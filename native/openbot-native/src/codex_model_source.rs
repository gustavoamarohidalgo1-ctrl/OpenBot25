use crate::utf16_text::utf16_head;
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn get_string(record: Option<&Map<String, Value>>, key: &str) -> Option<String> {
    match record.and_then(|record| record.get(key)) {
        Some(Value::String(text)) => Option::Some(text.clone()),
        _ => None,
    }
}

fn get_record<'a>(record: Option<&'a Map<String, Value>>, key: &str) -> Option<&'a Map<String, Value>> {
    match record.and_then(|record| record.get(key)) {
        Some(Value::Object(inner)) => Option::Some(inner),
        _ => None,
    }
}

fn as_record(value: &Value) -> Option<&Map<String, Value>> {
    match value {
        Value::Object(record) => Option::Some(record),
        _ => None,
    }
}

fn trimmed_or(value: Option<String>, fallback: &str) -> String {
    match value {
        Some(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                fallback.to_string()
            } else {
                trimmed.to_string()
            }
        }
        None => fallback.to_string(),
    }
}

fn provider_id(config: Option<&Map<String, Value>>) -> String {
    trimmed_or(get_string(config, "model_provider"), "openai")
}

fn parse_entries(request: &Value, field: &str) -> Result<Vec<(String, String)>, String> {
    let raw = match request.get(field) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut entries = Vec::with_capacity(raw.len());
    for item in raw {
        let Value::Object(record) = item else { return Err(invalid()) };
        let first = match record.get("first") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let second = match record.get("second") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        entries.push((first, second));
    }
    Ok(entries)
}

fn string_array(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn string_array_or(request: &Value, field: &str, default: &[&str]) -> Result<Vec<String>, String> {
    if request.get(field).is_none() {
        return Ok(default.iter().map(|text| text.to_string()).collect());
    }
    string_array(request, field)
}

const OPENAI_HOSTS: [&str; 2] = ["api.openai.com", "chatgpt.com"];
const WEB_SEARCH_FEATURES: [&str; 2] = ["web_search_request", "web_search_cached"];

fn required_limit(request: &Value) -> Result<usize, String> {
    let raw = match request.get("nameLimit") {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    usize::try_from(raw).map_err(|_| invalid())
}

fn codex_model_source(request: &Value) -> Result<Value, String> {
    let config_raw = request.get("config").ok_or_else(invalid)?;
    let config = as_record(config_raw);
    let name_limit = required_limit(request)?;
    let built_in = parse_entries(request, "builtInNames")?;
    let variable_provider = match request.get("variableProvider") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let provider = provider_id(config);
    let mut result = Map::new();
    if provider != "openai" && provider != variable_provider {
        let providers = get_record(config, "model_providers");
        let name = match get_string(get_record(providers, &provider), "name") {
            Some(text) if !text.trim().is_empty() => text.trim().to_string(),
            _ => built_in
                .iter()
                .find(|(id, _)| id == &provider)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| provider.clone()),
        };
        result.insert("kind".to_string(), Value::String("provider".to_string()));
        result.insert(
            "name".to_string(),
            Value::String(utf16_head(&name, name_limit).to_string()),
        );
        return Ok(Value::Object(result));
    }
    let catalog = get_string(config, "model_catalog_json")
        .map(|text| !text.trim().is_empty())
        .unwrap_or(false);
    result.insert(
        "kind".to_string(),
        Value::String(if catalog { "catalog" } else { "none" }.to_string()),
    );
    Ok(Value::Object(result))
}

enum BaseUrl {
    Absent,
    Missing,
    Present(String),
}

fn codex_route_base_url(config: Option<&Map<String, Value>>) -> BaseUrl {
    let provider = provider_id(config);
    if provider == "openai" {
        return match get_string(config, "openai_base_url") {
            Some(text) if !text.trim().is_empty() => BaseUrl::Present(text.trim().to_string()),
            _ => BaseUrl::Missing,
        };
    }
    let providers = get_record(config, "model_providers");
    match get_record(providers, &provider) {
        None => BaseUrl::Absent,
        Some(record) => match get_string(Option::Some(record), "base_url") {
            Some(text) if !text.trim().is_empty() => BaseUrl::Present(text.trim().to_string()),
            _ => BaseUrl::Missing,
        },
    }
}

fn routes_to_openai_with_hosts(config: Option<&Map<String, Value>>, hosts: &[String]) -> bool {
    match codex_route_base_url(config) {
        BaseUrl::Absent => false,
        BaseUrl::Missing => true,
        BaseUrl::Present(url) => https_host_matches(&url, hosts),
    }
}

fn https_host_matches(url: &str, hosts: &[String]) -> bool {
    let Some(separator) = url.find("://") else { return false };
    if !url[..separator].eq_ignore_ascii_case("https") {
        return false;
    }
    let authority = &url[separator + 3..];
    let authority_end = authority.find(['/', '?', '#']).unwrap_or(authority.len());
    let authority = &authority[..authority_end];
    let host_port = match authority.rfind('@') {
        Some(at) => &authority[at + 1..],
        None => authority,
    };
    if host_port.is_empty() {
        return false;
    }
    let host = if host_port.starts_with('[') {
        match host_port.find(']') {
            Some(end) => &host_port[..=end],
            None => return false,
        }
    } else {
        match host_port.find(':') {
            Some(colon) => &host_port[..colon],
            None => host_port,
        }
    };
    hosts.iter().any(|candidate| candidate.eq_ignore_ascii_case(host))
}

fn bool_result(name: &str, value: bool) -> Value {
    let mut result = Map::new();
    result.insert(name.to_string(), Value::Bool(value));
    Value::Object(result)
}

fn routes_to_openai(request: &Value) -> Result<Value, String> {
    let config_raw = request.get("config").ok_or_else(invalid)?;
    let hosts = string_array_or(request, "openaiHosts", &OPENAI_HOSTS)?;
    Ok(bool_result(
        "routesToOpenai",
        routes_to_openai_with_hosts(as_record(config_raw), &hosts),
    ))
}

fn routes_to_azure_with_markers(config: Option<&Map<String, Value>>, markers: &[String]) -> bool {
    let provider = get_string(config, "model_provider")
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    let providers = get_record(config, "model_providers");
    let name = get_string(get_record(providers, &provider), "name")
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    if name.to_lowercase() == "azure" {
        return true;
    }
    match codex_route_base_url(config) {
        BaseUrl::Present(url) => {
            let lowered = url.to_lowercase();
            markers.iter().any(|marker| lowered.contains(marker.as_str()))
        }
        _ => false,
    }
}

fn routes_to_azure(request: &Value) -> Result<Value, String> {
    let config_raw = request.get("config").ok_or_else(invalid)?;
    let markers = string_array(request, "azureMarkers")?;
    Ok(bool_result(
        "routesToAzure",
        routes_to_azure_with_markers(as_record(config_raw), &markers),
    ))
}

fn web_search_chosen(config: Option<&Map<String, Value>>, features: &[String]) -> bool {
    if get_string(config, "web_search").is_some() {
        return true;
    }
    let feature_record = get_record(config, "features");
    features.iter().any(|feature| {
        matches!(
            feature_record.and_then(|record| record.get(feature.as_str())),
            Some(Value::Bool(true))
        )
    })
}

fn web_search_chosen_op(request: &Value) -> Result<Value, String> {
    let config_raw = request.get("config").ok_or_else(invalid)?;
    let features = string_array_or(request, "webSearchFeatures", &WEB_SEARCH_FEATURES)?;
    Ok(bool_result(
        "webSearchChosen",
        web_search_chosen(as_record(config_raw), &features),
    ))
}

fn keeps_hosted_web_search(request: &Value) -> Result<Value, String> {
    let config_raw = request.get("config").ok_or_else(invalid)?;
    let config = as_record(config_raw);
    let hosts = string_array_or(request, "openaiHosts", &OPENAI_HOSTS)?;
    let markers = string_array(request, "azureMarkers")?;
    let features = string_array_or(request, "webSearchFeatures", &WEB_SEARCH_FEATURES)?;
    let keeps = web_search_chosen(config, &features)
        || routes_to_openai_with_hosts(config, &hosts)
        || routes_to_azure_with_markers(config, &markers);
    Ok(bool_result("keepsHostedWebSearch", keeps))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "codexModelSource" => codex_model_source(&request),
        "codexRoutesToOpenai" => routes_to_openai(&request),
        "codexRoutesToAzure" => routes_to_azure(&request),
        "codexWebSearchChosen" => web_search_chosen_op(&request),
        "codexKeepsHostedWebSearch" => keeps_hosted_web_search(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_codex_model_source_v1(request: *const c_char) -> *mut c_char {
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
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
