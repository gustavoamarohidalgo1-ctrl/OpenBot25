use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn nullable_text(parent: &Map<String, Value>, name: &str) -> Option<Option<String>> {
    match parent.get(name) {
        Some(Value::String(text)) => Some(Some(text.clone())),
        Some(Value::Null) | None => Some(None),
        Some(_) => None,
    }
}

fn error_out(message: impl Into<String>) -> Value {
    json!({ "kind": "error", "message": message.into() })
}

fn change_out(change: Map<String, Value>, body: Option<Value>) -> Value {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("change".to_string()));
    out.insert("change".to_string(), Value::Object(change));
    if let Some(body_value) = body {
        out.insert("body".to_string(), body_value);
    }
    Value::Object(out)
}

fn failure_text(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "gone" => "The card or its update changed before the run ended.",
        "exit" => "The command exited with an error. Run it in a shell to see why.",
        "timeout" => "The command did not end in 20 seconds.",
        "output" => "The command output did not fit the card: a chart needs chart block lines, a number its value on the first line and an optional caption on the second line.",
        "start" => "The command could not start.",
        _ => return None,
    })
}

fn run_body_from(record: &Map<String, Value>) -> Option<Value> {
    let chart = nullable_text(record, "chart")?;
    let number = nullable_text(record, "number")?;
    let text = nullable_text(record, "text")?;
    let caption = nullable_text(record, "caption")?;
    let chart_source = nullable_text(record, "chartSource")?;

    if caption.is_some() && number.is_none() {
        return Some(error_out("Give caption only with number."));
    }
    let given = [chart.is_some(), number.is_some(), text.is_some()]
        .into_iter()
        .filter(|present| *present)
        .count();
    if given == 0 {
        return Some(json!({ "kind": "none" }));
    }
    if given > 1 {
        return Some(error_out("Give exactly one of chart, number or text."));
    }
    let mut body = Map::new();
    if chart.is_some() {
        body.insert("kind".to_string(), Value::String("chart".to_string()));
        body.insert("source".to_string(), Value::String(chart_source?));
    } else if let Some(value) = number {
        body.insert("kind".to_string(), Value::String("stat".to_string()));
        body.insert("value".to_string(), Value::String(value));
        if let Some(caption_text) = caption {
            body.insert("caption".to_string(), Value::String(caption_text));
        }
    } else {
        body.insert("kind".to_string(), Value::String("text".to_string()));
        body.insert("text".to_string(), Value::String(text.unwrap_or_default()));
    }
    Some(json!({ "kind": "body", "body": Value::Object(body) }))
}

fn run_change_for(record: &Map<String, Value>) -> Option<Value> {
    let action = record.get("action")?.as_str()?;
    let agent_id = record.get("agentId")?.as_str()?;
    let card_id = nullable_text(record, "cardId")?;
    let title = nullable_text(record, "title")?;
    let request_text = nullable_text(record, "request")?;
    let before_defined = record.get("beforeDefined")?.as_bool()?;
    let before = nullable_text(record, "before")?;
    let refresh_defined = record.get("refreshDefined")?.as_bool()?;
    let refresh = match record.get("refresh") {
        Some(Value::Null) | None => None,
        Some(value) => Some(value.clone()),
    };
    let cols = match record.get("cols") {
        Some(Value::Number(value)) => value.as_i64(),
        Some(Value::Null) | None => None,
        Some(_) => return None,
    };
    let rows = match record.get("rows") {
        Some(Value::Number(value)) => value.as_i64(),
        Some(Value::Null) | None => None,
        Some(_) => return None,
    };
    if let Some(message) = nullable_text(record, "bodyError")? {
        return Some(error_out(message));
    }
    let body = match record.get("body") {
        Some(Value::Null) | None => None,
        Some(value) => Some(value.clone()),
    };
    let mut change = Map::new();
    match action {
        "add" => {
            if body.is_none() {
                return Some(error_out("add needs one of chart, number or text."));
            }
            let Some(title_text) = title else {
                return Some(error_out("add needs title."));
            };
            if refresh_defined && refresh.is_none() {
                return Some(error_out("add takes refresh only as an object."));
            }
            let mut card = Map::new();
            card.insert("agentId".to_string(), Value::String(agent_id.to_string()));
            card.insert("title".to_string(), Value::String(title_text));
            card.insert("body".to_string(), body.clone().unwrap_or(Value::Null));
            if let Some(c) = cols {
                card.insert("cols".to_string(), Value::Number(c.into()));
            }
            if let Some(r) = rows {
                card.insert("rows".to_string(), Value::Number(r.into()));
            }
            if let Some(req) = request_text {
                card.insert("request".to_string(), Value::String(req));
            }
            if let Some(ref_val) = &refresh {
                card.insert("refresh".to_string(), ref_val.clone());
            }
            if before_defined {
                card.insert(
                    "beforeCardId".to_string(),
                    before.map(Value::String).unwrap_or(Value::Null),
                );
            }
            change.insert("type".to_string(), Value::String("add".to_string()));
            change.insert("card".to_string(), Value::Object(card));
            Some(change_out(change, body))
        }
        "update" => {
            let Some(id) = card_id else {
                return Some(error_out(format!("{action} needs cardId.")));
            };
            if body.is_none() && title.is_none() && request_text.is_none() && !refresh_defined {
                return Some(error_out(
                    "update needs title, request, refresh, or one of chart, number or text.",
                ));
            }
            let mut patch = Map::new();
            if let Some(title_text) = title {
                patch.insert("title".to_string(), Value::String(title_text));
            }
            if let Some(body_value) = &body {
                patch.insert("body".to_string(), body_value.clone());
            }
            if let Some(req) = request_text {
                patch.insert("request".to_string(), Value::String(req));
            }
            if refresh_defined {
                patch.insert("refresh".to_string(), refresh.unwrap_or(Value::Null));
            }
            change.insert("type".to_string(), Value::String("update".to_string()));
            change.insert("cardId".to_string(), Value::String(id));
            change.insert("patch".to_string(), Value::Object(patch));
            Some(change_out(change, body))
        }
        "move" => {
            let Some(id) = card_id else {
                return Some(error_out(format!("{action} needs cardId.")));
            };
            change.insert("type".to_string(), Value::String("move".to_string()));
            change.insert("cardId".to_string(), Value::String(id));
            change.insert(
                "beforeCardId".to_string(),
                before.map(Value::String).unwrap_or(Value::Null),
            );
            Some(change_out(change, None))
        }
        "resize" => {
            let Some(id) = card_id else {
                return Some(error_out(format!("{action} needs cardId.")));
            };
            let (Some(c), Some(r)) = (cols, rows) else {
                return Some(error_out("resize needs cols and rows."));
            };
            change.insert("type".to_string(), Value::String("resize".to_string()));
            change.insert("cardId".to_string(), Value::String(id));
            change.insert("cols".to_string(), Value::Number(c.into()));
            change.insert("rows".to_string(), Value::Number(r.into()));
            Some(change_out(change, None))
        }
        "remove" => {
            let Some(id) = card_id else {
                return Some(error_out(format!("{action} needs cardId.")));
            };
            change.insert("type".to_string(), Value::String("remove".to_string()));
            change.insert("cardId".to_string(), Value::String(id));
            Some(change_out(change, None))
        }
        "list" => Some(error_out("list changes nothing.")),
        _ => None,
    }
}

fn run_listed_cards(record: &Map<String, Value>) -> Option<Value> {
    let agent_id = record.get("agentId")?.as_str()?;
    let with_source = record.get("withSource")?.as_bool()?;
    let cards = record.get("cards")?.as_array()?;
    let mut listed = Vec::with_capacity(cards.len());
    for card in cards {
        let card_record = card.as_object()?;
        let id = nullable_text(card_record, "id")??;
        let title = nullable_text(card_record, "title")??;
        let card_agent = nullable_text(card_record, "agentId")??;
        let cols = match card_record.get("cols") {
            Some(Value::Number(value)) => value.clone(),
            _ => return None,
        };
        let rows = match card_record.get("rows") {
            Some(Value::Number(value)) => value.clone(),
            _ => return None,
        };
        let updated_at = nullable_text(card_record, "updatedAt")??;
        let body = card_record.get("body")?.as_object()?;
        let kind = nullable_text(body, "kind")??;

        let mut entry = Map::new();
        entry.insert("cardId".to_string(), Value::String(id));
        entry.insert("title".to_string(), Value::String(title));
        entry.insert("kind".to_string(), Value::String(kind.clone()));
        match kind.as_str() {
            "chart" => {
                let chart_type = nullable_text(body, "chartType")?;
                entry.insert(
                    "chartType".to_string(),
                    chart_type.map(Value::String).unwrap_or(Value::Null),
                );
                if with_source {
                    entry.insert("chart".to_string(), Value::String(nullable_text(body, "source")??));
                }
            }
            "stat" => {
                entry.insert("number".to_string(), Value::String(nullable_text(body, "value")??));
                if let Some(caption) = nullable_text(body, "caption")? {
                    entry.insert("caption".to_string(), Value::String(caption));
                }
            }
            "text" => {
                entry.insert("text".to_string(), Value::String(nullable_text(body, "text")??));
            }
            _ => return None,
        }
        entry.insert("cols".to_string(), Value::Number(cols));
        entry.insert("rows".to_string(), Value::Number(rows));
        entry.insert("madeByYou".to_string(), Value::Bool(card_agent == agent_id));
        if let Some(req) = nullable_text(card_record, "request")? {
            entry.insert("request".to_string(), Value::String(req));
        }
        match card_record.get("refresh") {
            Some(Value::Null) | None => {}
            Some(Value::Object(refresh)) => {
                let every = match refresh.get("everySeconds") {
                    Some(Value::Number(value)) => value.clone(),
                    _ => return None,
                };
                let mut listed_refresh = Map::new();
                listed_refresh.insert("everySeconds".to_string(), Value::Number(every));
                if card_agent == agent_id
                    && let Some(command) = nullable_text(refresh, "command")?
                {
                    listed_refresh.insert("command".to_string(), Value::String(command));
                }
                if let Some(failure) = nullable_text(refresh, "failure")? {
                    listed_refresh.insert(
                        "lastRunFailed".to_string(),
                        Value::String(failure_text(&failure)?.to_string()),
                    );
                }
                entry.insert("refresh".to_string(), Value::Object(listed_refresh));
            }
            Some(_) => return None,
        }
        entry.insert("updatedAt".to_string(), Value::String(updated_at));
        listed.push(Value::Object(entry));
    }
    Some(json!({ "listed": Value::Array(listed) }))
}

fn handle(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    match record.get("op")?.as_str()? {
        "bodyFrom" => run_body_from(record),
        "changeFor" => run_change_for(record),
        "listedCards" => run_listed_cards(record),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_dashboard_tools_v1(input: *const c_char) -> *mut c_char {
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
    fn validates_body_from_variants_and_errors() {
        assert_eq!(
            handle(&json!({
                "op": "bodyFrom",
                "chart": null,
                "number": "42",
                "text": null,
                "caption": "total",
                "chartSource": null
            }))
            .unwrap(),
            json!({ "kind": "body", "body": { "kind": "stat", "value": "42", "caption": "total" } })
        );
        assert_eq!(
            handle(&json!({
                "op": "bodyFrom",
                "chart": null,
                "number": null,
                "text": "hi",
                "caption": "bad",
                "chartSource": null
            }))
            .unwrap()["kind"],
            "error"
        );
    }

    #[test]
    fn plans_add_and_resize_dashboard_changes() {
        let added = handle(&json!({
            "op": "changeFor",
            "action": "add",
            "agentId": "a1",
            "cardId": null,
            "title": "Revenue",
            "request": null,
            "beforeDefined": false,
            "before": null,
            "refreshDefined": false,
            "refresh": null,
            "cols": 2,
            "rows": 1,
            "bodyError": null,
            "body": { "kind": "stat", "value": "100" }
        }))
        .unwrap();
        assert_eq!(added["kind"], "change");
        assert_eq!(added["change"]["type"], "add");
        assert_eq!(added["change"]["card"]["title"], "Revenue");
    }

    #[test]
    fn formats_listed_cards_hiding_other_agent_refresh_commands() {
        let listed = handle(&json!({
            "op": "listedCards",
            "agentId": "a1",
            "withSource": false,
            "cards": [
                {
                    "id": "c1",
                    "title": "CPU",
                    "agentId": "a2",
                    "cols": 1,
                    "rows": 1,
                    "request": null,
                    "updatedAt": "2026-12-13T00:00:00Z",
                    "body": { "kind": "stat", "value": "15%" },
                    "refresh": { "everySeconds": 60, "command": "secret", "failure": "timeout" }
                }
            ]
        }))
        .unwrap();
        let card = &listed["listed"][0];
        assert_eq!(card["madeByYou"], false);
        assert!(card["refresh"].get("command").is_none());
        assert_eq!(card["refresh"]["lastRunFailed"], "The command did not end in 20 seconds.");
    }
}
