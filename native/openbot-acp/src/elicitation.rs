use crate::base::Rec as Fields;
use serde_json::{Value, json};

const OPTION_LABEL_LIMIT: usize = 120;
const PROTOTYPE_KEY: &str = "__proto__";

struct UnreadableNumber;

pub fn elicitation_reply(properties: &Fields, answers: Option<&Fields>) -> Option<Value> {
    let Some(answers) = answers else {
        return Some(json!({ "action": "decline" }));
    };
    let mut content = Fields::new();
    for (id, entry) in answers {
        let answer = answer_texts(entry);
        let Some(first) = answer.first() else {
            continue;
        };
        let property = properties.get(id).and_then(Value::as_object);
        let Ok(value) = field_value(property, first, &answer) else {
            return None;
        };
        if id != PROTOTYPE_KEY {
            content.insert(id.clone(), value);
        }
    }
    if content.is_empty() {
        return Some(json!({ "action": "decline" }));
    }
    Some(json!({ "action": "accept", "content": content }))
}

fn answer_texts(entry: &Value) -> Vec<&str> {
    entry
        .get("answers")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

fn field_value(
    property: Option<&Fields>,
    first: &str,
    answer: &[&str],
) -> Result<Value, UnreadableNumber> {
    let Some(property) = property else {
        return Ok(Value::from(first));
    };
    let kind = property.get("type").and_then(Value::as_str).unwrap_or("");
    let number = if matches!(kind, "number" | "integer") {
        typed_number(first)?
    } else {
        None
    };
    if kind == "array" {
        return Ok(Value::from(answer));
    }
    if kind == "boolean" {
        let lowered = first.to_ascii_lowercase();
        return Ok(Value::Bool(matches!(
            lowered.as_str(),
            "yes" | "true" | "1"
        )));
    }
    if let Some(selected) = titled_choice(property, first) {
        return Ok(Value::from(selected));
    }
    if let Some(selected) = listed_choice(property, first) {
        return Ok(Value::from(selected));
    }
    Ok(number.map_or_else(|| Value::from(first), Value::from))
}

fn titled_choice<'a>(property: &'a Fields, first: &'a str) -> Option<&'a str> {
    property
        .get("oneOf")?
        .as_array()?
        .iter()
        .filter_map(Value::as_object)
        .map(|option| {
            let constant = option.get("const").and_then(Value::as_str);
            let title = option.get("title").and_then(Value::as_str);
            (constant, title.or(constant).unwrap_or(""))
        })
        .find(|(_, label)| is_chosen(label, first))
        .map(|(constant, _)| constant.unwrap_or(first))
}

fn listed_choice<'a>(property: &'a Fields, first: &str) -> Option<&'a str> {
    property
        .get("enum")?
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .find(|label| is_chosen(label, first))
}

fn is_chosen(label: &str, answer: &str) -> bool {
    label == answer || label.chars().take(OPTION_LABEL_LIMIT).eq(answer.chars())
}

fn typed_number(text: &str) -> Result<Option<f64>, UnreadableNumber> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(Some(0.0));
    }
    if !is_decimal(trimmed) {
        return Err(UnreadableNumber);
    }
    let value = trimmed.parse::<f64>().ok().filter(|item| item.is_finite());
    Ok(value.map(|item| if item == 0.0 { 0.0 } else { item }))
}

fn is_decimal(text: &str) -> bool {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, Some(exponent)),
        None => (unsigned, None),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mantissa_is_valid =
        all_digits(whole) && all_digits(fraction) && whole.len() + fraction.len() > 0;
    let exponent_is_valid = exponent.is_none_or(|power| {
        let digits = power.strip_prefix(['+', '-']).unwrap_or(power);
        !digits.is_empty() && all_digits(digits)
    });
    mantissa_is_valid && exponent_is_valid
}

fn all_digits(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_digit())
}
