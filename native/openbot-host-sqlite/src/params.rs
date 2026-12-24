use crate::{Result, Statement, ToSql};

pub trait Params {
    fn bind_to(self, statement: &mut Statement<'_>) -> Result<()>;
}

fn bind_all<'a>(statement: &mut Statement<'_>, values: impl Iterator<Item = &'a dyn ToSql>) -> Result<()> {
    let mut count = 0;
    for value in values {
        count += 1;
        statement.bind(count, value)?;
    }
    statement.expect_parameters(count)
}

impl Params for [&(dyn ToSql + Send + Sync); 0] {
    fn bind_to(self, statement: &mut Statement<'_>) -> Result<()> {
        statement.expect_parameters(0)
    }
}

impl Params for () {
    fn bind_to(self, statement: &mut Statement<'_>) -> Result<()> {
        statement.expect_parameters(0)
    }
}

impl Params for &[&dyn ToSql] {
    fn bind_to(self, statement: &mut Statement<'_>) -> Result<()> {
        bind_all(statement, self.iter().copied())
    }
}

macro_rules! arrays {
    ($($count:literal)*) => {
        $(
            impl<T: ToSql> Params for [T; $count] {
                fn bind_to(self, statement: &mut Statement<'_>) -> Result<()> {
                    bind_all(statement, self.iter().map(|value| value as &dyn ToSql))
                }
            }

            impl<T: ToSql + ?Sized> Params for &[&T; $count] {
                fn bind_to(self, statement: &mut Statement<'_>) -> Result<()> {
                    bind_all(statement, self.iter().map(|value| value as &dyn ToSql))
                }
            }
        )*
    };
}

arrays!(1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32);

macro_rules! tuples {
    ($(($($name:ident)+))*) => {
        $(
            impl<$($name: ToSql),+> Params for ($($name,)+) {
                #[expect(non_snake_case)]
                fn bind_to(self, statement: &mut Statement<'_>) -> Result<()> {
                    let ($($name,)+) = self;
                    bind_all(statement, [$(&$name as &dyn ToSql),+].into_iter())
                }
            }
        )*
    };
}

tuples! {
    (A) (A B) (A B C) (A B C D) (A B C D E) (A B C D E F) (A B C D E F G) (A B C D E F G H)
    (A B C D E F G H I) (A B C D E F G H I J) (A B C D E F G H I J K) (A B C D E F G H I J K L)
}

pub struct ParamsFromIter<I>(I);

pub fn params_from_iter<I>(values: I) -> ParamsFromIter<I>
where
    I: IntoIterator,
    I::Item: ToSql,
{
    ParamsFromIter(values)
}

impl<I> Params for ParamsFromIter<I>
where
    I: IntoIterator,
    I::Item: ToSql,
{
    fn bind_to(self, statement: &mut Statement<'_>) -> Result<()> {
        let mut count = 0;
        for value in self.0 {
            count += 1;
            statement.bind(count, &value)?;
        }
        statement.expect_parameters(count)
    }
}
