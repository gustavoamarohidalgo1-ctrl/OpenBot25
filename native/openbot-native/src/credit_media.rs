use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_array(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = value.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    items
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_string)
                .ok_or_else(invalid)
        })
        .collect()
}

fn strings_value(values: Vec<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::Array(values.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn nullable_string(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn default_first(values: &[String], preferred: Option<&str>) -> Vec<String> {
    let Some(preferred) = preferred else {
        return values.to_vec();
    };
    let Some(position) = values.iter().position(|value| value == preferred) else {
        return values.to_vec();
    };
    let first = values[position].clone();
    let mut out = vec![first.clone()];
    out.extend(values.iter().filter(|value| *value != &first).cloned());
    out
}

fn chosen(values: &[String], value: &str, fallback: Option<&str>) -> Option<String> {
    if values.iter().any(|item| item == value) {
        return Some(value.to_string());
    }
    if let Some(fallback) = fallback
        && values.iter().any(|item| item == fallback)
    {
        return Some(fallback.to_string());
    }
    values.first().cloned()
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let mut units: Vec<u16> = text.encode_utf16().take(limit).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| invalid())
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn cm_string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn cm_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn cm_opt_text(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(|text| text.to_string())
}

fn cm_num_text(value: &Value) -> String {
    match value {
        Value::Number(number) => {
            if let Some(int) = number.as_i64() {
                int.to_string()
            } else if let Some(uint) = number.as_u64() {
                uint.to_string()
            } else if let Some(float) = number.as_f64() {
                if float.fract() == 0.0 && float.abs() < 9.0e15 {
                    format!("{}", float as i64)
                } else {
                    format!("{}", float)
                }
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

fn cm_num_field_of(value: &Value, key: &str) -> String {
    value.get(key).map_or_else(String::new, cm_num_text)
}

fn cm_num_field(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).map_or_else(String::new, cm_num_text)
}

fn cm_model_name(model: &Map<String, Value>) -> String {
    let name = cm_text(model, "name");
    match cm_opt_text(model, "variant") {
        Some(variant) if !variant.is_empty() => format!("{} \u{00b7} {}", name, variant),
        _ => name,
    }
}

fn cm_listed_model(request: &Value) -> Result<Value, String> {
    let model = request.get("model").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert("id".to_string(), model.get("id").cloned().unwrap_or(Value::Null));
    out.insert("kind".to_string(), model.get("kind").cloned().unwrap_or(Value::Null));
    out.insert("name".to_string(), Value::String(cm_model_name(&model)));
    out.insert("maker".to_string(), model.get("maker").cloned().unwrap_or(Value::Null));
    out.insert("aspects".to_string(), model.get("aspects").cloned().unwrap_or(Value::Null));
    out.insert("defaultAspect".to_string(), model.get("defaultAspect").cloned().unwrap_or(Value::Null));
    out.insert("resolutions".to_string(), model.get("resolutions").cloned().unwrap_or(Value::Null));
    out.insert("defaultResolution".to_string(), model.get("defaultResolution").cloned().unwrap_or(Value::Null));
    if cm_text(&model, "kind") == "video" {
        out.insert("durations".to_string(), model.get("durations").cloned().unwrap_or(Value::Null));
        out.insert("defaultDuration".to_string(), model.get("defaultDuration").cloned().unwrap_or(Value::Null));
        let frames = model.get("frames").and_then(Value::as_f64).unwrap_or(0.0);
        out.insert("firstFrame".to_string(), Value::Bool(frames >= 1.0));
        out.insert("lastFrame".to_string(), Value::Bool(frames >= 2.0));
        out.insert("audio".to_string(), model.get("audio").cloned().unwrap_or(Value::Null));
    }
    out.insert("referencePictures".to_string(), model.get("references").cloned().unwrap_or(Value::Null));
    out.insert("promptRequired".to_string(), model.get("promptRequired").cloned().unwrap_or(Value::Null));
    if model.get("welcome") == Some(&Value::Bool(true)) {
        out.insert("takesFreeCredits".to_string(), Value::Bool(true));
    }
    let mut prices: Vec<Value> = Vec::new();
    if let Some(Value::Array(items)) = model.get("prices") {
        for item in items {
            let Some(price) = item.as_object() else {
                continue;
            };
            let mut entry = Map::new();
            entry.insert("resolution".to_string(), price.get("resolution").cloned().unwrap_or(Value::Null));
            entry.insert("per".to_string(), price.get("unit").cloned().unwrap_or(Value::Null));
            entry.insert("credits".to_string(), price.get("credits").cloned().unwrap_or(Value::Null));
            if price.get("silentCredits").is_some() && price.get("silentCredits") != Some(&Value::Null) {
                entry.insert("silentCredits".to_string(), price.get("silentCredits").cloned().unwrap_or(Value::Null));
            }
            prices.push(Value::Object(entry));
        }
    }
    out.insert("prices".to_string(), Value::Array(prices));
    cm_string_result(Value::Object(out).to_string())
}

fn cm_frames(model: &Map<String, Value>) -> f64 {
    if cm_text(model, "kind") == "video" {
        model.get("frames").and_then(Value::as_f64).unwrap_or(0.0)
    } else {
        0.0
    }
}

fn cm_inputs(inputs: &Map<String, Value>) -> (bool, bool, usize) {
    let first = inputs.get("first").is_some_and(|value| !value.is_null());
    let last = inputs.get("last").is_some_and(|value| !value.is_null());
    let references = match inputs.get("references") {
        Some(Value::Array(items)) => items.len(),
        _ => 0,
    };
    (first, last, references)
}

fn cm_takes_inputs(model: &Map<String, Value>, inputs: &Map<String, Value>) -> bool {
    let (first, last, references) = cm_inputs(inputs);
    let frames = cm_frames(model);
    if first && frames < 1.0 {
        return false;
    }
    if last && frames < 2.0 {
        return false;
    }
    let allowed = model.get("references").and_then(Value::as_f64).unwrap_or(0.0);
    (references as f64) <= allowed
}

fn cm_input_problem(model: &Map<String, Value>, inputs: &Map<String, Value>) -> Option<String> {
    let (first, last, references) = cm_inputs(inputs);
    let frames = cm_frames(model);
    let id = cm_text(model, "id");
    if first && frames < 1.0 {
        return Some(format!("{} takes no first frame.", id));
    }
    if last && frames < 2.0 {
        return Some(format!("{} takes no last frame.", id));
    }
    if last && !first {
        return Some("Give firstFrame with lastFrame.".to_string());
    }
    let allowed = model.get("references").and_then(Value::as_f64).unwrap_or(0.0);
    if (references as f64) > allowed {
        if allowed == 0.0 {
            return Some(format!("{} takes no reference pictures.", id));
        }
        return Some(format!("{} takes at most {} reference pictures.", id, cm_num_text(&Value::from(allowed as i64))));
    }
    None
}

fn cm_input_problem_op(request: &Value) -> Result<Value, String> {
    let model = request.get("model").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let inputs = request.get("inputs").and_then(Value::as_object).cloned().unwrap_or_default();
    match cm_input_problem(&model, &inputs) {
        Some(text) => cm_string_result(text),
        None => cm_string_result("null".to_string()),
    }
}

fn cm_join_strs(record: &Map<String, Value>, key: &str) -> String {
    match record.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<&str>>()
            .join(", "),
        _ => String::new(),
    }
}

fn cm_request_problem_text(request: &Value) -> Result<Value, String> {
    let model = request.get("model").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let problem = request.get("problem").and_then(Value::as_str).unwrap_or("");
    let id = cm_text(&model, "id");
    let text = match problem {
        "aspect" => format!("aspect must be one of: {}.", cm_join_strs(&model, "aspects")),
        "resolution" => format!("resolution must be one of: {}.", cm_join_strs(&model, "resolutions")),
        "duration" => {
            let durations = match model.get("durations") {
                Some(Value::Array(items)) => items
                    .iter()
                    .map(cm_num_text)
                    .collect::<Vec<String>>()
                    .join(", "),
                _ => String::new(),
            };
            format!("duration must be one of: {} seconds.", durations)
        }
        "prompt" => "prompt is required for this model.".to_string(),
        "audio" => format!("{} makes no sound.", id),
        _ => format!("{} cannot make this request.", id),
    };
    cm_string_result(text)
}

fn cm_aspect_ratio_of(request: &Value) -> Result<Value, String> {
    let aspect = request.get("aspect").and_then(Value::as_str).unwrap_or("");
    let fallback = request.get("fallback").and_then(Value::as_str).unwrap_or("");
    let parse_part = |text: &str| -> Option<f64> {
        if text.is_empty() {
            return None;
        }
        text.parse::<f64>().ok()
    };
    let result = match aspect.split_once(':') {
        Some((width_text, height_text)) if !width_text.contains(':') && !height_text.contains(':') => {
            let valid = |text: &str| {
                !text.is_empty()
                    && text.chars().all(|ch| ch.is_ascii_digit() || ch == '.')
                    && text.matches('.').count() <= 1
                    && !text.starts_with('.')
                    && !text.ends_with('.')
            };
            if valid(width_text) && valid(height_text) {
                match (parse_part(width_text), parse_part(height_text)) {
                    (Some(width), Some(height)) if width > 0.0 && height > 0.0 => {
                        let ratio = width / height;
                        if ratio > 1.05 {
                            "landscape"
                        } else if ratio < 1.0 / 1.05 {
                            "portrait"
                        } else {
                            "square"
                        }
                    }
                    _ => fallback,
                }
            } else {
                fallback
            }
        }
        _ => fallback,
    };
    cm_string_result(result.to_string())
}

fn cm_extension_of(request: &Value) -> Result<Value, String> {
    let mime = request.get("mimeType").and_then(Value::as_str).unwrap_or("");
    let second = mime.split('/').nth(1).unwrap_or("");
    let cleaned: String = second
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .take(8)
        .collect();
    cm_string_result(if cleaned.is_empty() { "bin".to_string() } else { cleaned })
}

fn cm_chosen_model(request: &Value) -> Result<Value, String> {
    let models: Vec<Value> = match request.get("models") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let inputs = request.get("inputs").and_then(Value::as_object).cloned().unwrap_or_default();
    let find = |id: &str| -> Option<Value> {
        models
            .iter()
            .find(|item| item.as_object().is_some_and(|record| cm_text(record, "id") == id))
            .cloned()
    };
    let chosen = match request.get("requested") {
        Some(Value::String(id)) => find(id),
        _ => {
            let defaults: Vec<String> = match request.get("defaultModels") {
                Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
                _ => Vec::new(),
            };
            let mut found = None;
            for id in &defaults {
                if let Some(candidate) = find(id)
                    && let Some(record) = candidate.as_object()
                        && cm_takes_inputs(record, &inputs) {
                            found = Some(candidate);
                            break;
                        }
            }
            found.or_else(|| {
                models.iter().find(|item| {
                    item.as_object().is_some_and(|record| cm_takes_inputs(record, &inputs))
                }).cloned()
            })
        }
    };
    match chosen {
        Some(model) => cm_string_result(model.to_string()),
        None => cm_string_result("null".to_string()),
    }
}

fn cm_setting_choices(request: &Value) -> Result<Value, String> {
    let model = request.get("model").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let args = request.get("args").and_then(Value::as_object).cloned().unwrap_or_default();
    let absent = |record: &Map<String, Value>, key: &str| -> bool {
        !record.contains_key(key) || record.get(key) == Some(&Value::Null)
    };
    let resolutions: Vec<Option<Value>> = if absent(&args, "resolution") {
        match model.get("resolutions") {
            Some(Value::Array(items)) if !items.is_empty() => items.iter().map(|item| Some(item.clone())).collect(),
            _ => vec![args.get("resolution").cloned().filter(|value| !value.is_null())],
        }
    } else {
        vec![args.get("resolution").cloned()]
    };
    let durations: Vec<Option<Value>> = if cm_text(&model, "kind") == "video" && absent(&args, "duration") {
        match model.get("durations") {
            Some(Value::Array(items)) if !items.is_empty() => items.iter().map(|item| Some(item.clone())).collect(),
            _ => vec![args.get("duration").cloned().filter(|value| !value.is_null())],
        }
    } else {
        vec![args.get("duration").cloned().filter(|value| !value.is_null())]
    };
    let model_id = model.get("id").cloned().unwrap_or(Value::Null);
    let mut out: Vec<Value> = Vec::new();
    for resolution in &resolutions {
        for duration in &durations {
            let mut entry = args.clone();
            match resolution {
                Some(value) => {
                    entry.insert("resolution".to_string(), value.clone());
                }
                None => {
                    entry.shift_remove("resolution");
                }
            }
            match duration {
                Some(value) => {
                    entry.insert("duration".to_string(), value.clone());
                }
                None => {
                    entry.shift_remove("duration");
                }
            }
            entry.insert("model".to_string(), model_id.clone());
            out.push(Value::Object(entry));
        }
    }
    cm_string_result(Value::Array(out).to_string())
}

fn cm_job_of(record: &Map<String, Value>) -> Map<String, Value> {
    record.get("job").and_then(Value::as_object).cloned().unwrap_or_default()
}

fn cm_model_of(record: &Map<String, Value>) -> Map<String, Value> {
    record.get("model").and_then(Value::as_object).cloned().unwrap_or_default()
}

fn cm_settings_text(job: &Map<String, Value>) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(resolution) = job.get("resolution")
        && !resolution.is_null() {
            parts.push(cm_num_or_str(resolution));
        }
    if let Some(duration) = job.get("duration")
        && !duration.is_null() {
            parts.push(format!("{} s", cm_num_text(duration)));
        }
    parts.join(", ")
}

fn cm_num_or_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => cm_num_text(other),
    }
}

fn cm_free_offer_text(request: &Value) -> Result<Value, String> {
    let tool = request.get("tool").and_then(Value::as_str).unwrap_or("").to_string();
    let short = request.get("short").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let free = request.get("free").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let spendable = cm_num_field_of(request, "spendable");
    let short_model = cm_model_of(&short);
    let free_model = cm_model_of(&free);
    let free_job = cm_job_of(&free);
    let mut settings_parts: Vec<String> = vec![format!("model \"{}\"", cm_text(&free_model, "id"))];
    if let Some(resolution) = free_job.get("resolution")
        && !resolution.is_null() {
            settings_parts.push(format!("resolution \"{}\"", cm_num_or_str(resolution)));
        }
    if let Some(duration) = free_job.get("duration")
        && !duration.is_null() {
            settings_parts.push(format!("duration {}", cm_num_text(duration)));
        }
    let settings = settings_parts.join(", ");
    let balance = if short_model.get("welcome") == Some(&Value::Bool(true)) {
        format!("the free credits are {}, too few for these settings", spendable)
    } else {
        format!("the paid balance is {}", spendable)
    };
    let free_cost = cm_num_field(&free, "cost");
    let next = if cm_text(&free_model, "id") == cm_text(&short_model, "id") {
        format!("It fits at lower settings: call {} again with {} ({} credits).", tool, settings, free_cost)
    } else {
        format!(
            "{} takes free credits: call {} again with {} ({} credits).",
            cm_model_name(&free_model),
            tool,
            settings,
            free_cost
        )
    };
    let text = format!(
        "Nothing was spent. {} costs {} credits, and {}. {} When the user named {}, ask the user first; they add paid credits in Settings > Credits.",
        cm_text(&short_model, "id"),
        cm_num_field(&short, "cost"),
        balance,
        next,
        cm_text(&short_model, "id")
    );
    cm_string_result(text)
}

fn cm_free_note_text(request: &Value) -> Result<Value, String> {
    let asked = request.get("asked").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let free = request.get("free").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let asked_model = cm_model_of(&asked);
    let free_model = cm_model_of(&free);
    let asked_name = cm_model_name(&asked_model);
    let free_name = cm_model_name(&free_model);
    let settings = cm_settings_text(&cm_job_of(&free));
    let used = if settings.is_empty() {
        free_name.clone()
    } else {
        format!("{} at {}", free_name, settings)
    };
    let text = if asked_model.get("welcome") != Some(&Value::Bool(true)) {
        format!(
            "The paid balance was too low for {}, so OpenBot used {}, which takes free credits.",
            asked_name, used
        )
    } else if cm_text(&free_model, "id") == cm_text(&asked_model, "id") {
        format!(
            "The free credits were too few for {} at the asked settings, so OpenBot used {}.",
            asked_name, used
        )
    } else {
        format!(
            "The free credits were too few for {}, so OpenBot used {}, which also takes free credits.",
            asked_name, used
        )
    };
    cm_string_result(text)
}

fn cm_free_note(request: &Value) -> Result<Value, String> {
    match request.get("freeNote") {
        Some(value @ Value::String(_)) => {
            let mut out = Map::new();
            out.insert("note".to_string(), value.clone());
            cm_string_result(Value::Object(out).to_string())
        }
        _ => cm_string_result("{}".to_string()),
    }
}

fn cm_choice_of(request: &Value) -> Result<Value, String> {
    let planned = request.get("planned").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let model = cm_model_of(&planned);
    let job = cm_job_of(&planned);
    let mut out = Map::new();
    out.insert("model".to_string(), Value::String(cm_text(&model, "id")));
    out.insert("aspect".to_string(), job.get("aspect").cloned().unwrap_or(Value::Null));
    out.insert("resolution".to_string(), job.get("resolution").cloned().unwrap_or(Value::Null));
    out.insert("duration".to_string(), job.get("duration").cloned().unwrap_or(Value::Null));
    out.insert("audio".to_string(), job.get("audio").cloned().unwrap_or(Value::Null));
    cm_string_result(Value::Object(out).to_string())
}

fn cm_approval_offer(request: &Value) -> Result<Value, String> {
    let models: Vec<Value> = match request.get("models") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let kind = request.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
    let planned = request.get("planned").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let planned_model = cm_model_of(&planned);
    let planned_id = cm_text(&planned_model, "id");
    let planned_inputs = planned.get("inputs").and_then(Value::as_object).cloned().unwrap_or_default();
    let job = cm_job_of(&planned);
    let mut offered: Vec<Value> = vec![Value::Object(planned_model.clone())];
    for item in &models {
        let Some(record) = item.as_object() else {
            continue;
        };
        if cm_text(record, "kind") != kind || cm_text(record, "id") == planned_id {
            continue;
        }
        if cm_input_problem(record, &planned_inputs).is_some() {
            continue;
        }
        offered.push(item.clone());
    }
    offered.truncate(200);
    let defaults: Vec<String> = match request.get("defaultModels") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let default_model = defaults
        .iter()
        .find(|id| {
            offered.iter().any(|item| {
                item.as_object().is_some_and(|record| cm_text(record, "id") == **id)
            })
        })
        .map(|id| Value::String(id.clone()))
        .unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind));
    out.insert("prompt".to_string(), job.get("prompt").cloned().unwrap_or(Value::Null));
    out.insert("agentModel".to_string(), Value::String(planned_id));
    let choice = cm_choice_of(&serde_json::json!({ "planned": planned }))?;
    let choice_value = choice.get("value").cloned().unwrap_or(Value::Null);
    let choice_parsed: Value = serde_json::from_str(choice_value.as_str().unwrap_or("null")).unwrap_or(Value::Null);
    out.insert("choice".to_string(), choice_parsed);
    out.insert("defaultModel".to_string(), default_model);
    out.insert("canSetDefault".to_string(), Value::Bool(true));
    out.insert("models".to_string(), Value::Array(offered));
    if let Some(balance) = request.get("balance").and_then(Value::as_object) {
        let mut balance_out = Map::new();
        balance_out.insert("available".to_string(), balance.get("available").cloned().unwrap_or(Value::Null));
        let welcome = balance.get("welcome").filter(|value| !value.is_null()).cloned().unwrap_or(Value::from(0));
        balance_out.insert("welcome".to_string(), welcome);
        out.insert("balance".to_string(), Value::Object(balance_out));
    }
    cm_string_result(Value::Object(out).to_string())
}

fn cm_arguments_of(request: &Value) -> Result<Value, String> {
    let prompt = request.get("prompt").and_then(Value::as_str).unwrap_or("").to_string();
    let choice = request.get("choice").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert("prompt".to_string(), Value::String(prompt));
    out.insert("model".to_string(), choice.get("model").cloned().unwrap_or(Value::Null));
    if let Some(aspect) = choice.get("aspect")
        && !aspect.is_null() {
            out.insert("aspect".to_string(), aspect.clone());
        }
    if let Some(resolution) = choice.get("resolution")
        && !resolution.is_null() {
            out.insert("resolution".to_string(), resolution.clone());
        }
    if let Some(duration) = choice.get("duration")
        && !duration.is_null() {
            out.insert("duration".to_string(), duration.clone());
        }
    out.insert("audio".to_string(), choice.get("audio").cloned().unwrap_or(Value::Null));
    cm_string_result(Value::Object(out).to_string())
}

fn cm_settings_text_op(request: &Value) -> Result<Value, String> {
    let planned = request.get("planned").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    cm_string_result(cm_settings_text(&cm_job_of(&planned)))
}

fn cm_blocked_text(request: &Value) -> Result<Value, String> {
    let blocked = request.get("blocked").and_then(Value::as_object).cloned().unwrap_or_default();
    let cost = cm_num_field_of(request, "cost");
    let text = if cm_text(&blocked, "reason") == "agentsOff" {
        "Agents on this server cannot use credits.".to_string()
    } else {
        let balance = match blocked.get("balance") {
            Some(value) if !value.is_null() => cm_num_text(value),
            _ => "0".to_string(),
        };
        format!("This costs {} credits, and the balance is {}.", cost, balance)
    };
    cm_string_result(text)
}

fn cm_free_fit_value(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn cm_op_free_fit(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut asked: Vec<Value> = record.get("asked").and_then(Value::as_array).cloned().unwrap_or_default();
    asked.sort_by(|left, right| {
        let left_cost = left.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
        let right_cost = right.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
        left_cost.partial_cmp(&right_cost).unwrap_or(std::cmp::Ordering::Equal)
    });
    if let Some(first) = asked.first() {
        let job = first.get("job").cloned().unwrap_or(Value::Null);
        return cm_free_fit_value(job.to_string());
    }
    let mut reduced: Vec<Value> = record.get("reduced").and_then(Value::as_array).cloned().unwrap_or_default();
    reduced.sort_by(|left, right| {
        let left_duration = left.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
        let right_duration = right.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
        let by_duration = right_duration.partial_cmp(&left_duration).unwrap_or(std::cmp::Ordering::Equal);
        if by_duration != std::cmp::Ordering::Equal {
            return by_duration;
        }
        let left_cost = left.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
        let right_cost = right.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
        right_cost.partial_cmp(&left_cost).unwrap_or(std::cmp::Ordering::Equal)
    });
    match reduced.first() {
        Some(first) => cm_free_fit_value(first.get("job").cloned().unwrap_or(Value::Null).to_string()),
        None => cm_free_fit_value("null".to_string()),
    }
}

fn cm_op_late_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let texts = record.get("texts").and_then(Value::as_object).cloned().unwrap_or_default();
    let pick = |key: &str| texts.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let text = if record.get("success") != Some(&Value::Bool(true)) {
        pick("failed")
    } else {
        let shown = if record.get("kind").and_then(Value::as_str) == Some("image") {
            pick("shownImage")
        } else {
            pick("shownVideo")
        };
        match record.get("file").and_then(Value::as_str) {
            Some(file) => format!("{} {}", shown, pick("fileText").replace("{file}", file)),
            None => shown,
        }
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn cm_op_start_run(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut facts = Map::new();
    facts.insert("agentId".to_string(), Value::String(text_of("agentId")));
    facts.insert("turnId".to_string(), Value::String(text_of("turnId")));
    facts.insert("kind".to_string(), Value::String(text_of("kind")));
    facts.insert("outcome".to_string(), Value::String("failed".to_string()));
    for key in [
        "agentModel",
        "model",
        "modelSource",
        "cost",
        "charged",
        "resolution",
        "durationSeconds",
        "audio",
        "hold",
        "approval",
    ] {
        facts.insert(key.to_string(), Value::Null);
    }
    let mut result = Map::new();
    result.insert("facts".to_string(), Value::Object(facts));
    result.insert(
        "startedAt".to_string(),
        record
            .get("startedAt")
            .and_then(Value::as_i64)
            .map(Value::from)
            .unwrap_or_else(|| record.get("startedAt").and_then(Value::as_f64).map(Value::from).unwrap_or(Value::Null)),
    );
    result.insert("delivering".to_string(), Value::Bool(false));
    let mut out = Map::new();
    out.insert("value".to_string(), Value::Object(result));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "startRun" => cm_op_start_run(&request),
        "lateText" => cm_op_late_text(&request),
        "freeFit" => cm_op_free_fit(&request),
        "plannedJobBase" => {
            let models = request.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
            let kind = field_str(&request, "kind").unwrap_or("").to_string();
            let of_kind: Vec<Value> = models
                .iter()
                .filter(|model| model.get("kind").and_then(Value::as_str) == Some(kind.as_str()))
                .cloned()
                .collect();
            let finish_error = |message: String| -> Result<Value, String> {
                let rendered = serde_json::json!({ "error": message });
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(rendered.to_string()));
                Ok(Value::Object(out))
            };
            if of_kind.is_empty() {
                return finish_error(format!("No {kind} model is available now. Try again later."));
            }
            let Some(chosen) = request.get("chosen").and_then(Value::as_object).cloned() else {
                let list_tool = field_str(&request, "listTool").unwrap_or("").to_string();
                return match request.get("argsModel").and_then(Value::as_str) {
                    None => finish_error(format!("No {kind} model takes these pictures. Call {list_tool}.")),
                    Some(requested) => finish_error(format!(
                        "{requested} is not a {kind} model. Call {list_tool} for the model ids."
                    )),
                };
            };
            if let Some(problem) = request.get("inputProblem").and_then(Value::as_str)
                && !problem.is_empty() {
                    return finish_error(problem.to_string());
                }
            let args = request.get("args").and_then(Value::as_object).cloned().unwrap_or_default();
            let text_of = |record: &Map<String, Value>, key: &str| -> Option<String> {
                record.get(key).and_then(Value::as_str).map(|text| text.to_string())
            };
            let first_of = |record: &Map<String, Value>, key: &str| -> Option<Value> {
                record.get(key).and_then(Value::as_array).and_then(|items| items.first()).cloned()
            };
            let aspect = text_of(&args, "aspect")
                .map(Value::String)
                .or_else(|| text_of(&chosen, "defaultAspect").map(Value::String))
                .or_else(|| first_of(&chosen, "aspects"))
                .unwrap_or(Value::Null);
            let resolution = text_of(&args, "resolution")
                .map(Value::String)
                .or_else(|| text_of(&chosen, "defaultResolution").map(Value::String))
                .or_else(|| first_of(&chosen, "resolutions"))
                .unwrap_or(Value::Null);
            let duration = if kind == "video" {
                args.get("duration")
                    .cloned()
                    .filter(|value| !value.is_null())
                    .or_else(|| chosen.get("defaultDuration").cloned().filter(|value| !value.is_null()))
                    .or_else(|| first_of(&chosen, "durations"))
                    .unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            let audio = chosen.get("audio").and_then(Value::as_bool) == Some(true)
                && args.get("audio").and_then(Value::as_bool) != Some(false);
            let job = serde_json::json!({
                "model": chosen.get("id").cloned().unwrap_or(Value::Null),
                "prompt": args.get("prompt").cloned().unwrap_or(Value::Null),
                "aspect": aspect,
                "resolution": resolution,
                "duration": duration,
                "count": 1,
                "audio": audio,
            });
            let rendered = serde_json::json!({ "job": job, "modelId": chosen.get("id").cloned().unwrap_or(Value::Null) });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "defaultFirst" => {
            let values = string_array(&request, "values")?;
            let preferred = request.get("preferred").and_then(Value::as_str);
            strings_value(default_first(&values, preferred))
        }
        "workflowAspects" => {
            let aspects = string_array(&request, "aspects")?;
            let allowed = string_array(&request, "allowed")?;
            let preferred = request.get("defaultAspect").and_then(Value::as_str);
            let filtered: Vec<String> = aspects
                .into_iter()
                .filter(|aspect| allowed.contains(aspect))
                .collect();
            if filtered.is_empty() {
                let mut result = Map::new();
                result.insert("value".to_string(), Value::Null);
                return Ok(Value::Object(result));
            }
            strings_value(default_first(&filtered, preferred))
        }
        "workflowInputs" => {
            let frames = request.get("frames").and_then(Value::as_i64).ok_or_else(invalid)?;
            let references = request
                .get("references")
                .and_then(Value::as_i64)
                .ok_or_else(invalid)?;
            let mut out = Vec::new();
            if frames > 0 {
                out.push("frames".to_string());
            }
            if references > 0 {
                out.push("references".to_string());
            }
            strings_value(out)
        }
        "modelName" => {
            let name = request.get("name").and_then(Value::as_str).ok_or_else(invalid)?;
            let variant = request.get("variant").and_then(Value::as_str);
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
            let full = match variant {
                Some(variant) if !variant.is_empty() => format!("{name} · {variant}"),
                _ => name.to_string(),
            };
            let sliced = slice_utf16(&full, limit)?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(sliced));
            Ok(Value::Object(result))
        }
        "durationsFilter" => {
            let values = request.get("values").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut out: Vec<Value> = Vec::new();
            for item in values {
                let Some(number) = item.as_f64() else {
                    continue;
                };
                if number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_991.0 {
                    out.push(Value::from(number as i64));
                }
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(out));
            Ok(Value::Object(result))
        }
        "chosen" => {
            let values = string_array(&request, "values")?;
            let value = request.get("value").and_then(Value::as_str).ok_or_else(invalid)?;
            let fallback = request.get("fallback").and_then(Value::as_str);
            nullable_string(chosen(&values, value, fallback))
        }
        "chosenNumber" => {
            let values = request.get("values").and_then(Value::as_array).ok_or_else(invalid)?;
            let numbers: Vec<f64> = values
                .iter()
                .map(|item| item.as_f64().ok_or_else(invalid))
                .collect::<Result<Vec<_>, String>>()?;
            let value = request.get("value").and_then(Value::as_f64).ok_or_else(invalid)?;
            let fallback = request.get("fallback").and_then(Value::as_f64);
            let picked = if numbers.contains(&value) {
                Some(value)
            } else if fallback.is_some_and(|candidate| numbers.contains(&candidate)) {
                fallback
            } else {
                numbers.first().copied()
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                picked.map_or(Value::Null, |number| Value::from(number as i64)),
            );
            Ok(Value::Object(result))
        }
        "creditJobRequest" => {
            let mut job = Map::new();
            job.insert(
                "jobId".to_string(),
                Value::String(
                    request
                        .get("jobId")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?
                        .to_string(),
                ),
            );
            job.insert(
                "model".to_string(),
                Value::String(
                    request
                        .get("model")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?
                        .to_string(),
                ),
            );
            job.insert(
                "prompt".to_string(),
                Value::String(
                    request
                        .get("prompt")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?
                        .to_string(),
                ),
            );
            for field in ["aspect", "resolution", "duration"] {
                job.insert(field.to_string(), request.get(field).cloned().ok_or_else(invalid)?);
            }
            job.insert("count".to_string(), Value::from(1));
            job.insert(
                "audio".to_string(),
                Value::Bool(request.get("audio").and_then(Value::as_bool).unwrap_or(false)),
            );
            let mut result = Map::new();
            result.insert("job".to_string(), Value::Object(job));
            Ok(Value::Object(result))
        }
        "creditUploadPicks" => {
            let frames_total = request.get("frames").and_then(Value::as_i64).ok_or_else(invalid)?;
            let references_total = request
                .get("references")
                .and_then(Value::as_i64)
                .ok_or_else(invalid)?;
            let firsts = string_array(&request, "firsts")?;
            let lasts = string_array(&request, "lasts")?;
            let refs = string_array(&request, "referencesList")?;
            let is_video = request.get("isVideo").and_then(Value::as_bool).unwrap_or(false);
            let frames_allowed = if is_video { frames_total } else { 0 };
            let mut spare: Vec<String> = if references_total == 0 {
                let mut deduped: Vec<String> = Vec::new();
                for item in &refs {
                    if !deduped.contains(item) {
                        deduped.push(item.clone());
                    }
                }
                deduped
            } else {
                Vec::new()
            };
            let take_spare = |spare: &mut Vec<String>| -> Option<String> {
                if spare.is_empty() {
                    None
                } else {
                    Some(spare.remove(0))
                }
            };
            let first = if frames_allowed > 0 {
                firsts.first().cloned().or_else(|| take_spare(&mut spare))
            } else {
                None
            };
            let last = if frames_allowed > 1 && first.is_some() {
                lasts.first().cloned().or_else(|| take_spare(&mut spare))
            } else {
                None
            };
            let loose: Vec<String> = if frames_allowed == 0 {
                let mut all = firsts.clone();
                all.extend(lasts.iter().cloned());
                all
            } else {
                Vec::new()
            };
            let mut combined: Vec<String> = Vec::new();
            for item in refs.iter().chain(loose.iter()) {
                if !combined.contains(item) {
                    combined.push(item.clone());
                }
            }
            let take_count = usize::try_from(references_total).unwrap_or(0);
            combined.truncate(take_count);
            let mut picks: Vec<Value> = Vec::new();
            let push_pick = |picks: &mut Vec<Value>, attachment: &str, role: &str| {
                let mut pick = Map::new();
                pick.insert("attachmentId".to_string(), Value::String(attachment.to_string()));
                pick.insert("role".to_string(), Value::String(role.to_string()));
                picks.push(Value::Object(pick));
            };
            if let Some(first) = &first {
                push_pick(&mut picks, first, "first");
            }
            if let Some(last) = &last {
                push_pick(&mut picks, last, "last");
            }
            for reference in &combined {
                push_pick(&mut picks, reference, "reference");
            }
            let mut result = Map::new();
            result.insert("picks".to_string(), Value::Array(picks));
            Ok(Value::Object(result))
        }
        "listedModel" => cm_listed_model(&request),
        "inputProblem" => cm_input_problem_op(&request),
        "requestProblemText" => cm_request_problem_text(&request),
        "aspectRatioOf" => cm_aspect_ratio_of(&request),
        "extensionOf" => cm_extension_of(&request),
        "chosenModel" => cm_chosen_model(&request),
        "settingChoices" => cm_setting_choices(&request),
        "freeOfferText" => cm_free_offer_text(&request),
        "freeNoteText" => cm_free_note_text(&request),
        "settingsText" => cm_settings_text_op(&request),
        "freeNote" => cm_free_note(&request),
        "choiceOf" => cm_choice_of(&request),
        "approvalOffer" => cm_approval_offer(&request),
        "argumentsOf" => cm_arguments_of(&request),
        "blockedText" => cm_blocked_text(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_credit_media_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op() {
        assert!(run(json!({ "op": "__unknown__" })).is_err());
    }
}
