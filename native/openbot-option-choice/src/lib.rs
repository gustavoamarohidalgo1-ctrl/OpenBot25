use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn text_of(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or("").to_string()
}

fn string_list(values: &[Value]) -> Vec<String> {
    values
        .iter()
        .filter_map(|value| value.as_str().map(|text| text.to_string()))
        .collect()
}

fn dedupe_texts(values: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for value in values {
        if !out.iter().any(|seen| seen == value) {
            out.push(value.clone());
        }
    }
    out
}

fn identity_sent(options: &[String]) -> Value {
    let mut sent = Map::new();
    for option in options {
        sent.insert(option.clone(), Value::String(option.clone()));
    }
    Value::Object(sent)
}

fn option_outcome(
    parameter: &Map<String, Value>,
    needs_more: &[String],
    canvas_defaults: &Map<String, Value>,
    service_choice: &str,
    max_values: f64,
    max_text: f64,
) -> Value {
    let name = text_of(parameter.get("name"));
    let values: Vec<Value> = parameter
        .get("options")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let values_max = max_values.max(0.0) as usize;
    let text_max = max_text.max(0.0) as usize;
    let is_option_value = |value: &String| !value.is_empty() && value.chars().count() <= text_max;
    let all_boolean = !values.is_empty() && values.iter().all(|value| value.is_boolean());
    let default_is_bool = parameter.get("default").is_some_and(Value::is_boolean);
    if parameter.get("type").and_then(Value::as_str) == Some("boolean") || default_is_bool || all_boolean {
        let default_on = parameter.get("default").and_then(Value::as_bool) == Some(true);
        let mut option = Map::new();
        option.insert("name".to_string(), Value::String(name));
        option.insert("kind".to_string(), Value::String("switch".to_string()));
        option.insert(
            "values".to_string(),
            Value::Array(vec![Value::String("off".to_string()), Value::String("on".to_string())]),
        );
        option.insert(
            "default".to_string(),
            Value::String(if default_on { "on" } else { "off" }.to_string()),
        );
        let mut sent = Map::new();
        sent.insert("off".to_string(), Value::Bool(false));
        sent.insert("on".to_string(), Value::Bool(true));
        let mut out = Map::new();
        out.insert("option".to_string(), Value::Object(option));
        out.insert("sent".to_string(), Value::Object(sent));
        return Value::Object(out);
    }
    let listed = dedupe_texts(&string_list(&values));
    if listed.len() != values.len() {
        return Value::Null;
    }
    let options: Vec<String> = listed
        .into_iter()
        .filter(|value| !needs_more.iter().any(|needed| needed == value))
        .collect();
    if options.len() < 2 {
        return Value::Null;
    }
    let fallback = text_of(parameter.get("default"));
    if options.len() == 2 && options.iter().any(|value| value == "on") && options.iter().any(|value| value == "off") {
        let mut option = Map::new();
        option.insert("name".to_string(), Value::String(name));
        option.insert("kind".to_string(), Value::String("switch".to_string()));
        option.insert(
            "values".to_string(),
            Value::Array(vec![Value::String("off".to_string()), Value::String("on".to_string())]),
        );
        option.insert(
            "default".to_string(),
            Value::String(if fallback == "on" { "on" } else { "off" }.to_string()),
        );
        let mut sent = Map::new();
        sent.insert("off".to_string(), Value::String("off".to_string()));
        sent.insert("on".to_string(), Value::String("on".to_string()));
        let mut out = Map::new();
        out.insert("option".to_string(), Value::Object(option));
        out.insert("sent".to_string(), Value::Object(sent));
        return Value::Object(out);
    }
    if let Some(preferred) = canvas_defaults.get(&name).and_then(Value::as_str) {
        if !options.iter().any(|value| value == preferred) {
            return preferred_fallback(
                name,
                &options,
                &fallback,
                service_choice,
                values_max,
                &is_option_value,
            );
        }
        if options.len() > values_max || !options.iter().all(&is_option_value) {
            return Value::Null;
        }
        return choice_outcome(name, options.clone(), preferred.to_string(), &options);
    }
    preferred_fallback(name, &options, &fallback, service_choice, values_max, &is_option_value)
}

fn preferred_fallback(
    name: String,
    options: &[String],
    fallback: &str,
    service_choice: &str,
    values_max: usize,
    is_option_value: &dyn Fn(&String) -> bool,
) -> Value {
    let chosen = if options.iter().any(|value| value == fallback) {
        fallback.to_string()
    } else {
        service_choice.to_string()
    };
    let shown: Vec<String> = if options.iter().any(|value| value == &chosen) {
        options.to_vec()
    } else {
        let mut with_service = vec![service_choice.to_string()];
        with_service.extend(options.iter().cloned());
        with_service
    };
    if shown.len() > values_max || !options.iter().all(is_option_value) {
        return Value::Null;
    }
    choice_outcome(name, shown, chosen, options)
}

fn choice_outcome(name: String, shown: Vec<String>, chosen: String, sent_options: &[String]) -> Value {
    let mut option = Map::new();
    option.insert("name".to_string(), Value::String(name));
    option.insert("kind".to_string(), Value::String("choice".to_string()));
    option.insert(
        "values".to_string(),
        Value::Array(shown.into_iter().map(Value::String).collect::<Vec<Value>>()),
    );
    option.insert("default".to_string(), Value::String(chosen));
    let mut out = Map::new();
    out.insert("option".to_string(), Value::Object(option));
    out.insert("sent".to_string(), identity_sent(sent_options));
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "optionChoiceAll" => {
            let parameter = request
                .get("parameter")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let needs_value = request
                .get("needsMore")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let needs_more = string_list(needs_value);
            let canvas_defaults = request
                .get("canvasDefaults")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let service_choice = request
                .get("serviceChoice")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max_values = request
                .get("maxValues")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max_text = request
                .get("maxText")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(option_outcome(
                parameter,
                &needs_more,
                canvas_defaults,
                service_choice,
                max_values,
                max_text,
            ))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_option_choice_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_option_choice_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
