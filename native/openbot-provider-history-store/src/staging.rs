use super::invalid;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

pub fn digest(text: &str) -> String {
    format!("\"sha256:{:x}\"", Sha256::digest(text.as_bytes()))
}

pub(super) fn is_compacted(text: &str) -> bool {
    text.starts_with("\"sha256:")
}

pub struct Fragment {
    pub turn_id: String,
    pub complete: bool,
    pub status: Option<String>,
    pub started_at: Option<f64>,
    pub item_offset: Option<i64>,
    pub items: Vec<Item>,
}

pub struct Item {
    pub id: Option<String>,
    pub kind: String,
    pub json: String,
}

pub struct PriorTurn {
    pub imported: i64,
    pub complete: i64,
    pub turn_status: Option<String>,
}

pub struct Stored {
    pub item_index: i64,
    pub item_json: String,
}

pub struct Context {
    pub prior: Option<PriorTurn>,
    pub max_index: Option<i64>,
    pub compacted: bool,
    pub state: String,
    pub has_cursor: bool,
}

pub struct Write {
    pub key: String,
    pub index: i64,
    pub position: usize,
    pub merged: Option<String>,
}

impl Write {
    pub fn text<'a>(&'a self, fragment: &'a Fragment) -> &'a str {
        self.merged
            .as_deref()
            .unwrap_or(&fragment.items[self.position].json)
    }
}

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

pub fn encode_js_json(value: &Value) -> Result<String, String> {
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

fn optional<'a>(fields: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    fields.get(key).filter(|value| !value.is_null())
}

fn typed<'a, T>(value: Option<&'a Value>, read: fn(&'a Value) -> Option<T>) -> Result<Option<T>, String> {
    value.map(|value| read(value).ok_or_else(invalid)).transpose()
}

fn whole_number(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_f64().filter(|number| number.fract() == 0.0).map(|number| number as i64))
}

impl Fragment {
    pub fn parse(value: &Value) -> Result<Fragment, String> {
        let fields = value.as_object().ok_or_else(invalid)?;
        let text = |key: &str| typed(optional(fields, key), Value::as_str);
        Ok(Fragment {
            turn_id: text("turnId")?.ok_or_else(invalid)?.to_string(),
            complete: fields.get("complete").and_then(Value::as_bool).ok_or_else(invalid)?,
            status: text("status")?.map(str::to_string),
            started_at: typed(optional(fields, "startedAt"), Value::as_f64)?,
            item_offset: typed(optional(fields, "itemOffset"), whole_number)?,
            items: fields
                .get("items")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?
                .iter()
                .map(Item::parse)
                .collect::<Result<_, _>>()?,
        })
    }
}

impl Item {
    fn parse(value: &Value) -> Result<Item, String> {
        let fields = value.as_object().ok_or_else(invalid)?;
        Ok(Item {
            id: typed(optional(fields, "id"), Value::as_str)?.map(str::to_string),
            kind: fields.get("type").and_then(Value::as_str).ok_or_else(invalid)?.to_string(),
            json: encode_js_json(value)?,
        })
    }
}

pub fn plan<E: From<String>>(
    fragment: &Fragment,
    context: Context,
    mut lookup: impl FnMut(&str) -> Result<Option<Stored>, E>,
) -> Result<Plan, E> {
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
            stored = lookup(&key)?;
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
