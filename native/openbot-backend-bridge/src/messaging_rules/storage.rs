use crate::js_text::{
    js_number_text, list_field, number_field, number_value, optional_text, text_field, utf16_len,
};
use serde_json::{Map, Value, json};

const BASE64_URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

type Fields = Map<String, Value>;

pub fn direct_message_problem(input: &Fields) -> Result<Value, String> {
    let text = text_field(input, "text")?;
    let problem = if text.is_empty() {
        Some("required")
    } else if utf16_len(text) as f64 > number_field(input, "limit")? {
        Some("tooLong")
    } else if text_field(input, "senderMemberId")? == text_field(input, "recipientMemberId")? {
        Some("self")
    } else {
        None
    };
    Ok(problem.map_or(Value::Null, Value::from))
}

fn base64_url(text: &str) -> String {
    let mut out = String::new();
    for chunk in text.as_bytes().chunks(3) {
        let byte = |index: usize| u32::from(chunk.get(index).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for index in 0..=chunk.len() {
            let digit = bits >> (18 - 6 * index) & 63;
            out.push(char::from(BASE64_URL[digit as usize]));
        }
    }
    out
}

pub fn direct_page_info(input: &Fields) -> Result<Value, String> {
    let older_count = number_field(input, "olderCount")?;
    let first_sequence = number_field(input, "firstSequence")?;
    let has_older = older_count > 0.0;
    let mut info = Map::new();
    info.insert("hasOlder".to_string(), Value::Bool(has_older));
    let cursor = has_older.then(|| {
        base64_url(&format!(
            "{{\"version\":1,\"sequence\":{}}}",
            js_number_text(first_sequence)
        ))
    });
    info.insert("olderCursor".to_string(), json!(cursor));
    if has_older {
        info.insert("olderCount".to_string(), number_value(older_count));
    }
    if let Some(oldest_at) = optional_text(input, "oldestAt")?.filter(|text| !text.is_empty()) {
        info.insert("oldestAt".to_string(), Value::from(oldest_at));
    }
    Ok(Value::Object(info))
}

pub fn history_query(input: &Fields) -> Result<Value, String> {
    let mut conditions = vec!["connection_id = ?", "platform_channel_id = ?"];
    let mut values = vec![
        text_field(input, "connectionId")?,
        text_field(input, "platformChannelId")?,
    ];
    if let Some(thread_key) = optional_text(input, "threadKey")? {
        conditions.push("thread_key = ?");
        values.push(thread_key);
    }
    if let Some(before) = optional_text(input, "before")?.filter(|text| !text.is_empty()) {
        conditions.push("sent_at < ?");
        values.push(before);
    }
    Ok(json!({ "conditions": conditions.join(" AND "), "values": values }))
}

pub fn trim_count(input: &Fields) -> Result<Value, String> {
    let limit = number_field(input, "limit")?;
    let sizes = list_field(input, "sizes")?
        .iter()
        .map(|size| {
            size.as_f64()
                .ok_or_else(|| "invalidField:sizes".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut total = sizes.iter().fold(0.0, |total, size| total + size);
    let mut count = 0;
    for size in sizes {
        if total <= limit {
            break;
        }
        total -= size;
        count += 1;
    }
    Ok(Value::from(count))
}

pub fn saved_files(input: &Fields) -> Result<Value, String> {
    let file_id = text_field(input, "fileId")?;
    let path = text_field(input, "path")?;
    let size = number_value(number_field(input, "size")?);
    let mut found = false;
    let mut files = list_field(input, "files")?.to_vec();
    for file in files.iter_mut().filter_map(Value::as_object_mut) {
        if file.get("id").and_then(Value::as_str) != Some(file_id) {
            continue;
        }
        found = true;
        file.insert("path".to_string(), Value::from(path));
        file.insert("size".to_string(), size.clone());
    }
    Ok(if found {
        Value::Array(files)
    } else {
        Value::Null
    })
}
