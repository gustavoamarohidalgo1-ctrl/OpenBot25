use serde_json::{Map, Value, json};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn text_or<'a>(input: &'a Map<String, Value>, key: &str, fallback: &'a str) -> &'a str {
    text(input, key).unwrap_or(fallback)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn field(input: &Map<String, Value>, key: &str) -> Value {
    input.get(key).cloned().unwrap_or(Value::Null)
}

fn value_list(input: &Map<String, Value>, key: &str) -> Vec<Value> {
    input
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

static NULL_VALUE: Value = Value::Null;

fn arg<'a>(args: &'a [Value], index: usize) -> &'a Value {
    args.get(index).unwrap_or(&NULL_VALUE)
}

fn arg_str<'a>(args: &'a [Value], index: usize) -> Option<&'a str> {
    arg(args, index).as_str()
}

fn arg_bool(args: &[Value], index: usize) -> bool {
    arg(args, index).as_bool().unwrap_or(false)
}

fn obj_or_null(value: Option<&Value>) -> Value {
    match value {
        Some(value) if value.is_object() => value.clone(),
        _ => Value::Null,
    }
}

fn text_or_null(value: Option<&Value>) -> Value {
    match value {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    }
}

fn num_or_null(value: Option<&Value>) -> Value {
    match value {
        Some(value) if value.is_number() => value.clone(),
        _ => Value::Null,
    }
}

fn parse_json_value(value: Value) -> Value {
    match value {
        Value::String(text) => serde_json::from_str(&text).unwrap_or(Value::Null),
        other => other,
    }
}

fn call_flow(run: fn(Value) -> Result<Value, String>, request: Value) -> Result<Value, String> {
    let reply = run(request)?;
    Ok(reply.get("value").cloned().unwrap_or(Value::Null))
}

fn mcp_json(op: &str, mut fields: Map<String, Value>) -> Result<Value, String> {
    fields.insert(
        "op".to_string(),
        Value::String(format!("mcpOAuthFlow.{op}")),
    );
    let value = call_flow(crate::mcp_oauth_flow::run, Value::Object(fields))?;
    Ok(parse_json_value(value))
}

fn logic_json(op: &str, mut fields: Map<String, Value>) -> Result<Value, String> {
    fields.insert(
        "op".to_string(),
        Value::String(format!("messagingOauthLogic.{op}")),
    );
    let value = call_flow(crate::messaging_oauth_logic::run, Value::Object(fields))?;
    Ok(parse_json_value(value))
}

fn turn_logic_json(op: &str, mut fields: Map<String, Value>) -> Result<Value, String> {
    fields.insert("op".to_string(), Value::String(format!("turnLogic.{op}")));
    let value = call_flow(crate::turn_logic::run, Value::Object(fields))?;
    Ok(parse_json_value(value))
}

fn item_bool(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn item_string(value: &Value, key: &str) -> Value {
    value
        .get(key)
        .filter(|entry| entry.is_string())
        .cloned()
        .unwrap_or(Value::Null)
}

fn item_array(value: &Value, key: &str) -> Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn map_array(input: &Map<String, Value>, key: &str) -> Vec<Value> {
    input
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn completion_enter(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    fields.insert("state".to_string(), arg(args, 0).clone());
    fields.insert("flow".to_string(), arg(args, 1).clone());
    fields.insert("agentId".to_string(), arg(args, 2).clone());
    fields.insert("threadId".to_string(), arg(args, 3).clone());
    fields.insert("turnId".to_string(), arg(args, 4).clone());
    fields.insert("status".to_string(), arg(args, 5).clone());
    fields.insert("now".to_string(), arg(args, 6).clone());
    fields.insert(
        "image".to_string(),
        json!({
            "model": arg(args, 7),
            "publicThreadId": arg(args, 8),
            "executionThread": arg(args, 9),
            "routineSession": arg(args, 10)
        }),
    );
    fields.insert(
        "running".to_string(),
        if arg_bool(args, 14) {
            json!({
                "startedAt": arg(args, 11),
                "sentAt": arg(args, 12),
                "firstOutputAt": arg(args, 13)
            })
        } else {
            Value::Null
        },
    );
    let result = turn_logic_json("completionEnter", fields)?;
    let steps = match result.get("noUpdateSteps") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|text| Value::String(text.to_string()))
            .collect(),
        _ => Vec::new(),
    };
    let steps_present = matches!(result.get("noUpdateSteps"), Some(Value::Array(_)));
    Ok(json!({
        "a": item_bool(&result, "noUpdateCalled"),
        "b": item_bool(&result, "taskStarted"),
        "c": item_bool(&result, "quietChannelRun"),
        "d": item_bool(&result, "needsFreshSession"),
        "e": item_bool(&result, "imageLimitRepeated"),
        "f": item_bool(&result, "contextFull"),
        "g": item_bool(&result, "limitedFound"),
        "h": steps_present,
        "l1": steps,
        "A": text_or_null(result.get("reportedFailure")),
        "B": text_or_null(result.get("reportedError")),
        "C": text_or_null(result.get("failureCause")),
        "D": text_or_null(result.get("blockedProvider")),
        "n1": num_or_null(result.get("resetsAt")),
        "e1": obj_or_null(result.get("failover")),
        "e2": obj_or_null(result.get("compactionFailure")),
        "i1": obj_or_null(result.get("imageLimitChat")),
        "m1": text_or_null(result.get("planMark")),
        "t1": obj_or_null(result.get("timing"))
    }))
}

fn item_action(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let method = text_or(input, "m", "");
    let provider = text_or(input, "p", "");
    let item = field(input, "B");
    let completed = method == "item/completed";
    let mut notify_fields = Map::new();
    notify_fields.insert("state".to_string(), field(input, "r"));
    notify_fields.insert("flow".to_string(), field(input, "q"));
    notify_fields.insert("method".to_string(), field(input, "m"));
    notify_fields.insert("provider".to_string(), field(input, "p"));
    notify_fields.insert("params".to_string(), field(input, "e"));
    notify_fields.insert("agentId".to_string(), field(input, "g"));
    notify_fields.insert("threadId".to_string(), field(input, "f"));
    notify_fields.insert("turnId".to_string(), field(input, "A"));
    notify_fields.insert("item".to_string(), item.clone());
    notify_fields.insert("running".to_string(), field(input, "run"));
    notify_fields.insert("compactionTurn".to_string(), field(input, "ct"));
    notify_fields.insert("openClientMatches".to_string(), field(input, "om"));
    notify_fields.insert("contextCompactionEvents".to_string(), field(input, "ce"));
    let notify = turn_logic_json("notificationItem", notify_fields)?;
    let written: Vec<String> = item_array(&notify, "written")
        .into_iter()
        .filter_map(|entry| entry.as_str().map(str::to_string))
        .collect();
    let item_id = item_string(&notify, "itemId");
    let item_id_text = item_id.as_str().filter(|value| !value.is_empty());
    let acted = item_bool(&notify, "acted");
    let mark_produced = item_bool(&notify, "markProduced");
    let step_check = item_bool(&notify, "stepCheck");
    let narration_branch = item_bool(&notify, "narrationBranch");
    let set_narration = item_bool(&notify, "setNarration");
    let compaction = item_bool(&notify, "compaction");
    let set_compacted = item_bool(&notify, "setCompacted");
    let mismatch = item_bool(&notify, "compactionMismatch");
    let check_deadline = item_bool(&notify, "compactionCheckDeadline");
    let clear_deadline = item_bool(&notify, "compactionClearDeadline");
    let compaction_mark = item_bool(&notify, "compactionMark");
    let observe = item_string(&notify, "observeStatus");
    let step = text_or(input, "step", "");
    let step_result = step == "result";
    let step_note = !step.is_empty();
    let react = flag(input, "react");
    let keep = flag(input, "keep");
    let rev = flag(input, "rev");
    let dfa = flag(input, "dfa");
    let workspace_present = flag(input, "E");
    let review_error = completed && provider == "codex" && rev && workspace_present && dfa;
    let mut files: Vec<Value> = map_array(input, "pf");
    files.extend(map_array(input, "fc"));
    files.extend(map_array(input, "sr"));
    let mut folders: Vec<Value> = map_array(input, "pf2");
    folders.extend(map_array(input, "sf"));
    let written_value = Value::Array(written.into_iter().map(Value::String).collect());
    let clear_narration = !narration_branch && acted && !keep;
    Ok(json!({
        "wr": written_value,
        "run": item_bool(&notify, "runs"),
        "cmd": item_string(&notify, "commandLine"),
        "fc": files,
        "fo": folders,
        "rev": review_error,
        "id": item_id,
        "fr": item_id_text.is_some() && item_bool(&notify, "failureReport"),
        "car": item_bool(&notify, "carriedHistory"),
        "mp": mark_produced,
        "act": acted,
        "rc": react,
        "sc": step_check,
        "sres": step_result,
        "snote": step_note,
        "nb": narration_branch,
        "setn": set_narration,
        "clrn": clear_narration,
        "comp": compaction,
        "setc": set_compacted,
        "mis": mismatch,
        "chk": check_deadline,
        "clr": clear_deadline,
        "obs": observe,
        "mark": compaction_mark,
        "ct": flag(input, "ct"),
        "col": item_bool(&notify, "collab"),
        "sub": item_bool(&notify, "subAgentActivity")
    }))
}

fn parse_oauth_record(value: Value) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("value".to_string(), value);
    logic_json("parseOAuthRecord", fields)
}

fn with_issued_secret_method(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let mut fields = Map::new();
    fields.insert("information".to_string(), field(input, "information"));
    fields.insert("methods".to_string(), field(input, "methods"));
    let transformed = call_flow(
        crate::mcp_oauth_flow::run,
        Value::Object({
            let mut map = fields;
            map.insert(
                "op".to_string(),
                Value::String("mcpOAuthFlow.withIssuedSecretMethod".to_string()),
            );
            map
        }),
    )?;
    let mut parse_fields = Map::new();
    parse_fields.insert("value".to_string(), transformed);
    let parsed = logic_json("parseClientInformation", parse_fields)?;
    if parsed.is_null() {
        return Ok(Value::Null);
    }
    Ok(parsed)
}

fn oauth_refresh_access_after_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let record = field(input, "record");
    let rejected = field(input, "rejected");
    let mut after_fields = Map::new();
    after_fields.insert("record".to_string(), record.clone());
    after_fields.insert("rejected".to_string(), rejected.clone());
    let after = mcp_json("oauthRefreshAccessAfter", after_fields)?;
    let mark = after
        .get("markRenewalFailure")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let value = after
        .get("value")
        .and_then(Value::as_str)
        .map_or(Value::Null, |item| Value::String(item.to_string()));
    let mut next_record = Value::Null;
    if mark {
        let mut renewal_fields = Map::new();
        renewal_fields.insert("record".to_string(), record);
        renewal_fields.insert("rejected".to_string(), rejected);
        renewal_fields.insert("nowMs".to_string(), field(input, "nowMs"));
        let renewal = mcp_json("oauthRenewalFailure", renewal_fields)?;
        let raw = renewal.get("record").cloned().unwrap_or(Value::Null);
        let parsed = parse_oauth_record(raw)?;
        if !parsed.is_null() {
            next_record = parsed;
        }
    }
    Ok(json!({ "value": value, "record": next_record }))
}

fn oauth_end_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let mut fields = Map::new();
    fields.insert("record".to_string(), field(input, "record"));
    fields.insert("rejected".to_string(), field(input, "rejected"));
    fields.insert("nowMs".to_string(), field(input, "nowMs"));
    let result = mcp_json("oauthEnd", fields)?;
    let raw_record = result.get("record").cloned().unwrap_or(Value::Null);
    let record = parse_oauth_record(raw_record)?;
    let value = result
        .get("result")
        .and_then(Value::as_str)
        .map_or(Value::Null, |item| Value::String(item.to_string()));
    Ok(json!({ "result": value, "record": record }))
}

fn oauth_scope_refusal_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let mut fields = Map::new();
    fields.insert("record".to_string(), field(input, "record"));
    fields.insert("rejected".to_string(), field(input, "rejected"));
    fields.insert("scope".to_string(), field(input, "scope"));
    let result = mcp_json("oauthScopeRefusal", fields)?;
    let raw = result.get("record").cloned().unwrap_or(Value::Null);
    parse_oauth_record(raw)
}

fn oauth_save_sign_in_app_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let mut fields = Map::new();
    fields.insert("record".to_string(), field(input, "record"));
    fields.insert("input".to_string(), field(input, "input"));
    let result = mcp_json("oauthSaveSignInApp", fields)?;
    let raw = result.get("record").cloned().unwrap_or(Value::Null);
    let record = parse_oauth_record(raw)?;
    Ok(json!({
        "invalidate": result.get("invalidate").and_then(Value::as_bool).unwrap_or(false),
        "replacedTokens": result.get("replacedTokens").and_then(Value::as_bool).unwrap_or(false),
        "record": record
    }))
}

fn oauth_remove_sign_in_app_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let mut fields = Map::new();
    fields.insert("record".to_string(), field(input, "record"));
    let result = mcp_json("oauthRemoveSignInApp", fields)?;
    let removed = result
        .get("removed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let raw = result.get("record").cloned().unwrap_or(Value::Null);
    let record = parse_oauth_record(raw)?;
    Ok(json!({ "removed": removed, "record": record }))
}

fn receive_entry(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let message = arg(args, 2);
    let existing = arg(args, 3);
    let mut gate_fields = Map::new();
    gate_fields.insert("instance".to_string(), arg(args, 0).clone());
    gate_fields.insert("platform".to_string(), arg(args, 1).clone());
    gate_fields.insert("message".to_string(), message.clone());
    gate_fields.insert("hasExisting".to_string(), Value::Bool(existing.is_object()));
    gate_fields.insert("botUserId".to_string(), arg(args, 4).clone());
    gate_fields.insert("allowedRoles".to_string(), arg(args, 5).clone());
    let gate = logic_json("receiveGate", gate_fields)?;
    let allow = item_bool(&gate, "allow");
    if !allow {
        return Ok(json!([
            false,
            false,
            false,
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null
        ]));
    }
    let selected_pings = if item_bool(&gate, "pings") {
        arg(args, 9).as_array().cloned().unwrap_or_default()
    } else {
        Vec::new()
    };
    let author_id = message
        .get("authorId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let ping = selected_pings
        .iter()
        .find(|entry| entry.get("userId").and_then(Value::as_str) == Some(author_id))
        .cloned()
        .unwrap_or(Value::Null);
    let mut route_fields = Map::new();
    route_fields.insert("instance".to_string(), arg(args, 0).clone());
    route_fields.insert("platform".to_string(), arg(args, 1).clone());
    route_fields.insert("message".to_string(), message.clone());
    route_fields.insert("existing".to_string(), existing.clone());
    route_fields.insert("pings".to_string(), Value::Array(selected_pings));
    route_fields.insert("botUserId".to_string(), arg(args, 4).clone());
    route_fields.insert("orchestratorId".to_string(), arg(args, 6).clone());
    route_fields.insert("everyMessageGroup".to_string(), arg(args, 7).clone());
    route_fields.insert("agents".to_string(), arg(args, 8).clone());
    let route = logic_json("receiveRoute", route_fields)?;
    Ok(json!([
        true,
        item_bool(&route, "skip"),
        item_bool(&route, "cancel"),
        route.get("agentId").cloned().unwrap_or(Value::Null),
        route.get("noAgentKey").cloned().unwrap_or(Value::Null),
        route.get("pingAuthor").cloned().unwrap_or(Value::Null),
        ping
    ]))
}

fn redact_embed(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let embed = arg(&args, 0).as_object().cloned().unwrap_or_default();
    let redacted = arg(&args, 1).as_object().cloned().unwrap_or_default();
    let null_or_text = |key: &str| match redacted.get(key) {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    };
    let sub_object = |key: &str, mapped: Vec<(&str, Value)>| -> Value {
        match embed.get(key) {
            Some(Value::Object(_)) => {
                let mut object = Map::new();
                for (field, value) in mapped {
                    object.insert(field.to_string(), value);
                }
                Value::Object(object)
            }
            _ => Value::Null,
        }
    };
    let fields_value = match embed.get("fields").and_then(Value::as_array) {
        Some(fields) => Value::Array(
            fields
                .iter()
                .enumerate()
                .map(|(index, field_value)| {
                    let redacted_field = redacted
                        .get("fields")
                        .and_then(Value::as_array)
                        .and_then(|items| items.get(index))
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    let original = field_value.as_object().cloned().unwrap_or_default();
                    json!({
                        "name": redacted_field.get("name").cloned().unwrap_or(Value::Null),
                        "value": redacted_field.get("value").cloned().unwrap_or(Value::Null),
                        "inline": original.get("inline").cloned().unwrap_or(Value::Null)
                    })
                })
                .collect(),
        ),
        None => Value::Null,
    };
    Ok(json!({
        "title": null_or_text("title"),
        "description": null_or_text("description"),
        "url": null_or_text("url"),
        "color": embed.get("color").cloned().unwrap_or(Value::Null),
        "timestamp": embed.get("timestamp").cloned().unwrap_or(Value::Null),
        "author": sub_object("author", vec![
            ("name", redacted.get("authorName").cloned().unwrap_or(Value::Null)),
            ("url", redacted.get("authorUrl").cloned().unwrap_or(Value::Null)),
            ("icon_url", redacted.get("authorIconUrl").cloned().unwrap_or(Value::Null))
        ]),
        "footer": sub_object("footer", vec![
            ("text", redacted.get("footerText").cloned().unwrap_or(Value::Null)),
            ("icon_url", redacted.get("footerIconUrl").cloned().unwrap_or(Value::Null))
        ]),
        "thumbnail": sub_object("thumbnail", vec![
            ("url", redacted.get("thumbnailUrl").cloned().unwrap_or(Value::Null))
        ]),
        "image": sub_object("image", vec![
            ("url", redacted.get("imageUrl").cloned().unwrap_or(Value::Null))
        ]),
        "fields": fields_value
    }))
}

fn oauth_auth_server_choice(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    fields.insert("lookup".to_string(), arg(args, 0).clone());
    fields.insert("hasMetadata".to_string(), arg(args, 1).clone());
    fields.insert("metadataResource".to_string(), arg(args, 2).clone());
    fields.insert("resource".to_string(), arg(args, 3).clone());
    fields.insert("firstAuthorizationServer".to_string(), arg(args, 4).clone());
    let choice = mcp_json("authorizationServerChoice", fields)?;
    Ok(json!([
        text_or_null(choice.get("issuer")),
        text_or_null(choice.get("discoverOrigin"))
    ]))
}

fn oauth_url_param(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    fields.insert("url".to_string(), arg(args, 0).clone());
    fields.insert("name".to_string(), arg(args, 1).clone());
    let value = call_flow(
        crate::mcp_oauth_flow::run,
        Value::Object({
            let mut map = fields;
            map.insert(
                "op".to_string(),
                Value::String("mcpOAuthFlow.urlQueryParam".to_string()),
            );
            map
        }),
    )?;
    Ok(value)
}

fn oauth_query_param(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    fields.insert("query".to_string(), arg(args, 0).clone());
    fields.insert("name".to_string(), arg(args, 1).clone());
    let value = call_flow(
        crate::mcp_oauth_flow::run,
        Value::Object({
            let mut map = fields;
            map.insert(
                "op".to_string(),
                Value::String("mcpOAuthFlow.queryParam".to_string()),
            );
            map
        }),
    )?;
    Ok(value)
}

fn messaging_connection_summary(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    for (index, key) in [
        (0, "instance"),
        (1, "record"),
        (2, "credentialsStatus"),
        (3, "values"),
        (4, "required"),
        (5, "liveState"),
        (6, "retryAt"),
        (7, "missingScopes"),
    ] {
        fields.insert(key.to_string(), arg(args, index).clone());
    }
    logic_json("connectionSummary", fields)
}

fn messaging_connection_stop_reason(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    for (index, key) in [
        (0, "instance"),
        (1, "enabled"),
        (2, "state"),
        (3, "liveIdentity"),
        (4, "credentialsStatus"),
        (5, "migratedTo"),
        (6, "relinkedEnabled"),
        (7, "relinkedConnectionId"),
    ] {
        fields.insert(key.to_string(), arg(args, index).clone());
    }
    logic_json("connectionStopReason", fields)
}

fn messaging_delegated_status(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    fields.insert("instance".to_string(), arg(args, 0).clone());
    fields.insert("requests".to_string(), arg(args, 1).clone());
    fields.insert("agents".to_string(), arg(args, 2).clone());
    let result = logic_json("delegatedStatus", fields)?;
    if result.is_null() {
        return Ok(Value::Array(vec![Value::Null, Value::Null]));
    }
    Ok(json!([
        text_or_null(result.get("key")),
        text_or_null(result.get("agent"))
    ]))
}

fn messaging_require_connection_error(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    fields.insert("platform".to_string(), arg(args, 0).clone());
    fields.insert(
        "op".to_string(),
        Value::String("messagingOauthLogic.requireConnectionError".to_string()),
    );
    call_flow(crate::messaging_oauth_logic::run, Value::Object(fields))
}

fn state_json(op: &str, mut fields: Map<String, Value>) -> Result<Value, String> {
    fields.insert(
        "op".to_string(),
        Value::String(format!("turnLifecycleState.{op}")),
    );
    let value = call_flow(crate::turn_lifecycle_state::run, Value::Object(fields))?;
    Ok(parse_json_value(value))
}

fn lifecycle_failover_clear(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let instance = arg(args, 0).clone();
    let turn_id = arg(args, 1).clone();
    let mut get_fields = Map::new();
    get_fields.insert("instance".to_string(), instance.clone());
    get_fields.insert(
        "bucket".to_string(),
        Value::String("failoverTurns".to_string()),
    );
    get_fields.insert("key".to_string(), turn_id.clone());
    let current = state_json("mapGet", get_fields)?;
    if !item_bool(&current, "movesToBackup") {
        return Ok(Value::Bool(false));
    }
    for bucket in ["openBotStops", "failoverTurns", "turnErrors", "turnCauses"] {
        let mut delete_fields = Map::new();
        delete_fields.insert("instance".to_string(), instance.clone());
        delete_fields.insert("bucket".to_string(), Value::String(bucket.to_string()));
        delete_fields.insert("key".to_string(), turn_id.clone());
        state_json("mapDelete", delete_fields)?;
    }
    Ok(Value::Bool(true))
}

fn outbound_precheck(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    for (index, key) in [
        (0, "instance"),
        (1, "platform"),
        (2, "identity"),
        (3, "named"),
        (4, "mappedChannelId"),
        (5, "embedsCount"),
        (6, "hasPostEmbeds"),
    ] {
        fields.insert(key.to_string(), arg(args, index).clone());
    }
    let result = logic_json("outboundPrecheck", fields)?;
    if let Some(error) = result.get("error").and_then(Value::as_str) {
        return Ok(json!({ "k": false, "e": error }));
    }
    Ok(json!({
        "k": true,
        "t": result.get("target").cloned().unwrap_or(Value::Null),
        "g": result.get("guildId").cloned().unwrap_or(Value::Null)
    }))
}

fn outbound_upload_done(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    for (index, key) in [
        (0, "instance"),
        (1, "fileNames"),
        (2, "skipped"),
        (3, "firstId"),
        (4, "direct"),
        (5, "targetChannelId"),
    ] {
        fields.insert(key.to_string(), arg(args, index).clone());
    }
    let result = logic_json("outboundUploadDone", fields)?;
    Ok(json!([
        result.get("rememberId").cloned().unwrap_or(Value::Null),
        result.get("rememberText").cloned().unwrap_or(Value::Null),
        result.get("result").cloned().unwrap_or(Value::Null)
    ]))
}

fn outbound_caption(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mode = arg_str(args, 1).unwrap_or("");
    let mut fields = Map::new();
    fields.insert("instance".to_string(), arg(args, 0).clone());
    fields.insert("mode".to_string(), Value::String(mode.to_string()));
    fields.insert("text".to_string(), arg(args, 2).clone());
    fields.insert("singleName".to_string(), arg(args, 3).clone());
    fields.insert("guildId".to_string(), arg(args, 4).clone());
    fields.insert("targetChannelId".to_string(), arg(args, 5).clone());
    fields.insert("direct".to_string(), arg(args, 6).clone());
    if mode == "unconfirmed" {
        fields.insert("refusalText".to_string(), arg(args, 7).clone());
        fields.insert("unconfirmedMessageId".to_string(), arg(args, 8).clone());
    } else {
        fields.insert("successId".to_string(), arg(args, 7).clone());
    }
    let result = logic_json("outboundCaption", fields)?;
    Ok(json!([
        result.get("rememberId").cloned().unwrap_or(Value::Null),
        result.get("rememberText").cloned().unwrap_or(Value::Null),
        result.get("result").cloned().unwrap_or(Value::Null)
    ]))
}

fn outbound_posted(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    for (index, key) in [
        (0, "instance"),
        (1, "text"),
        (2, "messageId"),
        (3, "guildId"),
        (4, "targetChannelId"),
        (5, "pinged"),
        (6, "direct"),
    ] {
        fields.insert(key.to_string(), arg(args, index).clone());
    }
    logic_json("outboundPosted", fields)
}

fn outbound_post_failure(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    fields.insert("instance".to_string(), arg(args, 0).clone());
    fields.insert("refusalText".to_string(), arg(args, 1).clone());
    if args.len() > 2 {
        fields.insert("filesNote".to_string(), arg(args, 2).clone());
        fields.insert("text".to_string(), arg(args, 3).clone());
        fields.insert("direct".to_string(), arg(args, 4).clone());
        fields.insert("targetChannelId".to_string(), arg(args, 5).clone());
    }
    logic_json("outboundPostFailure", fields)
}

fn outbound_finish(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    for (index, key) in [
        (0, "instance"),
        (1, "posted"),
        (2, "fileNames"),
        (3, "skipped"),
        (4, "reason"),
        (5, "text"),
    ] {
        fields.insert(key.to_string(), arg(args, index).clone());
    }
    let result = logic_json("outboundFinish", fields)?;
    Ok(json!([
        result.get("rememberId").cloned().unwrap_or(Value::Null),
        result.get("rememberText").cloned().unwrap_or(Value::Null),
        result.get("result").cloned().unwrap_or(Value::Null)
    ]))
}

const LEGACY_KEYS: &[(&str, &str)] = &[
    ("$0", "instance"),
    ("$1", "handle"),
    ("$2", "bucket"),
    ("$3", "record"),
    ("$4", "connectionId"),
    ("$5", "agentId"),
    ("$6", "threadId"),
    ("$7", "value"),
    ("$8", "orchestratorAgentId"),
    ("$9", "platform"),
    ("$a", "message"),
    ("$b", "deliveryIds"),
    ("$c", "redirectUrl"),
    ("$d", "observedCompaction"),
    ("$e", "resultsAfterAnswer"),
    ("$f", "provider"),
    ("$g", "outer"),
    ("$h", "state"),
    ("$i", "turnId"),
    ("$j", "mayFailOver"),
    ("$k", "key"),
    ("$l", "openedElsewhere"),
    ("$m", "scopesSupported"),
    ("$n", "deliveryId"),
    ("$o", "routineSession"),
    ("$p", "reported"),
    ("$q", "compactionTurn"),
    ("$r", "status"),
    ("$s", "token"),
    ("$t", "resource"),
    ("$u", "lastAttemptOpenedElsewhere"),
    ("$v", "isTemporarilyUnavailable"),
    ("$w", "continues"),
    ("$x", "causeCode"),
    ("$y", "hasRegistrationEndpoint"),
    ("$z", "quietRoutine"),
    ("$A", "records"),
    ("$B", "serviceUnavailableText"),
    ("$C", "discoveryUrl"),
    ("$D", "renewalFailedAtPresent"),
    ("$E", "hasStartingDeliveries"),
    ("$F", "messages"),
    ("$G", "noUpdate"),
    ("$H", "turnStopped"),
    ("$I", "channelTask"),
    ("$J", "relayUnavailableText"),
    ("$K", "relayCertificateText"),
    ("$L", "relayUnreachableText"),
    ("$M", "hasMetadata"),
    ("$N", "isUnauthorizedClient"),
    ("$O", "poolHasOtherAccount"),
    ("$P", "poolMovesOffAccount"),
    ("$Q", "accountSettingsText"),
    ("$R", "mayContinueOnBackup"),
    ("$S", "fallbackWorkspaceId"),
    ("$T", "whatsappRefusedCode"),
    ("$U", "method"),
    ("$V", "unprompted"),
    ("$W", "replaceWorkspaceId"),
    ("$X", "connectionsStarted"),
    ("$Y", "authorName"),
    ("$Z", "failedText"),
    ("$00", "accept"),
    ("$01", "neededScopePresent"),
    ("$02", "inner"),
    ("$03", "runningActedFalse"),
    ("$04", "answeredOrUnasked"),
    ("$05", "continuesNonEmpty"),
    ("$06", "allUserDeliveries"),
    ("$07", "earlier"),
    ("$08", "nowMs"),
    ("$09", "isTooManyRequests"),
    ("$0a", "documentSupported"),
    ("$0b", "silentTaskReport"),
    ("$0c", "failedKey"),
    ("$0d", "failedKeyPresent"),
    ("$0e", "failedOnProvider"),
    ("$0f", "allTeammateReply"),
    ("$0g", "completed"),
    ("$0h", "replyToMessageId"),
    ("$0i", "argumentsCommand"),
    ("$0j", "kind"),
    ("$0k", "messageId"),
    ("$0l", "requestId"),
    ("$0m", "credentialIssuer"),
    ("$0n", "hasAuthorization"),
    ("$0o", "keepRecoverable"),
    ("$0p", "providerChecked"),
    ("$0q", "isGeminiLicense"),
    ("$0r", "quietRoutineAny"),
    ("$0s", "failedAfterWork"),
    ("$0t", "deliveriesCount"),
    ("$0u", "hasTurnMessages"),
    ("$0v", "providerPresent"),
    ("$0w", "telegramMessage"),
    ("$0x", "searchesHistory"),
    ("$0y", "registrationUrl"),
    ("$0z", "isInvalidClient"),
    ("$0A", "awaitsTeammate"),
    ("$0B", "quiet"),
    ("$0C", "params"),
    ("$0D", "existing"),
    ("$0E", "refusedSession"),
    ("$0F", "runningPresent"),
    ("$0G", "spentAfterWork"),
    ("$0H", "previous"),
    ("$0I", "fallback"),
    ("$0J", "agentIds"),
    ("$0K", "mentionedNames"),
    ("$0L", "quoteDelivered"),
    ("$0M", "recordPlatform"),
    ("$0N", "replacesAnswer"),
    ("$0O", "hasLastAttempt"),
    ("$0P", "lastUnanswered"),
    ("$0Q", "isInvalidGrant"),
    ("$0R", "modelVariable"),
    ("$0S", "hasPlanOutput"),
    ("$0T", "quietNoUpdate"),
    ("$0U", "backupReadyAt"),
    ("$0V", "warningNoText"),
    ("$0W", "failoverClear"),
    ("$0X", "messagingLane"),
    ("$0Y", "signInExpired"),
    ("$0Z", "hasAnswerText"),
    ("$10", "workspaceName"),
    ("$11", "ownFilesCount"),
    ("$12", "delegatedText"),
    ("$13", "allowedUserId"),
    ("$14", "requestedHref"),
    ("$15", "isServerError"),
    ("$16", "flow"),
    ("$17", "threadNotice"),
    ("$18", "resetDelayMs"),
    ("$19", "answerCutOff"),
    ("$1a", "mayHoldError"),
    ("$1b", "reportsUsage"),
    ("$1c", "hasFailedKey"),
    ("$1d", "limited"),
    ("$1e", "running"),
    ("$1f", "quietChannel"),
    ("$1g", "tokenRefused"),
    ("$1h", "continuation"),
    ("$1i", "limitReached"),
    ("$1j", "telegramNote"),
    ("$1k", "workingLabel"),
    ("$1l", "noAnswerText"),
    ("$1m", "teammateName"),
    ("$1n", "isError"),
    ("$1o", "telegramCode"),
    ("$1p", "notFoundText"),
    ("$1q", "resourceHref"),
    ("$1r", "body"),
    ("$1s", "refreshToken"),
    ("$1t", "isOAuthError"),
    ("$1u", "codeVerifier"),
    ("$1v", "responseBody"),
    ("$1w", "callbackPath"),
    ("$1x", "heldStalled"),
    ("$1y", "loopMessage"),
    ("$1z", "licenseText"),
    ("$1A", "count"),
    ("$1B", "mayRunAgain"),
    ("$1C", "mayContinue"),
    ("$1D", "channelNull"),
    ("$1E", "planStopped"),
    ("$1F", "workspaceId"),
    ("$1G", "hasExisting"),
    ("$1H", "hasAddEmoji"),
    ("$1I", "quietAnswer"),
    ("$1J", "stoppedText"),
    ("$1K", "finalAnswer"),
    ("$1L", "discordCode"),
    ("$1M", "information"),
    ("$1N", "contentType"),
    ("$1O", "deliveries"),
    ("$1P", "providerId"),
    ("$1Q", "expectedId"),
    ("$1R", "taskId"),
    ("$1S", "taskThread"),
    ("$1T", "runningHas"),
    ("$1U", "channelRun"),
    ("$1V", "imageCount"),
    ("$1W", "queued"),
    ("$1X", "isTool"),
    ("$1Y", "senderKind"),
    ("$1Z", "text"),
    ("$20", "nextOffset"),
    ("$21", "opened"),
    ("$22", "liveExists"),
    ("$23", "hasDeliver"),
    ("$24", "pingAuthor"),
    ("$25", "receivedAt"),
    ("$26", "totalBytes"),
    ("$27", "answerOnly"),
    ("$28", "sendsFiles"),
    ("$29", "partlySent"),
    ("$2a", "postTarget"),
    ("$2c", "issuer"),
    ("$2d", "generation"),
    ("$2e", "unanswered"),
    ("$2f", "registered"),
    ("$2g", "obtainedAt"),
    ("$2h", "quietStop"),
    ("$2i", "narration"),
    ("$2j", "isBalance"),
    ("$2k", "someQuiet"),
    ("$2l", "quietTurn"),
    ("$2m", "openTools"),
    ("$2n", "createdAt"),
    ("$2o", "subagents"),
    ("$2p", "liveState"),
    ("$2q", "fileBytes"),
    ("$2r", "stopLabel"),
    ("$2s", "hasBefore"),
    ("$2t", "inputHref"),
    ("$2u", "errorCode"),
    ("$2v", "discovery"),
    ("$2w", "replyBody"),
    ("$2x", "supported"),
    ("$2y", "causeName"),
    ("$2z", "expiresIn"),
    ("$2A", "limit"),
    ("$2B", "note"),
    ("$2C", "heldLoop"),
    ("$2D", "eligible"),
    ("$2E", "noAnswer"),
    ("$2F", "failover"),
    ("$2G", "answered"),
    ("$2H", "followUp"),
    ("$2I", "requeued"),
    ("$2J", "itemType"),
    ("$2K", "title"),
    ("$2L", "place"),
    ("$2M", "paths"),
    ("$2N", "maxFiles"),
    ("$2O", "identity"),
    ("$2P", "activity"),
    ("$2Q", "hasQuery"),
    ("$2R", "rejected"),
    ("$2S", "endpoint"),
    ("$2T", "scope"),
    ("$2U", "fragment"),
    ("$2V", "sentBody"),
    ("$2W", "pathname"),
    ("$2X", "metadata"),
    ("$2Y", "marginMs"),
    ("$2Z", "dropped"),
    ("$30", "waiting"),
    ("$31", "stalled"),
    ("$32", "reacted"),
    ("$33", "routine"),
    ("$35", "reports"),
    ("$36", "entries"),
    ("$37", "outcome"),
    ("$38", "ownLane"),
    ("$39", "steered"),
    ("$3a", "command"),
    ("$3b", "enabled"),
    ("$3c", "retryAt"),
    ("$3d", "replyTo"),
    ("$3e", "skipped"),
    ("$3f", "refused"),
    ("$3g", "decline"),
    ("$3h", "actorId"),
    ("$3i", "failure"),
    ("$3j", "apiCode"),
    ("$3k", "address"),
    ("$3l", "hasBody"),
    ("$3m", "keys"),
    ("$3n", "thread"),
    ("$3o", "worked"),
    ("$3p", "type"),
    ("$3q", "failed"),
    ("$3r", "states"),
    ("$3s", "values"),
    ("$3t", "chatId"),
    ("$3u", "target"),
    ("$3v", "link"),
    ("$3w", "answer"),
    ("$3x", "detail"),
    ("$3y", "filter"),
    ("$3z", "stored"),
    ("$3A", "tokens"),
    ("$3B", "scopes"),
    ("$3C", "client"),
    ("$3D", "texts"),
    ("$3E", "shows"),
    ("$3F", "acted"),
    ("$3G", "items"),
    ("$3H", "steps"),
    ("$3I", "model"),
    ("$3J", "hasId"),
    ("$3K", "phase"),
    ("$3L", "trace"),
    ("$3M", "usage"),
    ("$3N", "patch"),
    ("$3O", "botId"),
    ("$3P", "quote"),
    ("$3Q", "named"),
    ("$3R", "files"),
    ("$3S", "total"),
    ("$3T", "label"),
    ("$3U", "names"),
    ("$3V", "right"),
    ("$3W", "task"),
    ("$3X", "move"),
    ("$3Y", "next"),
    ("$3Z", "item"),
    ("$41", "name"),
    ("$42", "ping"),
    ("$43", "size"),
    ("$44", "send"),
    ("$45", "stop"),
    ("$46", "code"),
    ("$47", "open"),
    ("$48", "left"),
    ("$49", "from"),
    ("$4a", "hint"),
];
const LEGACY_OPS: &[(&str, &str, &str)] = &[
    ("w", "0", "teammateWorksInBackground"),
    ("w", "1", "isRefusedGeminiToken"),
    ("w", "2", "finishCheckSerialize"),
    ("w", "3", "dropSkippedWelcome"),
    ("w", "4", "isEmptyAttemptText"),
    ("w", "5", "notificationError"),
    ("w", "6", "turnMessageFields"),
    ("w", "7", "dropEmptyAttempts"),
    ("w", "8", "turnFailureNotice"),
    ("w", "9", "failedTurnImages"),
    ("w", "a", "isStreamingDelta"),
    ("w", "b", "finishCheckBuild"),
    ("w", "c", "safetyBlockText"),
    ("w", "d", "isRepeatedWork"),
    ("w", "e", "subagentStates"),
    ("w", "f", "turnCompleted"),
    ("w", "g", "turnContinues"),
    ("w", "h", "teammateReply"),
    ("w", "i", "isReplyAnswer"),
    ("w", "j", "turnStarted"),
    ("w", "k", "commandLine"),
    ("w", "l", "showsOutput"),
    (
        "s",
        "0",
        "turnLifecycleState.takeStoppedTaskDeliveriesForAgent",
    ),
    ("s", "1", "turnLifecycleState.nestedMapDeleteOuter"),
    ("s", "2", "turnLifecycleState.nestedSetDeleteOuter"),
    ("s", "3", "turnLifecycleState.nestedMapDeleteKeys"),
    ("s", "4", "turnLifecycleState.nestedMapTakeOuter"),
    ("s", "5", "turnLifecycleState.stopNoteClearIfId"),
    ("s", "6", "turnLifecycleState.mapDeleteByValue"),
    ("s", "7", "turnLifecycleState.nestedMapDelete"),
    ("s", "8", "turnLifecycleState.nestedMapValues"),
    ("s", "9", "turnLifecycleState.stopNoteEntries"),
    ("s", "a", "turnLifecycleState.stopNoteDelete"),
    ("s", "b", "turnLifecycleState.mapSetBounded"),
    ("s", "c", "turnLifecycleState.mapDeleteKeys"),
    ("s", "d", "turnLifecycleState.nestedMapGet"),
    ("s", "e", "turnLifecycleState.nestedMapHas"),
    ("s", "f", "turnLifecycleState.nestedMapSet"),
    ("s", "g", "turnLifecycleState.nestedSetAdd"),
    ("s", "h", "turnLifecycleState.stopNoteGet"),
    ("s", "i", "turnLifecycleState.stopNoteSet"),
    ("s", "j", "turnLifecycleState.mapEntries"),
    ("s", "k", "turnLifecycleState.mapDelete"),
    ("s", "l", "turnLifecycleState.setDelete"),
    ("s", "m", "turnLifecycleState.clearAll"),
    ("s", "n", "turnLifecycleState.mapTake"),
    ("s", "o", "turnLifecycleState.mapKeys"),
    ("s", "p", "turnLifecycleState.mapGet"),
    ("s", "q", "turnLifecycleState.mapHas"),
    ("s", "r", "turnLifecycleState.mapSet"),
    ("s", "s", "turnLifecycleState.setHas"),
    ("s", "t", "turnLifecycleState.setAdd"),
    ("t", "0", "retryFailoverAllClear"),
    ("t", "1", "completionMessagePlan"),
    ("t", "2", "retryRefusedAllClear"),
    ("t", "3", "retryEmptyAnswerHas"),
    ("t", "4", "retryClearDelivery"),
    ("t", "5", "retryFailoverMark"),
    ("t", "6", "retryRefusedAdd"),
    ("t", "7", "applyItemPlan"),
    ("t", "8", "lef"),
    ("t", "9", "ilk"),
    ("t", "a", "ilf"),
    ("t", "b", "leg"),
    ("t", "c", "cip"),
    ("t", "d", "cfp"),
    ("t", "e", "hae"),
    ("t", "f", "hsk"),
    ("t", "g", "hap"),
    ("t", "h", "nna"),
    ("t", "i", "nsn"),
    ("t", "j", "nsa"),
    ("t", "k", "sog"),
    ("t", "l", "ler"),
    ("t", "m", "cbp"),
    ("t", "n", "rup"),
    ("t", "o", "qap"),
    ("t", "p", "ewr"),
    ("t", "q", "qrt"),
    ("t", "r", "cmp"),
    ("t", "s", "cds"),
    ("t", "t", "ttl"),
    ("t", "u", "iln"),
    ("t", "v", "sfp"),
    ("t", "w", "srp"),
    ("t", "x", "nfs"),
    ("t", "y", "tsp"),
    ("t", "z", "mtu"),
    ("o", "0", "telegramNotReadySnapshot"),
    ("o", "1", "parseClientInformation"),
    ("o", "2", "toPendingApprovalList"),
    ("o", "3", "parseRevocationClient"),
    ("o", "4", "approvalAnswerStart"),
    ("o", "5", "parseClientMetadata"),
    ("o", "6", "toConnectionPatch"),
    ("o", "7", "builtInMcpClients"),
    ("o", "8", "approvalResolved"),
    ("o", "9", "tooLargeSnapshot"),
    ("o", "a", "parseOAuthRecord"),
    ("o", "b", "builtInMcpClient"),
    ("o", "c", "toSelectedFiles"),
    ("o", "d", "approvalPending"),
    ("o", "e", "refusalSnapshot"),
    ("o", "f", "parseAppSummary"),
    ("o", "g", "toStringRecord"),
    ("o", "h", "toPendingFinal"),
    ("o", "i", "receivePrepare"),
    ("o", "j", "activityTarget"),
    ("o", "k", "parseDiscovery"),
    ("o", "l", "receiveInput"),
    ("o", "m", "outboundSend"),
    ("o", "n", "progressBody"),
    ("o", "o", "approvalMeta"),
    ("o", "p", "filterRecent"),
    ("o", "q", "startedBody"),
    ("o", "r", "parseTokens"),
    ("o", "s", "finalPost"),
    ("f", "0", "assignSharedOrchestrator"),
    ("f", "1", "transportDeadlinesClear"),
    ("f", "2", "transportDeadlineDelete"),
    ("f", "3", "platformOrchestrator"),
    ("f", "4", "receiveFileSelection"),
    ("f", "5", "approvalPostingStart"),
    ("f", "6", "approvalAnswerFinish"),
    ("f", "7", "whatsAppAgentTarget"),
    ("f", "8", "completeConnection"),
    ("f", "9", "approvalPostingEnd"),
    ("f", "a", "whatsAppAgentLink"),
    ("f", "b", "whatsAppAgentSave"),
    ("f", "c", "shareOrchestrator"),
    ("f", "d", "deliverFinalError"),
    ("f", "e", "downloadDecision"),
    ("f", "f", "finalPlaceholder"),
    ("f", "g", "approvalUnposted"),
    ("f", "h", "rateLimitDelay"),
    ("f", "i", "approvalPosted"),
    ("f", "j", "actionDecision"),
    ("f", "k", "linkAgentName"),
    ("f", "l", "transportPlan"),
    ("f", "m", "hasLiveState"),
    ("f", "n", "linkTelegram"),
    ("f", "o", "targetDelete"),
    ("f", "p", "recentDirect"),
    ("f", "q", "targetStore"),
    ("f", "r", "finalForget"),
    ("f", "s", "retryDelay"),
    ("f", "t", "fatalState"),
    ("f", "u", "placesNote"),
    ("f", "v", "sliceText"),
    ("f", "w", "targetHas"),
    ("f", "x", "filesPlan"),
    ("c", "0", "registrationWithoutNullFields"),
    ("c", "1", "signInAppRedirectUrlDefault"),
    ("c", "2", "describeUnusableRedirectUrl"),
    ("c", "3", "registrationReplacesAddress"),
    ("c", "4", "oauthOpenedElsewhereDelete"),
    ("c", "5", "clientProviderOtherAddress"),
    ("c", "6", "metadataStatusAcceptable"),
    ("c", "7", "acceptsNewClientDecision"),
    ("c", "8", "oauthRefreshAccessStart"),
    ("c", "9", "oauthOpenedElsewhereAdd"),
    ("c", "a", "oauthOpenedElsewhereHas"),
    ("c", "b", "oauthSignInOfferClient"),
    ("c", "c", "scopeWithOfflineAccess"),
    ("c", "d", "oauthAccessTokenStart"),
    ("c", "e", "oauthAccessTokenAfter"),
    ("c", "f", "oauthSignInUnanswered"),
    ("c", "g", "oauthRevocationClient"),
    ("c", "h", "hasUnboundCredentials"),
    ("c", "i", "registrationErrorCode"),
    ("c", "j", "readableAnswerInspect"),
    ("c", "k", "oauthStateInvalidate"),
    ("c", "l", "oauthStateGeneration"),
    ("c", "m", "localhostRedirectUrl"),
    ("c", "n", "oauthUnansweredSave"),
    ("c", "o", "oauthRecordPresence"),
    ("c", "p", "registrationRequest"),
    ("c", "q", "callbackRedirectUrl"),
    ("c", "r", "builtInResourceKey"),
    ("c", "s", "oauthSignedInCheck"),
    ("c", "t", "revocationEndpoint"),
    ("c", "u", "mcpOAuthAccountKey"),
    ("c", "v", "readableAnswerBody"),
    ("c", "w", "oauthStateCurrent"),
    ("c", "x", "normalizeResource"),
    ("c", "y", "mcpOAuthServerUrl"),
    ("c", "z", "withOfflineAccess"),
    ("c", "A", "carriesCredential"),
    ("c", "B", "movesToOwnWwwHost"),
    ("c", "C", "oauthStateCreate"),
    ("c", "D", "credentialIssuer"),
    ("c", "E", "registersAddress"),
    ("c", "F", "isSecureEndpoint"),
    ("c", "G", "oauthAppSummary"),
    ("c", "H", "oauthStateDrop"),
    ("c", "I", "needsNewGrant"),
    ("c", "J", "legacyIssuer"),
    ("c", "K", "issuersMatch"),
    ("c", "L", "expiringSoon"),
    ("c", "M", "pServerHost"),
    ("c", "N", "pSaveTokens"),
    ("c", "O", "withoutHash"),
    ("c", "P", "pRegRefuse"),
    ("c", "Q", "pRegResult"),
    ("c", "R", "scopeUnion"),
    ("c", "S", "pRevokeReq"),
    ("c", "T", "pRedirect"),
    ("c", "U", "pRegUnsup"),
    ("c", "V", "pSignMiss"),
    ("c", "W", "pOtherRes"),
    ("c", "X", "pSaveInfo"),
    ("c", "Y", "pSaveDisc"),
    ("c", "Z", "pSaveCode"),
    ("c", "00", "errorKind"),
    ("c", "01", "pRegPend"),
    ("c", "02", "pRegCode"),
    ("c", "03", "pRefused"),
    ("c", "04", "pRegPath"),
    ("c", "05", "pSecrets"),
    ("c", "06", "pRestore"),
    ("c", "07", "pRegUrl"),
    ("c", "08", "pRegOff"),
    ("c", "09", "pTokens"),
    ("c", "0a", "pSecret"),
    ("c", "0b", "pBegin"),
    ("c", "0c", "pCodeV"),
    ("c", "0d", "pDrop"),
    ("c", "0e", "pDeep"),
    ("c", "0f", "pMeta"),
    ("c", "0g", "pInfo"),
    ("c", "0h", "pPrep"),
    ("c", "0i", "pFail"),
    ("c", "0j", "pAuth"),
    ("c", "0k", "pDisc"),
    ("c", "0l", "pNew"),
    ("c", "0m", "pOpR"),
    ("c", "0n", "pOpU"),
    ("c", "0o", "pInv"),
];

fn expand_legacy_key(key: &str) -> Option<&'static str> {
    LEGACY_KEYS
        .iter()
        .find(|(code, _)| *code == key)
        .map(|(_, original)| *original)
}

fn decode_legacy_op(module: &str, key: &str) -> Option<&'static str> {
    LEGACY_OPS
        .iter()
        .find(|(owner, code, _)| *owner == module && *code == key)
        .map(|(_, _, original)| *original)
}

fn legacy(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let module = text_or(input, "m", "");
    let key = text_or(input, "k", "");
    let suffix = decode_legacy_op(module, key).unwrap_or(key);
    let mut fields = Map::new();
    if let Some(Value::Object(payload)) = input.get("p") {
        for (name, value) in payload {
            let expanded = expand_legacy_key(name).unwrap_or(name.as_str());
            fields.insert(expanded.to_string(), value.clone());
        }
    }
    let (run, op): (fn(Value) -> Result<Value, String>, String) = match module {
        "t" => (
            crate::turn_lifecycle_flow::run,
            format!("turnLifecycleFlow.{suffix}"),
        ),
        "w" => (crate::turn_logic::run, format!("turnLogic.{suffix}")),
        "s" => (
            crate::turn_lifecycle_state::run,
            if suffix.starts_with("turnLifecycleState.") {
                suffix.to_string()
            } else {
                format!("turnLifecycleState.{suffix}")
            },
        ),
        "o" => (
            crate::messaging_oauth_logic::run,
            format!("messagingOauthLogic.{suffix}"),
        ),
        "f" => (
            crate::messaging_flow::run,
            format!("messagingFlow.{suffix}"),
        ),
        "c" => (crate::mcp_oauth_flow::run, format!("mcpOAuthFlow.{suffix}")),
        _ => return Err(invalid()),
    };
    fields.insert("op".to_string(), Value::String(op));
    call_flow(run, Value::Object(fields))
}

fn notification_error_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let mut fields = Map::new();
    for (index, key) in [
        (0, "state"),
        (1, "method"),
        (2, "provider"),
        (3, "params"),
        (4, "causeCode"),
        (5, "agentId"),
        (6, "threadId"),
        (7, "now"),
        (8, "runningHas"),
        (9, "runningActedFalse"),
        (10, "compactionTurn"),
        (11, "quietNoUpdate"),
        (12, "answeredOrUnasked"),
        (13, "silentTaskReport"),
        (14, "refusedSession"),
        (15, "answerCutOff"),
        (16, "mayFailOver"),
        (17, "mayHoldError"),
        (18, "poolHasOtherAccount"),
        (19, "poolMovesOffAccount"),
        (20, "backupReadyAt"),
        (21, "taskId"),
        (22, "reportsUsage"),
        (23, "warningNoText"),
        (24, "licenseText"),
        (25, "accountSettingsText"),
    ] {
        fields.insert(key.to_string(), arg(args, index).clone());
    }
    let result = turn_logic_json("notificationError", fields)?;
    let action = result.get("action").and_then(Value::as_str).unwrap_or("");
    let log = match action {
        "ignoredWarning" => Value::String("A provider warning needs no action.".to_string()),
        "quietEmpty" => match result.get("log") {
            Some(Value::String(text)) => Value::String(text.clone()),
            Some(Value::Null) | None => Value::String("null".to_string()),
            Some(other) => Value::String(other.to_string()),
        },
        "compactionFailed" => Value::String("A provider compaction failed.".to_string()),
        "warningNoText" => Value::String("A provider warning has no text to show.".to_string()),
        _ => Value::Null,
    };
    let usage_task_id = match result.get("usageTaskId") {
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(Value::Number(number)) => Value::String(number.to_string()),
        Some(Value::Bool(flag)) => Value::String(flag.to_string()),
        _ => Value::Null,
    };
    Ok(json!({
        "A": action,
        "B": text_or_null(result.get("capacityMessage")),
        "C": usage_task_id,
        "E": log,
        "c": item_bool(&result, "accountSettingsLog"),
        "d": item_bool(&result, "accountSettingsFailure"),
        "e": item_bool(&result, "setTurnError"),
        "f": item_bool(&result, "usageMarkFailed"),
        "g": item_bool(&result, "usageFailover"),
        "h": item_bool(&result, "usageEmitError"),
        "i": item_bool(&result, "poolMarkFailed"),
        "n1": num_or_null(result.get("retryAttempts"))
    }))
}

fn item_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let args = value_list(input, "a");
    let args = args.as_slice();
    let method = arg_str(args, 2).unwrap_or("");
    let provider = arg_str(args, 3).unwrap_or("");
    let item = arg(args, 8);
    let completed = method == "item/completed";
    let mut notify_fields = Map::new();
    for (index, key) in [
        (0, "state"),
        (1, "flow"),
        (2, "method"),
        (3, "provider"),
        (4, "params"),
        (5, "agentId"),
        (6, "threadId"),
        (7, "turnId"),
        (8, "item"),
        (9, "running"),
    ] {
        notify_fields.insert(key.to_string(), arg(args, index).clone());
    }
    notify_fields.insert("compactionTurn".to_string(), arg(args, 10).clone());
    notify_fields.insert("openClientMatches".to_string(), arg(args, 11).clone());
    notify_fields.insert("contextCompactionEvents".to_string(), arg(args, 12).clone());
    let notify = turn_logic_json("notificationItem", notify_fields)?;
    let written: Vec<Value> = item_array(&notify, "written")
        .into_iter()
        .filter(|entry| entry.is_string())
        .collect();
    let item_id = item_string(&notify, "itemId");
    let item_id_text = item_id.as_str().filter(|value| !value.is_empty());
    let acted = item_bool(&notify, "acted");
    let narration_branch = item_bool(&notify, "narrationBranch");
    let keep = arg_bool(args, 21);
    let step = arg_str(args, 19).unwrap_or("");
    let mut files = arg(args, 17).as_array().cloned().unwrap_or_default();
    if let Some(extra) = arg(args, 14).as_array() {
        files.extend(extra.clone());
    }
    if let Some(extra) = arg(args, 15).as_array() {
        files.extend(extra.clone());
    }
    let mut folders = arg(args, 18).as_array().cloned().unwrap_or_default();
    if let Some(extra) = arg(args, 16).as_array() {
        folders.extend(extra.clone());
    }
    let written_value = Value::Array(written);
    let review_error = completed
        && provider == "codex"
        && arg_bool(args, 22)
        && arg_bool(args, 13)
        && arg_bool(args, 23);
    Ok(json!({
        "l1": written_value,
        "l2": files,
        "l3": folders,
        "A": item_string(&notify, "commandLine"),
        "B": item_string(&notify, "observeStatus"),
        "C": item_id,
        "a": item_bool(&notify, "runs"),
        "b": review_error,
        "c": item_id_text.is_some() && item_bool(&notify, "failureReport"),
        "d": item_bool(&notify, "carriedHistory"),
        "e": item_bool(&notify, "markProduced"),
        "f": acted,
        "g": arg_bool(args, 20),
        "h": item_bool(&notify, "stepCheck"),
        "i": step == "result",
        "j": !step.is_empty(),
        "k": narration_branch,
        "l": item_bool(&notify, "setNarration"),
        "m": !narration_branch && acted && !keep,
        "n": item_bool(&notify, "compaction"),
        "o": item_bool(&notify, "setCompacted"),
        "p": item_bool(&notify, "compactionMismatch"),
        "q": item_bool(&notify, "compactionCheckDeadline"),
        "r": item_bool(&notify, "compactionClearDeadline"),
        "s": item_bool(&notify, "compactionMark"),
        "t": arg_bool(args, 10),
        "u": item_bool(&notify, "collab"),
        "v": item_bool(&notify, "subAgentActivity")
    }))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text(input, "op")
        .and_then(|value| value.strip_prefix("turnMessagingLogic."))
        .ok_or_else(invalid)?;
    let value = match op {
        "withIssuedSecretMethod" => with_issued_secret_method(&request)?,
        "oauthRefreshAccessAfterPlan" => oauth_refresh_access_after_plan(&request)?,
        "oauthEndPlan" => oauth_end_plan(&request)?,
        "oauthScopeRefusalPlan" => oauth_scope_refusal_plan(&request)?,
        "oauthSaveSignInAppPlan" => oauth_save_sign_in_app_plan(&request)?,
        "oauthRemoveSignInAppPlan" => oauth_remove_sign_in_app_plan(&request)?,
        "itemAction" => item_action(&request)?,
        "ce" => completion_enter(&request)?,
        "receiveEntry" => receive_entry(&request)?,
        "redactEmbed" => redact_embed(&request)?,
        "authServerChoice" => oauth_auth_server_choice(&request)?,
        "urlParam" => oauth_url_param(&request)?,
        "queryParam" => oauth_query_param(&request)?,
        "connectionSummary" => messaging_connection_summary(&request)?,
        "connectionStopReason" => messaging_connection_stop_reason(&request)?,
        "delegatedStatus" => messaging_delegated_status(&request)?,
        "requireConnectionError" => messaging_require_connection_error(&request)?,
        "failoverClear" => lifecycle_failover_clear(&request)?,
        "outboundPrecheck" => outbound_precheck(&request)?,
        "outboundUploadDone" => outbound_upload_done(&request)?,
        "outboundCaption" => outbound_caption(&request)?,
        "outboundPosted" => outbound_posted(&request)?,
        "outboundPostFailure" => outbound_post_failure(&request)?,
        "outboundFinish" => outbound_finish(&request)?,
        "legacy" => legacy(&request)?,
        "errorPlan" => notification_error_plan(&request)?,
        "itemPlan" => item_plan(&request)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
