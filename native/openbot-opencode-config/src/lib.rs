use serde_json::{Map, Value};
use std::collections::HashSet;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const PUBLIC_HEADER_NAMES: [&str; 12] = [
    "accept",
    "accept-encoding",
    "accept-language",
    "anthropic-beta",
    "anthropic-version",
    "api-version",
    "content-type",
    "http-referer",
    "origin",
    "referer",
    "user-agent",
    "x-title",
];

const SECRET_HEADER_NAME_PARTS: [&str; 12] = [
    "apikey",
    "auth",
    "authorization",
    "cookie",
    "credential",
    "credentials",
    "key",
    "password",
    "secret",
    "session",
    "signature",
    "token",
];







fn plain_word(value: &str) -> bool {
    let bytes = value.as_bytes();
    let mut index = 0;
    let mut groups = 0;
    loop {
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_lowercase() {
            index += 1;
        }
        if index == start {
            return false;
        }
        groups += 1;
        if index == bytes.len() {
            return groups > 0;
        }
        if !matches!(bytes[index], b'-' | b'_' | b'.') {
            return false;
        }
        index += 1;
        if index >= bytes.len() {
            return false;
        }
    }
}

fn is_secret_header(name: &str, value: &str) -> bool {
    let lowered = name.trim().to_lowercase();
    if PUBLIC_HEADER_NAMES.contains(&lowered.as_str()) {
        return false;
    }
    let secret_name = lowered.split(['-', '_']).any(|part| SECRET_HEADER_NAME_PARTS.contains(&part));
    secret_name || !plain_word(value)
}

fn secret_values(providers: &[Value]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for provider in providers {
        let record = provider.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let id = record.get("id").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
        let name = record.get("name").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
        let mut names: HashSet<String> = HashSet::new();
        names.insert(id.to_lowercase());
        names.insert(name.to_lowercase());
        let api_key = match record.get("apiKey") {
            Some(Value::Null) | None => "",
            Some(Value::String(item)) => item.as_str(),
            Some(_) => return Err("invalidRequest".to_string()),
        };
        let mut candidates: Vec<String> = vec![api_key.to_string()];
        match record.get("headers") {
            Some(Value::Array(headers)) => {
                for header in headers {
                    let header = header.as_object().ok_or_else(|| "invalidRequest".to_string())?;
                    let header_name = header.get("name").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                    let header_value = header.get("value").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                    if is_secret_header(header_name, header_value) {
                        candidates.push(header_value.to_string());
                    }
                }
            }
            Some(_) => return Err("invalidRequest".to_string()),
            None => {}
        }
        for value in candidates {
            if !value.is_empty() && !names.contains(&value.to_lowercase()) {
                out.push(value);
            }
        }
    }
    Ok(out)
}

fn oc_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn oc_url_parts(url: &str) -> Option<(String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "https" {
        return None;
    }
    let (hostport, path) = match rest.find('/') {
        Some(index) => (&rest[..index], &rest[index..]),
        None => (rest, "/"),
    };
    let host = hostport.rsplit('@').next().unwrap_or(hostport);
    let hostname = match host.strip_prefix('[') {
        Some(_) => host.to_string(),
        None => host.split(':').next().unwrap_or(host).to_string(),
    };
    let pathname = path.split(['?', '#']).next().unwrap_or(path).to_string();
    Some((hostname.to_lowercase(), pathname))
}

fn oc_uses_responses_api(request: &Value) -> Result<Value, String> {
    let provider = request.get("provider").and_then(Value::as_object).cloned().unwrap_or_default();
    let api_key = provider.get("apiKey").and_then(Value::as_str).unwrap_or("");
    let base_url = provider.get("baseUrl").and_then(Value::as_str).unwrap_or("");
    let result = if api_key.is_empty() {
        false
    } else {
        match oc_url_parts(base_url) {
            Some((hostname, pathname)) => {
                if hostname == "api.openai.com" {
                    pathname == "/v1" || pathname == "/v1/"
                } else {
                    (hostname.ends_with(".openai.azure.com")
                        || hostname.ends_with(".services.ai.azure.com"))
                        && (pathname == "/openai/v1" || pathname == "/openai/v1/")
                }
            }
            None => false,
        }
    };
    oc_string_result(if result { "true".to_string() } else { "false".to_string() })
}

fn oc_is_host_api(request: &Value, domain: &str) -> Result<Value, String> {
    let base_url = request.get("baseUrl").and_then(Value::as_str).unwrap_or("");
    let result = match oc_url_parts(base_url) {
        Some((hostname, _)) => hostname == domain || hostname.ends_with(&format!(".{}", domain)),
        None => false,
    };
    oc_string_result(if result { "true".to_string() } else { "false".to_string() })
}

fn oc_model_entry(request: &Value) -> Result<Value, String> {
    let model = request.get("model").and_then(Value::as_object).cloned().unwrap_or_default();
    let without_reasoning = request.get("withoutReasoning") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("name".to_string(), model.get("name").cloned().unwrap_or(Value::Null));
    if let Some(context) = model.get("contextWindow").filter(|value| !value.is_null()) {
        let output = match model.get("maxOutput").filter(|value| !value.is_null()) {
            Some(value) => value.clone(),
            None => {
                let context_number = context.as_f64().unwrap_or(0.0);
                let computed = (16_384f64).min((context_number / 2.0).floor());
                if computed.fract() == 0.0 {
                    Value::from(computed as i64)
                } else {
                    serde_json::Number::from_f64(computed).map_or(Value::Null, Value::Number)
                }
            }
        };
        let mut limit = Map::new();
        limit.insert("context".to_string(), context.clone());
        limit.insert("output".to_string(), output);
        out.insert("limit".to_string(), Value::Object(limit));
    }
    match model.get("reasoningEfforts").filter(|value| !value.is_null()) {
        None => {
            if without_reasoning {
                out.insert("variants".to_string(), Value::Object(Map::new()));
            }
        }
        Some(Value::Array(efforts)) => {
            let mut variants = Map::new();
            for effort in efforts {
                if let Some(text) = effort.as_str() {
                    let mut settings = Map::new();
                    settings.insert("reasoningEffort".to_string(), Value::String(text.to_string()));
                    variants.insert(text.to_string(), Value::Object(settings));
                }
            }
            out.insert("variants".to_string(), Value::Object(variants));
        }
        Some(_) => {
            if without_reasoning {
                out.insert("variants".to_string(), Value::Object(Map::new()));
            }
        }
    }
    if let Some(Value::Array(inputs)) = model.get("inputs") {
        let mut input_list: Vec<Value> = vec![Value::String("text".to_string())];
        input_list.extend(inputs.iter().cloned());
        let mut modalities = Map::new();
        modalities.insert("input".to_string(), Value::Array(input_list));
        modalities.insert("output".to_string(), Value::Array(vec![Value::String("text".to_string())]));
        out.insert("modalities".to_string(), Value::Object(modalities));
    }
    oc_string_result(Value::Object(out).to_string())
}

fn oc_native_model_entry_value(entry: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(id) = entry.get("id").and_then(Value::as_str)
        && !id.is_empty()
    {
        out.insert("modelID".to_string(), Value::String(id.to_string()));
    }
    out.insert("name".to_string(), entry.get("name").cloned().unwrap_or(Value::Null));
    if let Some(limit) = entry.get("limit").filter(|value| !value.is_null()) {
        out.insert("limit".to_string(), limit.clone());
    }
    if let Some(modalities) = entry.get("modalities").filter(|value| !value.is_null()) {
        out.insert("capabilities".to_string(), modalities.clone());
    }
    if let Some(Value::Object(variants)) = entry.get("variants") {
        let list: Vec<Value> = variants
            .iter()
            .map(|(id, settings)| {
                let mut item = Map::new();
                item.insert("id".to_string(), Value::String(id.clone()));
                item.insert("settings".to_string(), settings.clone());
                Value::Object(item)
            })
            .collect();
        out.insert("variants".to_string(), Value::Array(list));
    }
    out
}

fn oc_native_model_entry(request: &Value) -> Result<Value, String> {
    let entry = request.get("entry").and_then(Value::as_object).cloned().unwrap_or_default();
    oc_string_result(Value::Object(oc_native_model_entry_value(&entry)).to_string())
}

fn oc_native_provider_entry(request: &Value) -> Result<Value, String> {
    let entry = request.get("entry").and_then(Value::as_object).cloned().unwrap_or_default();
    let groq = request.get("groq") == Some(&Value::Bool(true));
    let options = entry.get("options").and_then(Value::as_object).cloned().unwrap_or_default();
    let npm = entry.get("npm").and_then(Value::as_str).unwrap_or("").to_string();
    let api_key = options.get("apiKey").and_then(Value::as_str).unwrap_or("");
    let package = if !api_key.is_empty() && !groq {
        "aisdk:@ai-sdk/mistral".to_string()
    } else {
        format!("aisdk:{}", npm)
    };
    let mut compatibility = Map::new();
    if groq {
        compatibility.insert("reasoningField".to_string(), Value::String("reasoning".to_string()));
    }
    compatibility.insert("requireReasoning".to_string(), Value::Bool(false));
    let mut settings = Map::new();
    let mut headers_present = false;
    let mut headers_value = Value::Null;
    for (key, value) in &options {
        if key == "headers" {
            headers_present = !value.is_null();
            headers_value = value.clone();
        } else {
            settings.insert(key.clone(), value.clone());
        }
    }
    let models = entry.get("models").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut native_models = Map::new();
    for (id, model) in &models {
        if let Some(model_record) = model.as_object() {
            native_models.insert(id.clone(), Value::Object(oc_native_model_entry_value(model_record)));
        }
    }
    let mut out = Map::new();
    out.insert("package".to_string(), Value::String(package));
    out.insert("name".to_string(), entry.get("name").cloned().unwrap_or(Value::Null));
    out.insert("compatibility".to_string(), Value::Object(compatibility));
    out.insert("settings".to_string(), Value::Object(settings));
    if headers_present {
        out.insert("headers".to_string(), headers_value);
    }
    out.insert("models".to_string(), Value::Object(native_models));
    oc_string_result(Value::Object(out).to_string())
}

fn oc_open_code_model_name(request: &Value) -> Result<Value, String> {
    let id = request.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let name = request.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let provider_name = request.get("providerName").and_then(Value::as_str).unwrap_or("").to_string();
    let result = match id.find('/') {
        None => name.clone(),
        Some(0) => name.clone(),
        Some(separator) => {
            let provider_id = &id[..separator];
            if !name.starts_with(&format!("{provider_id}/")) || provider_name.is_empty() {
                name.clone()
            } else {
                format!("{}{}", provider_name, &name[provider_id.len()..])
            }
        }
    };
    oc_string_result(result)
}

fn oc_nullable_string_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
    Ok(Value::Object(result))
}

fn oc_anthropic_base_url_value(base_url: &str) -> Option<String> {
    let trimmed = base_url
        .trim_matches(|character: char| character == ' ' || character.is_ascii_control());
    let (scheme, rest) = trimmed.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") || rest.contains('\\') {
        return None;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.starts_with('[') {
        return None;
    }
    let hostport = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host_port)| host_port);
    let (host, port) = match hostport.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (hostport, None),
    };
    if !host.eq_ignore_ascii_case("api.anthropic.com") {
        return None;
    }
    let port_suffix = match port {
        None | Some("") => String::new(),
        Some(text) => {
            if !text.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            let parsed: u32 = text.parse().ok()?;
            if parsed > 65_535 {
                return None;
            }
            if parsed == 443 {
                String::new()
            } else {
                format!(":{parsed}")
            }
        }
    };
    Some(format!("https://api.anthropic.com{port_suffix}/v1"))
}

fn oc_anthropic_base_url(request: &Value) -> Result<Value, String> {
    let base_url = request.get("baseUrl").and_then(Value::as_str).unwrap_or("");
    oc_nullable_string_result(oc_anthropic_base_url_value(base_url))
}

fn oc_open_code_display_name(request: &Value) -> Result<Value, String> {
    let id = request.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let name = request.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let providers = request
        .get("providers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let result = match id.find('/') {
        None | Some(0) => name,
        Some(separator) => {
            let provider_id = &id[..separator];
            let custom = providers.iter().find_map(|provider| {
                let record = provider.as_object()?;
                if record.get("id").and_then(Value::as_str) != Some(provider_id) {
                    return None;
                }
                record.get("name").and_then(Value::as_str).map(str::to_string)
            });
            let provider_name = custom.unwrap_or_else(|| match provider_id {
                "opencode" => "OpenCode".to_string(),
                "opencode-go" => "OpenCode Go".to_string(),
                _ => String::new(),
            });
            let prefix = format!("{provider_id}/");
            if provider_name.is_empty() || !name.starts_with(&prefix) {
                name
            } else {
                format!("{provider_name}{}", &name[provider_id.len()..])
            }
        }
    };
    oc_string_result(result)
}

fn oc_sign_in_message(request: &Value) -> Result<Value, String> {
    let count = request
        .get("customProviderCount")
        .and_then(Value::as_f64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let text = if count == 0.0 {
        "OpenCode listed no model. Add an OpenCode Go key to continue."
    } else {
        "OpenCode could not start a session. Check your custom provider's base URL and API key, or add an OpenCode Go key if you also use OpenCode's own models."
    };
    oc_string_result(text.to_string())
}

fn oc_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn oc_op_merge_config(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = record.get("base").and_then(Value::as_object).cloned().unwrap_or_default();
    out.insert(
        "agent".to_string(),
        record.get("titleOff").cloned().unwrap_or(Value::Null),
    );
    if record.get("hasEntries") == Some(&Value::Bool(true)) {
        out.insert(
            "provider".to_string(),
            record.get("entries").cloned().unwrap_or(Value::Null),
        );
    }
    if record.get("hasNative") == Some(&Value::Bool(true)) {
        out.insert(
            "providers".to_string(),
            record.get("nativeProviders").cloned().unwrap_or(Value::Null),
        );
    }
    oc_value_result(Value::Object(out))
}

fn oc_op_native_provider_entries(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let providers = record.get("providers").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out = Map::new();
    for provider in &providers {
        if provider.get("usable") != Some(&Value::Bool(true)) {
            continue;
        }
        let id = provider.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        out.insert(id, provider.get("entry").cloned().unwrap_or(Value::Null));
    }
    if out.is_empty() {
        return oc_value_result(Value::Null);
    }
    oc_value_result(Value::Object(out))
}

fn oc_op_has_media_key(request: &Value) -> Result<Value, String> {
    let providers = request.get("providers").and_then(Value::as_array).cloned().unwrap_or_default();
    let found = providers.iter().any(|provider| {
        provider.get("pays") == Some(&Value::Bool(true))
            && provider.get("npmCompatible") != Some(&Value::Bool(true))
            && provider.get("hasModels") == Some(&Value::Bool(true))
            && provider.get("hasKeyOrHeaders") == Some(&Value::Bool(true))
    });
    oc_value_result(Value::Bool(found))
}

fn oa_op_approval_defaults(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    if record.get("allTools") == Some(&Value::Bool(true)) {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Object(out));
        return Ok(Value::Object(result));
    }
    let tools = record.get("tools").and_then(Value::as_array).cloned().unwrap_or_default();
    for tool in &tools {
        if tool.get("excluded") == Some(&Value::Bool(true)) {
            continue;
        }
        let name = tool.get("tool").and_then(Value::as_str).unwrap_or("");
        out.insert(name.to_string(), Value::String("ask".to_string()));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn oc_op_is_secret_header(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let text_list = |key: &str| -> Vec<String> {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
            .unwrap_or_default()
    };
    let name = text_of("name").trim().to_lowercase();
    let public_names = text_list("publicNames");
    if public_names.iter().any(|known| known == &name) {
        return oc_value_result(Value::Bool(false));
    }
    let secret_parts = text_list("secretParts");
    let secret_name = name
        .split(['-', '_'])
        .any(|part| secret_parts.iter().any(|known| known == part));
    let plain_word = record.get("plainWord") == Some(&Value::Bool(true));
    oc_value_result(Value::Bool(secret_name || !plain_word))
}

fn oc_op_agent_config(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let base = record.get("baseConfig").and_then(Value::as_object).cloned().unwrap_or_default();
    if record.get("mediaSignIn") == Some(&Value::Bool(true)) {
        return oc_value_result(Value::Object(base));
    }
    let mut experimental = Map::new();
    experimental.insert("todo".to_string(), Value::Bool(true));
    if let Some(user) = record.get("userExperimental").and_then(Value::as_object) {
        for (key, value) in user.iter() {
            experimental.insert(key.clone(), value.clone());
        }
    }
    if let Some(off) = record.get("mediaToolsOff").and_then(Value::as_object) {
        for (key, value) in off.iter() {
            experimental.insert(key.clone(), value.clone());
        }
    }
    let mut out = base;
    out.insert("experimental".to_string(), Value::Object(experimental));
    oc_value_result(Value::Object(out))
}

fn oc_op_user_config_media(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let found = record
        .get("files")
        .and_then(Value::as_array)
        .map(|items| {
            items.iter().any(|item| {
                item.get("present") == Some(&Value::Bool(true))
                    && item.get("hasMedia") == Some(&Value::Bool(true))
            })
        })
        .unwrap_or(false);
    oc_value_result(Value::Bool(found))
}

fn oc_op_map_outside_strings(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = String::new();
    if let Some(segments) = record.get("segments").and_then(Value::as_array) {
        for segment in segments {
            out.push_str(segment.get("text").and_then(Value::as_str).unwrap_or(""));
        }
    }
    oc_value_result(Value::String(out))
}

fn oc_op_custom_providers_on(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let harness = record.get("harness").and_then(Value::as_str).unwrap_or("");
    let mut out: Vec<Value> = Vec::new();
    if let Some(providers) = record.get("providers").and_then(Value::as_array) {
        for provider in providers {
            let own = provider.get("harness").and_then(Value::as_str).unwrap_or("opencode");
            if own == harness {
                out.push(provider.clone());
            }
        }
    }
    oc_value_result(Value::Array(out))
}

fn oc_op_agent_config_env(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert(
        record.get("envName").and_then(Value::as_str).unwrap_or("").to_string(),
        Value::String(record.get("configText").and_then(Value::as_str).unwrap_or("").to_string()),
    );
    oc_value_result(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    match op {
        "openCodeConfigEnv" => oc_op_agent_config_env(&request),
        "customProvidersOn" => oc_op_custom_providers_on(&request),
        "mapOutsideStrings" => oc_op_map_outside_strings(&request),
        "openCodeUserConfigHasMediaSetup" => oc_op_user_config_media(&request),
        "openCodeAgentConfig" => oc_op_agent_config(&request),
        "isSecretHeader" => oc_op_is_secret_header(&request),
        "approvalDefaults" => oa_op_approval_defaults(&request),
        "hasCustomProviderMediaKey" => oc_op_has_media_key(&request),
        "nativeProviderEntries" => oc_op_native_provider_entries(&request),
        "mergeOpenCodeConfig" => oc_op_merge_config(&request),
        "modelEntry" => oc_model_entry(&request),
        "nativeModelEntry" => oc_native_model_entry(&request),
        "nativeProviderEntry" => oc_native_provider_entry(&request),
        "openCodeModelName" => oc_open_code_model_name(&request),
        "openCodeDisplayName" => oc_open_code_display_name(&request),
        "anthropicBaseUrl" => oc_anthropic_base_url(&request),
        "signInMessage" => oc_sign_in_message(&request),
        "usesResponsesApi" => oc_uses_responses_api(&request),
        "isMistralApi" => oc_is_host_api(&request, "mistral.ai"),
        "isGroqApi" => oc_is_host_api(&request, "groq.com"),
        "providerEntry" => {
            let provider = request.get("provider").and_then(Value::as_object).cloned().unwrap_or_default();
            let text_of = |record: &Map<String, Value>, key: &str| -> String {
                record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
            };
            let anthropic = request.get("anthropic").and_then(Value::as_str).map(|text| text.to_string());
            let uses_responses = request.get("usesResponses").and_then(Value::as_bool) == Some(true);
            let npm_value = if anthropic.is_some() {
                request.get("anthropicNpm").and_then(Value::as_str).unwrap_or("").to_string()
            } else if uses_responses {
                request.get("openaiNpm").and_then(Value::as_str).unwrap_or("").to_string()
            } else {
                request.get("compatibleNpm").and_then(Value::as_str).unwrap_or("").to_string()
            };
            let silence_ms = request.get("silenceMs").and_then(Value::as_i64).unwrap_or(0);
            let mut options = Map::new();
            options.insert(
                "baseURL".to_string(),
                Value::String(anthropic.clone().unwrap_or_else(|| text_of(&provider, "baseUrl"))),
            );
            options.insert("headerTimeout".to_string(), Value::from(silence_ms));
            options.insert("chunkTimeout".to_string(), Value::from(silence_ms));
            if let Some(api_key) = provider.get("apiKey").and_then(Value::as_str)
                && !api_key.is_empty()
            {
                options.insert("apiKey".to_string(), Value::String(api_key.to_string()));
            }
            let headers: Vec<Value> = provider.get("headers").and_then(Value::as_array).cloned().unwrap_or_default();
            if !headers.is_empty() {
                let mut header_map = Map::new();
                for header in &headers {
                    if let Some(record) = header.as_object() {
                        header_map.insert(text_of(record, "name"), Value::String(text_of(record, "value")));
                    }
                }
                options.insert("headers".to_string(), Value::Object(header_map));
            }
            let mut models = Map::new();
            if let Some(entries) = request.get("modelEntries").and_then(Value::as_array) {
                for entry_value in entries {
                    let Some(entry) = entry_value.as_object() else {
                        continue;
                    };
                    let key = text_of(entry, "key");
                    let model_entry = entry.get("entry").cloned().unwrap_or(Value::Null);
                    let model_id = text_of(entry, "id");
                    if key == model_id {
                        models.insert(key, model_entry);
                    } else {
                        let with_id = model_entry.as_object().cloned().unwrap_or_default();
                        let mut merged = Map::new();
                        merged.insert("id".to_string(), Value::String(model_id));
                        for (field, value) in with_id.iter().map(|(key, value)| (key.clone(), value.clone())) {
                            merged.insert(field, value);
                        }
                        models.insert(key, Value::Object(merged));
                    }
                }
            }
            let rendered = serde_json::json!({
                "npm": npm_value,
                "name": text_of(&provider, "name"),
                "options": Value::Object(options),
                "models": Value::Object(models),
            });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "secretValues" => {
            let providers = request.get("providers").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "values".to_string(),
                Value::Array(secret_values(providers)?.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "outputLimit" => {
            let max_output = request.get("maxOutput").cloned().unwrap_or(Value::Null);
            let context_window = request
                .get("contextWindow")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let limit = match &max_output {
                Value::Null => {
                    let computed = (context_window / 2.0).floor();
                    let capped = computed.min(16_384.0);
                    serde_json::Number::from_f64(capped).map_or(Value::Null, Value::Number)
                }
                Value::Number(_) => max_output,
                _ => return Err("invalidRequest".to_string()),
            };
            let mut result = Map::new();
            result.insert("limit".to_string(), limit);
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_opencode_config_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_opencode_config_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
