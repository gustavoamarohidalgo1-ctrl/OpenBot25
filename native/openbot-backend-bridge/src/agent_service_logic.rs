use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

const DEFAULT_ACCOUNT_ID: &str = "default";

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn optional_text(input: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn string_or_null(value: Option<String>) -> Value {
    value.map(Value::String).unwrap_or(Value::Null)
}

fn field_text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn choice_record(value: &Value) -> Result<(String, String, Option<String>), String> {
    let record = object_of(value)?;
    let provider = text_field(record, "provider")?.to_string();
    let model = text_field(record, "model")?.to_string();
    let account = optional_text(record, "providerAccountId")?;
    Ok((provider, model, account))
}

fn select_starting_model(
    models: &[Value],
    provider: &str,
    preference_provider: &str,
    preference_model: Option<&str>,
    default_model: &str,
) -> Option<Value> {
    let find = |wanted_provider: &str, wanted_id: &str| {
        models.iter().find(|model| {
            model.get("provider").and_then(Value::as_str) == Some(wanted_provider)
                && model.get("id").and_then(Value::as_str) == Some(wanted_id)
        })
    };
    let preferred = match preference_model {
        Some(model_id) if provider == preference_provider => find(provider, model_id),
        _ => None,
    };
    preferred
        .or_else(|| find(provider, default_model))
        .or_else(|| {
            models
                .iter()
                .find(|model| model.get("provider").and_then(Value::as_str) == Some(provider))
        })
        .cloned()
}

fn op_merge_agent_models(input: &Map<String, Value>) -> Result<Value, String> {
    let models = array_field(input, "models")?;
    let own = array_field(input, "own")?;
    let mut out = models.to_vec();
    for option in own {
        let provider = field_text(option, "provider")?;
        let id = field_text(option, "id")?;
        let exists = models.iter().any(|model| {
            model.get("provider").and_then(Value::as_str) == Some(provider)
                && model.get("id").and_then(Value::as_str) == Some(id)
        });
        if !exists {
            out.push(option.clone());
        }
    }
    Ok(Value::Array(out))
}

fn op_side_codex_model(input: &Map<String, Value>) -> Result<Value, String> {
    let models = array_field(input, "models")?;
    let default_model = text_field(input, "defaultModel")?;
    let codex: Vec<&Value> = models
        .iter()
        .filter(|model| model.get("provider").and_then(Value::as_str) == Some("codex"))
        .collect();
    let model = codex
        .iter()
        .find(|model| model.get("id").and_then(Value::as_str) == Some(default_model))
        .or_else(|| codex.first())
        .copied();
    let Some(model) = model else {
        return Ok(Value::Null);
    };
    let supports_low = model
        .get("supportedReasoningEfforts")
        .and_then(Value::as_array)
        .map(|efforts| efforts.iter().any(|effort| effort.as_str() == Some("low")))
        .unwrap_or(false);
    if !supports_low {
        return Ok((*model).clone());
    }
    let mut record = (*object_of(model)?).clone();
    record.insert(
        "defaultReasoningEffort".to_string(),
        Value::String("low".to_string()),
    );
    Ok(Value::Object(record))
}

fn op_live_voice_account_id(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_account = optional_text(input, "agentAccount")?;
    let plan_account = optional_text(input, "planAccount")?;
    let chosen = optional_text(input, "chosen")?;
    let own_account = match agent_account {
        Some(ref account) if account == DEFAULT_ACCOUNT_ID => None,
        ref other => other.clone(),
    };
    let usable_choice = match (plan_account.as_deref(), chosen.as_deref()) {
        (Some(_), Some(chosen)) if chosen == DEFAULT_ACCOUNT_ID => None,
        (_, chosen) => chosen.map(str::to_string),
    };
    let result = usable_choice
        .or(own_account)
        .or(plan_account)
        .or(agent_account);
    Ok(string_or_null(result))
}

fn op_channel_compact_candidates(input: &Map<String, Value>) -> Result<Value, String> {
    let blocked = input.get("blocked").and_then(Value::as_bool) == Some(true);
    let mut busy = false;
    let mut candidates = Vec::new();
    for entry in array_field(input, "entries")? {
        let record = object_of(entry)?;
        let Some(session) = record.get("externalSessionId").and_then(Value::as_str) else {
            continue;
        };
        busy |= record.get("busy").and_then(Value::as_bool) == Some(true);
        candidates.push(json!({
            "agentId": text_field(record, "agentId")?,
            "threadId": text_field(record, "threadId")?,
            "externalSessionId": session,
        }));
    }
    let error = if blocked || busy {
        candidates.clear();
        Value::from("error.backend.channelWaitBeforeCompact")
    } else {
        Value::Null
    };
    Ok(json!({ "error": error, "candidates": candidates }))
}

fn op_channel_compact_refusal(input: &Map<String, Value>) -> Result<Value, String> {
    let candidates = array_field(input, "candidates")?;
    if candidates.is_empty() {
        return Ok(Value::String(
            "error.backend.channelCompactNoSession".to_string(),
        ));
    }
    let mut any_supported = false;
    let mut any_not_running = false;
    for candidate in candidates {
        let record = object_of(candidate)?;
        if record.get("mayCompact").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        any_supported = true;
        if record.get("running").and_then(Value::as_bool) != Some(true) {
            any_not_running = true;
        }
    }
    let key = if !any_supported {
        "error.backend.channelCompactNotSupported"
    } else if any_not_running {
        "error.backend.channelCompactProviderUnavailable"
    } else {
        "error.backend.channelCompactUnavailable"
    };
    Ok(Value::String(key.to_string()))
}

fn op_account_reference_updates(input: &Map<String, Value>) -> Result<Value, String> {
    let agents = array_field(input, "agents")?;
    let gone_provider = text_field(input, "goneProvider")?;
    let gone_account_id = text_field(input, "goneAccountId")?;
    let on_gone = |choice: &(String, String, Option<String>)| {
        choice.2.as_deref() == Some(gone_account_id) && choice.0.as_str() == gone_provider
    };
    let mut updates = Vec::new();
    for agent in agents {
        let record = object_of(agent)?;
        let agent_id = text_field(record, "id")?.to_string();
        let backups = match record.get("backupModels") {
            None | Some(Value::Null) => None,
            Some(Value::Object(map)) => Some(map),
            Some(_) => return Err(invalid()),
        };
        let return_to = match record.get("usageLimitReturn") {
            None | Some(Value::Null) => None,
            Some(Value::Object(map)) => Some(map),
            Some(_) => return Err(invalid()),
        };
        let mut drop_backups = false;
        let mut backup_value = Value::Null;
        if let Some(backups) = backups {
            let automatic = bool_field(backups, "automatic")?;
            let order = array_field(backups, "order")?;
            let mut filtered = Vec::new();
            for choice in order {
                let parsed = choice_record(choice)?;
                if !on_gone(&parsed) {
                    filtered.push((*choice).clone());
                }
            }
            if filtered.len() < order.len() {
                drop_backups = true;
                if automatic || !filtered.is_empty() {
                    backup_value = json!({ "automatic": automatic, "order": filtered });
                }
            }
        }
        let mut move_return = false;
        let mut return_value = Value::Null;
        if let Some(return_to) = return_to {
            let parsed = choice_record(&Value::Object((*return_to).clone()))?;
            if on_gone(&parsed) {
                move_return = true;
                return_value = Value::Object((*return_to).clone());
            }
        }
        if !drop_backups && !move_return {
            continue;
        }
        let mut update = Map::new();
        update.insert("agentId".to_string(), Value::String(agent_id));
        if drop_backups {
            update.insert("backupModels".to_string(), backup_value);
        }
        if move_return {
            update.insert("returnTo".to_string(), return_value);
        }
        updates.push(Value::Object(update));
    }
    Ok(Value::Array(updates))
}

fn op_blocked_backups(input: &Map<String, Value>) -> Result<Value, String> {
    let backups = array_field(input, "backups")?;
    if backups.is_empty() {
        return Ok(Value::Null);
    }
    let mut any_workspace = false;
    for backup in backups {
        let record = object_of(backup)?;
        let workspace_only = bool_field(record, "workspaceOnly")?;
        let spent = bool_field(record, "spent")?;
        if !workspace_only && !spent {
            return Ok(Value::Null);
        }
        if workspace_only {
            any_workspace = true;
        }
    }
    let value = if any_workspace {
        "workspace-only"
    } else {
        "at-limit"
    };
    Ok(Value::String(value.to_string()))
}

fn op_model_for_account(input: &Map<String, Value>) -> Result<Value, String> {
    let choice = object_of(input.get("choice").ok_or_else(invalid)?)?;
    let choice_provider = text_field(choice, "provider")?;
    let choice_model = text_field(choice, "model")?;
    let choice_effort = text_field(choice, "reasoningEffort")?;
    let models = array_field(input, "models")?;
    let current_models = array_field(input, "currentModels")?;
    let preference = object_of(input.get("preference").ok_or_else(invalid)?)?;
    let preference_provider = text_field(preference, "provider")?;
    let preference_model = optional_text(preference, "model")?;
    let default_model = text_field(input, "defaultModel")?;
    let has_in_models = models.iter().any(|model| {
        model.get("provider").and_then(Value::as_str) == Some(choice_provider)
            && model.get("id").and_then(Value::as_str) == Some(choice_model)
    });
    let has_in_current = current_models.iter().any(|model| {
        model.get("provider").and_then(Value::as_str) == Some(choice_provider)
            && model.get("id").and_then(Value::as_str) == Some(choice_model)
    });
    if has_in_models || !has_in_current {
        return Ok(Value::Null);
    }
    let Some(model) = select_starting_model(
        models,
        choice_provider,
        preference_provider,
        preference_model.as_deref(),
        default_model,
    ) else {
        return Ok(Value::Null);
    };
    let default_effort = field_text(&model, "defaultReasoningEffort")?;
    let supported = model
        .get("supportedReasoningEfforts")
        .and_then(Value::as_array)
        .map(|efforts| {
            efforts
                .iter()
                .any(|effort| effort.as_str() == Some(choice_effort))
        })
        .unwrap_or(false);
    let effort = if supported {
        choice_effort
    } else {
        default_effort
    };
    let model_id = field_text(&model, "id")?;
    Ok(json!({ "model": model_id, "reasoningEffort": effort }))
}

fn op_move_input_reasoning(input: &Map<String, Value>) -> Result<Value, String> {
    let models = array_field(input, "models")?;
    let provider = text_field(input, "provider")?;
    let model_id = text_field(input, "model")?;
    let reasoning_effort = text_field(input, "reasoningEffort")?;
    let model = models.iter().find(|model| {
        model.get("provider").and_then(Value::as_str) == Some(provider)
            && model.get("id").and_then(Value::as_str) == Some(model_id)
    });
    let effort = match model {
        Some(model) => {
            let supported = model
                .get("supportedReasoningEfforts")
                .and_then(Value::as_array)
                .map(|efforts| {
                    efforts
                        .iter()
                        .any(|effort| effort.as_str() == Some(reasoning_effort))
                })
                .unwrap_or(false);
            if supported {
                reasoning_effort.to_string()
            } else {
                field_text(model, "defaultReasoningEffort")?.to_string()
            }
        }
        None => reasoning_effort.to_string(),
    };
    Ok(Value::String(effort))
}

fn optional_object<'a>(
    input: &'a Map<String, Value>,
    key: &str,
) -> Result<Option<&'a Map<String, Value>>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(map)) => Ok(Some(map)),
        Some(_) => Err(invalid()),
    }
}

fn truthy_text(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::String(text)) => Ok(!text.is_empty()),
        Some(_) => Err(invalid()),
    }
}

fn op_update_agent_validate(input: &Map<String, Value>) -> Result<Value, String> {
    let update = object_of(input.get("input").ok_or_else(invalid)?)?;
    let previous = optional_object(input, "previous")?;
    let previous_provider = optional_text(input, "previousProvider")?;
    let previous_account = optional_text(input, "previousAccount")?;
    let requested_model = optional_object(input, "requestedModel")?;
    let pool_account = optional_text(input, "poolAccount")?;
    let move_kind = optional_text(input, "move")?;
    let queue_while_busy = bool_field(input, "queueWhileBusy")?;
    let mut workspace_unavailable: HashMap<String, bool> = HashMap::new();
    for entry in array_field(input, "workspaceUnavailable")? {
        let pair = entry.as_array().ok_or_else(invalid)?;
        let provider = pair.first().and_then(Value::as_str).ok_or_else(invalid)?;
        let value = pair.get(1).and_then(Value::as_bool).ok_or_else(invalid)?;
        workspace_unavailable.insert(provider.to_string(), value);
    }
    let input_provider = optional_text(update, "provider")?;
    let input_model = optional_text(update, "model")?;
    let has_provider_account_id = update.contains_key("providerAccountId");
    if input_model.is_some() && requested_model.is_none() {
        return Ok(json!({
            "error": { "kind": "modelUnavailable" },
            "requestedProvider": Value::Null,
            "previousAccount": previous_account,
            "requestedAccount": Value::Null,
            "requireIdle": false,
            "requireIdleAfterAccount": false,
            "needsAccountCheck": false,
        }));
    }
    let requested_model_provider = requested_model
        .map(|model| text_field(model, "provider"))
        .transpose()?
        .map(str::to_string);
    let requested_provider = input_provider
        .clone()
        .or(requested_model_provider.clone())
        .or(previous_provider.clone());
    if let (Some(input_provider), Some(model_provider)) = (
        input_provider.as_deref(),
        requested_model_provider.as_deref(),
    ) && model_provider != input_provider
    {
        return Ok(json!({
            "error": { "kind": "refused", "key": "error.agent.modelProviderMismatch" },
            "requestedProvider": requested_provider,
            "previousAccount": previous_account,
            "requestedAccount": Value::Null,
            "requireIdle": false,
            "requireIdleAfterAccount": false,
            "needsAccountCheck": false,
        }));
    }
    let confined_provider = requested_provider.clone().or(previous_provider.clone());
    let provider_move = matches!(
        move_kind.as_deref(),
        None | Some("next-turn") | Some("pool")
    ) && previous_provider.is_some()
        && confined_provider != previous_provider;
    let input_access = optional_text(update, "access")?;
    let previous_access = previous
        .map(|agent| optional_text(agent, "access"))
        .transpose()?
        .flatten();
    let effective_access = if input_access.is_some() {
        input_access
    } else if provider_move {
        previous_access
    } else {
        None
    };
    if effective_access.as_deref() == Some("workspace")
        && let Some(confined) = confined_provider.as_deref()
        && workspace_unavailable
            .get(confined)
            .copied()
            .unwrap_or(false)
    {
        return Ok(json!({
            "error": { "kind": "refused", "key": "error.agent.workspaceOnlyMacOnly" },
            "requestedProvider": requested_provider,
            "previousAccount": previous_account,
            "requestedAccount": Value::Null,
            "requireIdle": false,
            "requireIdleAfterAccount": false,
            "needsAccountCheck": false,
        }));
    }
    let mut require_idle = false;
    if requested_provider.is_some() && previous.is_some() && requested_provider != previous_provider
    {
        if input_model.is_none() || input_provider.is_none() {
            return Ok(json!({
                "error": { "kind": "error", "message": "Changing provider requires an atomic provider and model selection." },
                "requestedProvider": requested_provider,
                "previousAccount": previous_account,
                "requestedAccount": Value::Null,
                "requireIdle": false,
                "requireIdleAfterAccount": false,
                "needsAccountCheck": false,
            }));
        }
        if !queue_while_busy {
            require_idle = true;
        }
    }
    let account_value = match update.get("providerAccountId") {
        Some(Value::String(text)) => Some(text.clone()),
        _ => pool_account.clone(),
    };
    let requested_account = if has_provider_account_id || pool_account.is_some() {
        account_value
    } else if previous.is_some() && requested_provider != previous_provider {
        None
    } else {
        previous_account.clone()
    }
    .filter(|account| account != DEFAULT_ACCOUNT_ID);
    let needs_account_check = requested_account.is_some() && has_provider_account_id;
    let require_idle_after_account =
        previous.is_some() && requested_account != previous_account && !queue_while_busy;
    Ok(json!({
        "error": Value::Null,
        "requestedProvider": requested_provider,
        "previousAccount": previous_account,
        "requestedAccount": requested_account,
        "requireIdle": require_idle,
        "requireIdleAfterAccount": require_idle_after_account,
        "needsAccountCheck": needs_account_check,
    }))
}

fn queued_effort(effort: &str, model: Option<&Map<String, Value>>) -> Result<String, String> {
    let Some(model) = model else {
        return Ok(effort.to_string());
    };
    let supported = model
        .get("supportedReasoningEfforts")
        .and_then(Value::as_array)
        .map(|efforts| efforts.iter().any(|value| value.as_str() == Some(effort)))
        .unwrap_or(false);
    if supported {
        return Ok(effort.to_string());
    }
    Ok(text_field(model, "defaultReasoningEffort")?.to_string())
}

fn op_update_agent_queued_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let queueable = bool_field(input, "queueable")?;
    let runtime_fields = bool_field(input, "runtimeFields")?;
    let provider_bound = bool_field(input, "providerBound")?;
    let previous = optional_object(input, "previous")?;
    let queued = optional_object(input, "queued")?;
    let update = object_of(input.get("input").ok_or_else(invalid)?)?;
    let requested_model = optional_object(input, "requestedModel")?;
    let pool_account = optional_text(input, "poolAccount")?;
    let previous_provider = optional_text(input, "previousProvider")?;
    if previous.is_none() {
        return Ok(json!({ "action": "none" }));
    }
    let Some(queued) = queued else {
        return Ok(json!({ "action": "none" }));
    };
    let queued_provider = text_field(queued, "provider")?;
    let queued_model_id = text_field(queued, "model")?;
    let input_has_provider_account = update.contains_key("providerAccountId");
    let input_provider_absent = !update.contains_key("provider");
    let input_provider_matches = input_provider_absent
        || update.get("provider").and_then(Value::as_str) == Some(queued_provider);
    let requested_model_provider = requested_model
        .map(|model| text_field(model, "provider"))
        .transpose()?;
    let provider_matches =
        requested_model_provider.is_none() || requested_model_provider == Some(queued_provider);
    let bound_matches = !provider_bound || previous_provider.as_deref() == Some(queued_provider);
    if !(queueable
        && runtime_fields
        && !input_has_provider_account
        && input_provider_matches
        && provider_matches
        && bound_matches)
    {
        return Ok(json!({ "action": "none" }));
    }
    let queued_models = array_field(input, "queuedModels")?;
    let target_model_id = requested_model
        .map(|model| text_field(model, "id"))
        .transpose()?
        .unwrap_or(queued_model_id);
    let listed_on_queued = queued_models.iter().find(|model| {
        model.get("provider").and_then(Value::as_str) == Some(queued_provider)
            && model.get("id").and_then(Value::as_str) == Some(target_model_id)
    });
    let queued_account_absent = !queued.contains_key("providerAccountId")
        || matches!(queued.get("providerAccountId"), Some(Value::Null));
    let pooled_queued = input.get("pooledQueued").and_then(Value::as_bool) == Some(true);
    let pool_serves = queued_account_absent && pooled_queued && pool_account.is_some();
    let queued_model: Option<&Map<String, Value>> = match listed_on_queued {
        Some(model) => Some(object_of(model)?),
        None if pool_serves => requested_model,
        None => None,
    };
    if requested_model.is_some() && queued_model.is_none() {
        return Ok(json!({
            "action": "queued",
            "errorModel": {
                "modelId": text_field(requested_model.ok_or_else(invalid)?, "id")?,
                "provider": queued_provider,
            },
            "needsProvider": false,
            "provider": queued_provider,
            "pendingRuntime": queued,
            "usePin": false,
        }));
    }
    let reasoning = match optional_text(update, "reasoningEffort")? {
        Some(effort) => Some(effort),
        None => optional_text(queued, "reasoningEffort")?,
    };
    let effort = queued_effort(reasoning.as_deref().unwrap_or(""), queued_model)?;
    let mut pending = (*queued).clone();
    if let Some(model) = requested_model {
        pending.insert(
            "model".to_string(),
            Value::String(text_field(model, "id")?.to_string()),
        );
    }
    pending.insert("reasoningEffort".to_string(), Value::String(effort));
    let needs_provider = truthy_text(update, "provider")? || truthy_text(update, "model")?;
    let use_pin = listed_on_queued.is_none() && pool_serves && requested_model.is_some();
    Ok(json!({
        "action": "queued",
        "errorModel": Value::Null,
        "needsProvider": needs_provider,
        "provider": queued_provider,
        "pendingRuntime": Value::Object(pending),
        "usePin": use_pin,
    }))
}

fn op_update_agent_handover_runtime(input: &Map<String, Value>) -> Result<Value, String> {
    let previous = object_of(input.get("previous").ok_or_else(invalid)?)?;
    let update = object_of(input.get("input").ok_or_else(invalid)?)?;
    let requested_provider = text_field(input, "requestedProvider")?;
    let requested_model = optional_object(input, "requestedModel")?;
    let requested_account = optional_text(input, "requestedAccount")?;
    let model = match requested_model {
        Some(model) => text_field(model, "id")?.to_string(),
        None => text_field(previous, "model")?.to_string(),
    };
    let reasoning = match optional_text(update, "reasoningEffort")? {
        Some(effort) => effort,
        None => match previous.get("pendingRuntime").and_then(Value::as_object) {
            Some(pending) => match optional_text(pending, "reasoningEffort")? {
                Some(effort) => effort,
                None => text_field(previous, "reasoningEffort")?.to_string(),
            },
            None => text_field(previous, "reasoningEffort")?.to_string(),
        },
    };
    let effort = queued_effort(&reasoning, requested_model)?;
    let mut pending = Map::new();
    pending.insert(
        "provider".to_string(),
        Value::String(requested_provider.to_string()),
    );
    pending.insert("model".to_string(), Value::String(model));
    pending.insert("reasoningEffort".to_string(), Value::String(effort));
    if let Some(account) = requested_account
        && !account.is_empty()
    {
        pending.insert("providerAccountId".to_string(), Value::String(account));
    }
    Ok(Value::Object(pending))
}

fn op_model_switch_marker_args(input: &Map<String, Value>) -> Result<Value, String> {
    let previous = optional_object(input, "previous")?;
    let leaving = bool_field(input, "leaving")?;
    let failing_over = bool_field(input, "failingOver")?;
    let spent_balance = bool_field(input, "spentBalance")?;
    let unlicensed = bool_field(input, "unlicensed")?;
    let provider_error_switch = bool_field(input, "providerErrorSwitch")?;
    let reason = if leaving {
        if provider_error_switch {
            "provider-error"
        } else {
            "usage-limit"
        }
    } else {
        let cause = previous
            .and_then(|agent| agent.get("usageLimitReturn"))
            .and_then(Value::as_object)
            .and_then(|return_to| return_to.get("cause"))
            .and_then(Value::as_str);
        if cause == Some("provider-error") {
            "provider-error-ended"
        } else {
            "usage-limit-ended"
        }
    };
    let held = if !leaving {
        Value::Null
    } else if spent_balance {
        Value::String("spent".to_string())
    } else if unlicensed {
        Value::String("unlicensed".to_string())
    } else {
        Value::Null
    };
    Ok(json!({
        "reason": reason,
        "held": held,
        "failedOver": leaving && failing_over,
    }))
}

fn op_workflow_media_generic_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if bool_field(input, "stopping")? {
        return Ok(json!({ "error": "error.backend.shuttingDown" }));
    }
    if bool_field(input, "busy")? {
        return Ok(json!({ "error": "error.workflow.modelBusy" }));
    }
    let workflow_input = object_of(input.get("input").ok_or_else(invalid)?)?;
    let provider = text_field(workflow_input, "provider")?;
    let prompt_text = text_field(workflow_input, "prompt")?;
    let media_text = text_field(input, "mediaText")?;
    let prompt = if prompt_text.is_empty() {
        media_text.to_string()
    } else if media_text.is_empty() {
        prompt_text.to_string()
    } else {
        format!("{prompt_text}\n\n{media_text}")
    };
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    for image in array_field(input, "images")? {
        let path = text_field(object_of(image)?, "path")?;
        if seen.insert(path.to_string()) {
            paths.push(Value::String(path.to_string()));
        }
    }
    let available = array_field(input, "available")?;
    let models: Vec<Value> = available
        .iter()
        .filter(|model| model.get("provider").and_then(Value::as_str) == Some(provider))
        .cloned()
        .collect();
    let default_model = text_field(input, "defaultModel")?;
    let preference = object_of(input.get("preference").ok_or_else(invalid)?)?;
    let preference_provider = text_field(preference, "provider")?;
    let preference_model = optional_text(preference, "model")?;
    let model = models
        .iter()
        .find(|model| model.get("id").and_then(Value::as_str) == Some(default_model))
        .cloned()
        .or_else(|| {
            select_starting_model(
                &models,
                provider,
                preference_provider,
                preference_model.as_deref(),
                default_model,
            )
        });
    let Some(model) = model else {
        return Ok(json!({ "error": "error.provider.noModel" }));
    };
    let supports_low = model
        .get("supportedReasoningEfforts")
        .and_then(Value::as_array)
        .map(|efforts| efforts.iter().any(|effort| effort.as_str() == Some("low")))
        .unwrap_or(false);
    let effort = if supports_low {
        "low".to_string()
    } else {
        text_field(object_of(&model)?, "defaultReasoningEffort")?.to_string()
    };
    if let Some(account) = optional_text(workflow_input, "account")?
        && !account.is_empty()
    {
        let accounts = array_field(input, "accounts")?;
        let found = accounts
            .iter()
            .any(|value| value.as_str() == Some(account.as_str()));
        if !found {
            return Ok(json!({ "error": "error.provider.accountNotFound" }));
        }
    }
    Ok(json!({
        "error": Value::Null,
        "model": model,
        "effort": effort,
        "prompt": prompt,
        "paths": paths,
    }))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text_field(input, "op")?;
    let value = match op {
        "agentServiceLogic.mergeAgentModels" => op_merge_agent_models(input)?,
        "agentServiceLogic.sideCodexModel" => op_side_codex_model(input)?,
        "agentServiceLogic.liveVoiceAccountId" => op_live_voice_account_id(input)?,
        "agentServiceLogic.channelCompactCandidates" => op_channel_compact_candidates(input)?,
        "agentServiceLogic.channelCompactRefusal" => op_channel_compact_refusal(input)?,
        "agentServiceLogic.accountReferenceUpdates" => op_account_reference_updates(input)?,
        "agentServiceLogic.blockedBackups" => op_blocked_backups(input)?,
        "agentServiceLogic.modelForAccount" => op_model_for_account(input)?,
        "agentServiceLogic.moveInputReasoning" => op_move_input_reasoning(input)?,
        "agentServiceLogic.updateAgentValidate" => op_update_agent_validate(input)?,
        "agentServiceLogic.updateAgentQueuedPlan" => op_update_agent_queued_plan(input)?,
        "agentServiceLogic.updateAgentHandoverRuntime" => op_update_agent_handover_runtime(input)?,
        "agentServiceLogic.modelSwitchMarkerArgs" => op_model_switch_marker_args(input)?,
        "agentServiceLogic.workflowMediaGenericPlan" => op_workflow_media_generic_plan(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
