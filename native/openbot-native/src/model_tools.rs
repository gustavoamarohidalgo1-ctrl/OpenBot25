use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn text_field(record: &Map<String, Value>, name: &str) -> Option<Option<String>> {
    match record.get(name) {
        Some(Value::String(value)) => Some(Some(value.clone())),
        Some(Value::Null) | None => Some(None),
        Some(_) => None,
    }
}

fn nullable_bool(record: &Map<String, Value>, name: &str) -> Option<Option<bool>> {
    match record.get(name) {
        Some(Value::Bool(value)) => Some(Some(*value)),
        Some(Value::Null) | None => Some(None),
        Some(_) => None,
    }
}

fn run_provider_can_run(record: &Map<String, Value>) -> Option<Value> {
    let provider = record.get("provider")?.as_str()?;
    let statuses = record.get("statuses")?.as_array()?;
    let mut found: Option<(bool, &str)> = None;
    for entry in statuses {
        let row = entry.as_object()?;
        let id = row.get("id")?.as_str()?;
        let off = row.get("off")?.as_bool()?;
        let state = row.get("state")?.as_str()?;
        if found.is_none() && id == provider {
            found = Some((off, state));
        }
    }
    let can_run = match found {
        None => true,
        Some(_) if provider == "acp" => true,
        Some((off, state)) => !off && matches!(state, "available" | "checking" | "not-started"),
    };
    Some(json!({ "value": can_run }))
}

fn run_agent_reasoning_effort(record: &Map<String, Value>) -> Option<Value> {
    let provider = record.get("provider")?.as_str()?;
    let model = record.get("model")?.as_str()?;
    let models = record.get("models")?.as_array()?;
    let mut include = true;
    for entry in models {
        let candidate = entry.as_object()?;
        let candidate_provider = candidate.get("provider")?.as_str()?;
        let candidate_id = candidate.get("id")?.as_str()?;
        let configurable = nullable_bool(candidate, "configurable")?;
        if candidate_provider == provider && candidate_id == model {
            include = configurable != Some(false);
            break;
        }
    }
    Some(json!({ "include": include }))
}

fn run_reasoning_effort_kind(record: &Map<String, Value>) -> Option<Value> {
    let effort = record.get("effort")?.as_str()?;
    let supported = record.get("supported")?.as_array()?;
    let mut listed = false;
    for entry in supported {
        listed = listed || entry.as_str()? == effort;
    }
    let configurable = nullable_bool(record, "configurable")?;
    let kind = if listed {
        "ok"
    } else if configurable == Some(false) {
        "notConfigurable"
    } else {
        "unsupported"
    };
    Some(json!({ "kind": kind }))
}

fn run_model_list(record: &Map<String, Value>) -> Option<Value> {
    let raw_models = record.get("models")?.as_array()?;
    let mut models: Vec<(&str, &str)> = Vec::with_capacity(raw_models.len());
    for entry in raw_models {
        let candidate = entry.as_object()?;
        models.push((candidate.get("provider")?.as_str()?, candidate.get("id")?.as_str()?));
    }
    let raw_providers = record.get("providers")?.as_array()?;
    let mut providers: Vec<&str> = Vec::with_capacity(raw_providers.len());
    for entry in raw_providers {
        providers.push(entry.as_str()?);
    }
    let raw_defaults = record.get("defaults")?.as_array()?;
    let mut defaults: Vec<(&str, &str)> = Vec::with_capacity(raw_defaults.len());
    for entry in raw_defaults {
        let candidate = entry.as_object()?;
        defaults.push((candidate.get("provider")?.as_str()?, candidate.get("id")?.as_str()?));
    }
    let selected = text_field(record, "selected")?;
    let ids_for = |provider: &str| -> String {
        let own: Vec<&(&str, &str)> = models
            .iter()
            .filter(|(entry_provider, _)| *entry_provider == provider)
            .collect();
        let default_id = defaults
            .iter()
            .find(|(entry_provider, _)| *entry_provider == provider)
            .map(|(_, id)| *id);
        let fallback_id = default_id
            .and_then(|id| own.iter().find(|(_, entry_id)| *entry_id == id).map(|(_, entry_id)| *entry_id))
            .or_else(|| own.first().map(|(_, entry_id)| *entry_id));
        let pinned_count = fallback_id
            .map(|pinned| own.iter().filter(|(_, entry_id)| *entry_id == pinned).count())
            .unwrap_or(0);
        let mut room: i64 = 8 - pinned_count as i64;
        let mut listed: Vec<&str> = Vec::new();
        for (_, entry_id) in &own {
            if fallback_id == Some(*entry_id) {
                listed.push(*entry_id);
                continue;
            }
            room -= 1;
            if room >= 0 {
                listed.push(*entry_id);
            }
        }
        if listed.len() < own.len() {
            listed.push("\u{2026}");
        }
        listed.join(", ")
    };
    let text = match selected.as_deref() {
        Some(provider) => ids_for(provider),
        None => providers
            .iter()
            .filter(|provider| models.iter().any(|(entry_provider, _)| entry_provider == *provider))
            .map(|provider| format!("{provider}: {}", ids_for(provider)))
            .collect::<Vec<String>>()
            .join("; "),
    };
    Some(json!({ "text": text }))
}

fn run_requested_tool_model(record: &Map<String, Value>) -> Option<Value> {
    let provider = text_field(record, "provider")?;
    let model = text_field(record, "model")?;
    let escaped = record.get("escaped")?.as_str()?;
    let default_id = text_field(record, "defaultId")?;
    let raw_models = record.get("models")?.as_array()?;
    let mut models: Vec<(&str, &str)> = Vec::with_capacity(raw_models.len());
    for entry in raw_models {
        let candidate = entry.as_object()?;
        models.push((candidate.get("provider")?.as_str()?, candidate.get("id")?.as_str()?));
    }
    let raw_encoded = record.get("encoded")?.as_array()?;
    if raw_encoded.len() != models.len() {
        return None;
    }
    let mut encoded: Vec<bool> = Vec::with_capacity(raw_encoded.len());
    for entry in raw_encoded {
        encoded.push(entry.as_bool()?);
    }
    if let Some(wanted) = provider.as_deref()
        && !models.iter().any(|(entry_provider, _)| *entry_provider == wanted)
    {
        return Some(json!({ "kind": "noModels" }));
    }
    let own = |index: usize| provider.as_deref().is_none_or(|wanted| models[index].0 == wanted);
    if let Some(wanted_model) = model.as_deref() {
        let chosen = (0..models.len())
            .find(|&index| models[index].1 == wanted_model && own(index))
            .or_else(|| (0..models.len()).find(|&index| encoded[index] && own(index)))
            .or_else(|| (0..models.len()).find(|&index| models[index].1 == escaped && own(index)));
        if let Some(index) = chosen {
            return Some(json!({ "kind": "chosen", "index": index }));
        }
        if models.is_empty() {
            return Some(json!({ "kind": "unavailable" }));
        }
        let base = match wanted_model.find('[') {
            Some(at) => format!("{}[", &wanted_model[..at]),
            None => format!("{wanted_model}["),
        };
        if let Some(first_index) = (0..models.len()).find(|&index| models[index].1.starts_with(&base) && own(index)) {
            let first_provider = models[first_index].0;
            let variant_ids: Vec<&str> = models
                .iter()
                .filter(|(entry_provider, entry_id)| *entry_provider == first_provider && entry_id.starts_with(&base))
                .map(|(_, entry_id)| *entry_id)
                .collect();
            return Some(json!({
                "kind": "variant",
                "firstIndex": first_index,
                "variantIds": variant_ids
            }));
        }
        return Some(json!({ "kind": "notListed" }));
    }
    if let Some(wanted) = provider.as_deref() {
        let chosen = default_id
            .as_deref()
            .and_then(|id| models.iter().position(|(p, entry_id)| *p == wanted && *entry_id == id))
            .or_else(|| models.iter().position(|(p, _)| *p == wanted));
        return Some(match chosen {
            Some(index) => json!({ "kind": "chosen", "index": index }),
            None => json!({ "kind": "none" }),
        });
    }
    Some(json!({ "kind": "none" }))
}

fn choice_map(value: &Value, default_account: &str) -> Option<Map<String, Value>> {
    let record = value.as_object()?;
    let provider = record.get("provider")?.as_str()?;
    let model = record.get("model")?.as_str()?;
    let account = text_field(record, "providerAccountId")?.unwrap_or_else(|| default_account.to_string());
    let mut out = Map::new();
    out.insert("provider".to_string(), Value::String(provider.to_string()));
    out.insert("model".to_string(), Value::String(model.to_string()));
    out.insert("providerAccountId".to_string(), Value::String(account));
    Some(out)
}

fn run_account_setup(record: &Map<String, Value>) -> Option<Value> {
    let default_account = record.get("defaultAccountId")?.as_str()?;
    let account = text_field(record, "providerAccountId")?.unwrap_or_else(|| default_account.to_string());
    let backup_models = match record.get("backup") {
        Some(Value::Null) | None => Value::Null,
        Some(value) => {
            let backup = value.as_object()?;
            let automatic = backup.get("automatic")?.as_bool()?;
            let order = backup.get("order")?.as_array()?;
            let mut mapped_order = Vec::with_capacity(order.len());
            for entry in order {
                let mut mapped = choice_map(entry, default_account)?;
                if let Some(effort) = text_field(entry.as_object()?, "reasoningEffort")? {
                    mapped.insert("reasoningEffort".to_string(), Value::String(effort));
                }
                mapped_order.push(Value::Object(mapped));
            }
            json!({ "automatic": automatic, "order": mapped_order })
        }
    };
    let usage_return = match record.get("usage") {
        Some(Value::Null) | None => Value::Null,
        Some(value) => {
            let mut mapped = choice_map(value, default_account)?;
            let usage_record = value.as_object()?;
            let effort = usage_record.get("reasoningEffort")?.as_str()?;
            mapped.insert("reasoningEffort".to_string(), Value::String(effort.to_string()));
            if text_field(usage_record, "cause")?.as_deref() == Some("provider-error") {
                mapped.insert("cause".to_string(), Value::String("provider-error".to_string()));
            }
            Value::Object(mapped)
        }
    };
    Some(json!({
        "providerAccountId": account,
        "backupModels": backup_models,
        "usageLimitReturn": usage_return
    }))
}

fn handle(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    match record.get("op")?.as_str()? {
        "providerCanRun" => run_provider_can_run(record),
        "agentReasoningEffort" => run_agent_reasoning_effort(record),
        "reasoningEffortKind" => run_reasoning_effort_kind(record),
        "modelList" => run_model_list(record),
        "requestedToolModel" => run_requested_tool_model(record),
        "accountSetup" => run_account_setup(record),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_model_tools_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_provider_can_run_and_reasoning_efforts() {
        assert_eq!(
            handle(&json!({
                "op": "providerCanRun",
                "provider": "codex",
                "statuses": [{ "id": "codex", "off": false, "state": "available" }]
            }))
            .unwrap(),
            json!({ "value": true })
        );
        assert_eq!(
            handle(&json!({
                "op": "reasoningEffortKind",
                "effort": "high",
                "supported": ["low", "medium"],
                "configurable": false
            }))
            .unwrap(),
            json!({ "kind": "notConfigurable" })
        );
    }

    #[test]
    fn selects_requested_model_or_variant_list() {
        let chosen = handle(&json!({
            "op": "requestedToolModel",
            "provider": "codex",
            "model": "gpt-5",
            "escaped": "gpt-5",
            "defaultId": "gpt-5",
            "models": [{ "provider": "codex", "id": "gpt-5[1m]" }],
            "encoded": [false]
        }))
        .unwrap();
        assert_eq!(chosen, json!({ "kind": "variant", "firstIndex": 0, "variantIds": ["gpt-5[1m]"] }));
    }

    #[test]
    fn formats_model_list_and_account_setup() {
        let list = handle(&json!({
            "op": "modelList",
            "models": [{ "provider": "codex", "id": "m1" }, { "provider": "codex", "id": "m2" }],
            "providers": ["codex"],
            "defaults": [{ "provider": "codex", "id": "m2" }],
            "selected": null
        }))
        .unwrap();
        assert_eq!(list["text"], "codex: m1, m2");

        let setup = handle(&json!({
            "op": "accountSetup",
            "providerAccountId": null,
            "defaultAccountId": "default",
            "backup": {
                "automatic": true,
                "order": [{ "provider": "codex", "model": "m1", "providerAccountId": null, "reasoningEffort": "high" }]
            },
            "usage": null
        }))
        .unwrap();
        assert_eq!(setup["providerAccountId"], "default");
        assert_eq!(setup["backupModels"]["order"][0]["providerAccountId"], "default");
    }
}
