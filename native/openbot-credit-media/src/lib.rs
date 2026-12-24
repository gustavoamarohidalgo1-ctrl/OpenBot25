use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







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
    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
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
                    && cm_takes_inputs(record, &inputs)
                {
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
        && !resolution.is_null()
    {
        parts.push(cm_num_or_str(resolution));
    }
    if let Some(duration) = job.get("duration")
        && !duration.is_null()
    {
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
        && !resolution.is_null()
    {
        settings_parts.push(format!("resolution \"{}\"", cm_num_or_str(resolution)));
    }
    if let Some(duration) = free_job.get("duration")
        && !duration.is_null()
    {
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
        && !aspect.is_null()
    {
        out.insert("aspect".to_string(), aspect.clone());
    }
    if let Some(resolution) = choice.get("resolution")
        && !resolution.is_null()
    {
        out.insert("resolution".to_string(), resolution.clone());
    }
    if let Some(duration) = choice.get("duration")
        && !duration.is_null()
    {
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

fn cm_free_fit_select(asked: &mut [Value], reduced: &mut [Value]) -> Value {
    asked.sort_by(|left, right| {
        let left_cost = left.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
        let right_cost = right.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
        left_cost.partial_cmp(&right_cost).unwrap_or(std::cmp::Ordering::Equal)
    });
    if let Some(first) = asked.first() {
        return first.get("job").cloned().unwrap_or(Value::Null);
    }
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
    reduced.first().and_then(|first| first.get("job").cloned()).unwrap_or(Value::Null)
}

fn cm_op_free_fit(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut asked: Vec<Value> = record.get("asked").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut reduced: Vec<Value> = record.get("reduced").and_then(Value::as_array).cloned().unwrap_or_default();
    let selected = cm_free_fit_select(&mut asked, &mut reduced);
    if selected.is_null() {
        cm_free_fit_value("null".to_string())
    } else {
        cm_free_fit_value(selected.to_string())
    }
}

fn cm_planned_job_base(request: &Value) -> Result<Value, String> {
    let models = request.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let kind = field_str(request, "kind").unwrap_or("").to_string();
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
        let list_tool = field_str(request, "listTool").unwrap_or("").to_string();
        return match request.get("argsModel").and_then(Value::as_str) {
            None => finish_error(format!("No {kind} model takes these pictures. Call {list_tool}.")),
            Some(requested) => finish_error(format!(
                "{requested} is not a {kind} model. Call {list_tool} for the model ids."
            )),
        };
    };
    if let Some(problem) = request.get("inputProblem").and_then(Value::as_str)
        && !problem.is_empty()
    {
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
            Some(file) => format!(
                "{} {}",
                shown,
                pick("fileText").replace("{file}", file).replace("__FILE__", file)
            ),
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

fn cm_number_value(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_991.0 {
        Value::from(value as i64)
    } else {
        Value::from(value)
    }
}

fn cm_json_result(value: Value) -> Result<Value, String> {
    cm_string_result(value.to_string())
}

fn cm_string_payload(result: Result<Value, String>) -> Result<String, String> {
    let value = result?;
    value.get("value").and_then(Value::as_str).map(str::to_string).ok_or_else(invalid)
}

fn cm_truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Null) | None => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0 && !value.is_nan()),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(record)) => !record.is_empty(),
    }
}

fn cm_value_type(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

fn cm_push_issue(issues: &mut Vec<(String, String)>, path: &str, message: String) {
    issues.push((path.to_string(), message));
}

fn cm_expected(issues: &mut Vec<(String, String)>, path: &str, expected: &str, value: Option<&Value>) {
    cm_push_issue(issues, path, format!("Invalid input: expected {expected}, received {}", cm_value_type(value)));
}

fn cm_path_depth(path: &str) -> usize {
    if path.is_empty() {
        return 0;
    }
    1 + path.chars().filter(|character| *character == '.' || *character == '[').count()
}

fn cm_prettify_issues(issues: &[(String, String)]) -> String {
    let mut sorted: Vec<&(String, String)> = issues.iter().collect();
    sorted.sort_by_key(|(path, _)| cm_path_depth(path));
    let mut lines: Vec<String> = Vec::new();
    for (path, message) in sorted {
        lines.push(format!("✖ {message}"));
        if !path.is_empty() {
            lines.push(format!("  → at {path}"));
        }
    }
    lines.join("\n")
}

fn cm_take_string(
    value: Option<&Value>,
    path: &str,
    trim: bool,
    min: usize,
    max: usize,
    issues: &mut Vec<(String, String)>,
) -> Option<String> {
    let Some(value) = value else {
        cm_expected(issues, path, "string", None);
        return None;
    };
    let Some(raw) = value.as_str() else {
        cm_expected(issues, path, "string", Some(value));
        return None;
    };
    let text = if trim { raw.trim() } else { raw };
    let length = text.encode_utf16().count();
    if length < min {
        cm_push_issue(issues, path, format!("Too small: expected string to have >={min} characters"));
        return None;
    }
    if length > max {
        cm_push_issue(issues, path, format!("Too big: expected string to have <={max} characters"));
        return None;
    }
    Some(text.to_string())
}

fn cm_tool_args_list(arguments: Option<&Value>) -> Result<Value, String> {
    let normalized = match arguments {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(record)) => record.clone(),
        Some(other) => {
            let mut issues = Vec::new();
            cm_expected(&mut issues, "", "object", Some(other));
            return cm_json_result(serde_json::json!({ "ok": false, "error": cm_prettify_issues(&issues) }));
        }
    };
    let mut issues = Vec::new();
    let kind = match normalized.get("kind") {
        None => Value::Null,
        Some(Value::String(text)) if text == "image" || text == "video" => Value::String(text.clone()),
        Some(_) => {
            cm_push_issue(&mut issues, "kind", "Invalid option: expected one of \"image\"|\"video\"".to_string());
            Value::Null
        }
    };
    for key in normalized.keys() {
        if key != "kind" {
            cm_push_issue(&mut issues, "", format!("Unrecognized key: \"{key}\""));
        }
    }
    if !issues.is_empty() {
        return cm_json_result(serde_json::json!({ "ok": false, "error": cm_prettify_issues(&issues) }));
    }
    cm_json_result(serde_json::json!({
        "ok": true,
        "kind": kind,
        "args": {},
        "inputs": { "first": null, "last": null, "references": [] },
    }))
}

fn cm_tool_args_generate(tool: &str, arguments: Option<&Value>) -> Result<Value, String> {
    if tool != "generate_image" && tool != "generate_video" {
        return cm_json_result(serde_json::json!({ "ok": false, "error": "Invalid tool." }));
    }
    let is_image = tool == "generate_image";
    let mut issues: Vec<(String, String)> = Vec::new();
    let Some(record) = (match arguments {
        Some(Value::Object(record)) => Some(record.clone()),
        other => {
            cm_expected(&mut issues, "", "object", other);
            None
        }
    }) else {
        return cm_json_result(serde_json::json!({ "ok": false, "error": cm_prettify_issues(&issues) }));
    };
    let allowed: &[&str] = if is_image {
        &["prompt", "model", "aspect", "resolution", "images"]
    } else {
        &["prompt", "model", "aspect", "resolution", "duration", "audio", "firstFrame", "lastFrame", "images"]
    };
    for key in record.keys() {
        if !allowed.contains(&key.as_str()) {
            cm_push_issue(&mut issues, "", format!("Unrecognized key: \"{key}\""));
        }
    }
    let prompt = cm_take_string(record.get("prompt"), "prompt", false, 0, 4_000, &mut issues);
    let model = if record.contains_key("model") {
        cm_take_string(record.get("model"), "model", true, 1, 80, &mut issues)
    } else {
        None
    };
    let aspect = if record.contains_key("aspect") {
        cm_take_string(record.get("aspect"), "aspect", true, 1, 16, &mut issues)
    } else {
        None
    };
    let resolution = if record.contains_key("resolution") {
        cm_take_string(record.get("resolution"), "resolution", true, 1, 16, &mut issues)
    } else {
        None
    };
    let mut duration: Option<Value> = None;
    if !is_image && record.contains_key("duration") {
        match record.get("duration") {
            Some(Value::Number(number)) => {
                let value = number.as_f64().unwrap_or(f64::NAN);
                if !value.is_finite() || value.fract() != 0.0 || value.abs() > 9_007_199_254_740_991.0 {
                    cm_push_issue(&mut issues, "duration", "Invalid input: expected int, received number".to_string());
                } else if value < 1.0 {
                    cm_push_issue(&mut issues, "duration", "Too small: expected number to be >=1".to_string());
                } else if value > 600.0 {
                    cm_push_issue(&mut issues, "duration", "Too big: expected number to be <=600".to_string());
                } else {
                    duration = Some(cm_number_value(value));
                }
            }
            Some(other) => cm_expected(&mut issues, "duration", "number", Some(other)),
            None => {}
        }
    }
    let mut audio: Option<Value> = None;
    if !is_image && record.contains_key("audio") {
        match record.get("audio") {
            Some(Value::Bool(flag)) => audio = Some(Value::Bool(*flag)),
            Some(other) => cm_expected(&mut issues, "audio", "boolean", Some(other)),
            None => {}
        }
    }
    let first_frame = if !is_image && record.contains_key("firstFrame") {
        cm_take_string(record.get("firstFrame"), "firstFrame", true, 1, 4_096, &mut issues)
    } else {
        None
    };
    let last_frame = if !is_image && record.contains_key("lastFrame") {
        cm_take_string(record.get("lastFrame"), "lastFrame", true, 1, 4_096, &mut issues)
    } else {
        None
    };
    let mut references: Vec<Value> = Vec::new();
    if record.contains_key("images") {
        match record.get("images") {
            Some(Value::Array(items)) => {
                if items.len() > 8 {
                    cm_push_issue(&mut issues, "images", "Too big: expected array to have <=8 items".to_string());
                }
                for (index, item) in items.iter().enumerate() {
                    let path = format!("images[{index}]");
                    if let Some(text) = cm_take_string(Some(item), &path, true, 1, 4_096, &mut issues) {
                        references.push(Value::String(text));
                    }
                }
            }
            Some(other) => cm_expected(&mut issues, "images", "array", Some(other)),
            None => {}
        }
    }
    if !issues.is_empty() {
        return cm_json_result(serde_json::json!({ "ok": false, "error": cm_prettify_issues(&issues) }));
    }
    let mut normalized = Map::new();
    normalized.insert("prompt".to_string(), Value::String(prompt.unwrap_or_default()));
    if let Some(model) = model {
        normalized.insert("model".to_string(), Value::String(model));
    }
    if let Some(aspect) = aspect {
        normalized.insert("aspect".to_string(), Value::String(aspect));
    }
    if let Some(resolution) = resolution {
        normalized.insert("resolution".to_string(), Value::String(resolution));
    }
    if !is_image {
        if let Some(duration) = duration {
            normalized.insert("duration".to_string(), duration);
        }
        if let Some(audio) = audio {
            normalized.insert("audio".to_string(), audio);
        }
    }
    let mut inputs = Map::new();
    inputs.insert(
        "first".to_string(),
        if is_image { Value::Null } else { first_frame.map_or(Value::Null, Value::String) },
    );
    inputs.insert(
        "last".to_string(),
        if is_image { Value::Null } else { last_frame.map_or(Value::Null, Value::String) },
    );
    inputs.insert("references".to_string(), Value::Array(references));
    cm_json_result(serde_json::json!({
        "ok": true,
        "kind": if is_image { "image" } else { "video" },
        "args": Value::Object(normalized),
        "inputs": Value::Object(inputs),
    }))
}

fn cm_op_tool_args(request: &Value) -> Result<Value, String> {
    let tool = field_str(request, "tool").unwrap_or("");
    if tool == "list_media_models" {
        return cm_tool_args_list(request.get("arguments"));
    }
    cm_tool_args_generate(tool, request.get("arguments"))
}

fn cm_op_late_result_text(request: &Value) -> Result<Value, String> {
    let success = request.get("success").and_then(Value::as_bool) == Some(true);
    let kind = field_str(request, "kind").unwrap_or("image");
    let texts = request.get("texts").and_then(Value::as_object).cloned().unwrap_or_default();
    let pick = |key: &str| texts.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut data_file: Option<String> = None;
    let mut data_error: Option<String> = None;
    if let Some(text) = request.get("text").and_then(Value::as_str)
        && let Ok(Value::Object(record)) = serde_json::from_str::<Value>(text)
    {
        let file_valid = match record.get("file") {
            None => true,
            Some(Value::String(value)) => {
                data_file = Some(value.clone());
                true
            }
            _ => false,
        };
        let error_valid = match record.get("error") {
            None => true,
            Some(Value::String(value)) => {
                data_error = Some(value.clone());
                true
            }
            _ => false,
        };
        if !(file_valid && error_valid) {
            data_file = None;
            data_error = None;
        }
    }
    let answer = if !success {
        let reason = data_error.unwrap_or_else(|| pick("notSaved"));
        pick("failed").replace("__REASON__", &reason)
    } else {
        let shown = if kind == "image" { pick("shownImage") } else { pick("shownVideo") };
        match data_file {
            Some(file) => format!(
                "{} {}",
                shown,
                pick("fileText").replace("{file}", &file).replace("__FILE__", &file)
            ),
            None => shown,
        }
    };
    cm_json_result(Value::String(answer))
}

fn cm_cost_of(model: &Map<String, Value>, job: &Map<String, Value>) -> Option<f64> {
    let resolution = match job.get("resolution") {
        Some(value) if !value.is_null() => value.clone(),
        _ => model.get("defaultResolution").cloned().filter(|value| !value.is_null()).unwrap_or(Value::Null),
    };
    let prices = model.get("prices").and_then(Value::as_array)?;
    let price = prices
        .iter()
        .filter_map(Value::as_object)
        .find(|price| price.get("resolution") == Some(&resolution))
        .or_else(|| {
            prices
                .iter()
                .filter_map(Value::as_object)
                .find(|price| price.get("resolution") == Some(&Value::Null))
        })?;
    let credits = price.get("credits").and_then(Value::as_f64)?;
    let units = if price.get("unit").and_then(Value::as_str) == Some("second") {
        match job.get("duration") {
            Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
            _ => match model.get("defaultDuration") {
                Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
                _ => 0.0,
            },
        }
    } else {
        1.0
    };
    let silent_credits = price.get("silentCredits").and_then(Value::as_f64);
    let silent = model.get("audio").and_then(Value::as_bool) == Some(true)
        && job.get("audio").and_then(Value::as_bool) != Some(true)
        && price.get("silentCredits").is_some_and(|value| !value.is_null());
    let per_unit = if silent { silent_credits.unwrap_or(credits) } else { credits };
    let count = job.get("count").and_then(Value::as_f64).unwrap_or(1.0);
    let total = per_unit * units * count.max(1.0);
    if !total.is_finite() || total <= 0.0 {
        return None;
    }
    let rounded = (total * 10.0 * 100.0 + 0.5).floor();
    let tenths = (rounded / 100.0).ceil();
    Some(tenths / 10.0)
}

fn cm_request_problem_value(model: &Map<String, Value>, job: &Map<String, Value>) -> Option<&'static str> {
    if job.get("model").and_then(Value::as_str) != model.get("id").and_then(Value::as_str) {
        return Some("model");
    }
    let prompt = job.get("prompt").and_then(Value::as_str).unwrap_or("");
    if model.get("promptRequired").and_then(Value::as_bool) == Some(true) && prompt.trim().is_empty() {
        return Some("prompt");
    }
    if let Some(aspect) = job.get("aspect").filter(|value| !value.is_null()) {
        let allowed = model.get("aspects").and_then(Value::as_array).is_some_and(|items| items.contains(aspect));
        if !allowed {
            return Some("aspect");
        }
    }
    if let Some(resolution) = job.get("resolution").filter(|value| !value.is_null()) {
        let allowed = model
            .get("resolutions")
            .and_then(Value::as_array)
            .is_some_and(|items| items.contains(resolution));
        if !allowed {
            return Some("resolution");
        }
    }
    let kind = cm_text(model, "kind");
    if kind == "video" {
        if let Some(duration) = job.get("duration").filter(|value| !value.is_null()) {
            let allowed = model.get("durations").and_then(Value::as_array).is_some_and(|items| items.contains(duration));
            if !allowed {
                return Some("duration");
            }
        }
    } else if kind == "image" && job.get("duration").is_some_and(|value| !value.is_null()) {
        return Some("duration");
    }
    let count = job.get("count").and_then(Value::as_f64).unwrap_or(1.0);
    let max_count = model.get("maxCount").and_then(Value::as_f64).unwrap_or(0.0);
    if count > max_count {
        return Some("count");
    }
    if job.get("audio").and_then(Value::as_bool) == Some(true)
        && model.get("audio").and_then(Value::as_bool) != Some(true)
    {
        return Some("audio");
    }
    None
}

fn cm_chosen_model_value(
    of_kind: &[Value],
    requested: Option<&str>,
    defaults: &[String],
    inputs: &Map<String, Value>,
) -> Result<Option<Value>, String> {
    let request = serde_json::json!({
        "models": of_kind,
        "requested": requested.map_or(Value::Null, |id| Value::String(id.to_string())),
        "defaultModels": defaults,
        "inputs": Value::Object(inputs.clone()),
    });
    let text = cm_string_payload(cm_chosen_model(&request))?;
    if text == "null" {
        Ok(None)
    } else {
        let value: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
        Ok(Some(value))
    }
}

fn cm_plan_job_value(request: &Value) -> Result<Value, String> {
    let models = request.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let kind = field_str(request, "kind").unwrap_or("").to_string();
    let args = request.get("args").and_then(Value::as_object).cloned().unwrap_or_default();
    let inputs = request.get("inputs").and_then(Value::as_object).cloned().unwrap_or_default();
    let defaults: Vec<String> = request
        .get("defaultModels")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let list_tool = field_str(request, "listTool").unwrap_or("list_media_models").to_string();
    let of_kind: Vec<Value> = models
        .iter()
        .filter(|model| model.get("kind").and_then(Value::as_str) == Some(kind.as_str()))
        .cloned()
        .collect();
    let args_model = args.get("model").and_then(Value::as_str).map(str::to_string);
    let chosen = if of_kind.is_empty() {
        None
    } else {
        cm_chosen_model_value(&of_kind, args_model.as_deref(), &defaults, &inputs)?
    };
    let input_problem = chosen.as_ref().and_then(Value::as_object).and_then(|record| cm_input_problem(record, &inputs));
    let base_request = serde_json::json!({
        "models": Value::Array(models),
        "kind": kind,
        "chosen": chosen.clone().unwrap_or(Value::Null),
        "argsModel": args_model.map_or(Value::Null, Value::String),
        "inputProblem": input_problem.map_or(Value::Null, Value::String),
        "args": Value::Object(args),
        "listTool": list_tool,
    });
    let text = cm_string_payload(cm_planned_job_base(&base_request))?;
    let parsed: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
    if let Some(error) = parsed.get("error").and_then(Value::as_str) {
        return Ok(serde_json::json!({ "error": error }));
    }
    let Some(job_value) = parsed.get("job").cloned() else {
        return Err(invalid());
    };
    let Some(chosen_value) = chosen else {
        return Err(invalid());
    };
    let chosen_record = chosen_value.as_object().ok_or_else(invalid)?;
    let job_record = job_value.as_object().ok_or_else(invalid)?;
    if let Some(problem) = cm_request_problem_value(chosen_record, job_record) {
        let text = cm_string_payload(cm_request_problem_text(&serde_json::json!({
            "model": chosen_value,
            "problem": problem,
        })))?;
        return Ok(serde_json::json!({ "error": text }));
    }
    let Some(cost) = cm_cost_of(chosen_record, job_record) else {
        let id = cm_text(chosen_record, "id");
        return Ok(serde_json::json!({
            "error": format!("{id} has no price for this request. Choose another resolution or model."),
        }));
    };
    let mut planned = Map::new();
    planned.insert("model".to_string(), chosen_value);
    planned.insert("job".to_string(), job_value);
    planned.insert("inputs".to_string(), Value::Object(inputs));
    planned.insert("cost".to_string(), cm_number_value(cost));
    planned.insert("freeNote".to_string(), Value::Null);
    Ok(Value::Object(planned))
}

fn cm_op_plan_job(request: &Value) -> Result<Value, String> {
    let planned = cm_plan_job_value(request)?;
    let mut out = Map::new();
    match planned.get("error").and_then(Value::as_str) {
        Some(error) => {
            out.insert("error".to_string(), Value::String(error.to_string()));
            out.insert("planned".to_string(), Value::Null);
        }
        None => {
            out.insert("error".to_string(), Value::Null);
            out.insert("planned".to_string(), planned);
        }
    }
    cm_json_result(Value::Object(out))
}

fn cm_try_plan_job(
    models: &[Value],
    kind: &str,
    args: &Map<String, Value>,
    inputs: &Map<String, Value>,
    defaults: &[String],
    list_tool: &str,
) -> Result<Option<Map<String, Value>>, String> {
    let request = serde_json::json!({
        "models": models,
        "kind": kind,
        "args": Value::Object(args.clone()),
        "inputs": Value::Object(inputs.clone()),
        "defaultModels": defaults,
        "listTool": list_tool,
    });
    let value = cm_plan_job_value(&request)?;
    let record = value.as_object().cloned().ok_or_else(invalid)?;
    if record.contains_key("error") {
        Ok(None)
    } else {
        Ok(Some(record))
    }
}

fn cm_setting_choices_list(model: &Map<String, Value>, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let text = cm_string_payload(cm_setting_choices(&serde_json::json!({
        "model": Value::Object(model.clone()),
        "args": Value::Object(args.clone()),
    })))?;
    let value: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
    Ok(value.as_array().cloned().unwrap_or_default())
}

fn cm_free_fit_plan_models(
    models: &[Value],
    kind: &str,
    args: &Map<String, Value>,
    inputs: &Map<String, Value>,
    credits: f64,
    list_tool: &str,
) -> Result<Value, String> {
    let free: Vec<Map<String, Value>> = models
        .iter()
        .filter_map(Value::as_object)
        .filter(|model| {
            cm_text(model, "kind") == kind
                && model.get("welcome") == Some(&Value::Bool(true))
                && cm_takes_inputs(model, inputs)
        })
        .cloned()
        .collect();
    let defaults: Vec<String> = Vec::new();
    let mut asked: Vec<Value> = Vec::new();
    let mut reduced: Vec<Value> = Vec::new();
    for model in &free {
        let model_id = cm_text(model, "id");
        let mut args_model = args.clone();
        args_model.insert("model".to_string(), Value::String(model_id));
        if let Some(planned) = cm_try_plan_job(models, kind, &args_model, inputs, &defaults, list_tool)?
            && let Some(cost) = planned.get("cost").and_then(Value::as_f64)
            && cost <= credits
        {
            asked.push(serde_json::json!({
                "cost": cm_number_value(cost),
                "job": Value::Object(planned),
            }));
        }
        let choices = cm_setting_choices_list(model, args)?;
        for choice in choices {
            let Some(choice_record) = choice.as_object() else {
                continue;
            };
            if let Some(planned) = cm_try_plan_job(models, kind, choice_record, inputs, &defaults, list_tool)?
                && let Some(cost) = planned.get("cost").and_then(Value::as_f64)
                && cost <= credits
            {
                let duration = planned
                    .get("job")
                    .and_then(Value::as_object)
                    .and_then(|job| job.get("duration"))
                    .cloned()
                    .filter(|value| !value.is_null())
                    .unwrap_or(Value::Null);
                reduced.push(serde_json::json!({
                    "cost": cm_number_value(cost),
                    "duration": duration,
                    "job": Value::Object(planned),
                }));
            }
        }
    }
    Ok(cm_free_fit_select(&mut asked, &mut reduced))
}

fn cm_op_free_fit_plan(request: &Value) -> Result<Value, String> {
    let models = request.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let kind = field_str(request, "kind").unwrap_or("");
    let args = request.get("args").and_then(Value::as_object).cloned().unwrap_or_default();
    let inputs = request.get("inputs").and_then(Value::as_object).cloned().unwrap_or_default();
    let credits = request.get("credits").and_then(Value::as_f64).unwrap_or(0.0);
    let list_tool = field_str(request, "listTool").unwrap_or("list_media_models");
    let selected = cm_free_fit_plan_models(&models, kind, &args, &inputs, credits, list_tool)?;
    cm_json_result(selected)
}

fn cm_spendable_f64(balance: &Map<String, Value>, welcome: bool) -> f64 {
    let kept = balance.get("welcome").and_then(Value::as_f64).unwrap_or(0.0);
    let available = balance.get("available").and_then(Value::as_f64).unwrap_or(0.0);
    let paid = (available - kept).max(0.0);
    if welcome { kept.max(paid) } else { paid }
}

fn cm_op_spendable(request: &Value) -> Result<Value, String> {
    let Some(balance) = request.get("balance").and_then(Value::as_object) else {
        return cm_json_result(Value::Null);
    };
    let welcome = request.get("welcome").and_then(Value::as_bool).unwrap_or(false);
    cm_json_result(cm_number_value(cm_spendable_f64(balance, welcome)))
}

fn cm_free_instead_value(request: &Value) -> Result<Value, String> {
    let Some(balance) = request.get("balance").and_then(Value::as_object) else {
        return Ok(Value::Null);
    };
    if !cm_truthy(balance.get("welcome")) {
        return Ok(Value::Null);
    }
    let Some(asked) = request.get("asked").and_then(Value::as_object) else {
        return Ok(Value::Null);
    };
    let models = request.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let kind = field_str(request, "kind").unwrap_or("");
    let args = request.get("args").and_then(Value::as_object).cloned().unwrap_or_default();
    let inputs = asked.get("inputs").and_then(Value::as_object).cloned().unwrap_or_default();
    let model_welcome = asked
        .get("model")
        .and_then(Value::as_object)
        .and_then(|model| model.get("welcome"))
        == Some(&Value::Bool(true));
    let spendable = cm_spendable_f64(balance, model_welcome);
    let asked_cost = asked.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
    if asked_cost <= spendable {
        return Ok(Value::Null);
    }
    let free_credits = cm_spendable_f64(balance, true);
    let list_tool = field_str(request, "listTool").unwrap_or("list_media_models");
    let planned = cm_free_fit_plan_models(&models, kind, &args, &inputs, free_credits, list_tool)?;
    if planned.is_null() {
        return Ok(Value::Null);
    }
    Ok(serde_json::json!({
        "planned": planned,
        "spendable": cm_number_value(spendable),
    }))
}

fn cm_op_free_instead(request: &Value) -> Result<Value, String> {
    let value = cm_free_instead_value(request)?;
    cm_json_result(value)
}

fn cm_op_list_result(request: &Value) -> Result<Value, String> {
    let models = request.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let balance = request.get("balance").and_then(Value::as_object).cloned();
    let kind = request.get("kind").and_then(Value::as_str);
    let preferred = request.get("preferred").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    let available = balance
        .as_ref()
        .and_then(|record| record.get("available"))
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    out.insert("balance".to_string(), available);
    if let Some(record) = &balance
        && cm_truthy(record.get("welcome"))
    {
        out.insert("freeCredits".to_string(), record.get("welcome").cloned().unwrap_or(Value::Null));
    }
    out.insert(
        "agentsCanUseCredits".to_string(),
        Value::Bool(request.get("agentsCanUseCredits").and_then(Value::as_bool).unwrap_or(false)),
    );
    out.insert(
        "askAboveCredits".to_string(),
        request.get("askAboveCredits").cloned().unwrap_or(Value::Null),
    );
    let mut defaults_out = Map::new();
    for default_kind in ["image", "video"] {
        let ids: Vec<String> = preferred
            .get(default_kind)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let offered = ids
            .iter()
            .find(|id| {
                models.iter().any(|model| {
                    model.get("kind").and_then(Value::as_str) == Some(default_kind)
                        && model.get("id").and_then(Value::as_str) == Some(id.as_str())
                })
            })
            .cloned();
        let chosen = offered.or_else(|| ids.first().cloned());
        defaults_out.insert(default_kind.to_string(), chosen.map_or(Value::Null, Value::String));
    }
    out.insert("defaultModels".to_string(), Value::Object(defaults_out));
    let mut listed: Vec<Value> = Vec::new();
    for model in &models {
        let matches = kind.is_none() || model.get("kind").and_then(Value::as_str) == kind;
        if !matches {
            continue;
        }
        let Some(record) = model.as_object() else {
            continue;
        };
        let text = cm_string_payload(cm_listed_model(&serde_json::json!({
            "model": Value::Object(record.clone()),
        })))?;
        let value: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
        listed.push(value);
    }
    out.insert("models".to_string(), Value::Array(listed));
    cm_json_result(Value::Object(out))
}

fn cm_op_note_plan(request: &Value) -> Result<Value, String> {
    let kind = field_str(request, "kind").unwrap_or("");
    let planned = request.get("planned").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let model = planned.get("model").and_then(Value::as_object).cloned().unwrap_or_default();
    let job = planned.get("job").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert("model".to_string(), model.get("id").cloned().unwrap_or(Value::Null));
    out.insert("cost".to_string(), planned.get("cost").cloned().unwrap_or(Value::Null));
    out.insert("resolution".to_string(), job.get("resolution").cloned().unwrap_or(Value::Null));
    out.insert("durationSeconds".to_string(), job.get("duration").cloned().unwrap_or(Value::Null));
    out.insert(
        "audio".to_string(),
        if kind == "video" {
            job.get("audio").cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        },
    );
    cm_json_result(Value::Object(out))
}

fn cm_push_role(roles: &mut Vec<Value>, role: &str, path: &str) {
    roles.push(serde_json::json!({ "role": role, "path": path }));
}

fn cm_op_input_roles(request: &Value) -> Result<Value, String> {
    let inputs = request.get("inputs").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut roles: Vec<Value> = Vec::new();
    if let Some(first) = inputs.get("first").and_then(Value::as_str) {
        cm_push_role(&mut roles, "first", first);
    }
    if let Some(last) = inputs.get("last").and_then(Value::as_str) {
        cm_push_role(&mut roles, "last", last);
    }
    if let Some(references) = inputs.get("references").and_then(Value::as_array) {
        for path in references {
            if let Some(text) = path.as_str() {
                cm_push_role(&mut roles, "reference", text);
            }
        }
    }
    cm_json_result(Value::Array(roles))
}

fn cm_op_free_choice(request: &Value) -> Result<Value, String> {
    let tool = field_str(request, "tool").unwrap_or("").to_string();
    let asked = request.get("asked").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let named = request.get("named").and_then(Value::as_bool).unwrap_or(false);
    let free = request.get("free").and_then(Value::as_object).cloned();
    let mut out = Map::new();
    if let Some(free_record) = free {
        let planned_free = free_record
            .get("planned")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(invalid)?;
        let spendable = free_record.get("spendable").cloned().unwrap_or(Value::Null);
        if named {
            let text = cm_string_payload(cm_free_offer_text(&serde_json::json!({
                "tool": tool,
                "short": Value::Object(asked),
                "free": Value::Object(planned_free),
                "spendable": spendable,
            })))?;
            out.insert("error".to_string(), Value::String(text));
            out.insert("planned".to_string(), Value::Null);
            return cm_json_result(Value::Object(out));
        }
        let note = cm_string_payload(cm_free_note_text(&serde_json::json!({
            "asked": Value::Object(asked),
            "free": Value::Object(planned_free.clone()),
        })))?;
        let mut planned = planned_free;
        planned.insert("freeNote".to_string(), Value::String(note));
        out.insert("error".to_string(), Value::Null);
        out.insert("planned".to_string(), Value::Object(planned));
    } else {
        out.insert("error".to_string(), Value::Null);
        out.insert("planned".to_string(), Value::Object(asked));
    }
    cm_json_result(Value::Object(out))
}

fn cm_op_not_asked_text(request: &Value) -> Result<Value, String> {
    let base = cm_string_payload(cm_blocked_text(&serde_json::json!({
        "blocked": request.get("blocked").cloned().unwrap_or(Value::Null),
        "cost": request.get("cost").cloned().unwrap_or(Value::Null),
    })))?;
    let text = format!(
        "{base} The user turned off credit requests, so OpenBot did not ask. Nothing was spent. Do not try again with credits in this turn. Tell the user once, in a few words, that you skipped this step."
    );
    cm_json_result(Value::String(text))
}

fn cm_op_hold_resolution(request: &Value) -> Result<Value, String> {
    let answer = request.get("answer").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let stopped = answer.get("stopped").and_then(Value::as_bool).unwrap_or(false);
    let action = answer.get("action").and_then(Value::as_str).unwrap_or("");
    let enabled = answer.get("enabled").and_then(Value::as_bool).unwrap_or(false);
    let answer_outcome = if stopped {
        "stopped"
    } else if action == "skip" {
        "skipped"
    } else if action == "mute" {
        "muted"
    } else if enabled {
        "enabled"
    } else {
        "continued"
    };
    let (outcome, text, mute) = if action == "continue" {
        (Value::Null, Value::Null, false)
    } else {
        let outcome = if stopped {
            "stopped"
        } else if action == "skip" {
            "skipped"
        } else {
            "muted"
        };
        let not_again = "Nothing was spent. Do not try again with credits in this turn.";
        let text = if action == "skip" {
            format!("The user skipped this step. {not_again}")
        } else {
            format!("The user skipped this step and asked OpenBot not to ask about credits again. {not_again}")
        };
        (Value::String(outcome.to_string()), Value::String(text), action != "skip")
    };
    cm_json_result(serde_json::json!({
        "answer": answer_outcome,
        "outcome": outcome,
        "text": text,
        "mute": mute,
    }))
}

fn cm_op_funded_text(request: &Value) -> Result<Value, String> {
    let cost = request.get("cost").cloned().unwrap_or(Value::Null);
    let spendable = request.get("spendable").cloned().unwrap_or(Value::Null);
    let text = format!(
        "This costs {} credits, and the balance for this model is {}. Tell the user to add credits in Settings > Credits. Nothing was spent.",
        cm_num_text(&cost),
        cm_num_text(&spendable),
    );
    cm_json_result(Value::String(text))
}

fn cm_extension_for(path: &str, allowed: &[&str], fallback: &str) -> String {
    match path.rfind('.') {
        Some(dot) => {
            let suffix = &path[dot + 1..];
            if allowed.iter().any(|item| suffix.eq_ignore_ascii_case(item)) {
                suffix.to_ascii_lowercase()
            } else {
                fallback.to_string()
            }
        }
        None => fallback.to_string(),
    }
}

fn cm_generated_image_name(path: &str) -> String {
    let extension = cm_extension_for(path, &["png", "jpeg", "jpg", "webp", "gif", "avif"], "png");
    format!("generated-image.{extension}")
}

fn cm_generated_video_name(path: &str, prompt: &str) -> String {
    let extension = cm_extension_for(path, &["mp4", "webm", "mov"], "mp4");
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    for character in prompt.chars() {
        if character.is_ascii_alphanumeric() {
            current.push(character.to_ascii_lowercase());
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    let joined = words[..words.len().min(6)].join("-");
    let truncated: String = joined.chars().take(48).collect();
    let stem = truncated.trim_end_matches('-');
    if stem.is_empty() {
        format!("generated-video.{extension}")
    } else {
        format!("{stem}.{extension}")
    }
}

fn cm_aspect_ratio_string(aspect: &str, fallback: &str) -> Result<String, String> {
    cm_string_payload(cm_aspect_ratio_of(&serde_json::json!({
        "aspect": aspect,
        "fallback": fallback,
    })))
}

fn cm_image_size_aspect_ratio(size: &Map<String, Value>) -> &'static str {
    let width = size.get("width").and_then(Value::as_f64).unwrap_or(0.0);
    let height = size.get("height").and_then(Value::as_f64).unwrap_or(0.0);
    let ratio = width / height;
    if ratio > 1.05 {
        "landscape"
    } else if ratio < 1.0 / 1.05 {
        "portrait"
    } else {
        "square"
    }
}

fn cm_op_shown_fields(request: &Value) -> Result<Value, String> {
    let kind = field_str(request, "kind").unwrap_or("image");
    let extension = field_str(request, "extension").unwrap_or("bin");
    let planned = request.get("planned").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let job = planned.get("job").and_then(Value::as_object).cloned().unwrap_or_default();
    let size = request.get("size").and_then(Value::as_object);
    let mut out = Map::new();
    if kind == "image" {
        let path = format!("image.{extension}");
        out.insert("name".to_string(), Value::String(cm_generated_image_name(&path)));
        out.insert("itemType".to_string(), Value::String("image_generation".to_string()));
        let mut generation = Map::new();
        generation.insert("prompt".to_string(), job.get("prompt").cloned().unwrap_or(Value::Null));
        let resolution = match size {
            Some(size) => format!(
                "{} × {}",
                size.get("width").map_or_else(String::new, cm_num_text),
                size.get("height").map_or_else(String::new, cm_num_text),
            ),
            None => match job.get("resolution") {
                Some(Value::Null) | None => String::new(),
                Some(Value::String(text)) => text.clone(),
                Some(other) => cm_num_or_str(other),
            },
        };
        generation.insert("resolution".to_string(), Value::String(resolution));
        let aspect_ratio = match size {
            Some(size) => cm_image_size_aspect_ratio(size).to_string(),
            None => cm_aspect_ratio_string(job.get("aspect").and_then(Value::as_str).unwrap_or(""), "square")?,
        };
        generation.insert("aspectRatio".to_string(), Value::String(aspect_ratio));
        out.insert("imageGeneration".to_string(), Value::Object(generation));
    } else {
        let prompt = job.get("prompt").and_then(Value::as_str).unwrap_or("").to_string();
        let path = format!("video.{extension}");
        out.insert("name".to_string(), Value::String(cm_generated_video_name(&path, &prompt)));
        out.insert("itemType".to_string(), Value::String("video_generation".to_string()));
        let mut generation = Map::new();
        generation.insert("prompt".to_string(), job.get("prompt").cloned().unwrap_or(Value::Null));
        generation.insert(
            "aspectRatio".to_string(),
            Value::String(cm_aspect_ratio_string(job.get("aspect").and_then(Value::as_str).unwrap_or(""), "landscape")?),
        );
        if let Some(duration) = job.get("duration").filter(|value| !value.is_null()) {
            generation.insert("durationSeconds".to_string(), duration.clone());
        }
        if let Some(resolution) = job.get("resolution").filter(|value| !value.is_null()) {
            generation.insert("resolution".to_string(), resolution.clone());
        }
        out.insert("videoGeneration".to_string(), Value::Object(generation));
    }
    cm_json_result(Value::Object(out))
}

fn cm_op_make_request(request: &Value) -> Result<Value, String> {
    let planned = request.get("planned").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let roles = request.get("roles").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut images: Vec<Value> = Vec::new();
    for (index, role) in roles.iter().enumerate() {
        let mut pick = Map::new();
        pick.insert("role".to_string(), role.get("role").cloned().unwrap_or(Value::Null));
        pick.insert("attachmentId".to_string(), Value::String(index.to_string()));
        images.push(Value::Object(pick));
    }
    let mut out = Map::new();
    out.insert("jobId".to_string(), request.get("jobId").cloned().unwrap_or(Value::Null));
    out.insert("model".to_string(), planned.get("model").cloned().unwrap_or(Value::Null));
    out.insert("job".to_string(), planned.get("job").cloned().unwrap_or(Value::Null));
    out.insert("images".to_string(), Value::Array(images));
    cm_json_result(Value::Object(out))
}

fn cm_op_delivery_result(request: &Value) -> Result<Value, String> {
    let kind = field_str(request, "kind").unwrap_or("");
    let planned = request.get("planned").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let model = planned.get("model").and_then(Value::as_object).cloned().unwrap_or_default();
    let job = planned.get("job").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut summary = Map::new();
    summary.insert("status".to_string(), Value::String("shown".to_string()));
    summary.insert("model".to_string(), model.get("id").cloned().unwrap_or(Value::Null));
    summary.insert("credits".to_string(), request.get("credits").cloned().unwrap_or(Value::Null));
    if kind == "image" {
        if let Some(size) = request.get("size").and_then(Value::as_object) {
            for key in ["width", "height"] {
                if let Some(value) = size.get(key) {
                    summary.insert(key.to_string(), value.clone());
                }
            }
        }
    } else {
        summary.insert("duration".to_string(), job.get("duration").cloned().unwrap_or(Value::Null));
        summary.insert("resolution".to_string(), job.get("resolution").cloned().unwrap_or(Value::Null));
    }
    if let Some(file) = request.get("file").and_then(Value::as_str) {
        summary.insert("file".to_string(), Value::String(file.to_string()));
    }
    if let Some(note) = planned.get("freeNote").and_then(Value::as_str) {
        summary.insert("note".to_string(), Value::String(note.to_string()));
    }
    cm_json_result(Value::Object(summary))
}

fn cm_op_making_response(_request: &Value) -> Result<Value, String> {
    let note = "It is still being made. It shows in the chat when it is ready, and its result arrives as the user's next message. Do not call the tool again for it. End your turn unless other work does not need it.";
    let inner = serde_json::json!({ "status": "making", "next": note });
    let response = serde_json::json!({
        "success": true,
        "contentItems": [{ "type": "inputText", "text": inner.to_string() }],
    });
    cm_json_result(response)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "startRun" => cm_op_start_run(&request),
        "lateText" => cm_op_late_text(&request),
        "freeFit" => cm_op_free_fit(&request),
        "plannedJobBase" => cm_planned_job_base(&request),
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
        "toolArgs" => cm_op_tool_args(&request),
        "lateResultText" => cm_op_late_result_text(&request),
        "planJob" => cm_op_plan_job(&request),
        "freeFitPlan" => cm_op_free_fit_plan(&request),
        "freeInstead" => cm_op_free_instead(&request),
        "spendable" => cm_op_spendable(&request),
        "listResult" => cm_op_list_result(&request),
        "notePlan" => cm_op_note_plan(&request),
        "inputRoles" => cm_op_input_roles(&request),
        "freeChoice" => cm_op_free_choice(&request),
        "notAskedText" => cm_op_not_asked_text(&request),
        "holdResolution" => cm_op_hold_resolution(&request),
        "fundedText" => cm_op_funded_text(&request),
        "shownFields" => cm_op_shown_fields(&request),
        "makeRequest" => cm_op_make_request(&request),
        "deliveryResult" => cm_op_delivery_result(&request),
        "makingResponse" => cm_op_making_response(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_credit_media_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_credit_media_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
