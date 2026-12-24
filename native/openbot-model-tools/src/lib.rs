use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn bool_field(record: &Map<String, Value>, name: &str) -> Result<bool, String> {
    match record.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err("invalidRequest".to_string()),
    }
}
fn text_field(record: &Map<String, Value>, name: &str) -> Result<Option<String>, String> {
    match record.get(name) {
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(Value::Null) | None => Ok(None),
        Some(_) => Err("invalidRequest".to_string()),
    }
}
fn required_text(record: &Map<String, Value>, name: &str) -> Result<String, String> {
    text_field(record, name)?.ok_or_else(|| "invalidRequest".to_string())
}
fn can_run(provider: &str, statuses: &[Value]) -> Result<bool, String> {
    let mut found: Option<(bool, String)> = None;
    for entry in statuses {
        let row = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let id = required_text(row, "id")?;
        let off = bool_field(row, "off")?;
        let state = required_text(row, "state")?;
        if found.is_none() && id == provider {
            found = Some((off, state));
        }
    }
    match found {
        None => Ok(true),
        Some(_) if provider == "acp" => Ok(true),
        Some((off, state)) => Ok(!off && matches!(state.as_str(), "available" | "checking" | "not-started")),
    }
}
fn not_ready_kind(row: Option<&Value>) -> Result<&'static str, String> {
    let Some(value) = row else {
        return Ok("notConnected");
    };
    if value.is_null() {
        return Ok("notConnected");
    }
    let record = value.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if bool_field(record, "off")? {
        return Ok("off");
    }
    let state = text_field(record, "state")?;
    let message = text_field(record, "message")?;
    if state.as_deref() == Some("error") && message.as_deref().is_some_and(|text| !text.is_empty()) {
        return Ok("failed");
    }
    Ok(match state.as_deref() {
        Some("sign-in-required") => "signInRequired",
        Some("not-installed") => "notInstalled",
        Some("outdated") => "outdated",
        _ => "notConnected",
    })
}
fn nullable_bool(record: &Map<String, Value>, name: &str) -> Result<Option<bool>, String> {
    match record.get(name) {
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(Value::Null) | None => Ok(None),
        Some(_) => Err("invalidRequest".to_string()),

    }
}
fn reasoning_include(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let provider = required_text(record, "provider")?;
    let model = required_text(record, "model")?;
    let models = match record.get("models") {
        Some(Value::Array(values)) => values,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut include = true;
    for entry in models {
        let candidate = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let candidate_provider = required_text(candidate, "provider")?;
        let candidate_id = required_text(candidate, "id")?;
        let configurable = nullable_bool(candidate, "configurable")?;
        if candidate_provider == provider && candidate_id == model {
            include = configurable != Some(false);
            break;
        }
    }
    let mut out = Map::new();
    out.insert("include".to_string(), Value::Bool(include));
    Ok(Value::Object(out))
}
fn reasoning_kind(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let effort = required_text(record, "effort")?;
    let supported = match record.get("supported") {
        Some(Value::Array(values)) => values,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut listed = false;
    for entry in supported {
        match entry {
            Value::String(text) => listed = listed || *text == effort,
            _ => return Err("invalidRequest".to_string()),
        }
    }
    let configurable = nullable_bool(record, "configurable")?;
    let kind = if listed {
        "ok"
    } else if configurable == Some(false) {
        "notConfigurable"
    } else {
        "unsupported"
    };
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    Ok(Value::Object(out))
}


fn model_list(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let raw_models = match record.get("models") {
        Some(Value::Array(values)) => values,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut models: Vec<(String, String)> = Vec::with_capacity(raw_models.len());
    for entry in raw_models {
        let candidate = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        models.push((required_text(candidate, "provider")?, required_text(candidate, "id")?));
    }
    let providers = match record.get("providers") {
        Some(Value::Array(values)) => values,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut provider_names: Vec<String> = Vec::with_capacity(providers.len());
    for entry in providers {
        match entry {
            Value::String(text) => provider_names.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    let raw_defaults = match record.get("defaults") {
        Some(Value::Array(values)) => values,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut defaults: Vec<(String, String)> = Vec::with_capacity(raw_defaults.len());
    for entry in raw_defaults {
        let candidate = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        defaults.push((required_text(candidate, "provider")?, required_text(candidate, "id")?));
    }
    let selected = match record.get("selected") {
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Null) | None => None,
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let ids_for = |provider: &str, models: &[(String, String)], defaults: &[(String, String)]| -> String {
        let own: Vec<&(String, String)> = models.iter().filter(|(entry_provider, _)| entry_provider == provider).collect();
        let default_id = defaults.iter().find(|(entry_provider, _)| entry_provider == provider).map(|(_, id)| id.clone());
        let fallback_id = default_id
            .as_ref()
            .and_then(|id| own.iter().find(|(_, entry_id)| entry_id == id).map(|(_, entry_id)| entry_id.clone()))
            .or_else(|| own.first().map(|(_, entry_id)| entry_id.clone()));
        let pinned_count = fallback_id
            .as_ref()
            .map(|pinned| own.iter().filter(|(_, entry_id)| entry_id == pinned).count())
            .unwrap_or(0);
        let mut room: i64 = 8 - pinned_count as i64;
        let mut listed: Vec<String> = Vec::new();
        for (_, entry_id) in &own {
            if fallback_id.as_ref() == Some(entry_id) {
                listed.push(entry_id.clone());
                continue;
            }
            room -= 1;
            if room >= 0 {
                listed.push(entry_id.clone());
            }
        }
        if listed.len() < own.len() {
            listed.push("\u{2026}".to_string());
        }
        listed.join(", ")
    };
    let text = match &selected {
        Some(provider) => ids_for(provider, &models, &defaults),
        None => provider_names

            .iter()
            .filter(|provider| models.iter().any(|(entry_provider, _)| entry_provider == *provider))
            .map(|provider| format!("{provider}: {}", ids_for(provider, &models, &defaults)))
            .collect::<Vec<String>>()
            .join("; "),
    };
    let mut out = Map::new();
    out.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(out))
}

fn requested_tool_model(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let provider = text_field(record, "provider")?;
    let model = text_field(record, "model")?;
    let escaped = required_text(record, "escaped")?;
    let default_id = text_field(record, "defaultId")?;
    let raw_models = match record.get("models") {

        Some(Value::Array(values)) => values,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut models: Vec<(String, String)> = Vec::with_capacity(raw_models.len());
    for entry in raw_models {
        let candidate = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        models.push((required_text(candidate, "provider")?, required_text(candidate, "id")?));
    }
    let raw_encoded = match record.get("encoded") {
        Some(Value::Array(values)) => values,
        _ => return Err("invalidRequest".to_string()),
    };
    if raw_encoded.len() != models.len() {
        return Err("invalidRequest".to_string());
    }
    let mut encoded: Vec<bool> = Vec::with_capacity(raw_encoded.len());
    for entry in raw_encoded {
        match entry {

            Value::Bool(value) => encoded.push(*value),
            _ => return Err("invalidRequest".to_string()),
        }
    }

    let result = |kind: &str, extra: &[(&str, Value)]| {
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String(kind.to_string()));
        for (name, value) in extra {
            out.insert(name.to_string(), value.clone());
        }
        Ok(Value::Object(out))
    };

    if let Some(wanted) = &provider
        && !models.iter().any(|(entry_provider, _)| entry_provider == wanted) {
        return result("noModels", &[]);

    }
    let own = |index: usize, models: &[(String, String)]| -> bool {
        provider.as_ref().is_none_or(|wanted| models[index].0 == *wanted)
    };
    if let Some(wanted_model) = &model {
        let chosen = (0..models.len()).find(|index| models[*index].1 == *wanted_model && own(*index, &models))
            .or_else(|| (0..models.len()).find(|index| encoded[*index] && own(*index, &models)))
            .or_else(|| (0..models.len()).find(|index| models[*index].1 == escaped && own(*index, &models)));
        if let Some(index) = chosen {
            return result("chosen", &[("index", Value::Number(index.into()))]);
        }
        if models.is_empty() {
            return result("unavailable", &[]);
        }
        let base = match wanted_model.find('[') {
            Some(at) => format!("{}[", &wanted_model[..at]),
            None => format!("{wanted_model}["),
        };

        let first = (0..models.len()).find(|index| models[*index].1.starts_with(&base) && own(*index, &models));
        return match first {
            Some(first_index) => {
                let first_provider = models[first_index].0.clone();
                let variant_ids: Vec<Value> = models
                    .iter()
                    .filter(|(entry_provider, entry_id)| entry_provider == &first_provider && entry_id.starts_with(&base))
                    .map(|(_, entry_id)| Value::String(entry_id.clone()))
                    .collect();
                result(
                    "variant",
                    &[
                        ("firstIndex", Value::Number(first_index.into())),
                        ("variantIds", Value::Array(variant_ids)),
                    ],
                )
            }
            None => result("notListed", &[]),

        };
    }
    if let Some(wanted) = &provider {
        let chosen = default_id
            .as_ref()
            .and_then(|id| models.iter().position(|(entry_provider, entry_id)| entry_provider == wanted && entry_id == id))
            .or_else(|| models.iter().position(|(entry_provider, _)| entry_provider == wanted));
        return match chosen {
            Some(index) => result("chosen", &[("index", Value::Number(index.into()))]),
            None => result("none", &[]),
        };
    }
    result("none", &[])
}

fn choice_map(value: &Value, default_account: &str) -> Result<Map<String, Value>, String> {
    let record = value.as_object().ok_or_else(|| "invalidRequest".to_string())?;

    let provider = required_text(record, "provider")?;
    let model = required_text(record, "model")?;
    let account = text_field(record, "providerAccountId")?.unwrap_or_else(|| default_account.to_string());
    let mut out = Map::new();
    out.insert("provider".to_string(), Value::String(provider));
    out.insert("model".to_string(), Value::String(model));
    out.insert("providerAccountId".to_string(), Value::String(account));
    Ok(out)
}

fn account_setup(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let default_account = required_text(record, "defaultAccountId")?;
    let account = text_field(record, "providerAccountId")?.unwrap_or_else(|| default_account.clone());

    let backup_models = match record.get("backup") {
        Some(Value::Null) | None => Value::Null,
        Some(value) => {

            let backup = value.as_object().ok_or_else(|| "invalidRequest".to_string())?;
            let automatic = bool_field(backup, "automatic")?;
            let order = match backup.get("order") {
                Some(Value::Array(values)) => values,
                _ => return Err("invalidRequest".to_string()),
            };
            let mut mapped_order = Vec::with_capacity(order.len());
            for entry in order {
                let mut mapped = choice_map(entry, &default_account)?;
                let entry_record = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
                if let Some(effort) = text_field(entry_record, "reasoningEffort")? {
                    mapped.insert("reasoningEffort".to_string(), Value::String(effort));
                }
                mapped_order.push(Value::Object(mapped));
            }
            let mut out = Map::new();
            out.insert("automatic".to_string(), Value::Bool(automatic));

            out.insert("order".to_string(), Value::Array(mapped_order));
            Value::Object(out)
        }
    };

    let usage_return = match record.get("usage") {
        Some(Value::Null) | None => Value::Null,
        Some(value) => {
            let mut mapped = choice_map(value, &default_account)?;
            let usage_record = value.as_object().ok_or_else(|| "invalidRequest".to_string())?;
            let effort = required_text(usage_record, "reasoningEffort")?;
            mapped.insert("reasoningEffort".to_string(), Value::String(effort));
            if text_field(usage_record, "cause")?.as_deref() == Some("provider-error") {
                mapped.insert("cause".to_string(), Value::String("provider-error".to_string()));
            }
            Value::Object(mapped)
        }
    };


    let mut out = Map::new();
    out.insert("providerAccountId".to_string(), Value::String(account));
    out.insert("backupModels".to_string(), backup_models);
    out.insert("usageLimitReturn".to_string(), usage_return);
    Ok(Value::Object(out))
}

fn model_record_of(model: &Value) -> Option<&Map<String, Value>> {
    model.as_object()
}

fn lm_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn lm_opt_text(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(|text| text.to_string())

}

fn lm_matches(model: &Map<String, Value>, words: &[String]) -> bool {
    let text = format!("{} {}", lm_text(model, "id"), lm_text(model, "name")).to_lowercase();
    words.iter().all(|word| text.contains(word.as_str()))
}

fn lm_tool_model(model: &Value) -> Value {
    let Some(record) = model.as_object() else {
        return Value::Null;
    };
    let mut out = serde_json::json!({
        "id": lm_text(record, "id"),
        "name": lm_text(record, "name"),
    });
    if record.get("reasoningEffortConfigurable").and_then(Value::as_bool) != Some(false)
        && let Some(map) = out.as_object_mut()
    {
        map.insert(
            "defaultReasoningEffort".to_string(),
            record.get("defaultReasoningEffort").cloned().unwrap_or(Value::Null),
        );
        map.insert(
            "supportedReasoningEfforts".to_string(),
            record.get("supportedReasoningEfforts").cloned().unwrap_or(Value::Null),
        );
    }
    out
}

fn lm_can_run(provider: &str, statuses: &[Value]) -> bool {
    let row = statuses
        .iter()
        .filter_map(|entry| entry.as_object())
        .find(|candidate| lm_text(candidate, "id") == provider);

    let Some(row) = row else {
        return true;
    };
    if provider == "acp" {
        return true;
    }
    let off = row.get("off").and_then(Value::as_bool) == Some(true);
    let state = lm_text(row, "state");
    !off && matches!(state.as_str(), "available" | "checking" | "not-started")
}

fn lm_turned_off_models(
    provider: &str,
    off: &[Value],
    short_list: usize,
    label: &str,
    fix_in: &str,
) -> Value {

    let listed: Vec<Value> = off
        .iter()
        .take(short_list)
        .map(|model| model.get("id").cloned().unwrap_or(Value::Null))
        .collect();
    let mut out = serde_json::json!({
        "models": listed,
        "reason": format!(
            "These models are turned off, so the model picker does not show them. An admin turns them on in {fix_in} > {label} > Models."
        ),
    });
    if off.len() > short_list
        && let Some(record) = out.as_object_mut()
    {
        record.insert("omittedModels".to_string(), Value::from(off.len() - short_list));
    }
    let _ = provider;

    out
}

fn list_models_op(request: &Value) -> Result<Value, String> {
    let models = request.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let turned_flags: Vec<bool> = request
        .get("turnedOffFlags")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| item.as_bool() == Some(true)).collect())
        .unwrap_or_default();
    let is_turned_off = |index: usize| turned_flags.get(index).copied().unwrap_or(false);
    let statuses = request.get("statuses").and_then(Value::as_array).cloned().unwrap_or_default();
    let words: Vec<String> = request
        .get("words")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();

    let request_provider = request.get("requestProvider").and_then(Value::as_str).unwrap_or("").to_string();
    let preferred = request.get("preferredProvider").and_then(Value::as_str).unwrap_or("").to_string();
    let short_list = request.get("shortListLength").and_then(Value::as_i64).unwrap_or(8) as usize;
    let query_limit = request.get("queryLimit").and_then(Value::as_i64).unwrap_or(20);
    let fix_in = request.get("fixIn").and_then(Value::as_str).unwrap_or("").to_string();
    let openrouter_reason = request.get("openrouterNoMatchReason").and_then(Value::as_str).unwrap_or("").to_string();
    let custom_settings = request.get("customSettings").and_then(Value::as_str).unwrap_or("").to_string();
    let pairs_of = |key: &str| -> Vec<(String, String)> {
        request
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|entry| {
                        let pair = entry.as_array()?;
                        Some((

                            pair.first()?.as_str()?.to_string(),
                            pair.get(1)?.as_str()?.to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let defaults = pairs_of("defaults");
    let labels = pairs_of("labels");
    let label_of = |provider: &str| -> String {
        labels
            .iter()
            .find(|(known, _)| known == provider)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| provider.to_string())
    };
    let providers_list: Vec<String> = request

        .get("providersList")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let in_use = request.get("inUse").and_then(Value::as_array).cloned().unwrap_or_default();
    let model_record = model_record_of;
    let matches = |model: &Value| -> bool {
        model_record(model).is_some_and(|record| lm_matches(record, &words))
    };
    let mut result_room = query_limit;
    let mut providers_out: Vec<Value> = Vec::new();
    for provider in &providers_list {
        if !request_provider.is_empty() && request_provider != *provider {
            continue;
        }
        let default_id = defaults
            .iter()
            .find(|(known, _)| known == provider)

            .map(|(_, value)| value.clone())
            .unwrap_or_default();
        let fallback_index = models.iter().position(|model| {
            model_record(model).is_some_and(|record| {
                lm_text(record, "provider") == *provider && lm_text(record, "id") == default_id
            })
        });
        let fallback_index = fallback_index.or_else(|| {
            models
                .iter()
                .position(|model| model_record(model).is_some_and(|record| lm_text(record, "provider") == *provider))
        });
        let Some(fallback_index) = fallback_index else {
            continue;
        };
        if !lm_can_run(provider, &statuses) {
            continue;

        }
        let in_use_ids: Vec<String> = in_use
            .iter()
            .filter_map(|choice| choice.as_object())
            .filter(|choice| lm_text(choice, "provider") == *provider)
            .map(|choice| lm_text(choice, "model"))
            .collect();
        let own_indexes: Vec<usize> = models
            .iter()
            .enumerate()
            .filter(|(index, model)| {
                model_record(model).is_some_and(|record| lm_text(record, "provider") == *provider)
                    && !is_turned_off(*index)
            })
            .map(|(index, _)| index)
            .collect();
        let candidate_indexes: Vec<usize> = if words.is_empty() {
            own_indexes.clone()

        } else {
            own_indexes
                .iter()
                .copied()
                .filter(|index| matches(&models[*index]))
                .collect()
        };
        let listed_indexes: Vec<usize> = if !words.is_empty() {
            let take = result_room.max(0) as usize;
            let listed = candidate_indexes.iter().take(take).copied().collect::<Vec<usize>>();
            result_room -= listed.len() as i64;
            listed
        } else {
            let fallback_id = model_record(&models[fallback_index])
                .map(|record| lm_text(record, "id"))
                .unwrap_or_default();
            let mut pinned: Vec<String> = vec![fallback_id];
            pinned.extend(in_use_ids.iter().cloned());

            let pinned_count = own_indexes
                .iter()
                .filter(|index| {
                    let id = model_record(&models[**index]).map(|record| lm_text(record, "id")).unwrap_or_default();
                    pinned.iter().any(|known| known == &id)
                })
                .count() as i64;
            let mut room = short_list as i64 - pinned_count;
            own_indexes
                .iter()
                .copied()
                .filter(|index| {
                    let id = model_record(&models[*index]).map(|record| lm_text(record, "id")).unwrap_or_default();
                    if pinned.iter().any(|known| known == &id) {
                        return true;
                    }
                    room -= 1;

                    room >= 0
                })
                .collect()
        };
        let omitted = candidate_indexes.len() as i64 - listed_indexes.len() as i64;
        let off_models: Vec<Value> = models
            .iter()
            .enumerate()
            .filter(|(index, model)| {
                model_record(model).is_some_and(|record| lm_text(record, "provider") == *provider)
                    && is_turned_off(*index)
                    && (words.is_empty() || matches(model))
            })
            .map(|(_, model)| model.clone())
            .collect();
        let mut entry = serde_json::json!({
            "provider": provider,
            "defaultModel": model_record(&models[fallback_index]).map(|record| Value::String(lm_text(record, "id"))).unwrap_or(Value::Null),

            "models": listed_indexes.iter().map(|index| lm_tool_model(&models[*index])).collect::<Vec<Value>>(),
        });
        if omitted > 0
            && let Some(record) = entry.as_object_mut()
        {
            record.insert("omittedModels".to_string(), Value::from(omitted));
        }
        if !off_models.is_empty()
            && let Some(record) = entry.as_object_mut()
        {
            record.insert(
                "turnedOffModels".to_string(),
                lm_turned_off_models(provider, &off_models, short_list, &label_of(provider), &fix_in),
            );
        }
        if provider == "openrouter" && !words.is_empty() && candidate_indexes.is_empty()
            && let Some(record) = entry.as_object_mut()
        {
            record.insert("noMatchReason".to_string(), Value::String(openrouter_reason.clone()));
        }
        let accounts_entry = request
            .get("accountsByProvider")
            .and_then(Value::as_array)
            .and_then(|items| {
                items.iter().find(|entry| {
                    entry
                        .as_array()
                        .is_some_and(|pair| pair.first().and_then(Value::as_str) == Some(provider.as_str()))
                })
            })
            .and_then(|entry| entry.as_array())
            .and_then(|pair| pair.get(1))
            .and_then(Value::as_array)
            .cloned();
        if let Some(rows) = accounts_entry {

            let mapped_rows: Vec<Value> = rows
                .iter()
                .filter_map(|row| row.as_object())
                .map(|row| {
                    let extra: Vec<Value> = row
                        .get("models")
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter(|model| words.is_empty() || matches(model))
                                .map(lm_tool_model)
                                .collect()
                        })
                        .unwrap_or_default();
                    let mut mapped = serde_json::json!({
                        "id": row.get("id").cloned().unwrap_or(Value::Null),
                        "label": row.get("label").cloned().unwrap_or(Value::Null),

                        "state": row.get("state").cloned().unwrap_or(Value::Null),
                    });
                    if row.get("usesApiKey").and_then(Value::as_bool) == Some(true)
                        && let Some(record) = mapped.as_object_mut()
                    {
                        record.insert("usesApiKey".to_string(), Value::Bool(true));
                    }
                    if !extra.is_empty()
                        && let Some(record) = mapped.as_object_mut()
                    {
                        record.insert("models".to_string(), Value::Array(extra));
                    }
                    mapped
                })
                .collect();
            if let Some(record) = entry.as_object_mut() {
                record.insert("accounts".to_string(), Value::Array(mapped_rows));

            }
        }
        providers_out.push(entry);
    }
    let needs_user_states: Vec<String> = request
        .get("needsUserStates")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let mut unavailable: Vec<Value> = Vec::new();
    for row in &statuses {
        let Some(record) = row.as_object() else {
            continue;
        };
        let row_id = lm_text(record, "id");
        let off = record.get("off").and_then(Value::as_bool) == Some(true);
        let state = lm_text(record, "state");
        let included = if request_provider.is_empty() {

            !off && needs_user_states.iter().any(|known| known == &state)
        } else {
            row_id == request_provider
        };
        if !included {
            continue;
        }
        if providers_out
            .iter()
            .any(|entry| entry.get("provider").and_then(Value::as_str) == Some(row_id.as_str()))
        {
            continue;
        }
        let message_text = lm_opt_text(record, "message").filter(|text| !text.is_empty());
        let last_error = lm_opt_text(record, "lastError").filter(|text| !text.is_empty());
        let available = !off && state == "available";
        let ready = available && message_text.is_none() && last_error.is_none();
        let message = if ready {

            if row_id == "muse" {
                Some("Muse is signed in, but Muse sent no models for this account. Muse may not be available in the country where this agent runs, or this account may have no access to Muse models. The provider settings cannot fix this. Choose a model from another provider.".to_string())
            } else {
                Some(format!(
                    "{} is ready, but it lists no models now. Choose a model from another provider.",
                    label_of(&row_id)
                ))
            }
        } else {
            message_text.clone().or_else(|| if available { last_error.clone() } else { None })
        };
        let mut entry = serde_json::json!({ "provider": row_id, "state": state });
        if let Some(record) = entry.as_object_mut() {
            if off {
                record.insert("off".to_string(), Value::Bool(true));
            }
            if let Some(text) = &message {

                record.insert("message".to_string(), Value::String(text.clone()));
            }
            if !(ready && row_id == "muse") {
                record.insert("fixIn".to_string(), Value::String(fix_in.clone()));
            }
        }
        unavailable.push(entry);
    }
    let endpoints_in = request.get("customEndpoints").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut endpoints_out: Vec<Value> = Vec::new();
    for endpoint in &endpoints_in {
        let Some(record) = endpoint.as_object() else {
            continue;
        };
        let endpoint_id = lm_text(record, "id");
        let endpoint_provider = lm_text(record, "provider");
        let runner = label_of(&endpoint_provider);
        let can_run = lm_can_run(&endpoint_provider, &statuses);

        let all: Vec<Value> = if can_run {
            models
                .iter()
                .filter(|model| {
                    model_record(model).is_some_and(|found| {
                        lm_text(found, "provider") == endpoint_provider
                            && lm_text(found, "id").starts_with(&format!("{endpoint_id}/"))
                    })
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let own: Vec<Value> = all
            .iter()
            .filter(|model| {

                let index = models.iter().position(|candidate| candidate == *model).unwrap_or(usize::MAX);
                !is_turned_off(index)
            })
            .cloned()
            .collect();
        let off: Vec<Value> = all
            .iter()
            .filter(|model| {
                let index = models.iter().position(|candidate| candidate == *model).unwrap_or(usize::MAX);
                is_turned_off(index) && (words.is_empty() || matches(model))
            })
            .cloned()
            .collect();
        let matching: Vec<Value> = if words.is_empty() {
            own.clone()
        } else {
            own.iter().filter(|model| matches(model)).cloned().collect()
        };

        let listed: Vec<Value> = matching
            .iter()
            .take(short_list)
            .map(|model| model.get("id").cloned().unwrap_or(Value::Null))
            .collect();
        let loading = record.get("loading").and_then(Value::as_bool) == Some(true);
        let message: Option<String> = if !can_run {
            Some(format!("{runner} runs this endpoint and cannot run now. The user fixes it in {fix_in}."))
        } else if loading {
            Some(format!("{runner} reads the last change of this endpoint after its current task stops."))
        } else if all.is_empty() {
            Some(format!(
                "{runner} lists no model of this endpoint. The user checks it in {custom_settings}."
            ))
        } else {
            None
        };
        if listed.is_empty() && message.is_none() && off.is_empty() {

            continue;
        }
        let mut entry = serde_json::json!({
            "id": endpoint_id,
            "name": lm_text(record, "name"),
            "provider": endpoint_provider,
            "models": listed,
        });
        if matching.len() > short_list
            && let Some(found) = entry.as_object_mut()
        {
            found.insert("omittedModels".to_string(), Value::from(matching.len() - short_list));
        }
        if !off.is_empty()
            && let Some(found) = entry.as_object_mut()
        {
            found.insert(
                "turnedOffModels".to_string(),
                lm_turned_off_models(&endpoint_provider, &off, short_list, &runner, &fix_in),
            );
        }
        if let Some(text) = &message
            && let Some(found) = entry.as_object_mut()
        {
            found.insert("message".to_string(), Value::String(text.clone()));
        }
        endpoints_out.push(entry);
    }
    let mut result = serde_json::json!({
        "preferredProvider": preferred,
        "providers": providers_out,
    });
    if !unavailable.is_empty()
        && let Some(record) = result.as_object_mut()
    {
        record.insert("unavailableProviders".to_string(), Value::Array(unavailable));
    }
    if !endpoints_out.is_empty()
        && let Some(record) = result.as_object_mut()
    {
        record.insert(
            "customProviders".to_string(),
            serde_json::json!({ "settings": custom_settings, "endpoints": endpoints_out }),
        );
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(result.to_string()));
    Ok(Value::Object(out))
}

fn rb_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}


fn rb_same_choice(left: &Map<String, Value>, right: &Map<String, Value>, default_account: &str) -> bool {
    let account_of = |record: &Map<String, Value>| -> String {
        record
            .get("providerAccountId")
            .and_then(Value::as_str)
            .unwrap_or(default_account)
            .to_string()
    };
    rb_text(left, "provider") == rb_text(right, "provider")
        && rb_text(left, "model") == rb_text(right, "model")
        && account_of(left) == account_of(right)
}

fn requested_backup_op(request: &Value) -> Result<Value, String> {
    let default_account = request
        .get("defaultAccountId")

        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let automatic = request.get("automatic").and_then(Value::as_bool) == Some(true);
    let own = request.get("own").and_then(Value::as_object).cloned().unwrap_or_default();
    let entries = request.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut order: Vec<Map<String, Value>> = Vec::new();
    let add_choice = |order: &mut Vec<Map<String, Value>>, choice: Map<String, Value>| {
        let duplicate = rb_same_choice(&own, &choice, &default_account)
            || order.iter().any(|known| rb_same_choice(known, &choice, &default_account));
        if !duplicate {
            order.push(choice);
        }
    };
    let finish = |descriptor: Value| -> Result<Value, String> {
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String(descriptor.to_string()));
        Ok(Value::Object(out))

    };
    for entry_value in &entries {
        let Some(entry) = entry_value.as_object() else {
            continue;
        };
        let provider = rb_text(entry, "provider");
        let model = rb_text(entry, "model");
        let account_missing = entry.get("accountMissing").and_then(Value::as_bool) == Some(true);
        if account_missing {
            match entry.get("kept").and_then(Value::as_object) {
                Some(kept) => {
                    add_choice(&mut order, kept.clone());
                    continue;
                }
                None => {
                    let label = entry.get("providerLabel").and_then(Value::as_str).unwrap_or("");
                    return finish(serde_json::json!({ "error": label }));

                }
            }
        }
        let account_id = rb_text(entry, "accountId");
        let mut choice = serde_json::json!({
            "provider": provider,
            "model": entry.get("listedModelId").and_then(Value::as_str).map(|text| text.to_string()).unwrap_or(model),
        })
        .as_object()
        .cloned()
        .unwrap_or_default();
        if account_id != default_account {
            choice.insert("providerAccountId".to_string(), Value::String(account_id));
        }
        if let Some(effort) = entry.get("reasoningEffort").and_then(Value::as_str) {
            choice.insert("reasoningEffort".to_string(), Value::String(effort.to_string()));
        }
        add_choice(&mut order, choice);

    }
    let result = if automatic || !order.is_empty() {
        serde_json::json!({
            "automatic": automatic,
            "order": order.iter().map(|choice| Value::Object(choice.clone())).collect::<Vec<Value>>(),
        })
    } else {
        Value::Null
    };
    finish(serde_json::json!({ "result": result }))
}

fn custom_endpoints_op(request: &Value) -> Result<Value, String> {
    let endpoints = request.get("endpoints").and_then(Value::as_array).cloned().unwrap_or_default();
    let models = request.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let turned_flags: Vec<bool> = request
        .get("turnedOffFlags")
        .and_then(Value::as_array)

        .map(|items| items.iter().map(|item| item.as_bool() == Some(true)).collect())
        .unwrap_or_default();
    let is_turned_off = |index: usize| turned_flags.get(index).copied().unwrap_or(false);
    let statuses = request.get("statuses").and_then(Value::as_array).cloned().unwrap_or_default();
    let words: Vec<String> = request
        .get("words")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let short_list = request.get("shortListLength").and_then(Value::as_i64).unwrap_or(8).max(0) as usize;
    let fix_in = request.get("fixIn").and_then(Value::as_str).unwrap_or("").to_string();
    let custom_settings = request.get("customSettings").and_then(Value::as_str).unwrap_or("").to_string();
    let labels: Vec<(String, String)> = request
        .get("labels")
        .and_then(Value::as_array)
        .map(|items| {
            items

                .iter()
                .filter_map(|entry| {
                    let pair = entry.as_array()?;
                    Some((pair.first()?.as_str()?.to_string(), pair.get(1)?.as_str()?.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let label_of = |provider: &str| -> String {
        labels
            .iter()
            .find(|(known, _)| known == provider)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| provider.to_string())
    };
    let matches = |model: &Value| -> bool {
        model.as_object().is_some_and(|record| lm_matches(record, &words))
    };

    let mut out_entries: Vec<Value> = Vec::new();
    for endpoint_value in &endpoints {
        let Some(endpoint) = endpoint_value.as_object() else {
            continue;
        };
        let endpoint_id = lm_text(endpoint, "id");
        let provider = lm_text(endpoint, "provider");
        let runner = label_of(&provider);
        let can_run = lm_can_run(&provider, &statuses);
        let all: Vec<Value> = if can_run {
            models
                .iter()
                .filter(|model| {
                    model.as_object().is_some_and(|record| {
                        lm_text(record, "provider") == provider
                            && lm_text(record, "id").starts_with(&format!("{endpoint_id}/"))
                    })
                })

                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let index_of = |model: &Value| models.iter().position(|candidate| candidate == model).unwrap_or(usize::MAX);
        let own: Vec<Value> = all
            .iter()
            .filter(|model| !is_turned_off(index_of(model)))
            .cloned()
            .collect();
        let off: Vec<Value> = all
            .iter()
            .filter(|model| is_turned_off(index_of(model)) && (words.is_empty() || matches(model)))
            .cloned()
            .collect();
        let matching: Vec<Value> = if words.is_empty() {

            own.clone()
        } else {
            own.iter().filter(|model| matches(model)).cloned().collect()
        };
        let listed: Vec<Value> = matching
            .iter()
            .take(short_list)
            .map(|model| model.get("id").cloned().unwrap_or(Value::Null))
            .collect();
        let loading = endpoint.get("loading").and_then(Value::as_bool) == Some(true);
        let message: Option<String> = if !can_run {
            Some(format!("{runner} runs this endpoint and cannot run now. The user fixes it in {fix_in}."))
        } else if loading {
            Some(format!("{runner} reads the last change of this endpoint after its current task stops."))
        } else if all.is_empty() {
            Some(format!(
                "{runner} lists no model of this endpoint. The user checks it in {custom_settings}."
            ))

        } else {
            None
        };
        if listed.is_empty() && message.is_none() && off.is_empty() {
            continue;
        }
        let mut entry = serde_json::json!({
            "id": lm_text(endpoint, "id"),
            "name": lm_text(endpoint, "name"),
            "provider": provider,
            "models": listed,
        });
        if matching.len() > short_list
            && let Some(record) = entry.as_object_mut()
        {
            record.insert("omittedModels".to_string(), Value::from(matching.len() - short_list));
        }

        if !off.is_empty()
            && let Some(record) = entry.as_object_mut()
        {
            record.insert(
                "turnedOffModels".to_string(),
                lm_turned_off_models(&provider, &off, short_list, &runner, &fix_in),
            );
        }
        if let Some(text) = &message
            && let Some(record) = entry.as_object_mut()
        {
            record.insert("message".to_string(), Value::String(text.clone()));
        }
        out_entries.push(entry);
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(Value::Array(out_entries).to_string()));
    Ok(Value::Object(out))

}

fn requested_runtime_op(request: &Value) -> Result<Value, String> {
    let finish = |descriptor: Value| -> Result<Value, String> {
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String(descriptor.to_string()));
        Ok(Value::Object(out))
    };
    let request_effort = request.get("requestEffort").and_then(Value::as_str).map(|text| text.to_string());
    if let Some(requested) = request.get("requested").and_then(Value::as_object) {
        let pending_provider = request.get("pendingProvider").and_then(Value::as_str).unwrap_or("");
        let next_effort = if request.get("pendingProvider").is_some_and(Value::is_string)
            && pending_provider == lm_text(requested, "provider")
        {
            request
                .get("pendingEffort")
                .and_then(Value::as_str)
                .unwrap_or("")

                .to_string()
        } else {
            request.get("targetEffort").and_then(Value::as_str).unwrap_or("").to_string()
        };
        let supported: Vec<String> = requested
            .get("supportedReasoningEfforts")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
            .unwrap_or_default();
        let kept = if supported.iter().any(|known| known == &next_effort) {
            next_effort
        } else {
            lm_text(requested, "defaultReasoningEffort")
        };
        return finish(serde_json::json!({
            "kind": "runtime",
            "provider": lm_text(requested, "provider"),

            "model": lm_text(requested, "id"),
            "reasoningEffort": request_effort.unwrap_or(kept),
        }));
    }
    let Some(effort) = request_effort else {
        return finish(serde_json::json!({ "kind": "empty" }));
    };
    if request.get("current").is_none() || request.get("current") == Some(&Value::Null) {
        return finish(serde_json::json!({ "kind": "error", "error": "modelNotListed" }));
    }
    let kind = request.get("currentEffortKind").and_then(Value::as_str).unwrap_or("");
    if kind == "ok" {
        return finish(serde_json::json!({ "kind": "effort", "reasoningEffort": effort }));
    }
    if kind == "notConfigurable" {
        return finish(serde_json::json!({ "kind": "error", "error": "notConfigurable" }));
    }
    finish(serde_json::json!({ "kind": "error", "error": "unsupported" }))

}

fn mt_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn mt_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn mt_flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key) == Some(&Value::Bool(true))
}

fn mt_op_provider_default(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let provider = mt_text(&record, "provider");
    let default_id = mt_text(&record, "defaultModelId");
    let models = record.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let matches = |entry: &Value, wanted_id: Option<&str>| -> bool {
        let Some(entry_record) = entry.as_object() else {
            return false;
        };
        mt_text(entry_record, "provider") == provider
            && wanted_id.is_none_or(|id| mt_text(entry_record, "id") == id)
    };
    let found = models
        .iter()
        .find(|entry| matches(entry, Some(default_id.as_str())))
        .or_else(|| models.iter().find(|entry| matches(entry, None)));
    match found {
        Some(model) => mt_string_result(model.to_string()),
        None => mt_string_result("null".to_string()),
    }
}

fn mt_op_tool_model(request: &Value) -> Result<Value, String> {
    let model = request.get("model").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert("id".to_string(), model.get("id").cloned().unwrap_or(Value::Null));
    out.insert("name".to_string(), model.get("name").cloned().unwrap_or(Value::Null));
    if model.get("reasoningEffortConfigurable") != Some(&Value::Bool(false)) {
        out.insert(
            "defaultReasoningEffort".to_string(),
            model.get("defaultReasoningEffort").cloned().unwrap_or(Value::Null),
        );
        out.insert(
            "supportedReasoningEfforts".to_string(),
            model.get("supportedReasoningEfforts").cloned().unwrap_or(Value::Null),
        );
    }
    mt_string_result(Value::Object(out).to_string())
}

fn mt_op_provider_not_ready_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let pick = |key: &str| -> String { mt_text(&record, key) };
    if let Some(kind) = record.get("kind").and_then(Value::as_str) {
        let text = match kind {
            "failed" => pick("failedText"),
            "signInRequired" => pick("signInText"),
            "notInstalled" => pick("notInstalledText"),
            "outdated" => pick("outdatedText"),
            _ => pick("notConnectedText"),
        };
        return mt_string_result(text);
    }
    if mt_flag(&record, "off") {
        return mt_string_result(pick("notConnectedText"));
    }
    let state = record.get("state").and_then(Value::as_str).unwrap_or("");
    let message = record.get("message").and_then(Value::as_str).unwrap_or("");
    if state == "error" && !message.is_empty() {
        return mt_string_result(pick("failedText"));
    }
    let text = match state {
        "sign-in-required" => pick("signInText"),
        "not-installed" => pick("notInstalledText"),
        "outdated" => pick("outdatedText"),
        _ => pick("notConnectedText"),
    };
    mt_string_result(text)
}

fn mt_op_provider_failed_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let key = if mt_flag(&record, "hasSourceKeys") {
        "failedText"
    } else {
        "failedCheckText"
    };
    mt_string_result(mt_text(&record, key))
}

fn mt_op_as_sentence(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = mt_text(&record, "text");
    if text.ends_with('.') || text.ends_with('!') || text.ends_with('?') {
        mt_string_result(text)
    } else {
        mt_string_result(format!("{}.", text))
    }
}

fn mt_op_empty_catalog_message(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if mt_text(&record, "provider") == "muse" {
        return mt_string_result(
            "Muse is signed in, but Muse sent no models for this account. Muse may not be available in the country where this agent runs, or this account may have no access to Muse models. The provider settings cannot fix this. Choose a model from another provider.".to_string(),
        );
    }
    mt_string_result(format!(
        "{} is ready, but it lists no models now. Choose a model from another provider.",
        mt_text(&record, "label")
    ))
}

fn mt_op_turned_off_models(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let off_ids: Vec<String> = match record.get("offIds") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(8);
    let listed: Vec<Value> = off_ids
        .iter()
        .take(limit.max(0) as usize)
        .map(|id| Value::String(id.clone()))
        .collect();
    let mut out = Map::new();
    out.insert("models".to_string(), Value::Array(listed));
    if (off_ids.len() as i64) > limit {
        out.insert("omittedModels".to_string(), Value::from(off_ids.len() as i64 - limit));
    }
    out.insert(
        "reason".to_string(),
        Value::String(format!(
            "These models are turned off, so the model picker does not show them. An admin turns them on in {} > {} > Models.",
            mt_text(&record, "fixIn"),
            mt_text(&record, "providerLabel")
        )),
    );
    mt_string_result(Value::Object(out).to_string())
}

fn mt_op_short_list(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let own = record.get("own").and_then(Value::as_array).cloned().unwrap_or_default();
    let pinned: Vec<String> = match record.get("pinnedIds") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(8);
    let pinned_count = own
        .iter()
        .filter(|entry| {
            entry
                .as_object()
                .and_then(|model| model.get("id"))
                .and_then(Value::as_str)
                .is_some_and(|id| pinned.contains(&id.to_string()))
        })
        .count() as i64;
    let mut room = limit - pinned_count;
    let kept: Vec<Value> = own
        .iter()
        .filter(|entry| {
            let id = entry.as_object().and_then(|model| model.get("id")).and_then(Value::as_str).unwrap_or("");
            if pinned.contains(&id.to_string()) {
                return true;
            }
            room -= 1;
            room >= 0
        })
        .cloned()
        .collect();
    mt_string_result(Value::Array(kept).to_string())
}

fn mt_op_matches_query(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = format!("{} {}", mt_text(&record, "id"), mt_text(&record, "name")).to_lowercase();
    let matched = match record.get("words") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .all(|word| text.contains(&word.to_lowercase())),
        _ => true,
    };
    mt_string_result(if matched { "true".to_string() } else { "false".to_string() })
}

fn mt_op_listed_account_id(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let provider = mt_text(&record, "provider");
    let account_id = mt_text(&record, "accountId");
    let api_key_account = mt_text(&record, "apiKeyAccountId");
    let default_account = mt_text(&record, "defaultAccountId");
    if provider != "claude" || account_id != api_key_account {
        return mt_string_result(account_id);
    }
    let rows = record.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    if rows.is_empty() && record.get("rows").is_none() {
        return mt_string_result(account_id);
    }
    if rows.iter().any(|entry| entry.as_object().and_then(|row| row.get("id")).and_then(Value::as_str) == Some(account_id.as_str())) {
        return mt_string_result(account_id);
    }
    let found = rows.iter().find(|entry| {
        entry.as_object().is_some_and(|row| {
            mt_text(row, "id") == default_account && row.get("usesApiKey") == Some(&Value::Bool(true))
        })
    });
    match found {
        Some(entry) => mt_string_result(
            entry
                .as_object()
                .map_or_else(|| account_id.clone(), |row| mt_text(row, "id")),
        ),
        None => mt_string_result(account_id),
    }
}

fn mt_op_own_provider_first(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let provider = mt_text(&record, "provider");
    let models = record.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for entry in &models {
        if entry.as_object().is_some_and(|model| mt_text(model, "provider") == provider) {
            out.push(entry.clone());
        }
    }
    for entry in &models {
        if !entry.as_object().is_some_and(|model| mt_text(model, "provider") == provider) {
            out.push(entry.clone());
        }
    }
    mt_string_result(Value::Array(out).to_string())
}

fn mt_op_model_variant(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let id = record.get("id").and_then(Value::as_str).unwrap_or("");
    let parts_set: Vec<String> = record
        .get("parts")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let mut kept: Vec<String> = id
        .to_lowercase()
        .split(['-', '_', '/'])
        .filter(|part| parts_set.iter().any(|known| known == part))
        .map(|part| part.to_string())
        .collect();
    kept.sort();
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(kept.join("-")));
    Ok(Value::Object(result))
}

fn mt_op_provider_without_models(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("rowPresent") && !flag("canRun") {
        if flag("off") {
            "off"
        } else if flag("hasMessage") {
            "notReady"
        } else {
            "notListed"
        }
    } else {
        "notListed"
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn mt_op_require_runnable_provider(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let can_run = record.get("canRun") == Some(&Value::Bool(true));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(!can_run));
    Ok(Value::Object(result))
}

fn mt_op_require_runnable_change(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let should_throw = flag("providerDefined")
        && flag("modelDefined")
        && !flag("sameProviderModel")
        && !flag("canRun");
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(should_throw));
    Ok(Value::Object(result))
}

const PROVIDERS: [(&str, &str); 18] = [
    ("codex", "gpt-6-luna"),
    ("claude", "claude-haiku-5-5"),
    ("grok", "grok-4.7"),
    ("opencode", ""),
    ("antigravity", ""),
    ("cursor", ""),
    ("cline", ""),
    ("pi", ""),
    ("muse", ""),
    ("inception", "mercury-3"),
    ("deepseek", "deepseek-v4-pro"),
    ("openrouter", "anthropic/claude-sonnet-5.5"),
    ("hermes", ""),
    ("acp", ""),
    ("kimi", ""),
    ("devin", ""),
    ("copilot", ""),
    ("mistral", ""),
];

fn default_provider_model(provider: &str) -> Option<&'static str> {
    PROVIDERS.iter().find(|(id, _)| *id == provider).map(|(_, model)| *model)
}

fn is_agent_provider(value: &str) -> bool {
    PROVIDERS.iter().any(|(id, _)| *id == value)
}

fn is_agent_model(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if value.encode_utf16().count() > 160 || !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|ch| {
        ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | ':' | '/' | '[' | ']' | ',' | '=' | '-')
    })
}

const ENCODED_MODEL: &str = "b64:";
const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_url_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let first = chunk[0] as u32;
        let second = *chunk.get(1).unwrap_or(&0) as u32;
        let third = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (first << 16) | (second << 8) | third;
        out.push(B64_ALPHABET[((triple >> 18) & 63) as usize] as char);
        out.push(B64_ALPHABET[((triple >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_ALPHABET[((triple >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(B64_ALPHABET[(triple & 63) as usize] as char);
        }
    }
    out.replace('+', "-").replace('/', "_")
}

fn encoded_model_id(prefix: &str, value: &str) -> String {
    let plain = format!("{prefix}{value}");
    if is_agent_model(&plain) && !value.starts_with(ENCODED_MODEL) {
        plain
    } else {
        format!("{prefix}{ENCODED_MODEL}{}", base64_url_encode(value.as_bytes()))
    }
}

fn is_encoded_model_of(id: &str, value: &str) -> bool {
    let start = id.rfind('/').map_or(0, |index| index + 1);
    id[start..].starts_with(ENCODED_MODEL)
        && value.starts_with(&id[..start])
        && encoded_model_id(&id[..start], &value[start..]) == id
}

fn is_escapable_model_id(value: &str) -> bool {
    value.chars().all(|ch| {
        ch.is_ascii_alphanumeric()
            || matches!(
                ch,
                '.' | '_'
                    | ':'
                    | '/'
                    | '['
                    | ']'
                    | ','
                    | '!'
                    | '#'
                    | '$'
                    | '%'
                    | '&'
                    | '('
                    | ')'
                    | '*'
                    | '+'
                    | ';'
                    | '<'
                    | '>'
                    | '?'
                    | '@'
                    | '^'
                    | '{'
                    | '|'
                    | '}'
                    | '~'
                    | '='
                    | '-'
            )
    })
}

fn composed_custom_model_id(provider_id: &str, model_id: &str) -> String {
    let plain = format!("{provider_id}/{model_id}");
    if is_agent_model(&plain) || !is_escapable_model_id(model_id) {
        return plain;
    }
    let mut escaped = String::new();
    for ch in model_id.chars() {
        if matches!(
            ch,
            '!' | '#' | '$' | '%' | '&' | '(' | ')' | '*' | '+' | ';' | '<' | '>' | '?' | '@' | '^' | '{' | '|' | '}' | '~' | '='
        ) {
            escaped.push_str(&format!("={:X}", ch as u32));
        } else {
            escaped.push(ch);
        }
    }
    format!("{provider_id}/{escaped}")
}

fn provider_can_run_rows(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let provider = required_text(record, "provider")?;
    let statuses = match request.get("statuses") {
        Some(Value::Array(items)) => items,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut mapped = Vec::with_capacity(statuses.len());
    for entry in statuses {
        let row = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let mut item = Map::new();
        item.insert(
            "id".to_string(),
            row.get("id").cloned().unwrap_or(Value::Null),
        );
        item.insert(
            "off".to_string(),
            Value::Bool(row.get("off") == Some(&Value::Bool(true))),
        );
        item.insert(
            "state".to_string(),
            row.get("state").cloned().unwrap_or(Value::Null),
        );
        mapped.push(Value::Object(item));
    }
    let mut out = Map::new();
    out.insert("canRun".to_string(), Value::Bool(can_run(&provider, &mapped)?));
    Ok(Value::Object(out))
}

fn agent_reasoning_effort_rows(request: &Value) -> Result<Value, String> {
    let provider = request.get("provider").cloned().unwrap_or(Value::Null);
    let model = request.get("model").cloned().unwrap_or(Value::Null);
    let raw_models = match request.get("models") {
        Some(Value::Array(items)) => items,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut mapped = Vec::with_capacity(raw_models.len());
    for entry in raw_models {
        let candidate = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let mut item = Map::new();
        item.insert(
            "provider".to_string(),
            candidate.get("provider").cloned().unwrap_or(Value::Null),
        );
        item.insert("id".to_string(), candidate.get("id").cloned().unwrap_or(Value::Null));
        let configurable = match candidate.get("reasoningEffortConfigurable") {
            Some(Value::Null) | None => Value::Null,
            Some(value) => value.clone(),
        };
        item.insert("configurable".to_string(), configurable);
        mapped.push(Value::Object(item));
    }
    let mut inner = Map::new();
    inner.insert("provider".to_string(), provider);
    inner.insert("model".to_string(), model);
    inner.insert("models".to_string(), Value::Array(mapped));
    reasoning_include(&Value::Object(inner))
}

fn reasoning_effort_kind_from_model(request: &Value) -> Result<Value, String> {
    let model = request
        .get("model")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let supported = model
        .get("supportedReasoningEfforts")
        .cloned()
        .unwrap_or(Value::Null);
    let configurable = match model.get("reasoningEffortConfigurable") {
        Some(Value::Null) | None => Value::Null,
        Some(value) => value.clone(),
    };
    let mut inner = Map::new();
    inner.insert(
        "effort".to_string(),
        request.get("effort").cloned().unwrap_or(Value::Null),
    );
    inner.insert("supported".to_string(), supported);
    inner.insert("configurable".to_string(), configurable);
    reasoning_kind(&Value::Object(inner))
}

fn model_list_from_models(request: &Value) -> Result<Value, String> {
    let raw_models = match request.get("models") {
        Some(Value::Array(items)) => items,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut models = Vec::with_capacity(raw_models.len());
    for entry in raw_models {
        let model = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let mut item = Map::new();
        item.insert(
            "provider".to_string(),
            model.get("provider").cloned().unwrap_or(Value::Null),
        );
        item.insert("id".to_string(), model.get("id").cloned().unwrap_or(Value::Null));
        models.push(Value::Object(item));
    }
    let providers: Vec<Value> = PROVIDERS
        .iter()
        .map(|(provider, _)| Value::String((*provider).to_string()))
        .collect();
    let defaults: Vec<Value> = PROVIDERS
        .iter()
        .map(|(provider, model)| {
            let mut item = Map::new();
            item.insert("provider".to_string(), Value::String((*provider).to_string()));
            item.insert("id".to_string(), Value::String((*model).to_string()));
            Value::Object(item)
        })
        .collect();
    let mut inner = Map::new();
    inner.insert("models".to_string(), Value::Array(models));
    inner.insert("providers".to_string(), Value::Array(providers));
    inner.insert("defaults".to_string(), Value::Array(defaults));
    inner.insert(
        "selected".to_string(),
        request.get("selected").cloned().unwrap_or(Value::Null),
    );
    model_list(&Value::Object(inner))
}

fn requested_tool_model_from_request(request: &Value) -> Result<Value, String> {
    let input = request
        .get("request")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let provider = match input.get("provider") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => value.clone(),
    };
    let model = match input.get("model") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => value.clone(),
    };
    let escaped = match &model {
        Value::Null => String::new(),
        Value::String(text) => match text.find('/') {
            Some(separator) if separator > 0 => {
                composed_custom_model_id(&text[..separator], &text[separator + 1..])
            }
            _ => text.clone(),
        },
        _ => return Err("invalidRequest".to_string()),
    };
    let default_id = match &provider {
        Value::Null => Value::Null,
        Value::String(text) => {
            let default = default_provider_model(text).ok_or_else(|| "invalidRequest".to_string())?;
            Value::String(default.to_string())
        }
        _ => return Err("invalidRequest".to_string()),
    };
    let raw_models = match request.get("models") {
        Some(Value::Array(items)) => items,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut models = Vec::with_capacity(raw_models.len());
    let mut encoded = Vec::with_capacity(raw_models.len());
    for entry in raw_models {
        let candidate = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let mut item = Map::new();
        let provider_value = candidate.get("provider").cloned().unwrap_or(Value::Null);
        let id_value = candidate.get("id").cloned().unwrap_or(Value::Null);
        item.insert("provider".to_string(), provider_value);
        item.insert("id".to_string(), id_value.clone());
        models.push(Value::Object(item));
        let flag = match (&model, &id_value) {
            (Value::Null, _) => false,
            (Value::String(wanted), Value::String(id)) => is_encoded_model_of(id, wanted),
            _ => return Err("invalidRequest".to_string()),
        };
        encoded.push(Value::Bool(flag));
    }
    let mut inner = Map::new();
    inner.insert("provider".to_string(), provider);
    inner.insert("model".to_string(), model);
    inner.insert("escaped".to_string(), Value::String(escaped));
    inner.insert("defaultId".to_string(), default_id);
    inner.insert("models".to_string(), Value::Array(models));
    inner.insert("encoded".to_string(), Value::Array(encoded));
    let result = requested_tool_model(&Value::Object(inner))?;
    let record = result.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("kind").and_then(Value::as_str) {
        Some("chosen") => {
            let index = record.get("index").and_then(Value::as_u64).unwrap_or(u64::MAX);
            if index >= raw_models.len() as u64 {
                return Err("invalidRequest".to_string());
            }
        }
        Some("variant") => {
            let index = record
                .get("firstIndex")
                .and_then(Value::as_u64)
                .unwrap_or(u64::MAX);
            if index >= raw_models.len() as u64 {
                return Err("invalidRequest".to_string());
            }
        }
        _ => {}
    }
    Ok(result)
}

fn account_setup_from_agent(request: &Value) -> Result<Value, String> {
    let agent = request
        .get("agent")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let provider_account = match agent.get("providerAccountId") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => value.clone(),
    };
    let backup = match agent.get("backupModels") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::Object(backup)) => {
            let order = match backup.get("order") {
                Some(Value::Array(items)) => items,
                _ => return Err("invalidRequest".to_string()),
            };
            let mut mapped = Vec::with_capacity(order.len());
            for entry in order {
                let choice = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
                let mut item = Map::new();
                item.insert(
                    "provider".to_string(),
                    choice.get("provider").cloned().unwrap_or(Value::Null),
                );
                item.insert("model".to_string(), choice.get("model").cloned().unwrap_or(Value::Null));
                item.insert(
                    "providerAccountId".to_string(),
                    match choice.get("providerAccountId") {
                        None | Some(Value::Null) => Value::Null,
                        Some(value) => value.clone(),
                    },
                );
                item.insert(
                    "reasoningEffort".to_string(),
                    match choice.get("reasoningEffort") {
                        None | Some(Value::Null) => Value::Null,
                        Some(value) => value.clone(),
                    },
                );
                mapped.push(Value::Object(item));
            }
            let mut out = Map::new();
            out.insert(
                "automatic".to_string(),
                backup.get("automatic").cloned().unwrap_or(Value::Null),
            );
            out.insert("order".to_string(), Value::Array(mapped));
            Value::Object(out)
        }
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let usage = match agent.get("usageLimitReturn") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::Object(usage)) => {
            let mut out = Map::new();
            out.insert(
                "provider".to_string(),
                usage.get("provider").cloned().unwrap_or(Value::Null),
            );
            out.insert("model".to_string(), usage.get("model").cloned().unwrap_or(Value::Null));
            out.insert(
                "providerAccountId".to_string(),
                match usage.get("providerAccountId") {
                    None | Some(Value::Null) => Value::Null,
                    Some(value) => value.clone(),
                },
            );
            out.insert(
                "reasoningEffort".to_string(),
                usage.get("reasoningEffort").cloned().unwrap_or(Value::Null),
            );
            out.insert(
                "cause".to_string(),
                match usage.get("cause") {
                    None | Some(Value::Null) => Value::Null,
                    Some(value) => value.clone(),
                },
            );
            Value::Object(out)
        }
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let mut inner = Map::new();
    inner.insert("providerAccountId".to_string(), provider_account);
    inner.insert("defaultAccountId".to_string(), Value::String("default".to_string()));
    inner.insert("backup".to_string(), backup);
    inner.insert("usage".to_string(), usage);
    let result = account_setup(&Value::Object(inner))?;
    let record = result.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if let Some(Value::Object(backup)) = record.get("backupModels")
        && let Some(Value::Array(order)) = backup.get("order")
    {
        for entry in order {
            let choice = entry.as_object().ok_or_else(|| "invalidRequest".to_string())?;
            let provider = choice.get("provider").and_then(Value::as_str).unwrap_or("");
            let model = choice.get("model").and_then(Value::as_str).unwrap_or("");
            if !is_agent_provider(provider) || !is_agent_model(model) {
                return Err("invalidRequest".to_string());
            }
        }
    }
    if let Some(Value::Object(usage)) = record.get("usageLimitReturn") {
        let provider = usage.get("provider").and_then(Value::as_str).unwrap_or("");
        let model = usage.get("model").and_then(Value::as_str).unwrap_or("");
        if !is_agent_provider(provider) || !is_agent_model(model) {
            return Err("invalidRequest".to_string());
        }
    }
    Ok(result)
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("providerWithoutModelsText") => mt_op_provider_without_models(&request),
        Some("requireRunnableProvider") => mt_op_require_runnable_provider(&request),
        Some("requireRunnableChange") => mt_op_require_runnable_change(&request),
        Some("modelVariant") => mt_op_model_variant(&request),
        Some("providerDefault") => mt_op_provider_default(&request),
        Some("toolModel") => mt_op_tool_model(&request),
        Some("providerNotReadyText") => mt_op_provider_not_ready_text(&request),
        Some("providerFailedText") => mt_op_provider_failed_text(&request),
        Some("asSentence") => mt_op_as_sentence(&request),
        Some("emptyCatalogMessage") => mt_op_empty_catalog_message(&request),
        Some("turnedOffModels") => mt_op_turned_off_models(&request),
        Some("shortList") => mt_op_short_list(&request),
        Some("matchesQuery") => mt_op_matches_query(&request),
        Some("listedAccountId") => mt_op_listed_account_id(&request),
        Some("ownProviderFirst") => mt_op_own_provider_first(&request),
        Some("providerCanRunRows") => provider_can_run_rows(&request),
        Some("agentReasoningEffortRows") => agent_reasoning_effort_rows(&request),
        Some("reasoningEffortKindFromModel") => reasoning_effort_kind_from_model(&request),
        Some("modelListFromModels") => model_list_from_models(&request),
        Some("requestedToolModelFromRequest") => requested_tool_model_from_request(&request),
        Some("accountSetupFromAgent") => account_setup_from_agent(&request),
        Some("providerCanRun") => {
            let provider = required_text(record, "provider")?;
            let statuses = match record.get("statuses") {
                Some(Value::Array(values)) => values.clone(),
                _ => return Err("invalidRequest".to_string()),
            };
            let mut out = Map::new();
            out.insert("canRun".to_string(), Value::Bool(can_run(&provider, &statuses)?));
            Ok(Value::Object(out))
        }
        Some("modelList") => model_list(&request),
        Some("requestedToolModel") => requested_tool_model(&request),
        Some("accountSetup") => account_setup(&request),

        Some("agentReasoningEffort") => reasoning_include(&request),
        Some("listModels") => list_models_op(&request),
        Some("requestedBackup") => requested_backup_op(&request),
        Some("customEndpoints") => custom_endpoints_op(&request),
        Some("requestedRuntime") => requested_runtime_op(&request),
        Some("reasoningEffortKind") => reasoning_kind(&request),
        Some("providerNotReadyKind") => {
            let row = record.get("row");
            let mut out = Map::new();
            out.insert(
                "kind".to_string(),
                Value::String(not_ready_kind(row)?.to_string()),
            );
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }

}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_model_tools_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_model_tools_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
