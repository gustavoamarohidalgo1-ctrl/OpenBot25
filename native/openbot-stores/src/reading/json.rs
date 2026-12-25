use crate::failure::{Failure, Outcome};
use crate::js_text::utf16_len;
use crate::lone_surrogates::without_lone_surrogates;
use serde::Serialize;
use std::borrow::Cow;

const EACH_BYTE: u64 = 0x0101_0101_0101_0101;

#[derive(Clone, Copy)]
pub struct Json<'a>(&'a str);

pub struct Record<'a>(Vec<(Cow<'a, str>, Json<'a>)>);

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

fn unescaped(json: &str) -> String {
    serde_json::from_str(json).or_else(|_| serde_json::from_str(&without_lone_surrogates(json))).unwrap_or_default()
}

impl<'a> Json<'a> {
    pub fn of(json: &'a str) -> Json<'a> {
        Json(json)
    }

    pub fn get(self) -> &'a str {
        self.0
    }

    pub fn text(self) -> Option<Cow<'a, str>> {
        let inner = self.0.strip_prefix('"')?.strip_suffix('"')?;
        Some(if inner.contains('\\') { Cow::Owned(unescaped(self.0)) } else { Cow::Borrowed(inner) })
    }

    pub fn number(self) -> Option<f64> {
        self.0.starts_with(|first: char| first == '-' || first.is_ascii_digit()).then(|| self.0.parse().ok())?
    }

    pub fn record(self) -> Option<Record<'a>> {
        Record::parse(self.0)
    }

    pub fn depth(self) -> usize {
        Reader::of(self.0).skip_nested().unwrap_or(0)
    }

    pub fn is_null(self) -> bool {
        self.0 == "null"
    }

    pub fn items(self) -> Option<Vec<Json<'a>>> {
        let mut items = Vec::new();
        Reader::of(self.0).each(b'[', b']', |reader| {
            items.push(reader.value()?);
            Some(())
        })?;
        Some(items)
    }
}

impl<'a> Record<'a> {
    pub fn parse(json: &'a str) -> Option<Record<'a>> {
        let mut record = Record(Vec::with_capacity(12));
        Reader::of(json).each(b'{', b'}', |reader| {
            let name = reader.value()?.text()?;
            reader.take(b':')?;
            record.set(name, reader.value()?);
            Some(())
        })?;
        Some(record)
    }

    pub fn fields(&self) -> impl Iterator<Item = (&str, Json<'a>)> {
        self.0.iter().map(|(name, value)| (name.as_ref(), *value))
    }

    pub fn get(&self, name: &str) -> Option<Json<'a>> {
        self.fields().find(|(known, _)| *known == name).map(|(_, value)| value)
    }

    pub fn text(&self, name: &str) -> Option<Cow<'a, str>> {
        self.get(name)?.text()
    }

    pub fn has(&self, name: &str, rule: impl Fn(Json<'_>) -> bool) -> bool {
        self.get(name).is_some_and(rule)
    }

    pub fn may_have(&self, name: &str, rule: impl Fn(Json<'_>) -> bool) -> bool {
        self.get(name).is_none_or(rule)
    }

    fn set(&mut self, name: Cow<'a, str>, value: Json<'a>) {
        match self.0.iter_mut().find(|(known, _)| *known == name) {
            Some(field) => field.1 = value,
            None => self.0.push((name, value)),
        }
    }
}

fn bytes_equal_to(word: u64, byte: u8) -> u64 {
    let difference = word ^ (EACH_BYTE * u64::from(byte));
    difference.wrapping_sub(EACH_BYTE) & !difference & (EACH_BYTE << 7)
}

fn next_mark(bytes: &[u8]) -> Option<usize> {
    let (words, rest) = bytes.as_chunks::<8>();
    for (index, word) in words.iter().enumerate() {
        let word = u64::from_le_bytes(*word);
        let marks = bytes_equal_to(word, b'"') | bytes_equal_to(word, b'\\');
        if marks != 0 {
            return Some(index * 8 + marks.trailing_zeros() as usize / 8);
        }
    }
    let last = rest.iter().position(|byte| matches!(byte, b'"' | b'\\'))?;
    Some(words.len() * 8 + last)
}

impl<'a> Reader<'a> {
    fn of(text: &'a str) -> Reader<'a> {
        Reader { text, at: 0 }
    }

    fn next(&mut self) -> Option<u8> {
        let rest = &self.text.as_bytes()[self.at..];
        self.at += rest.iter().position(|byte| !matches!(byte, b' ' | b'\n' | b'\r' | b'\t'))?;
        Some(self.text.as_bytes()[self.at])
    }

    fn take(&mut self, mark: u8) -> Option<()> {
        (self.next()? == mark).then(|| self.at += 1)
    }

    fn skip_string(&mut self) -> Option<()> {
        let bytes = self.text.as_bytes();
        self.at += 1;
        loop {
            self.at += next_mark(bytes.get(self.at..)?)?;
            if bytes[self.at] == b'"' {
                self.at += 1;
                return Some(());
            }
            self.at += 2;
        }
    }

    fn skip_nested(&mut self) -> Option<usize> {
        let (mut depth, mut deepest) = (0_usize, 0);
        loop {
            match *self.text.as_bytes().get(self.at)? {
                b'"' => {
                    self.skip_string()?;
                    continue;
                }
                b'{' | b'[' => {
                    depth += 1;
                    deepest = deepest.max(depth);
                }
                b'}' | b']' => depth -= 1,
                _ => {}
            }
            self.at += 1;
            if depth == 0 {
                return Some(deepest);
            }
        }
    }

    fn value(&mut self) -> Option<Json<'a>> {
        let first = self.next()?;
        let start = self.at;
        match first {
            b'"' => self.skip_string()?,
            b'{' | b'[' => drop(self.skip_nested()?),
            _ => {
                let is_end = |byte: &u8| matches!(byte, b',' | b':' | b'}' | b']' | b' ' | b'\n' | b'\r' | b'\t');
                let rest = &self.text.as_bytes()[start..];
                self.at += rest.iter().position(is_end).unwrap_or(rest.len());
            }
        }
        (self.at > start).then(|| Json(&self.text[start..self.at]))
    }

    fn each(&mut self, open: u8, close: u8, mut read: impl FnMut(&mut Reader<'a>) -> Option<()>) -> Option<()> {
        self.take(open)?;
        if self.take(close).is_none() {
            loop {
                read(self)?;
                if self.take(b',').is_none() {
                    break self.take(close)?;
                }
            }
        }
        self.next().is_none().then_some(())
    }
}

pub fn is_string(value: Json<'_>) -> bool {
    value.0.starts_with('"')
}

pub fn is_true(value: Json<'_>) -> bool {
    value.0 == "true"
}

pub fn is_flag(value: Json<'_>) -> bool {
    matches!(value.0, "true" | "false")
}

pub fn bounded(limit: usize) -> impl Fn(Json<'_>) -> bool {
    move |value| is_string(value) && (value.0.len() <= limit + 2 || value.text().is_some_and(|text| utf16_len(&text) <= limit))
}

pub fn one_of(values: &[&str]) -> impl Fn(Json<'_>) -> bool {
    move |value| value.text().is_some_and(|text| values.contains(&text.as_ref()))
}

pub fn number(rule: impl Fn(f64) -> bool) -> impl Fn(Json<'_>) -> bool {
    move |value| value.number().is_some_and(&rule)
}

pub fn nullable(rule: impl Fn(Json<'_>) -> bool) -> impl Fn(Json<'_>) -> bool {
    move |value| value.is_null() || rule(value)
}

pub fn list(limit: usize, rule: impl Fn(Json<'_>) -> bool) -> impl Fn(Json<'_>) -> bool {
    move |value| value.items().is_some_and(|items| items.len() <= limit && items.into_iter().all(&rule))
}

pub fn record(rule: impl Fn(&Record<'_>) -> bool) -> impl Fn(Json<'_>) -> bool {
    move |value| value.record().is_some_and(|record| rule(&record))
}

pub fn json(value: &impl Serialize) -> Outcome<String> {
    serde_json::to_string(value).map_err(Failure::from)
}

pub fn object<Name: AsRef<str>>(fields: impl IntoIterator<Item = (Name, String)>) -> Outcome<String> {
    let mut out = String::from("{");
    for (name, value) in fields {
        if out.len() > 1 {
            out.push(',');
        }
        out.push_str(&json(&name.as_ref())?);
        out.push(':');
        out.push_str(&value);
    }
    out.push('}');
    Ok(out)
}

pub fn array(items: &[String]) -> String {
    let length = items.iter().map(|item| item.len() + 1).sum::<usize>();
    let mut out = String::with_capacity(length + 2);
    out.push('[');
    for item in items {
        if out.len() > 1 {
            out.push(',');
        }
        out.push_str(item);
    }
    out.push(']');
    out
}
