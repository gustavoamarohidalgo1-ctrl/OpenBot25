use crate::failure::{Failure, Outcome};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

pub struct Args {
    values: Vec<Value>,
}

impl Args {
    pub fn new(input: Value) -> Args {
        match input {
            Value::Array(values) => Args { values },
            single => Args { values: vec![single] },
        }
    }

    pub fn value(&self, index: usize) -> &Value {
        self.values.get(index).unwrap_or(&Value::Null)
    }

    pub fn is_given(&self, index: usize) -> bool {
        index < self.values.len()
    }

    pub fn is_missing(&self, index: usize) -> bool {
        self.value(index).is_null()
    }

    pub fn text(&self, index: usize) -> Outcome<&str> {
        self.value(index).as_str().ok_or_else(|| wrong(index, "text"))
    }

    pub fn optional_text(&self, index: usize) -> Outcome<Option<&str>> {
        match self.value(index) {
            Value::Null => Ok(None),
            Value::String(text) => Ok(Some(text)),
            _ => Err(wrong(index, "text or null")),
        }
    }

    pub fn integer(&self, index: usize) -> Outcome<i64> {
        let value = self.value(index);
        value
            .as_i64()
            .or_else(|| value.as_f64().filter(|number| number.fract() == 0.0).map(|number| number as i64))
            .ok_or_else(|| wrong(index, "a whole number"))
    }

    pub fn number(&self, index: usize) -> Outcome<f64> {
        self.value(index).as_f64().ok_or_else(|| wrong(index, "a number"))
    }

    pub fn flag(&self, index: usize) -> Outcome<bool> {
        match self.value(index) {
            Value::Null => Ok(false),
            Value::Bool(flag) => Ok(*flag),
            _ => Err(wrong(index, "true or false")),
        }
    }

    pub fn list(&self, index: usize) -> Outcome<&[Value]> {
        self.value(index).as_array().map(Vec::as_slice).ok_or_else(|| wrong(index, "a list"))
    }

    pub fn texts(&self, index: usize) -> Outcome<Vec<&str>> {
        self.list(index)?.iter().map(|item| item.as_str().ok_or_else(|| wrong(index, "a list of texts"))).collect()
    }

    pub fn parse<T: DeserializeOwned>(&self, index: usize) -> Outcome<T> {
        serde_json::from_value(self.value(index).clone())
            .map_err(|error| Failure::Message(format!("Argument {index}: {error}")))
    }
}

pub fn given<'de, T: Deserialize<'de>, D: Deserializer<'de>>(input: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(input).map(Some)
}

fn wrong(index: usize, expected: &str) -> Failure {
    Failure::Message(format!("Argument {index} must be {expected}."))
}

pub fn reply(value: impl Serialize) -> Outcome {
    serde_json::to_value(value).map_err(Failure::from)
}
