use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn get_bool(request: &Value, key: &str) -> bool {
    request.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn get_str<'a>(request: &'a Value, key: &str) -> Option<&'a str> {
    request.get(key).and_then(Value::as_str)
}

fn js_falsy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::Bool(flag)) => !*flag,
        Some(Value::Number(number)) => number.as_f64() == Some(0.0),
        Some(Value::String(text)) => text.is_empty(),
        Some(_) => false,
    }
}

fn value_string(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn trimmed_value(values: &Map<String, Value>, key: &str) -> String {
    match values.get(key) {
        Some(Value::String(text)) => text.trim().to_string(),
        _ => String::new(),
    }
}

fn entered_expiry(text: &str) -> (Value, Value) {
    let trimmed = text.trim();
    let parse_part = |part: &str, min_len: usize, max_len: usize| -> Option<i64> {
        let part = part.trim();
        if part.len() < min_len || part.len() > max_len || !part.chars().all(|ch| ch.is_ascii_digit()) {
            return None;
        }
        part.parse::<i64>().ok()
    };
    let Some((month_text, year_text)) = trimmed.split_once('/') else {
        return nan_pair();
    };
    if year_text.contains('/') {
        return nan_pair();
    }
    let (Some(month), Some(year_raw)) = (parse_part(month_text, 1, 2), parse_part(year_text, 2, 4)) else {
        return nan_pair();
    };
    if year_text.trim().len() != 2 && year_text.trim().len() != 4 {
        return nan_pair();
    }
    let year = if year_raw < 100 && year_text.trim().len() == 2 {
        2000 + year_raw
    } else {
        year_raw
    };
    (Value::from(month), Value::from(year))
}

fn nan_pair() -> (Value, Value) {
    (Value::String("NaN".to_string()), Value::String("NaN".to_string()))
}

fn entered_vault_item_op(request: &Value) -> Result<Value, String> {
    let kind = get_str(request, "kind").ok_or_else(invalid)?.to_string();
    let empty = Map::new();
    let values = request.get("values").and_then(Value::as_object).unwrap_or(&empty);
    let text = |key: &str| trimmed_value(values, key);
    let item: Option<Value> = match kind.as_str() {
        "login" => {
            if text("website").is_empty() && js_falsy(values.get("password")) {
                None
            } else {
                let password = match values.get("password") {
                    Some(Value::String(password)) => password.clone(),
                    _ => String::new(),
                };
                Some(serde_json::json!({
                    "kind": kind,
                    "id": Value::Null,
                    "website": text("website"),
                    "username": text("username"),
                    "notes": "",
                    "password": password,
                }))
            }
        }
        "card" => {
            if text("number").is_empty() {
                None
            } else {
                let (exp_month, exp_year) = entered_expiry(&text("expiry"));
                let security = text("securityCode");
                Some(serde_json::json!({
                    "kind": kind,
                    "id": Value::Null,
                    "label": text("label"),
                    "nameOnCard": text("nameOnCard"),
                    "expMonth": exp_month,
                    "expYear": exp_year,
                    "billingContactId": Value::Null,
                    "number": text("number"),
                    "securityCode": if security.is_empty() { Value::Null } else { Value::String(security) },
                }))
            }
        }
        "contact" => {
            let mut fields = serde_json::Map::new();
            for key in ["label", "fullName", "address", "address2", "city", "region", "postalCode", "country", "phone", "email"] {
                fields.insert(key.to_string(), Value::String(text(key)));
            }
            let any = fields.values().any(|value| value.as_str().is_some_and(|text| !text.is_empty()));
            if !any {
                None
            } else {
                let mut item = serde_json::json!({ "kind": kind, "id": Value::Null });
                if let Some(record) = item.as_object_mut() {
                    for (key, value) in fields {
                        record.insert(key, value);
                    }
                }
                Some(item)
            }
        }
        _ => None,
    };
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::String(item.map(|value| value.to_string()).unwrap_or_default()),
    );
    Ok(Value::Object(result))
}

fn vault_error(message: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(serde_json::json!({ "error": message }).to_string()));
    Ok(Value::Object(result))
}

fn vault_ok(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn vault_change_op(request: &Value) -> Result<Value, String> {
    let empty = Map::new();
    let args = request.get("args").and_then(Value::as_object).unwrap_or(&empty);
    let allowed: Vec<String> = request
        .get("allowed")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let kind = value_string(args, "kind");
    let two_step_invalid_text = get_str(request, "twoStepInvalidText")
        .filter(|text| !text.is_empty())
        .unwrap_or(VAULT_TWO_STEP_KEY_INVALID)
        .to_string();
    let login_add_fields_text = get_str(request, "loginAddFieldsText")
        .filter(|text| !text.is_empty())
        .unwrap_or(VAULT_LOGIN_ADD_FIELDS)
        .to_string();
    let card_add_refused_text = get_str(request, "cardAddRefusedText")
        .filter(|text| !text.is_empty())
        .unwrap_or(VAULT_CARD_ADD_REFUSED)
        .to_string();
    for (key, value) in args.iter() {
        if value.is_null() {
            continue;
        }
        if key == "kind" || key == "id" {
            continue;
        }
        if !allowed.iter().any(|candidate| candidate == key) {
            return vault_error(format!("{key} is not a field of a {kind}. Its fields are: {}.", allowed.join(", ")));
        }
    }
    let has_id = args.get("id").is_some_and(|value| !value.is_null());
    let text_field = |key: &str| -> String { value_string(args, key) };
    if kind == "login" {
        let two_step = args.get("twoStepKey").filter(|value| !js_falsy(Some(value)));
        if two_step.is_some() && get_bool(request, "twoStepKeyInvalid") {
            return vault_error(two_step_invalid_text);
        }
        if has_id {
            if args.contains_key("website") && !args.get("website").is_none_or(Value::is_null)
                && args.get("website").is_some() {
                    return vault_error("A saved login keeps its website. Omit website, or omit id to add a login.".to_string());
                }
            if args.get("website").is_some_and(|value| value.is_string()) {
                return vault_error("A saved login keeps its website. Omit website, or omit id to add a login.".to_string());
            }
            return vault_ok(serde_json::json!({
                "kind": "login",
                "id": args.get("id").cloned().unwrap_or(Value::Null),
                "username": args.get("username").cloned().unwrap_or(Value::Null),
                "password": args.get("password").cloned().unwrap_or(Value::Null),
                "twoStepKey": args.get("twoStepKey").cloned().unwrap_or(Value::Null),
            }));
        }
        if text_field("website").trim().is_empty() || text_field("password").trim().is_empty() {
            return vault_error(login_add_fields_text);
        }
        let url_origin = get_str(request, "urlOrigin");
        let url_hostname = get_str(request, "urlHostname");
        if !get_bool(request, "urlHttp") || url_origin.is_none() || url_hostname.is_none_or(|text| text.is_empty()) {
            return vault_error("website must be an HTTP or HTTPS website, such as example.com or http://192.168.1.1.".to_string());
        }
        let login = serde_json::json!({
            "origin": url_origin.unwrap_or(""),
            "username": args.get("username").and_then(Value::as_str).unwrap_or(""),
            "password": text_field("password"),
        });
        let two_step_value = match args.get("twoStepKey") {
            Some(value) if !js_falsy(Some(value)) => Some(value.clone()),
            _ => None,
        };
        let mut saved = serde_json::json!({ "kind": "newLogin", "login": login });
        if let Some(record) = saved.as_object_mut() {
            record.insert("twoStepKey".to_string(), two_step_value.unwrap_or(Value::Null));
        }
        return vault_ok(saved);
    }
    if kind == "card" {
        if has_id {
            return vault_ok(serde_json::json!({
                "kind": "card",
                "id": args.get("id").cloned().unwrap_or(Value::Null),
                "label": args.get("label").cloned().unwrap_or(Value::Null),
                "nameOnCard": args.get("nameOnCard").cloned().unwrap_or(Value::Null),
                "expMonth": args.get("expMonth").cloned().unwrap_or(Value::Null),
                "expYear": args.get("expYear").cloned().unwrap_or(Value::Null),
                "billingContactId": args.get("billingContactId").cloned().unwrap_or(Value::Null),
            }));
        }
        return vault_error(card_add_refused_text);
    }
    let field_names = ["label", "fullName", "address", "address2", "city", "region", "postalCode", "country", "phone", "email"];
    let mut fields = serde_json::Map::new();
    for key in field_names {
        fields.insert(key.to_string(), args.get(key).cloned().unwrap_or(Value::Null));
    }
    let any_filled = field_names.iter().any(|key| {
        args.get(*key)
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
    });
    if !has_id && !any_filled {
        return vault_error("Give at least one contact field.".to_string());
    }
    vault_ok(serde_json::json!({
        "kind": "contact",
        "id": args.get("id").cloned().unwrap_or(Value::Null),
        "fields": fields,
    }))
}

fn agent_script_note_op(request: &Value) -> Result<Value, String> {
    let usable: Vec<String> = request
        .get("usableTabIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let hidden: Vec<String> = request
        .get("hiddenOwners")
        .and_then(Value::as_str)
        .map(|text| text.to_string())
        .into_iter()
        .collect();
    let hidden_owners: Vec<String> = request
        .get("hiddenOwners")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let _ = hidden;
    let reload = get_str(request, "reloadRetry").unwrap_or("");
    if usable.is_empty() && hidden_owners.is_empty() && request.get("tabCount").and_then(Value::as_i64) == Some(0) {
        return string_result(&format!(
            "a script that ran with evaluate can still run in this page or in data that this site keeps in the browser. Reload this page {reload}"
        ));
    }
    let mut steps: Vec<String> = Vec::new();
    if !usable.is_empty() {
        let noun = if usable.len() == 1 { "tab" } else { "tabs" };
        let pronoun = if usable.len() == 1 { "it" } else { "them" };
        steps.push(format!(
            "Close {noun} {} with close_tab, or navigate {pronoun} to another site.",
            usable.join(", ")
        ));
    }
    if !hidden_owners.is_empty() {
        steps.push(format!(
            "Ask the user to close {} on this site in the Browser panel. list_tabs does not show tabs of other agents or of the user.",
            hidden_owners.join(", ")
        ));
    }
    string_result(&format!(
        "a script that ran with evaluate can still run in another open tab of this site. {} Then reload this page {reload}",
        steps.join(" ")
    ))
}

fn agent_script_tab_owner_op(request: &Value) -> Result<Value, String> {
    let owner = get_str(request, "ownerAgentId").map(|text| text.to_string());
    let agent_id = get_str(request, "agentId").unwrap_or("");
    let owner_name = get_str(request, "ownerName").map(|text| text.to_string());
    let text = match owner.as_deref() {
        None => "a tab that the user opened".to_string(),
        Some(id) if id == agent_id => "a tab of another chat of this agent".to_string(),
        Some(_) => match owner_name {
            Some(name) if !name.is_empty() => format!("a tab of the agent {}", serde_json::to_string(&name).unwrap_or_default()),
            _ => "a tab of another agent".to_string(),
        },
    };
    string_result(&text)
}

fn approval_reply_op(request: &Value) -> Result<Value, String> {
    let method = get_str(request, "method").unwrap_or("");
    let accept = get_bool(request, "decisionAccept");
    let rejection = get_str(request, "rejection").unwrap_or("");
    let value: Value = if method == "item/permissions/requestApproval" {
        if accept {
            let permissions = request.get("permissions").cloned().unwrap_or_else(|| serde_json::json!({}));
            serde_json::json!({ "permissions": permissions, "scope": "turn" })
        } else {
            serde_json::json!({ "permissions": {}, "scope": "turn" })
        }
    } else if method == "applyPatchApproval" || method == "execCommandApproval" {
        if accept {
            serde_json::json!({ "decision": "approved" })
        } else {
            serde_json::json!({ "decision": { "denied": { "rejection": rejection } } })
        }
    } else if accept {
        serde_json::json!({ "decision": "accept" })
    } else {
        serde_json::json!({ "decision": "decline" })
    };
    string_result(&value.to_string())
}

fn owner_card_call_op(request: &Value) -> Result<Value, String> {
    if !get_bool(request, "answerBeforePresent") || !get_bool(request, "isDynamicToolCall") {
        return string_result("");
    }
    let thread_id = get_str(request, "threadId").unwrap_or("");
    let turn_id = get_str(request, "turnId").unwrap_or("");
    let tool = get_str(request, "tool").unwrap_or("");
    let agent_id = get_str(request, "agentId").unwrap_or("");
    let command = request.get("command").cloned().unwrap_or(Value::Null);
    let reason = request.get("reason").cloned().unwrap_or(Value::Null);
    let arguments = request.get("arguments").cloned().unwrap_or(Value::Null);
    let scope = serde_json::json!([agent_id, thread_id, turn_id, tool]);
    let card = serde_json::json!([command, reason]);
    let key = serde_json::json!([agent_id, thread_id, turn_id, tool, arguments, card]);
    let value = serde_json::json!({
        "key": key.to_string(),
        "scope": scope.to_string(),
        "threadId": thread_id,
        "turnId": turn_id,
    });
    string_result(&value.to_string())
}

fn answered_ui_block_state_op(request: &Value) -> Result<Value, String> {
    let has_response = request.get("response").is_some_and(|value| !value.is_null());
    let mut state = serde_json::Map::new();
    if has_response {
        state.insert("status".to_string(), Value::String("answered".to_string()));
        state.insert("response".to_string(), request.get("response").cloned().unwrap_or(Value::Null));
    } else {
        state.insert("status".to_string(), Value::String("closed".to_string()));
    }
    let outcome = get_str(request, "outcome").unwrap_or("");
    if !outcome.trim().is_empty() {
        state.insert("outcome".to_string(), Value::String(outcome.to_string()));
    }
    if get_bool(request, "includeAutoAnswer")
        && let Some(auto) = request.get("autoAnswer").and_then(Value::as_object).cloned() {
            let mut done_auto = auto;
            done_auto.insert("done".to_string(), Value::Bool(true));
            state.insert("autoAnswer".to_string(), Value::Object(done_auto));
        }
    if get_bool(request, "includeSender") {
        state.insert("respondedBy".to_string(), request.get("sender").cloned().unwrap_or(Value::Null));
    }
    state.insert(
        "respondedAt".to_string(),
        Value::String(get_str(request, "respondedAt").unwrap_or("").to_string()),
    );
    string_result(&Value::Object(state).to_string())
}

fn ui_block_answer_op(request: &Value) -> Result<Value, String> {
    if request.get("read").is_none_or(Value::is_null) {
        return string_result("none");
    }
    if request.get("validated").is_none_or(Value::is_null) {
        return string_result("invalid");
    }
    if get_bool(request, "hasResponder") && !get_bool(request, "responderPrivileged") && get_bool(request, "privileged") {
        return string_result("forbidden");
    }
    string_result("ok")
}

fn ar_op_local_question(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let matched = flag("isSecret") || flag("idDiffers") || flag("optionsDiffer");
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(matched));
    Ok(Value::Object(result))
}

fn ar_op_surface_prompt(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("hasThreadId")
        || !flag("hasTurnId")
        || !flag("hasAgentId")
        || !flag("questionsValid")
        || flag("messagingThread")
        || flag("messagingRequestTurn")
    {
        "empty"
    } else {
        "proceed"
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn ar_op_surface_mcp_elicitation(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("hasOwner") || !flag("hasQuestions") {
        "decline"
    } else if flag("consentWithoutAsking") {
        "consent"
    } else if flag("messagingThread") || flag("messagingRequestTurn") {
        "messaging"
    } else {
        "proceed"
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn ar_op_surface_prompt_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let problem = record
        .get("problem")
        .and_then(Value::as_str)
        .map(|text| text.to_string());
    let code = if problem.is_some() {
        "invalidProblem"
    } else if !flag("hasThreadId")
        || !flag("hasTurnId")
        || !flag("hasAgentId")
        || !flag("hasPublicThreadId")
    {
        "invalidPlain"
    } else if flag("messagingThread") {
        "messagingThread"
    } else if flag("messagingRequestTurn") {
        "messagingRequestTurn"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert(
        "problem".to_string(),
        problem.map(Value::String).unwrap_or(Value::Null),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ar_op_cancel_request_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let prompt_for_client = flag("promptForClient") && !flag("promptDetached");
    let prompt_action = if !prompt_for_client {
        "none"
    } else if flag("providerStoppedWaiting") && flag("detachOk") {
        "detachOnly"
    } else {
        "expire"
    };
    let approval_present = flag("approvalPresent");
    let mut takeover_actions: Vec<Value> = Vec::new();
    if let Some(takeovers) = record.get("takeovers").and_then(Value::as_array) {
        for takeover in takeovers {
            let matches = takeover.get("matches") == Some(&Value::Bool(true));
            let detached = takeover.get("detached") == Some(&Value::Bool(true));
            let released = takeover.get("released") == Some(&Value::Bool(true));
            let action = if matches && !detached && !released {
                if flag("providerStoppedWaiting") {
                    "release"
                } else {
                    "resolveCancel"
                }
            } else {
                "none"
            };
            takeover_actions.push(Value::String(action.to_string()));
        }
    }
    let changed = prompt_action != "none" || approval_present;
    let mut out = Map::new();
    out.insert(
        "promptAction".to_string(),
        Value::String(prompt_action.to_string()),
    );
    out.insert("approvalPresent".to_string(), Value::Bool(approval_present));
    out.insert("takeoverActions".to_string(), Value::Array(takeover_actions));
    out.insert("changed".to_string(), Value::Bool(changed));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ar_op_clear_for_turn(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let completed = record.get("completed") == Some(&Value::Bool(true));
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let mut expire_prompts: Vec<Value> = Vec::new();
    if let Some(prompts) = record.get("prompts").and_then(Value::as_array) {
        for prompt in prompts {
            let skip = !flag_of(prompt, "threadMatch")
                || !flag_of(prompt, "turnMatch")
                || (completed && flag_of(prompt, "outlives"));
            expire_prompts.push(Value::Bool(!skip));
        }
    }
    let mut cancel_approvals: Vec<Value> = Vec::new();
    if let Some(approvals) = record.get("approvals").and_then(Value::as_array) {
        for approval in approvals {
            cancel_approvals.push(Value::Bool(
                flag_of(approval, "threadMatch") && flag_of(approval, "turnOk"),
            ));
        }
    }
    let mut resolve_takeovers: Vec<Value> = Vec::new();
    if let Some(takeovers) = record.get("takeovers").and_then(Value::as_array) {
        for takeover in takeovers {
            let skip = !flag_of(takeover, "threadMatch")
                || !flag_of(takeover, "turnMatch")
                || (completed && flag_of(takeover, "skipByCompleted"));
            resolve_takeovers.push(Value::Bool(!skip));
        }
    }
    let mut delete_held: Vec<Value> = Vec::new();
    if let Some(held) = record.get("held").and_then(Value::as_array) {
        for entry in held {
            delete_held.push(Value::Bool(
                flag_of(entry, "threadMatch") && flag_of(entry, "turnMatch"),
            ));
        }
    }
    let mut out = Map::new();
    out.insert("expirePrompts".to_string(), Value::Array(expire_prompts));
    out.insert("cancelApprovals".to_string(), Value::Array(cancel_approvals));
    out.insert(
        "resolveTakeovers".to_string(),
        Value::Array(resolve_takeovers),
    );
    out.insert("deleteHeld".to_string(), Value::Array(delete_held));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ar_op_surface_approval_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("threadPresent") && flag("turnPresent") && flag("agentPresent") {
        "proceed"
    } else {
        "malformed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ar_op_waits_for_person(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let mut waits = false;
    if let Some(prompts) = record.get("prompts").and_then(Value::as_array) {
        for prompt in prompts {
            if flag_of(prompt, "agentMatches")
                && flag_of(prompt, "turnMatches")
                && flag_of(prompt, "detachedUndefined")
                && flag_of(prompt, "autoAnswerUndefined")
                && flag_of(prompt, "subagentNotTrue")
            {
                waits = true;
            }
        }
    }
    if let Some(approvals) = record.get("approvals").and_then(Value::as_array) {
        for approval in approvals {
            if flag_of(approval, "agentMatches") && flag_of(approval, "turnMatches") {
                waits = true;
            }
        }
    }
    if let Some(takeovers) = record.get("takeovers").and_then(Value::as_array) {
        for takeover in takeovers {
            if flag_of(takeover, "agentMatches")
                && flag_of(takeover, "turnMatches")
                && flag_of(takeover, "notDetached")
                && flag_of(takeover, "notReleased")
                && flag_of(takeover, "subagentNotTrue")
            {
                waits = true;
            }
        }
    }
    let mut out = Map::new();
    out.insert("waits".to_string(), Value::Bool(waits));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ar_op_has_attention(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let mut has = false;
    if let Some(prompts) = record.get("prompts").and_then(Value::as_array) {
        for prompt in prompts {
            if flag_of(prompt, "notDetached") && flag_of(prompt, "threadMatch") && flag_of(prompt, "turnMatch") {
                has = true;
            }
        }
    }
    if let Some(approvals) = record.get("approvals").and_then(Value::as_array) {
        for approval in approvals {
            if flag_of(approval, "threadMatch") && flag_of(approval, "turnMatch") {
                has = true;
            }
        }
    }
    if let Some(takeovers) = record.get("takeovers").and_then(Value::as_array) {
        for takeover in takeovers {
            if flag_of(takeover, "notReleased") && flag_of(takeover, "threadMatch") && flag_of(takeover, "turnMatch") {
                has = true;
            }
        }
    }
    let mut out = Map::new();
    out.insert("has".to_string(), Value::Bool(has));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

const RELOAD_AND_RETRY: &str = r#"with navigate direction=reload, not with evaluate or by opening its address again, and call submit_secret again."#;
const MESSAGING_QUESTION_REFUSED: &str = r#"This conversation is in an external chat, where nobody can answer a question card. Ask the question in your answer: the person replies in the conversation."#;
const MESSAGING_REQUEST_CARD_REFUSED: &str = r#"This request came from an external chat (Slack, Discord, Telegram or WhatsApp) through another agent, and nobody can answer a card here. Decide on your own and continue. When only the OpenBot user can unblock you, such as a sign-in, a key or a password, stop and say in your answer exactly what the OpenBot user must do in OpenBot."#;
const TAKEOVER_TAB_ID_MISSING: &str = r#"Give tabId: the id of the tab, from open or list_tabs."#;
const TAKEOVER_TAB_OF_OTHER_CHAT: &str = r#"This chat cannot use this tab. Open the page in this chat with open, then call this tool with the new tabId."#;
const TAKEOVER_ALREADY_WAITING: &str = r#"A takeover of this tab already waits for the user. Wait for it to return."#;
const VAULT_UNAVAILABLE: &str = r#"No Vault is available on this computer. Ask the user."#;
const ROUTINE_SAVED_LOGIN_NOT_FILLED: &str = r#"This is a routine run, so nobody can answer a password card. When this text says how to correct the call, correct it and call submit_secret again with the loginId. Else stop the sign-in and say in your report that the user must sign in, and why OpenBot did not fill the saved login. Do not call submit_secret without loginId or request_takeover."#;
const NO_LOGIN_FOR_SITE: &str = r#"No saved login is for the site of this page. A login fits only the site of a website saved in it, with its subdomains, and a sign-in page can be on a different site than the service. When the user says that a login for this account is saved, tell them what to check. In a password manager: add the address of this sign-in page as a website of the login, and keep the login where they share logins with OpenBot; the page of each password manager in Marketplace shows where. In the OpenBot Vault, a login has one website: save a second login for the address of this sign-in page in Server settings > Vault, and let this agent use the login under Agents. Until then, continue as for a site with no saved login."#;
const VAULT_LOGIN_ADD_FIELDS: &str = r#"A new login needs website and password. When you do not have the password, call request_vault_item kind=login."#;
const VAULT_PASSWORD_EXTERNAL_REFUSED: &str = r#"You cannot save a password in an external chat. Ask the user to add it in Server settings > Vault."#;
const VAULT_PASSWORD_PERSON_ONLY: &str = r#"Only a person's message, in your OpenBot chat or a thread they opened, can save a password or a two-step key. Ask the user to add it in Server settings > Vault."#;
const VAULT_TWO_STEP_KEY_INVALID: &str = r#"twoStepKey is not an authenticator setup key. Give the base32 key (at least 16 characters) or the otpauth://totp/ link that the site shows with its QR code."#;
const VAULT_CARD_ADD_REFUSED: &str = r#"You cannot add a card: its number comes only from the user. Call request_vault_item kind=card. In a Slack, Discord or Telegram chat, ask the user to add it in Server settings > Vault."#;
const LINK_UNAVAILABLE: &str = r#"Link is not connected. Ask the user to connect Link in Server settings > Vault > Cards, or use a saved card."#;
const NEAR_UNAVAILABLE: &str = r#"The NEAR Intents wallet is not ready. Ask the user to set it up or unfreeze it in Server settings > Vault > Crypto."#;
const TYPED_PASSWORD_NOT_SAVED: &str = r#"The password was not saved in the Vault: the secure input did not complete. Tell the user in one short sentence that the password was not saved."#;
const CODE_FIELDS_TEXT: &str = r#"A code field has autocomplete="one-time-code", or is a text, tel, or number input with a word such as otp, totp, authentication code, or verification code in its id, name, aria-label, placeholder, title, or label, or a field named "code" or "passcode" whose form, or the nearest part of the page around it, shows text that names an authenticator app and no email or SMS. Its name and label have no backup, recovery, mail, phone, SMS, name, label, promo, coupon, voucher, discount, gift, invite, referral, zip, postal, country, card, CVC, CVV, or CSC word."#;

fn truthy(value: Option<&Value>) -> bool {
    !js_falsy(value)
}

fn js_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

fn tool_text_result(text: &str, success: bool) -> Value {
    let mut item = Map::new();
    item.insert("type".to_string(), Value::String("inputText".to_string()));
    item.insert("text".to_string(), Value::String(text.to_string()));
    let mut out = Map::new();
    out.insert("success".to_string(), Value::Bool(success));
    out.insert("contentItems".to_string(), Value::Array(vec![Value::Object(item)]));
    Value::Object(out)
}

fn welcome_answer_text(request: &Value) -> String {
    let questions = request.get("questions").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    if questions.len() != 1 {
        return String::new();
    }
    let Some(question) = questions[0].as_object() else {
        return String::new();
    };
    if truthy(question.get("isSecret")) {
        return String::new();
    }
    let Some(resolution) = request.get("resolution").and_then(Value::as_object) else {
        return String::new();
    };
    if resolution.get("status").and_then(Value::as_str) != Some("answered") {
        return String::new();
    }
    let Some(question_id) = question.get("id").and_then(Value::as_str) else {
        return String::new();
    };
    let Some(response) = resolution
        .get("responses")
        .and_then(Value::as_object)
        .and_then(|responses| responses.get(question_id))
        .and_then(Value::as_object)
    else {
        return String::new();
    };
    if response.get("status").and_then(Value::as_str) != Some("answered") {
        return String::new();
    }
    let Some(answers) = response.get("answers") else {
        return String::new();
    };
    if js_falsy(Some(answers)) {
        return String::new();
    }
    let joined = match answers {
        Value::Array(items) => items.iter().map(js_string).collect::<Vec<_>>().join(", "),
        other => js_string(other),
    };
    joined.trim().to_string()
}

fn tab_owner_label(owner_id: Option<&str>, agent_id: &str, owner_name: Option<&str>) -> String {
    match owner_id {
        None => "a tab that the user opened".to_string(),
        Some(id) if id == agent_id => "a tab of another chat of this agent".to_string(),
        Some(_) => match owner_name {
            Some(name) if !name.is_empty() => {
                format!("a tab of the agent {}", serde_json::to_string(name).unwrap_or_default())
            }
            _ => "a tab of another agent".to_string(),
        },
    }
}

fn agent_script_note_text(tab_count: usize, usable: &[String], hidden: &[String], reload: &str) -> String {
    if tab_count == 0 {
        return format!(
            "a script that ran with evaluate can still run in this page or in data that this site keeps in the browser. Reload this page {reload}"
        );
    }
    let mut steps: Vec<String> = Vec::new();
    if !usable.is_empty() {
        let noun = if usable.len() == 1 { "tab" } else { "tabs" };
        let pronoun = if usable.len() == 1 { "it" } else { "them" };
        steps.push(format!(
            "Close {noun} {} with close_tab, or navigate {pronoun} to another site.",
            usable.join(", ")
        ));
    }
    if !hidden.is_empty() {
        steps.push(format!(
            "Ask the user to close {} on this site in the Browser panel. list_tabs does not show tabs of other agents or of the user.",
            hidden.join(", ")
        ));
    }
    format!(
        "a script that ran with evaluate can still run in another open tab of this site. {} Then reload this page {reload}",
        steps.join(" ")
    )
}

fn agent_script_note_from_tabs(request: &Value) -> String {
    let tabs = request.get("tabs").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let agent_id = get_str(request, "agentId").unwrap_or("");
    let reload = get_str(request, "reloadRetry").filter(|text| !text.is_empty()).unwrap_or(RELOAD_AND_RETRY);
    let mut usable: Vec<String> = Vec::new();
    let mut hidden: Vec<String> = Vec::new();
    for tab in tabs {
        let tab_id = match tab.get("tabId") {
            Some(Value::String(text)) => Some(text.clone()),
            None | Some(Value::Null) => None,
            Some(_) => Some(String::new()),
        };
        if let Some(id) = tab_id {
            usable.push(id);
        } else {
            let owner_id = tab.get("ownerAgentId").and_then(Value::as_str);
            let owner_name = tab.get("ownerName").and_then(Value::as_str);
            let label = tab_owner_label(owner_id, agent_id, owner_name);
            if !hidden.contains(&label) {
                hidden.push(label);
            }
        }
    }
    agent_script_note_text(tabs.len(), &usable, &hidden, reload)
}

fn vault_logins_answer(request: &Value) -> Result<String, String> {
    let logins = request.get("logins").cloned().unwrap_or(Value::Null);
    let unreadable = request.get("unreadable").filter(|value| !value.is_null());
    let mut answer = Map::new();
    if let Some(sources) = unreadable {
        let names: Vec<String> = sources
            .as_array()
            .map(|items| items.iter().map(js_string).collect())
            .unwrap_or_default();
        answer.insert("connected".to_string(), Value::Bool(true));
        answer.insert("logins".to_string(), logins);
        answer.insert("unreadable".to_string(), sources.clone());
        answer.insert(
            "next".to_string(),
            Value::String(format!(
                "OpenBot could not read the saved logins of {}, so this list can be incomplete. Tell the user which of them could not be read: the page of each password manager in Marketplace shows what to do. Use a listed login only when it is the account for the task; else use submit_secret without loginId.",
                names.join(", ")
            )),
        );
    } else if logins.is_null() {
        answer.insert("connected".to_string(), Value::Bool(false));
        answer.insert("logins".to_string(), Value::Array(Vec::new()));
        answer.insert(
            "next".to_string(),
            Value::String("No password vault is connected. Use submit_secret without loginId.".to_string()),
        );
    } else {
        let empty = logins.as_array().is_some_and(|items| items.is_empty());
        answer.insert("connected".to_string(), Value::Bool(true));
        answer.insert("logins".to_string(), logins);
        if empty {
            answer.insert("next".to_string(), Value::String(NO_LOGIN_FOR_SITE.to_string()));
        }
    }
    Ok(Value::Object(answer).to_string())
}

fn vault_items_answer(request: &Value) -> String {
    let result = request.get("result").cloned().unwrap_or(Value::Null);
    let mut answer = Map::new();
    if result.is_null() {
        answer.insert("available".to_string(), Value::Bool(false));
        answer.insert("logins".to_string(), Value::Array(Vec::new()));
        answer.insert("cards".to_string(), Value::Array(Vec::new()));
        answer.insert("contacts".to_string(), Value::Array(Vec::new()));
        answer.insert(
            "next".to_string(),
            Value::String("No Vault is available. Ask the user, or use request_takeover.".to_string()),
        );
    } else {
        answer.insert("available".to_string(), Value::Bool(true));
        if let Some(record) = result.as_object() {
            for (key, value) in record {
                answer.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Object(answer).to_string()
}

fn browser_takeover_message(request: &Value) -> Result<String, String> {
    let code = get_str(request, "code").ok_or_else(invalid)?;
    let vault_skipped = get_str(request, "vaultSkipped");
    let fallback = vault_skipped.unwrap_or("OpenBot did not fill a saved login: no password manager is connected.");
    let message = match code {
        "messagingRequest" => MESSAGING_REQUEST_CARD_REFUSED.to_string(),
        "routineSavedLogin" => format!("{fallback} {ROUTINE_SAVED_LOGIN_NOT_FILLED}"),
        "withCode" => format!("{fallback} Correct the call, or use request_takeover so that the user signs in."),
        "httpSecret" => format!(
            "{fallback} On an HTTP page, OpenBot fills only a saved login. Use request_takeover so that the user signs in."
        ),
        "agentScriptLogin" => format!(
            "{} When OpenBot still does not fill the saved login, call submit_secret without loginId so that the user types the password, or use request_takeover.",
            vault_skipped.unwrap_or("undefined")
        ),
        "routineFillFailed" => {
            let login_id = get_str(request, "vaultLoginId").unwrap_or("");
            let failure = match get_str(request, "secureInputFailed") {
                Some(reason) if !reason.is_empty() => format!(" {reason}"),
                _ => String::new(),
            };
            format!("OpenBot could not finish filling saved login {login_id}.{failure} {ROUTINE_SAVED_LOGIN_NOT_FILLED}")
        }
        "vaultFilledLogin" => format!(
            "OpenBot filled saved login {}; the user did not type it.",
            get_str(request, "vaultLoginId").unwrap_or("")
        ),
        "noVaultPasswordSaved" => "The password was not saved: no Vault is available.".to_string(),
        "passwordNotSavedInVault" => "The password was not saved in the Vault.".to_string(),
        "typedPasswordSaved" => format!(
            "The user saved this password in the Vault as login {} ({}).",
            get_str(request, "id").unwrap_or(""),
            get_str(request, "name").unwrap_or("")
        ),
        "vaultReadFailed" => "The Vault could not be read. Ask the user, or use request_takeover.".to_string(),
        "loginListReadFailed" => "The shared password vault could not be read. Use submit_secret without loginId.".to_string(),
        "requestVaultExternal" => "request_vault_item does not work in a Slack, Discord or Telegram chat. Ask the user to add the item in Server settings > Vault.".to_string(),
        "deleteItemMissing" => "No Vault item has this id. Call list_vault_items.".to_string(),
        "linkCardMissing" => "Link has no approved card with this id. Call request_link_payment first.".to_string(),
        "takeoverTabIdMissing" => TAKEOVER_TAB_ID_MISSING.to_string(),
        "takeoverOtherChat" => TAKEOVER_TAB_OF_OTHER_CHAT.to_string(),
        "takeoverAlreadyWaiting" => TAKEOVER_ALREADY_WAITING.to_string(),
        "vaultUnavailable" => VAULT_UNAVAILABLE.to_string(),
        "vaultPasswordExternalRefused" => VAULT_PASSWORD_EXTERNAL_REFUSED.to_string(),
        "vaultPasswordPersonOnly" => VAULT_PASSWORD_PERSON_ONLY.to_string(),
        "linkUnavailable" => LINK_UNAVAILABLE.to_string(),
        "nearUnavailable" => NEAR_UNAVAILABLE.to_string(),
        "typedPasswordNotSaved" => TYPED_PASSWORD_NOT_SAVED.to_string(),
        "vaultFillUnreadable" => "OpenBot did not fill a saved login: the password manager could not be read.".to_string(),
        "vaultFailure" => match get_str(request, "message") {
            Some(message) => message.to_string(),
            None => format!("The Vault item could not be {}d.", get_str(request, "action").unwrap_or("")),
        },
        _ => return Err(invalid()),
    };
    Ok(message)
}

fn near_payment_message(request: &Value) -> Result<String, String> {
    let code = get_str(request, "code").ok_or_else(invalid)?;
    let message = match code {
        "notReady" => NEAR_UNAVAILABLE.to_string(),
        "messaging" => "request_near_payment does not work for a request from a Slack, Discord or Telegram chat. Ask the user to start the payment in the OpenBot chat.".to_string(),
        "refused" => format!(
            "NEAR payment refused: {} Do not try again; tell the user.",
            get_str(request, "message").unwrap_or("")
        ),
        "declined" => "The owner declined this NEAR payment. Do not ask again; tell the user.".to_string(),
        "failed" => format!("NEAR payment failed: {}", get_str(request, "message").unwrap_or("")),
        _ => return Err(invalid()),
    };
    Ok(message)
}

fn near_payment_next(request: &Value) -> String {
    let status = get_str(request, "status").unwrap_or("");
    if status == "paid" {
        if get_bool(request, "hasTransactionHash") {
            "Go back to the site and continue.".to_string()
        } else {
            "The payment is settled. Some payments have no public NEAR transaction hash; this is normal. Do not tell the user that the payment is not confirmed. Go back to the site and continue.".to_string()
        }
    } else if status == "uncertain" {
        "Do not pay again. OpenBot finishes this payment; tell the user to check the wallet in Server settings > Vault > Crypto.".to_string()
    } else {
        "Do not try again; tell the user.".to_string()
    }
}

fn link_payment_message(request: &Value) -> Result<String, String> {
    let code = get_str(request, "code").ok_or_else(invalid)?;
    let message = match code {
        "notConnected" => LINK_UNAVAILABLE.to_string(),
        "failed" => format!("Link payment failed: {}", get_str(request, "message").unwrap_or("")),
        "cardFailed" => format!("Link card failed: {}", get_str(request, "message").unwrap_or("")),
        "cardMissing" => "Link has no approved card with this id. Call request_link_payment first.".to_string(),
        _ => return Err(invalid()),
    };
    Ok(message)
}

fn link_payment_next(request: &Value) -> String {
    if get_bool(request, "approved") {
        "Take a fresh snapshot of the checkout and call fill_card with this cardId.".to_string()
    } else {
        "Do not ask Link again for this purchase. Tell the user.".to_string()
    }
}

fn text_op(request: &Value) -> Result<Value, String> {
    let kind = get_str(request, "kind").ok_or_else(invalid)?;
    let text = match kind {
        "reloadAndRetry" => RELOAD_AND_RETRY.to_string(),
        "noLoginForSite" => NO_LOGIN_FOR_SITE.to_string(),
        "messagingQuestionRefused" => MESSAGING_QUESTION_REFUSED.to_string(),
        "messagingRequestCardRefused" => MESSAGING_REQUEST_CARD_REFUSED.to_string(),
        "routineSavedLoginNotFilled" => ROUTINE_SAVED_LOGIN_NOT_FILLED.to_string(),
        "twoStepKeyInvalid" => VAULT_TWO_STEP_KEY_INVALID.to_string(),
        "loginAddFields" => VAULT_LOGIN_ADD_FIELDS.to_string(),
        "cardAddRefused" => VAULT_CARD_ADD_REFUSED.to_string(),
        "welcomeAnswerText" => welcome_answer_text(request),
        "agentScriptNote" => agent_script_note_from_tabs(request),
        "vaultLoginsAnswer" => vault_logins_answer(request)?,
        "vaultItemsAnswer" => vault_items_answer(request),
        "browserTakeoverMessage" => browser_takeover_message(request)?,
        "nearPaymentMessage" => near_payment_message(request)?,
        "nearPaymentNext" => near_payment_next(request),
        "nearPaymentState" => match get_str(request, "status") {
            Some("paid") => "paid".to_string(),
            Some("declined") => "rejected".to_string(),
            Some("failed") => "failed".to_string(),
            _ => "uncertain".to_string(),
        },
        "linkPaymentMessage" => link_payment_message(request)?,
        "linkPaymentNext" => link_payment_next(request),
        _ => return Err(invalid()),
    };
    string_result(&text)
}

fn vault_fill_skip_op(request: &Value) -> Result<Value, String> {
    let reason = get_str(request, "reason").ok_or_else(invalid)?;
    let login_id = get_str(request, "loginId");
    let login = get_str(request, "login");
    let note: String;
    let mut card: Option<&str> = None;
    let mut logged_login: Option<&str> = None;
    match reason {
        "agent-scripted-origin" => {
            note = get_str(request, "note").unwrap_or("").to_string();
            if get_bool(request, "savedLoginSkipped") {
                logged_login = login_id;
                card = Some("agent-script");
            }
        }
        "field-kind" => {
            note = if get_bool(request, "withCode") {
                format!("the field target is not a password input, or the code targets are not code fields. {CODE_FIELDS_TEXT}")
            } else if get_str(request, "kind") == Some("password") {
                "the field target is not a password input.".to_string()
            } else {
                format!("the field targets are not code fields. {CODE_FIELDS_TEXT}")
            };
            logged_login = login_id;
            card = Some("field-kind");
        }
        "other-username" => {
            note = "the only saved login for this site has another username than this sign-in, so the user types the password. When the sign-in is for that saved account, call list_logins and use its loginId.".to_string();
        }
        "no-login" => {
            note = "no saved login matches this site, or several match and the call has no loginId from list_logins.".to_string();
            if get_bool(request, "several") {
                card = Some("login-choice");
            }
        }
        "unknown-login" => {
            let login_id_value = login.unwrap_or("");
            note = format!(
                "no saved login for this site has the id {login_id_value}. Call list_logins and give the id of a login exactly as list_logins shows it, with its prefix, for example openbot:."
            );
            logged_login = login;
            if get_bool(request, "otherLogins") {
                card = Some("login-choice");
            }
        }
        "no-secret" => {
            let login_id_value = login.unwrap_or("");
            let what = if get_str(request, "kind") == Some("password") { "password" } else { "authenticator key" };
            note = format!("saved login {login_id_value} has no {what} for this site.");
            logged_login = login;
            if !get_bool(request, "listUnread") {
                card = Some("no-secret");
            }
        }
        "no-code" => {
            let login_id_value = login.unwrap_or("");
            note = format!("saved login {login_id_value} has no authenticator key for this site.");
            logged_login = login;
        }
        "vault-unreadable" => {
            note = "the password manager could not be read.".to_string();
            card = Some("vault-unreadable");
        }
        _ => return Err(invalid()),
    }
    let mut out = Map::new();
    out.insert(
        "skipped".to_string(),
        Value::String(format!("OpenBot did not fill a saved login: {note}")),
    );
    out.insert(
        "card".to_string(),
        card.map_or(Value::Null, |value| Value::String(value.to_string())),
    );
    out.insert(
        "loginId".to_string(),
        logged_login.map_or(Value::Null, |value| Value::String(value.to_string())),
    );
    Ok(Value::Object(out))
}

fn result_op(request: &Value) -> Result<Value, String> {
    let kind = get_str(request, "kind").ok_or_else(invalid)?;
    match kind {
        "refusal" => {
            let code = get_str(request, "code").unwrap_or("");
            let text = match code {
                "invalidProblem" => format!(
                    "OpenBot could not create a user question: {} Correct the arguments and retry.",
                    get_str(request, "problem").unwrap_or("")
                ),
                "invalidPlain" => "OpenBot could not create a user question.".to_string(),
                "messagingThread" => MESSAGING_QUESTION_REFUSED.to_string(),
                "messagingRequestTurn" => MESSAGING_REQUEST_CARD_REFUSED.to_string(),
                "invalidBlock" => "OpenBot could not show this block.".to_string(),
                _ => return Err(invalid()),
            };
            Ok(tool_text_result(&text, false))
        }
        "toolText" => {
            let text = get_str(request, "text").ok_or_else(invalid)?;
            Ok(tool_text_result(text, get_bool(request, "success")))
        }
        "mcpMessaging" => {
            let mut out = Map::new();
            out.insert("action".to_string(), Value::String("cancel".to_string()));
            out.insert("content".to_string(), Value::Null);
            if get_bool(request, "allow") {
                let mut meta = Map::new();
                meta.insert(
                    "codex_approval_cancellation_reason".to_string(),
                    Value::String("non_interactive".to_string()),
                );
                out.insert("_meta".to_string(), Value::Object(meta));
            } else {
                out.insert("_meta".to_string(), Value::Null);
            }
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

fn credits_hold_summary_op(request: &Value) -> Result<Value, String> {
    let calls = request.get("calls").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let images = calls
        .iter()
        .filter(|call| call.get("kind").and_then(Value::as_str) == Some("image"))
        .count();
    let videos = calls
        .iter()
        .filter(|call| call.get("kind").and_then(Value::as_str) == Some("video"))
        .count();
    let total: f64 = calls
        .iter()
        .map(|call| call.get("cost").and_then(Value::as_f64).unwrap_or(0.0))
        .sum();
    let rounded = (total * 1000.0 + 0.5).floor() / 1000.0;
    let mut out = Map::new();
    out.insert(
        "reason".to_string(),
        Value::String(if get_bool(request, "walletAllowed") { "balance" } else { "agentsOff" }.to_string()),
    );
    out.insert("images".to_string(), Value::from(images as i64));
    out.insert("videos".to_string(), Value::from(videos as i64));
    out.insert(
        "cost".to_string(),
        serde_json::Number::from_f64(rounded).map_or(Value::Null, Value::Number),
    );
    out.insert("balance".to_string(), request.get("balance").cloned().unwrap_or(Value::Null));
    out.insert("canEnable".to_string(), Value::Bool(get_bool(request, "canEnable")));
    Ok(Value::Object(out))
}

fn fill_login_choice_op(request: &Value) -> Result<Value, String> {
    let kind = get_str(request, "kind").unwrap_or("");
    let login_id = get_str(request, "loginId").filter(|text| !text.is_empty());
    let candidates: Vec<&Value> = request
        .get("candidates")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| {
                    kind == "password" || item.get("hasOneTimePassword") == Some(&Value::Bool(true))
                })
                .collect()
        })
        .unwrap_or_default();
    let only = if candidates.len() == 1 { Some(candidates[0]) } else { None };
    let normalize = |text: &str| text.trim().to_lowercase();
    let wanted = get_str(request, "username").map(normalize).unwrap_or_default();
    let saved = only
        .and_then(|candidate| candidate.get("username").and_then(Value::as_str))
        .map(normalize)
        .unwrap_or_default();
    if only.is_some() && !wanted.is_empty() && !saved.is_empty() && saved != wanted {
        return Ok(serde_json::json!({
            "chosen": Value::Null,
            "several": false,
            "otherAccount": true,
        }));
    }
    let chosen = match login_id {
        Some(id) => Some(id.to_string()),
        None => only
            .and_then(|candidate| candidate.get("id").and_then(Value::as_str))
            .map(str::to_string),
    }
    .filter(|text| !text.is_empty());
    let out = match chosen {
        Some(id) => serde_json::json!({
            "chosen": id,
            "several": false,
            "otherAccount": false,
        }),
        None => serde_json::json!({
            "chosen": Value::Null,
            "several": candidates.len() > 1,
            "otherAccount": false,
        }),
    };
    Ok(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "hasAttention" => ar_op_has_attention(&request),
        "waitsForPerson" => ar_op_waits_for_person(&request),
        "surfaceApprovalGuard" => ar_op_surface_approval_guard(&request),
        "clearForTurn" => ar_op_clear_for_turn(&request),
        "cancelRequestDecision" => ar_op_cancel_request_decision(&request),
        "surfacePromptDecision" => ar_op_surface_prompt_decision(&request),
        "surfaceMcpElicitation" => ar_op_surface_mcp_elicitation(&request),
        "surfacePrompt" => ar_op_surface_prompt(&request),
        "localQuestionNeedsOpenBot" => ar_op_local_question(&request),
        "closesForUserMessage" => bool_result(
            get_str(&request, "pendingAgentId") == get_str(&request, "agentId")
                && get_str(&request, "pendingThreadId") == get_str(&request, "publicThreadId")
                && get_str(&request, "pendingTurnId") == get_str(&request, "turnId")
                && !get_bool(&request, "saving")
                && !get_bool(&request, "detached")
                && get_str(&request, "responseKind") != Some("mcp-elicitation"),
        ),
        "outlivesTurn" => bool_result(get_bool(&request, "detachedPresent") || get_bool(&request, "subagent")),
        "plainBlock" => bool_result(
            !get_bool(&request, "vault")
                && !get_bool(&request, "apiKey")
                && !get_bool(&request, "location")
                && !get_bool(&request, "autoPresent")
                && !get_bool(&request, "anySecret"),
        ),
        "providerStopsCall" => bool_result(get_bool(&request, "detachPresent") || get_bool(&request, "answerBeforePresent")),
        "answerVia" => string_result(if get_bool(&request, "hasResponder") { "remote" } else { "local" }),
        "respondsAsAdmin" => {
            if !get_bool(&request, "hasResponder") {
                return bool_result(true);
            }
            match request.get("canAdminister").and_then(Value::as_bool) {
                Some(value) => bool_result(value),
                None => bool_result(get_bool(&request, "owner")),
            }
        }
        "creditsSum" => {
            let values = request.get("values").and_then(Value::as_array).ok_or_else(invalid)?;
            let total: f64 = values
                .iter()
                .map(|value| value.as_f64().unwrap_or(0.0))
                .sum();
            let rounded = (total * 1000.0 + 0.5).floor() / 1000.0;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                serde_json::Number::from_f64(rounded).map_or(Value::Null, Value::Number),
            );
            Ok(Value::Object(result))
        }
        "toolAnswer" => {
            let decision = get_str(&request, "decision").ok_or_else(invalid)?;
            let has_responder = get_bool(&request, "hasResponder");
            let mut answer = Map::new();
            answer.insert("decision".to_string(), Value::String(decision.to_string()));
            answer.insert(
                "via".to_string(),
                Value::String(if has_responder { "remote" } else { "local" }.to_string()),
            );
            if let Some(phone) = request.get("phone").cloned()
                && !phone.is_null()
            {
                answer.insert("phone".to_string(), phone);
            }
            if get_bool(&request, "hasChoice")
                && decision == "accept"
                && let Some(choice) = request.get("choice").cloned()
                && !choice.is_null()
            {
                answer.insert("choice".to_string(), choice);
            }
            let mut result = Map::new();
            result.insert("answer".to_string(), Value::Object(answer));
            Ok(Value::Object(result))
        }
        "httpsHostOk" => {
            let protocol = get_str(&request, "protocol").unwrap_or("");
            let hostname = get_str(&request, "hostname").unwrap_or("");
            match if protocol == "https:" && !hostname.is_empty() {
                Some(hostname.to_lowercase())
            } else {
                None
            } {
                Some(host) => string_result(&host),
                None => {
                    let mut result = Map::new();
                    result.insert("value".to_string(), Value::Null);
                    Ok(Value::Object(result))
                }
            }
        }
        "enteredVaultItem" => entered_vault_item_op(&request),
        "vaultChange" => vault_change_op(&request),
        "agentScriptNote" => agent_script_note_op(&request),
        "agentScriptTabOwner" => agent_script_tab_owner_op(&request),
        "approvalReply" => approval_reply_op(&request),
        "ownerCardCall" => owner_card_call_op(&request),
        "answeredUiBlockState" => answered_ui_block_state_op(&request),
        "uiBlockAnswer" => ui_block_answer_op(&request),
        "text" => text_op(&request),
        "vaultFillSkip" => vault_fill_skip_op(&request),
        "result" => result_op(&request),
        "creditsHoldSummary" => credits_hold_summary_op(&request),
        "fillLoginChoice" => fill_login_choice_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_attention_registry_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_attention_registry_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
