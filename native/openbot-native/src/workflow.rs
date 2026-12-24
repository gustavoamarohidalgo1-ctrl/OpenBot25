use crate::utf16_text::utf16_head;
use ring::digest::{SHA256, digest};
use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;
use std::sync::OnceLock;

fn preferred(values: &[Value], first: &Value) -> Vec<Value> {
    if !values.contains(first) {
        return values.to_vec();
    }
    std::iter::once(first)
        .chain(values.iter().filter(|value| *value != first))
        .cloned()
        .collect()
}

fn credit_model(input: &Value) -> Option<Value> {
    let model = &input["model"];
    let id = model["id"].as_str()?;
    let kind = model["kind"].as_str()?;
    let name = model["name"].as_str()?;
    let name = match model["variant"].as_str() {
        Some(variant) if !variant.is_empty() => format!("{name} · {variant}"),
        _ => name.to_owned(),
    };
    let limit = usize::try_from(input["nameMax"].as_u64()?).ok()?;
    let name = utf16_head(&name, limit);
    let allowed = input["allowed"].as_array()?;
    let mut aspects: Vec<_> = model["aspects"]
        .as_array()?
        .iter()
        .filter(|item| allowed.contains(item))
        .cloned()
        .collect();
    if aspects.is_empty() {
        aspects.push(json!("1:1"));
    }
    let mut result = json!({
        "id": format!("{}{id}", input["prefix"].as_str()?),
        "provider": "openbot",
        "providerModel": id,
        "name": name,
        "maker": model["maker"].as_str()?,
        "kinds": [kind],
        "aspects": preferred(&aspects, &model["defaultAspect"]),
        "durations": []
    });
    if kind == "video" {
        let durations: Vec<_> = model["durations"]
            .as_array()?
            .iter()
            .filter(|item| {
                item.as_i64()
                    .is_some_and(|duration| duration.unsigned_abs() <= 9_007_199_254_740_991)
            })
            .cloned()
            .collect();
        if durations.contains(&model["defaultDuration"]) {
            result["defaultDuration"] = model["defaultDuration"].clone();
        }
        result["durations"] = Value::Array(durations);
    } else if kind != "image" {
        return None;
    }
    result["resolutions"] = Value::Array(preferred(
        model["resolutions"].as_array()?,
        &model["defaultResolution"],
    ));
    result["transparent"] = Value::Bool(false);
    if model["audio"].as_bool()? {
        result["options"] = json!([{
            "name": input["audioName"].as_str()?,
            "kind": "switch",
            "values": input["switchValues"].as_array()?,
            "default": "on"
        }]);
    }
    let frames = model["frames"].as_u64()?;
    let mut inputs = Vec::new();
    if frames > 0 {
        inputs.push("frames");
    }
    if model["references"].as_u64()? > 0 {
        inputs.push("references");
    }
    result["inputs"] = json!(inputs);
    if kind == "video" && frames > 0 {
        result["frameCount"] = json!(frames);
    }
    Some(result)
}

fn chosen(values: &[Value], requested: &Value, fallback: &Value) -> Value {
    if values.contains(requested) {
        requested.clone()
    } else if !fallback.is_null() && values.contains(fallback) {
        fallback.clone()
    } else {
        values.first().cloned().unwrap_or(Value::Null)
    }
}

fn credit_choices(input: &Value) -> Option<Value> {
    let model = &input["model"];
    let specs = &input["specs"];
    let enabled = specs["options"]
        .as_array()?
        .iter()
        .find(|option| option["name"] == input["audioName"])
        .and_then(|option| option["value"].as_str())
        .unwrap_or("on")
        == "on";
    let resolution = if specs["resolution"].is_null() {
        model["defaultResolution"].clone()
    } else {
        chosen(
            model["resolutions"].as_array()?,
            &specs["resolution"],
            &model["defaultResolution"],
        )
    };
    let duration = if model["kind"] == "video" {
        chosen(
            model["durations"].as_array()?,
            &specs["duration"],
            &model["defaultDuration"],
        )
    } else {
        Value::Null
    };
    Some(json!({
        "aspect": chosen(model["aspects"].as_array()?, &specs["aspect"], &model["defaultAspect"]),
        "resolution": resolution,
        "duration": duration,
        "audio": model["audio"].as_bool()? && enabled
    }))
}

fn higgsfield_choices(input: &Value) -> Option<Value> {
    let specs = &input["specs"];
    let plan = &input["plan"];
    let options = specs["options"].as_array()?;
    let mut sent = Map::new();
    let mut select = |name: &str, option: &Value| -> Option<()> {
        if let Some(value) = plan["options"]
            .get(name)
            .and_then(|values| values.get(option.as_str()?))
        {
            if !matches!(value, Value::String(_) | Value::Bool(_)) || name == "__proto__" {
                return None;
            }
            sent.insert(name.to_owned(), value.clone());
        }
        Some(())
    };
    for option in options {
        select(option["name"].as_str()?, &option["value"])?;
    }
    if let Some(defaults) = plan["defaults"].as_object() {
        for (name, value) in defaults {
            if !options
                .iter()
                .any(|entry| entry["name"].as_str() == Some(name.as_str()))
            {
                select(name, value)?;
            }
        }
    }
    sent.insert("aspect_ratio".into(), json!(specs["aspect"].as_str()?));
    if let Some(resolution) = specs["resolution"]
        .as_str()
        .filter(|value| !value.is_empty())
    {
        let config = &plan["resolution"];
        let parameter = config["param"].as_str().unwrap_or("resolution");
        if !matches!(parameter, "resolution" | "quality") {
            return None;
        }
        let selected = config["values"]
            .get(resolution)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| resolution.to_lowercase());
        sent.insert(parameter.into(), Value::String(selected));
    }
    match input["kind"].as_str()? {
        "video" => {
            sent.insert("duration".into(), json!(specs["duration"].as_u64()?));
        }
        "image" => {
            let transparent = specs["transparent"].as_bool()?;
            let background = &plan["background"];
            match background["param"].as_str() {
                Some("remove_bg") if transparent => {
                    sent.insert("remove_bg".into(), Value::Bool(true));
                }
                Some("background") if transparent => {
                    sent.insert("background".into(), json!("transparent"));
                }
                Some("background") if background["opaque"] == true => {
                    sent.insert("background".into(), json!("opaque"));
                }
                _ => {}
            }
        }
        _ => return None,
    }
    Some(Value::Object(sent))
}

fn chat_output(input: &Value, needs_place: bool) -> Option<Value> {
    let action = match input["action"].as_str() {
        Some("post") => "post",
        Some("react") => "react",
        _ => "reply",
    };
    let selected = input["connection"].as_str()?;
    let origin = input["origin"].as_str();
    let connection = if selected.is_empty() || selected == input["useOrigin"].as_str()? {
        origin.unwrap_or_default()
    } else {
        selected
    };
    if connection.is_empty() || (action != "post" && origin != Some(connection)) {
        return Some(json!({"error":"noMessage"}));
    }
    if action == "post" && needs_place && !input["placePresent"].as_bool()? {
        return Some(json!({"error":"placeMissing"}));
    }
    if action != "react" && !input["hasBody"].as_bool()? && input["hasInput"].as_bool()? {
        return Some(json!({"error":"eventText"}));
    }
    let emoji_index = input["emojiValues"]
        .as_array()?
        .iter()
        .position(|value| *value == input["emoji"])
        .unwrap_or(0);
    Some(json!({"action":action,"connectionId":connection,"emojiIndex":emoji_index}))
}

fn answer_inputs(input: &Value) -> Option<Value> {
    let id = input["nodeId"].as_str()?;
    let inputs = |edges: &Value| -> Option<String> {
        let mut rows = Vec::new();
        for edge in edges.as_array()? {
            if edge["to"].as_str()? == id {
                rows.push(json!([
                    edge["from"].as_str()?,
                    edge["type"].as_str()?,
                    edge["branch"]
                ]));
            }
        }
        serde_json::to_string(&rows).ok()
    };
    Some(json!({
        "basis": inputs(&input["basisEdges"])?,
        "current": inputs(&input["currentEdges"])?
    }))
}

fn edit_fields(input: &Value) -> Option<Value> {
    let patch = input["patchKeys"].as_array()?;
    let mut seen = std::collections::HashSet::new();
    let mut ordered = Vec::new();
    for field in input["beforeNames"].as_array()?.iter().chain(patch) {
        let name = field.as_str()?;
        if seen.insert(name) {
            ordered.push(name);
        }
    }
    let changes = |a: &str, b: &str| patch.iter().any(|field| field == a || field == b);
    Some(json!({
        "names":ordered,
        "checkEvent":changes("event","trigger"),
        "checkMedia":changes("media","model")
    }))
}

fn media_metadata(input: &Value) -> Option<&'static Value> {
    static METADATA: OnceLock<Option<(String, Value)>> = OnceLock::new();
    let (checksum, catalog) = METADATA
        .get_or_init(|| {
            let catalog: Value = serde_json::from_str(include_str!("../workflow.json")).ok()?;
            let hash = digest(&SHA256, &serde_json::to_vec(&catalog).ok()?);
            let checksum = hash
                .as_ref()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            Some((checksum, catalog))
        })
        .as_ref()?;
    (input["checksum"].as_str()? == checksum.as_str()).then_some(catalog)
}

fn higgsfield_plan(input: &Value) -> Option<Value> {
    let rules = &media_metadata(input)?["higgsfield"];
    let id = input["model"].as_str()?;
    if let Some(plan) = rules["fixed"].get(id) {
        return Some(plan.clone());
    }
    let video = match input["kind"].as_str()? {
        "video" => true,
        "image" => false,
        _ => return None,
    };
    Some(json!({"referenceRole":null,"references":0,"start":video,"end":video}))
}

fn higgsfield_filters(input: &Value) -> Option<Value> {
    let metadata = media_metadata(input)?;
    let reserved = metadata["higgsfield"]["reserved"].as_array()?;
    let extra = input["reserved"].as_array()?;
    let mut indices = Vec::new();
    for (index, field) in input["names"].as_array()?.iter().enumerate() {
        let name = field.as_str()?;
        if (1..=64).contains(&name.len())
            && name.as_bytes()[0].is_ascii_alphabetic()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            && !reserved.contains(field)
            && !extra.contains(field)
            && field != &input["first"]
        {
            indices.push(index);
        }
    }
    Some(json!({"indices":indices}))
}

fn sunra_profile(input: &Value) -> Option<Value> {
    let makers = media_metadata(input)?["sunra"]["makers"].as_object()?;
    let id = input["id"].as_str()?;
    let maker = makers
        .iter()
        .find(|(prefix, _)| id.starts_with(prefix.as_str()))
        .and_then(|(_, name)| name.as_str())
        .unwrap_or("Sunra");
    let capabilities = input["capabilities"].as_array()?;
    let has = |name: &str| capabilities.iter().any(|cap| cap == name);
    let video = input["kind"] == "video";
    let maximum = if !has(if video {
        "reference-images"
    } else {
        "image-editing"
    }) {
        0
    } else if input["listed"].as_bool()? {
        input["max"].as_u64()?
    } else {
        input["fallback"].as_u64()?
    };
    Some(json!({"maker":maker,"plan":{
        "references":maximum,
        "start":video && has("image-to-video"),
        "end":video && has("end-frame"),
        "transparent":!video && has("transparent-background")
    }}))
}

fn workflow(input: &str) -> Option<CString> {
    let request: Value = serde_json::from_str(input).ok()?;
    let fields = request.get("fields")?;
    let result = match request["op"].as_str()? {
        "discordOutput" | "slackOutput" => chat_output(fields, true)?,
        "telegramOutput" => chat_output(fields, false)?,
        "answerInputs" => answer_inputs(fields)?,
        "editFields" => edit_fields(fields)?,
        "sunraProfile" => sunra_profile(fields)?,
        "higgsfieldPlan" => higgsfield_plan(fields)?,
        "higgsfieldFilters" => higgsfield_filters(fields)?,
        "creditModel" => credit_model(fields)?,
        "creditChoices" => credit_choices(fields)?,
        "higgsfieldChoices" => higgsfield_choices(fields)?,
        _ => return None,
    };
    CString::new(result.to_string()).ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_workflow_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| workflow(unsafe { CStr::from_ptr(input) }.to_str().ok()?))
        .ok()
        .flatten()
        .map_or(ptr::null_mut(), CString::into_raw)
}
