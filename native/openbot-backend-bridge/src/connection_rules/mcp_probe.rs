use crate::js_text::{flag_field, list_field, number_field, text_field};
use serde_json::{Map, Value};

fn optional_status(input: &Map<String, Value>, key: &str) -> Result<Option<f64>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => number_field(input, key).map(Some),
    }
}

pub fn refusal_lookup(input: &Map<String, Value>) -> Result<Value, String> {
    let may_look = flag_field(input, "canOfferSignIn")? && !flag_field(input, "hasCredential")?;
    let Some(status) = optional_status(input, "status")?.filter(|_| may_look) else {
        return Ok(Value::from("none"));
    };
    let signed_out = status == 401.0;
    let lookup = if signed_out && !flag_field(input, "bearer")? {
        "resource"
    } else if signed_out && !flag_field(input, "resourceMetadata")? {
        "signInMetadata"
    } else if status == 403.0 && !flag_field(input, "hasAuthorization")? {
        "authorizationServer"
    } else {
        "none"
    };
    Ok(Value::from(lookup))
}

pub fn failed_probe_step(input: &Map<String, Value>) -> Result<Value, String> {
    let status = optional_status(input, "status")?;
    let step = if !flag_field(input, "signInOpen")? {
        let modern_may_work =
            flag_field(input, "http")? && status == Some(400.0) && flag_field(input, "timeLeft")?;
        if modern_may_work {
            "tryModernProtocol"
        } else {
            "report"
        }
    } else if flag_field(input, "unauthorized")? {
        "completeSignIn"
    } else if status != Some(403.0) || flag_field(input, "hasCredential")? {
        "report"
    } else {
        "beginSignIn"
    };
    Ok(Value::from(step))
}

fn names_sign_in(answer: &Value) -> Result<Option<bool>, String> {
    let Some(fields) = answer.as_object() else {
        return if answer.is_null() {
            Ok(None)
        } else {
            Err("invalidField:answers".to_string())
        };
    };
    if flag_field(fields, "ok")? {
        return Ok(Some(text_field(fields, "contentType")?.contains("json")));
    }
    let status = number_field(fields, "status")?;
    let absent = [404.0, 410.0, 401.0].contains(&status);
    Ok(absent.then_some(false))
}

pub fn sign_in_metadata_verdict(input: &Map<String, Value>) -> Result<Value, String> {
    let answers = list_field(input, "answers")?
        .iter()
        .map(names_sign_in)
        .collect::<Result<Vec<_>, _>>()?;
    if answers.contains(&Some(true)) {
        return Ok(Value::Bool(true));
    }
    Ok(if answers.contains(&None) {
        Value::Null
    } else {
        Value::Bool(false)
    })
}
