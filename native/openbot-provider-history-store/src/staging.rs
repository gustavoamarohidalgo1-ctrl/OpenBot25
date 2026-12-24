use super::{field_bool, field_num, invalid};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

const INLINE_REPLY_BYTES: usize = 15 * 1024 * 1024;

pub fn digest(text: &str) -> String {
    format!("\"sha256:{:x}\"", Sha256::digest(text.as_bytes()))
}

pub(super) fn is_compacted(text: &str) -> bool {
    text.starts_with("\"sha256:")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fragment {
    pub turn_id: String,
    pub complete: bool,
    pub status: Option<String>,
    pub started_at: Option<f64>,
    pub item_offset: Option<i64>,
    pub items: Vec<Item>,
}

#[derive(Deserialize)]
pub struct Item {
    pub id: Option<String>,
    pub kind: String,
    pub json: String,
}

#[derive(Deserialize)]
pub struct PriorTurn {
    pub imported: i64,
    pub complete: i64,
    pub turn_status: Option<String>,
}

#[derive(Deserialize)]
pub struct Stored {
    pub item_index: i64,
    pub item_json: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Context {
    pub prior: Option<PriorTurn>,
    pub max_index: Option<i64>,
    pub compacted: bool,
    pub state: String,
    pub has_cursor: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Write {
    pub key: String,
    pub index: i64,
    pub position: usize,
    pub merged: Option<String>,
    deferred_merge: bool,
}

impl Write {
    pub fn text<'a>(&'a self, fragment: &'a Fragment) -> &'a str {
        self.merged
            .as_deref()
            .unwrap_or(&fragment.items[self.position].json)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub writes: Vec<Write>,
    pub changed: bool,
    pub state: Option<&'static str>,
    pub turn_imported: bool,
    pub rewrote_items: bool,
}

pub(super) fn decode_item(text: &str) -> Result<Map<String, Value>, String> {
    let parsed: Value = serde_json::from_str(text).map_err(|_| invalid())?;
    let decoded = openbot_protocol::run(json!({"op":"threadItem","value":&parsed}))?;
    super::merge_stored_item(&parsed, decoded.as_object().ok_or_else(invalid)?)
}

pub(super) fn merge(old: &str, incoming: &str) -> Result<Option<Map<String, Value>>, String> {
    let Ok(previous) = decode_item(old) else {
        return Ok(None);
    };
    let next: Map<String, Value> = serde_json::from_str(incoming).map_err(|_| invalid())?;
    Ok(Some(super::merged_item(&previous, &next)))
}

fn merged_text(old: &str, incoming: &str) -> Result<String, String> {
    let Some(merged) = merge(old, incoming)? else {
        return Ok(incoming.to_owned());
    };
    let mut text = String::new();
    stringify(&mut text, &Value::Object(merged))?;
    Ok(text)
}

pub(super) fn encode_js_json(value: &Value) -> Result<String, String> {
    let mut text = String::new();
    stringify(&mut text, value)?;
    Ok(text)
}

fn stringify(out: &mut String, value: &Value) -> Result<(), String> {
    match value {
        Value::Number(n) if n.is_f64() => {
            let f = n.as_f64().ok_or_else(invalid)?;
            if f == 0.0 {
                out.push('0')
            } else if (1e-6..1e21).contains(&f.abs()) {
                out.push_str(&f.to_string())
            } else {
                let exponent = format!("{f:e}");
                if f.abs() >= 1e21 {
                    out.push_str(&exponent.replace('e', "e+"))
                } else {
                    out.push_str(&exponent)
                }
            }
        }
        Value::Array(a) => {
            out.push('[');
            for (i, v) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',')
                }
                stringify(out, v)?;
            }
            out.push(']');
        }
        Value::Object(o) => {
            out.push('{');
            for (i, (k, v)) in o.iter().enumerate() {
                if i > 0 {
                    out.push(',')
                }
                out.push_str(&serde_json::to_string(k).map_err(|_| invalid())?);
                out.push(':');
                stringify(out, v)?;
            }
            out.push('}');
        }
        _ => out.push_str(&value.to_string()),
    }
    Ok(())
}

pub fn plan(
    fragment: &Fragment,
    context: Context,
    mut lookup: impl FnMut(usize, &str) -> Result<Option<Stored>, String>,
) -> Result<Plan, String> {
    let imported = context.prior.as_ref().is_some_and(|row| row.imported == 1);
    let mut changed = context.prior.as_ref().is_none_or(|row| {
        (fragment.complete && row.complete != 1)
            || (fragment.status.is_some() && fragment.status != row.turn_status)
    });
    let offset = match fragment.item_offset {
        Some(offset) => offset,
        None => context
            .max_index
            .unwrap_or(-1)
            .checked_add(1)
            .ok_or_else(invalid)?,
    };
    let mut writes: Vec<Write> = Vec::new();
    let mut latest: HashMap<String, usize> = HashMap::new();
    let mut deferred: Vec<Write> = Vec::new();
    for (position, item) in fragment.items.iter().enumerate() {
        let mut index = offset
            .checked_add(position.try_into().map_err(|_| invalid())?)
            .ok_or_else(invalid)?;
        let key = item
            .id
            .clone()
            .unwrap_or_else(|| format!("{}:{index}", item.kind));
        let mut merged = None;
        let stored;
        let previous = if let Some(&slot) = latest.get(&key) {
            let row = &writes[slot];
            Some((row.index, row.text(fragment)))
        } else {
            stored = lookup(position, &key)?;
            stored
                .as_ref()
                .map(|row| (row.item_index, row.item_json.as_str()))
        };
        let expand = context.compacted && (changed || !imported);
        if let Some((prior_index, old)) = previous {
            let compacted = is_compacted(old);
            if fragment.item_offset.is_none() && item.id.as_deref().is_some_and(|id| !id.is_empty())
            {
                index = prior_index;
                if !compacted {
                    merged = Some(merged_text(old, &item.json)?)
                }
            }
            if index == prior_index && !(compacted && expand) {
                if compacted && old == digest(&item.json) {
                    deferred.push(Write {
                        key,
                        index,
                        position,
                        merged,
                        deferred_merge: false,
                    });
                    continue;
                }
                if !compacted && old == merged.as_deref().unwrap_or(&item.json) {
                    continue;
                }
            }
        }
        if context.compacted && !expand {
            for row in deferred.drain(..) {
                latest.insert(row.key.clone(), writes.len());
                writes.push(row);
            }
        }
        latest.insert(key.clone(), writes.len());
        writes.push(Write {
            key,
            index,
            position,
            merged,
            deferred_merge: false,
        });
        changed = true;
    }
    let state = if changed || context.state != "complete" {
        Some("active")
    } else if context.has_cursor {
        Some("complete")
    } else {
        None
    };
    Ok(Plan {
        writes,
        changed,
        state,
        turn_imported: !changed && imported,
        rewrote_items: context.compacted && (changed || !imported),
    })
}

#[derive(Deserialize)]
struct Request {
    fragment: Fragment,
    context: Context,
    previous: Vec<Option<Stored>>,
}

pub(super) fn plan_fragment(request: Value) -> Result<Value, String> {
    let Request {
        fragment,
        context,
        mut previous,
    } = serde_json::from_value(request).map_err(|_| invalid())?;
    if previous.len() != fragment.items.len() {
        return Err(invalid());
    }
    let mut result = plan(&fragment, context, |pos, _| Ok(previous[pos].take()))?;
    let reply_bound: usize = result
        .writes
        .iter()
        .map(|row| 160 + 6 * row.key.len() + 2 * row.merged.as_ref().map_or(0, String::len))
        .sum();
    if reply_bound > INLINE_REPLY_BYTES {
        for row in &mut result.writes {
            row.deferred_merge = row.merged.take().is_some();
        }
    }
    serde_json::to_value(result).map_err(|_| invalid())
}

pub(super) fn turn_query(input: &Value) -> Result<Value, String> {
    let mut predicate = String::from("session_id = ?");
    let mut params = Vec::new();
    if let Some(after) = input.get("after").filter(|after| !after.is_null()) {
        if after["startedAt"].is_null() {
            predicate.push_str(" AND turn_started_at IS NULL AND turn_id < ?");
        } else {
            predicate.push_str(" AND (turn_started_at IS NULL OR turn_started_at < ? OR (turn_started_at = ? AND turn_id < ?))");
            params.push(&after["startedAt"]);
            params.push(&after["startedAt"]);
        }
        params.push(&after["turnId"]);
    }
    let value = json!({ "predicate": predicate, "params": params });
    let encoded = encode_js_json(&value)?;
    let mut result = value.as_object().cloned().ok_or_else(invalid)?;
    result.insert("json".to_string(), Value::String(encoded));
    Ok(Value::Object(result))
}

pub(super) fn item_query(input: &Value) -> Result<Value, String> {
    let filter = if field_bool(input, "pendingOnly").unwrap_or(false) {
        " AND imported = 0"
    } else {
        ""
    };
    let after = field_num(input, "afterIndex").unwrap_or(-1.0);
    let value = json!({ "predicate": filter, "params": [after] });
    let encoded = encode_js_json(&value)?;
    let mut result = value.as_object().cloned().ok_or_else(invalid)?;
    result.insert("json".to_string(), Value::String(encoded));
    Ok(Value::Object(result))
}
