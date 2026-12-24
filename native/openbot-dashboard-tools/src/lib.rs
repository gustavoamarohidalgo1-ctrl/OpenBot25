use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn nullable_text(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(Value::Null) | None => Ok(None),
        Some(_) => Err("invalidRequest".to_string()),
    }
}

fn error_out(message: String) -> Value {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("error".to_string()));
    out.insert("message".to_string(), Value::String(message));
    Value::Object(out)
}

fn change_out(change: Map<String, Value>, body: Option<Value>) -> Value {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("change".to_string()));
    out.insert("change".to_string(), Value::Object(change));
    if let Some(body) = body {
        out.insert("body".to_string(), body);
    }
    Value::Object(out)
}

fn body_from(root: &Value) -> Result<Value, String> {
    let chart = nullable_text(root, "chart")?;
    let number = nullable_text(root, "number")?;
    let text = nullable_text(root, "text")?;
    let caption = nullable_text(root, "caption")?;
    let chart_source = nullable_text(root, "chartSource")?;

    if caption.is_some() && number.is_none() {
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("error".to_string()));
        out.insert("message".to_string(), Value::String("Give caption only with number.".to_string()));
        return Ok(Value::Object(out));
    }
    let given = [chart.is_some(), number.is_some(), text.is_some()].iter().filter(|present| **present).count();
    if given == 0 {
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("none".to_string()));
        return Ok(Value::Object(out));
    }
    if given > 1 {
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("error".to_string()));
        out.insert("message".to_string(), Value::String("Give exactly one of chart, number or text.".to_string()));
        return Ok(Value::Object(out));
    }
    let mut body = Map::new();
    if chart.is_some() {
        body.insert("kind".to_string(), Value::String("chart".to_string()));
        body.insert(
            "source".to_string(),
            Value::String(chart_source.ok_or_else(|| "invalidRequest".to_string())?),
        );
    } else if let Some(value) = number {
        body.insert("kind".to_string(), Value::String("stat".to_string()));
        body.insert("value".to_string(), Value::String(value));
        if let Some(caption) = caption {
            body.insert("caption".to_string(), Value::String(caption));
        }
    } else {
        body.insert("kind".to_string(), Value::String("text".to_string()));
        body.insert("text".to_string(), Value::String(text.unwrap_or_default()));
    }
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("body".to_string()));
    out.insert("body".to_string(), Value::Object(body));
    Ok(Value::Object(out))
}

fn change_for(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let root = Value::Object(record.clone());
    let text = |name: &str| nullable_text(&root, name);
    let action = match record.get("action") {
        Some(Value::String(value)) => value.clone(),
        _ => return Err("invalidRequest".to_string()),
    };
    let agent_id = match record.get("agentId") {
        Some(Value::String(value)) => value.clone(),
        _ => return Err("invalidRequest".to_string()),
    };
    let card_id = text("cardId")?;
    let title = text("title")?;
    let request_text = text("request")?;
    let before_defined = record.contains_key("before");
    let before = text("before")?;
    let refresh_defined = record.contains_key("refresh");
    let refresh = match record.get("refresh") {
        Some(Value::Null) | None => None,
        Some(value) => Some(value.clone()),
    };
    let cols = match record.get("cols") {
        Some(Value::Number(value)) => value.as_i64(),
        Some(Value::Null) | None => None,
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let rows = match record.get("rows") {
        Some(Value::Number(value)) => value.as_i64(),
        Some(Value::Null) | None => None,
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let body = match action.as_str() {
        "add" | "update" => {
            let made = body_from(&root)?;
            if made.get("kind").and_then(Value::as_str) == Some("error") {
                return Ok(made);
            }
            made.get("body").cloned()
        }
        _ => None,
    };
    let mut change = Map::new();
    match action.as_str() {
        "add" => {
            if body.is_none() {
                return Ok(error_out("add needs one of chart, number or text.".to_string()));
            }
            let Some(title) = title else {
                return Ok(error_out("add needs title.".to_string()));
            };
            if refresh_defined && refresh.is_none() {
                return Ok(error_out("add takes refresh only as an object.".to_string()));
            }
            let mut card = Map::new();
            if let Some(id) = text("newCardId")? {
                card.insert("id".to_string(), Value::String(id));
            }
            card.insert("agentId".to_string(), Value::String(agent_id));
            card.insert("title".to_string(), Value::String(title));
            card.insert("body".to_string(), body.clone().unwrap_or(Value::Null));
            if let Some(cols) = cols {
                card.insert("cols".to_string(), Value::Number(cols.into()));
            }
            if let Some(rows) = rows {
                card.insert("rows".to_string(), Value::Number(rows.into()));
            }
            if let Some(request_value) = request_text {
                card.insert("request".to_string(), Value::String(request_value));
            }
            if let Some(refresh_value) = &refresh {
                card.insert("refresh".to_string(), refresh_value.clone());
            }
            if before_defined {
                card.insert(
                    "beforeCardId".to_string(),
                    before.map(Value::String).unwrap_or(Value::Null),
                );
            }
            change.insert("type".to_string(), Value::String("add".to_string()));
            change.insert("card".to_string(), Value::Object(card));
            Ok(change_out(change, body))
        }
        "update" => {
            let Some(card_id) = card_id else {
                return Ok(error_out(format!("{action} needs cardId.")));
            };
            if body.is_none() && title.is_none() && request_text.is_none() && !refresh_defined {
                return Ok(error_out(
                    "update needs title, request, refresh, or one of chart, number or text.".to_string(),
                ));
            }
            let mut patch = Map::new();
            if let Some(title) = title {
                patch.insert("title".to_string(), Value::String(title));
            }
            if let Some(body_value) = &body {
                patch.insert("body".to_string(), body_value.clone());
            }
            if let Some(request_value) = request_text {
                patch.insert("request".to_string(), Value::String(request_value));
            }
            if refresh_defined {
                patch.insert("refresh".to_string(), refresh.unwrap_or(Value::Null));
            }
            change.insert("type".to_string(), Value::String("update".to_string()));
            change.insert("cardId".to_string(), Value::String(card_id));
            change.insert("patch".to_string(), Value::Object(patch));
            Ok(change_out(change, body))
        }
        "move" => {
            let Some(card_id) = card_id else {
                return Ok(error_out(format!("{action} needs cardId.")));
            };
            change.insert("type".to_string(), Value::String("move".to_string()));
            change.insert("cardId".to_string(), Value::String(card_id));
            change.insert(
                "beforeCardId".to_string(),
                before.map(Value::String).unwrap_or(Value::Null),
            );
            Ok(change_out(change, None))
        }
        "resize" => {
            let Some(card_id) = card_id else {
                return Ok(error_out(format!("{action} needs cardId.")));
            };
            let (Some(cols), Some(rows)) = (cols, rows) else {
                return Ok(error_out("resize needs cols and rows.".to_string()));
            };
            change.insert("type".to_string(), Value::String("resize".to_string()));
            change.insert("cardId".to_string(), Value::String(card_id));
            change.insert("cols".to_string(), Value::Number(cols.into()));
            change.insert("rows".to_string(), Value::Number(rows.into()));
            Ok(change_out(change, None))
        }
        "remove" => {
            let Some(card_id) = card_id else {
                return Ok(error_out(format!("{action} needs cardId.")));
            };
            change.insert("type".to_string(), Value::String("remove".to_string()));
            change.insert("cardId".to_string(), Value::String(card_id));
            Ok(change_out(change, None))
        }
        "list" => Ok(error_out("list changes nothing.".to_string())),
        _ => Err("invalidRequest".to_string()),
    }
}

fn failure_text(kind: &str) -> Result<&'static str, String> {
    Ok(match kind {
        "gone" => "The card or its update changed before the run ended.",
        "exit" => "The command exited with an error. Run it in a shell to see why.",
        "timeout" => "The command did not end in 20 seconds.",
        "output" => "The command output did not fit the card: a chart needs chart block lines, a number its value on the first line and an optional caption on the second line.",
        "start" => "The command could not start.",
        _ => return Err("invalidRequest".to_string()),
    })
}

fn listed_cards(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let agent_id = match record.get("agentId") {
        Some(Value::String(value)) => value.clone(),
        _ => return Err("invalidRequest".to_string()),
    };
    let with_source = match record.get("withSource") {
        Some(Value::Bool(value)) => *value,
        _ => return Err("invalidRequest".to_string()),
    };
    let cards = match record.get("cards") {
        Some(Value::Array(values)) => values,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut listed = Vec::with_capacity(cards.len());
    for card in cards {
        let card_record = card.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let card_root = Value::Object(card_record.clone());
        let id = nullable_text(&card_root, "id")?.ok_or_else(|| "invalidRequest".to_string())?;
        let title = nullable_text(&card_root, "title")?.ok_or_else(|| "invalidRequest".to_string())?;
        let card_agent = nullable_text(&card_root, "agentId")?.ok_or_else(|| "invalidRequest".to_string())?;
        let cols = match card_record.get("cols") {
            Some(Value::Number(value)) => value.clone(),
            _ => return Err("invalidRequest".to_string()),
        };
        let rows = match card_record.get("rows") {
            Some(Value::Number(value)) => value.clone(),
            _ => return Err("invalidRequest".to_string()),
        };
        let updated_at = nullable_text(&card_root, "updatedAt")?.ok_or_else(|| "invalidRequest".to_string())?;
        let body = card_record.get("body").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?;
        let body_root = Value::Object(body.clone());
        let kind = nullable_text(&body_root, "kind")?.ok_or_else(|| "invalidRequest".to_string())?;

        let mut entry = Map::new();
        entry.insert("cardId".to_string(), Value::String(id));
        entry.insert("title".to_string(), Value::String(title));
        entry.insert("kind".to_string(), Value::String(kind.clone()));
        match kind.as_str() {
            "chart" => {
                let chart_type = nullable_text(&card_root, "chartType")?;
                entry.insert(
                    "chartType".to_string(),
                    chart_type.map(Value::String).unwrap_or(Value::Null),
                );
                if with_source {
                    let source = nullable_text(&body_root, "source")?.ok_or_else(|| "invalidRequest".to_string())?;
                    entry.insert("chart".to_string(), Value::String(source));
                }
            }
            "stat" => {
                let value_text = nullable_text(&body_root, "value")?.ok_or_else(|| "invalidRequest".to_string())?;
                entry.insert("number".to_string(), Value::String(value_text));
                if let Some(caption) = nullable_text(&body_root, "caption")? {
                    entry.insert("caption".to_string(), Value::String(caption));
                }
            }
            "text" => {
                let text_value = nullable_text(&body_root, "text")?.ok_or_else(|| "invalidRequest".to_string())?;
                entry.insert("text".to_string(), Value::String(text_value));
            }
            _ => return Err("invalidRequest".to_string()),
        }
        entry.insert("cols".to_string(), Value::Number(cols));
        entry.insert("rows".to_string(), Value::Number(rows));
        entry.insert("madeByYou".to_string(), Value::Bool(card_agent == agent_id));
        if let Some(request_text) = nullable_text(&card_root, "request")? {
            entry.insert("request".to_string(), Value::String(request_text));
        }
        match card_record.get("refresh") {
            Some(Value::Null) | None => {}
            Some(Value::Object(refresh)) => {
                let refresh_root = Value::Object(refresh.clone());
                let every = match refresh.get("everySeconds") {
                    Some(Value::Number(value)) => value.clone(),
                    _ => return Err("invalidRequest".to_string()),
                };
                let mut listed_refresh = Map::new();
                listed_refresh.insert("everySeconds".to_string(), Value::Number(every));
                if card_agent == agent_id
                    && let Some(command) = nullable_text(&refresh_root, "command")?
                {
                    listed_refresh.insert("command".to_string(), Value::String(command));
                }
                if let Some(failure) = nullable_text(&refresh_root, "failure")? {
                    listed_refresh.insert(
                        "lastRunFailed".to_string(),
                        Value::String(failure_text(&failure)?.to_string()),
                    );
                }
                entry.insert("refresh".to_string(), Value::Object(listed_refresh));
            }
            Some(_) => return Err("invalidRequest".to_string()),
        }
        entry.insert("updatedAt".to_string(), Value::String(updated_at));
        listed.push(Value::Object(entry));
    }
    let mut out = Map::new();
    out.insert("listed".to_string(), Value::Array(listed));
    Ok(Value::Object(out))
}

fn listed_card_op(request: &Value) -> Result<Value, String> {
    let empty = Map::new();
    let card = request.get("card").and_then(Value::as_object).unwrap_or(&empty);
    let body = card.get("body").and_then(Value::as_object).unwrap_or(&empty);
    let agent_id = request.get("agentId").and_then(Value::as_str).unwrap_or("");
    let with_source = request.get("withSource").and_then(Value::as_bool) == Some(true);
    let body_kind = body.get("kind").and_then(Value::as_str).unwrap_or("");
    let mut content = Map::new();
    if body_kind == "chart" {
        content.insert(
            "chartType".to_string(),
            request.get("chartType").cloned().unwrap_or(Value::Null),
        );
        if with_source {
            content.insert("chart".to_string(), body.get("source").cloned().unwrap_or(Value::Null));
        }
    } else if body_kind == "stat" {
        content.insert("number".to_string(), body.get("value").cloned().unwrap_or(Value::Null));
        if let Some(caption) = body.get("caption") {
            if !caption.is_null() {
                content.insert("caption".to_string(), caption.clone());
            }
        }
    } else {
        content.insert("text".to_string(), body.get("text").cloned().unwrap_or(Value::Null));
    }
    let mut out = Map::new();
    out.insert("cardId".to_string(), card.get("id").cloned().unwrap_or(Value::Null));
    out.insert("title".to_string(), card.get("title").cloned().unwrap_or(Value::Null));
    out.insert("kind".to_string(), Value::String(body_kind.to_string()));
    for (key, value) in content {
        out.insert(key, value);
    }
    out.insert("cols".to_string(), card.get("cols").cloned().unwrap_or(Value::Null));
    out.insert("rows".to_string(), card.get("rows").cloned().unwrap_or(Value::Null));
    out.insert(
        "madeByYou".to_string(),
        Value::Bool(card.get("agentId").and_then(Value::as_str) == Some(agent_id)),
    );
    if card.get("request").is_some_and(|value| !value.is_null()) {
        out.insert("request".to_string(), card.get("request").cloned().unwrap_or(Value::Null));
    }
    if card.get("refresh").is_some_and(|value| !value.is_null()) {
        out.insert("refresh".to_string(), request.get("refreshValue").cloned().unwrap_or(Value::Null));
    }
    out.insert("updatedAt".to_string(), card.get("updatedAt").cloned().unwrap_or(Value::Null));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(Value::Object(out).to_string()));
    Ok(Value::Object(result))
}

fn refusal_response_op(request: &Value) -> Result<Value, String> {
    let reason = request.get("reason").and_then(Value::as_str).unwrap_or("");
    let message = request.get("message").and_then(Value::as_str).unwrap_or("").to_string();
    let has_body = request.get("hasBody").and_then(Value::as_bool) == Some(true);
    let nearest_cols = request.get("nearestCols").and_then(Value::as_i64);
    let nearest_rows = request.get("nearestRows").and_then(Value::as_i64);
    let refresh_min = request.get("refreshMin").and_then(Value::as_i64).unwrap_or(0);
    let refresh_max = request.get("refreshMax").and_then(Value::as_i64).unwrap_or(0);
    let (text, cols, rows) = if reason == "size" && has_body && nearest_cols.is_some() && nearest_rows.is_some() {
        (
            format!("{message} The nearest size that fits is cols {}, rows {}.", nearest_cols.unwrap(), nearest_rows.unwrap()),
            nearest_cols,
            nearest_rows,
        )
    } else if reason == "size" && has_body {
        (message.clone(), None, None)
    } else if reason == "refresh" {
        (
            format!("{message} Give refresh.command and refresh.everySeconds from {refresh_min} to {refresh_max}."),
            None,
            None,
        )
    } else if reason == "chart" {
        (
            format!("{message} Give the lines of a chart block, with its type line and data rows."),
            None,
            None,
        )
    } else {
        (message.clone(), None, None)
    };
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    result.insert("cols".to_string(), cols.map(Value::from).unwrap_or(Value::Null));
    result.insert("rows".to_string(), rows.map(Value::from).unwrap_or(Value::Null));
    Ok(Value::Object(result))
}

fn refresh_failure_text(outcome: &str) -> &'static str {
    match outcome {
        "gone" => "The card or its update changed before the run ended.",
        "exit" => "The command exited with an error. Run it in a shell to see why.",
        "timeout" => "The command did not end in 20 seconds.",
        "output" => "The command output did not fit the card: a chart needs chart block lines, a number its value on the first line and an optional caption on the second line.",
        "start" => "The command could not start.",
        _ => "",
    }
}

fn listed_refresh_op(request: &Value) -> Result<Value, String> {
    let present = request.get("refreshPresent").and_then(Value::as_bool) == Some(true);
    let value = if !present {
        String::new()
    } else {
        let mut listed = serde_json::json!({
            "everySeconds": request.get("everySeconds").cloned().unwrap_or(Value::Null),
        });
        if request.get("showCommand").and_then(Value::as_bool) == Some(true) {
            if let Some(record) = listed.as_object_mut() {
                record.insert("command".to_string(), request.get("command").cloned().unwrap_or(Value::Null));
            }
        }
        if let Some(outcome) = request.get("failureOutcome").and_then(Value::as_str) {
            if let Some(record) = listed.as_object_mut() {
                record.insert(
                    "lastRunFailed".to_string(),
                    Value::String(refresh_failure_text(outcome).to_string()),
                );
            }
        }
        listed.to_string()
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if record.get("op").and_then(Value::as_str) == Some("changeFor") {
        return change_for(&Value::Object(record.clone()));
    }
    if record.get("op").and_then(Value::as_str) == Some("listedCards") {
        return listed_cards(&Value::Object(record.clone()));
    }
    if record.get("op").and_then(Value::as_str) == Some("listedRefresh") {
        return listed_refresh_op(&Value::Object(record.clone()));
    }
    if record.get("op").and_then(Value::as_str) == Some("refreshFailureText") {
        let outcome = record.get("outcome").and_then(Value::as_str).unwrap_or("");
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(refresh_failure_text(outcome).to_string()));
        return Ok(Value::Object(result));
    }
    if record.get("op").and_then(Value::as_str) == Some("listedCard") {
        return listed_card_op(&Value::Object(record.clone()));
    }
    if record.get("op").and_then(Value::as_str) == Some("refusalResponse") {
        return refusal_response_op(&Value::Object(record.clone()));
    }
    if record.get("op").and_then(Value::as_str) != Some("bodyFrom") {
        return Err("invalidRequest".to_string());
    }
    body_from(&request)
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_dashboard_tools_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_dashboard_tools_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
