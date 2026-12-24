use serde_json::{Map, Value};
use std::borrow::Cow;
use std::cmp::Reverse;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::OnceLock;

fn invalid() -> String {
    "invalidRequest".to_string()
}

#[derive(Clone)]
struct Entry {
    id: Option<String>,
    title: String,
    place: String,
    about: String,
    words: String,
    found_without: Vec<String>,
    answers_provider_account: bool,
}

fn required_string(record: &Map<String, Value>, field: &str) -> Result<String, String> {
    match record.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn string_array(value: &Value) -> Result<Vec<String>, String> {
    match value {
        Value::Array(items) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn parse_entry(record: &Map<String, Value>, id: Option<String>) -> Result<Entry, String> {
    let found_without = match record.get("foundWithoutServerWord") {
        None | Some(Value::Null) => Vec::new(),
        Some(value) => string_array(value)?,
    };
    let answers = match record.get("answersProviderAccountQuestion") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err(invalid()),
    };
    Ok(Entry {
        id,
        title: required_string(record, "title")?,
        place: required_string(record, "place")?,
        about: required_string(record, "about")?,
        words: required_string(record, "words")?,
        found_without,
        answers_provider_account: answers,
    })
}

fn parse_entries(value: &Value, with_id: bool) -> Result<Vec<Entry>, String> {
    value
        .as_array()
        .ok_or_else(invalid)?
        .iter()
        .map(|item| {
            let record = item.as_object().ok_or_else(invalid)?;
            let id = with_id.then(|| required_string(record, "id")).transpose()?;
            parse_entry(record, id)
        })
        .collect()
}

struct Catalog {
    source: Value,
    settings: Vec<Entry>,
    servers: Vec<Entry>,
    chats: Vec<Entry>,
}

fn catalog() -> Result<&'static Catalog, String> {
    static CATALOG: OnceLock<Result<Catalog, String>> = OnceLock::new();
    CATALOG
        .get_or_init(|| {
            let source: Value =
                serde_json::from_str(include_str!("../catalog.json")).map_err(|_| invalid())?;
            let settings = source["settings"]
                .as_object()
                .ok_or_else(invalid)?
                .iter()
                .map(|(id, item)| {
                    parse_entry(item.as_object().ok_or_else(invalid)?, Some(id.clone()))
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Catalog {
                settings,
                servers: parse_entries(&source["servers"], false)?,
                chats: parse_entries(&source["chats"], false)?,
                source,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn matches_catalog(request: &Value) -> Result<Value, String> {
    let data = catalog()?;
    let ids = string_array(&request["ids"])?;
    let matches = request["catalog"] == data.source
        && data
            .settings
            .iter()
            .filter_map(|entry| entry.id.as_ref())
            .eq(ids.iter());
    Ok(serde_json::json!({ "matches": matches }))
}

fn entries(request: &Value, with_id: bool) -> Result<Cow<'static, [Entry]>, String> {
    let items = &request["entries"];
    if items == "catalog" {
        let data = catalog()?;
        return Ok(Cow::Borrowed(if with_id {
            &data.settings
        } else {
            &data.chats
        }));
    }
    parse_entries(items, with_id).map(Cow::Owned)
}

fn server_entries(request: &Value, provider_words: &[String]) -> Result<Vec<Entry>, String> {
    let places = &request["places"];
    if places != "catalog" {
        return parse_entries(places, false);
    }
    let mut rows = catalog()?.servers.clone();
    for entry in rows
        .iter_mut()
        .filter(|entry| entry.answers_provider_account)
    {
        for word in provider_words {
            entry.words.push(' ');
            entry.words.push_str(word);
        }
    }
    Ok(rows)
}

fn terms(text: &str) -> Vec<String> {
    let lowered = text.to_lowercase();
    let mut result: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in lowered.chars() {
        if ch.is_alphanumeric() {
            current.push(ch);
        } else {
            if current.len() > 1 {
                result.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
    }
    if current.len() > 1 {
        result.push(current);
    }
    result
}

fn hits(term: &str, words: &[String]) -> bool {
    words.iter().any(|word| {
        word == term
            || (term.len() > 3 && word.starts_with(term))
            || (word.len() > 3 && term.starts_with(word.as_str()))
    })
}

fn score(query_terms: &[String], entry: &Entry, sentences: bool) -> i64 {
    let title = terms(&entry.title);
    let words = terms(&entry.words);
    let rest = if sentences {
        terms(&format!("{} {}", entry.about, entry.place))
    } else {
        Vec::new()
    };
    let mut total: i64 = 0;
    for term in query_terms {
        if hits(term, &title) {
            total += 3;
        } else if hits(term, &words) {
            total += 2;
        } else if term.len() > 2 && hits(term, &rest) {
            total += 1;
        }
    }
    total
}

fn rank<'a>(
    entries: impl Iterator<Item = &'a Entry>,
    query_terms: &[String],
    limit: i64,
    sentences: bool,
) -> Vec<&'a Entry> {
    if query_terms.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(&Entry, i64)> = entries
        .map(|entry| (entry, score(query_terms, entry, sentences)))
        .filter(|(_, value)| *value > 0)
        .collect();
    scored.sort_by_key(|left| Reverse(left.1));
    let keep = if limit < 0 {
        scored.len().saturating_sub(limit.unsigned_abs() as usize)
    } else {
        (limit as usize).min(scored.len())
    };
    scored
        .into_iter()
        .take(keep)
        .map(|(entry, _)| entry)
        .collect()
}

fn summary_object(entry: &Entry) -> Value {
    let mut result = Map::new();
    if let Some(id) = &entry.id {
        result.insert("id".to_string(), Value::String(id.clone()));
    }
    result.insert("title".to_string(), Value::String(entry.title.clone()));
    result.insert("place".to_string(), Value::String(entry.place.clone()));
    result.insert("about".to_string(), Value::String(entry.about.clone()));
    Value::Object(result)
}

fn summaries_result(entries: Vec<&Entry>) -> Value {
    let mut result = Map::new();
    result.insert(
        "summaries".to_string(),
        Value::Array(entries.into_iter().map(summary_object).collect()),
    );
    Value::Object(result)
}

fn required_limit(request: &Value) -> Result<i64, String> {
    match request.get("limit") {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn setting_link_summary(request: &Value) -> Result<Value, String> {
    let entries = entries(request, true)?;
    let id = required_string(request.as_object().ok_or_else(invalid)?, "id")?;
    let entry = entries
        .iter()
        .find(|candidate| candidate.id.as_deref() == Option::Some(id.as_str()))
        .ok_or_else(invalid)?;
    Ok(summary_object(entry))
}

fn agent_access_summary(request: &Value) -> Result<Value, String> {
    let level_names: Option<Vec<String>> = match request.get("levelNames") {
        None | Some(Value::Null) => None,
        Some(value) => Option::Some(string_array(value)?),
    };
    let mut result = Map::new();
    match level_names {
        None => {
            result.insert("kind".to_string(), Value::String("same".to_string()));
        }
        Some(names) => {
            result.insert("kind".to_string(), Value::String("modified".to_string()));
            result.insert(
                "about".to_string(),
                Value::String(format!(
                    "What the agent can do without approval. Your choices are: {}. For another agent, read_agent gives its choices in permissionLevels.",
                    names.join(", ")
                )),
            );
        }
    }
    Ok(Value::Object(result))
}

fn search_setting_links(request: &Value) -> Result<Value, String> {
    let query = required_string(request.as_object().ok_or_else(invalid)?, "query")?;
    let limit = required_limit(request)?;
    let entries = entries(request, true)?;
    Ok(summaries_result(rank(
        entries.iter(),
        &terms(&query),
        limit,
        true,
    )))
}

fn search_chat_places(request: &Value) -> Result<Value, String> {
    let query = required_string(request.as_object().ok_or_else(invalid)?, "query")?;
    let limit = required_limit(request)?;
    let entries = entries(request, false)?;
    Ok(summaries_result(rank(
        entries.iter(),
        &terms(&query),
        limit,
        false,
    )))
}

fn search_server_places(request: &Value) -> Result<Value, String> {
    let query = required_string(request.as_object().ok_or_else(invalid)?, "query")?;
    let limit = required_limit(request)?;
    let server_terms = string_array(request.get("serverTerms").ok_or_else(invalid)?)?;
    let provider_words = string_array(request.get("providerWords").ok_or_else(invalid)?)?;
    let account_words = string_array(request.get("accountWords").ok_or_else(invalid)?)?;
    let places = server_entries(request, &provider_words)?;
    let query_terms = terms(&query);
    let asks_about_provider_account = query_terms.iter().any(|term| hits(term, &account_words))
        && query_terms.iter().any(|term| provider_words.contains(term));
    let has_server_term = query_terms.iter().any(|term| hits(term, &server_terms));
    let gated = places.iter().filter(|entry| {
        has_server_term
            || query_terms
                .iter()
                .any(|term| hits(term, &entry.found_without))
            || (entry.answers_provider_account && asks_about_provider_account)
    });
    let scored_terms: Vec<String> = query_terms
        .iter()
        .filter(|term| !hits(term, &server_terms))
        .cloned()
        .collect();
    Ok(summaries_result(rank(gated, &scored_terms, limit, false)))
}

fn sl_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn sl_op_rank_indexes(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let scores = record
        .get("scores")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_f64().unwrap_or(0.0))
                .collect::<Vec<f64>>()
        })
        .unwrap_or_default();
    let limit = record
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let mut indexed: Vec<(usize, f64)> = scores
        .iter()
        .enumerate()
        .filter(|(_, score)| **score > 0.0)
        .map(|(index, score)| (index, *score))
        .collect();
    indexed.sort_by(|left, right| {
        right
            .1
            .partial_cmp(&left.1)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let selected: Vec<Value> = indexed
        .into_iter()
        .take(limit)
        .map(|(index, _)| Value::from(index as i64))
        .collect();
    sl_value_result(Value::Array(selected))
}

fn sl_terms_of(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|character: char| !character.is_alphanumeric())
        .filter(|term| term.encode_utf16().count() > 1)
        .map(|term| term.to_string())
        .collect()
}

fn sl_hits(term: &str, words: &[String]) -> bool {
    let term_len = term.encode_utf16().count();
    words.iter().any(|word| {
        word == term
            || (term_len > 3 && word.starts_with(term))
            || (word.encode_utf16().count() > 3 && term.starts_with(word.as_str()))
    })
}

fn sl_op_score(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let title = sl_terms_of(&text_of("title"));
    let words = sl_terms_of(&text_of("words"));
    let rest = if record.get("sentences") == Some(&Value::Bool(true)) {
        sl_terms_of(&text_of("rest"))
    } else {
        Vec::new()
    };
    let query_terms: Vec<String> = record
        .get("queryTerms")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| text.to_string())
                .collect()
        })
        .unwrap_or_default();
    let mut total = 0i64;
    for term in &query_terms {
        if sl_hits(term, &title) {
            total += 3;
        } else if sl_hits(term, &words) {
            total += 2;
        } else if term.encode_utf16().count() > 2 && sl_hits(term, &rest) {
            total += 1;
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::from(total));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "matchesCatalog" => matches_catalog(&request),
        "score" => sl_op_score(&request),
        "rankIndexes" => sl_op_rank_indexes(&request),
        "settingLinkSummary" => setting_link_summary(&request),
        "agentAccessSummary" => agent_access_summary(&request),
        "searchSettingLinks" => search_setting_links(&request),
        "searchChatPlaces" => search_chat_places(&request),
        "searchServerPlaces" => search_server_places(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_setting_links_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_setting_links_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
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
