use crate::wire::text;
use serde_json::{Value, json};

struct Usage {
    total: f64,
    rows: Vec<(&'static str, f64)>,
    tool_results: f64,
}

fn count(value: &Value, name: &str) -> Option<f64> {
    value
        .get(name)?
        .as_f64()
        .filter(|count| count.is_finite() && *count >= 0.0)
}

fn category(name: &str) -> Option<&'static str> {
    match name {
        "System prompt" => Some("systemPrompt"),
        "Memory files" => Some("memoryFiles"),
        "System tools" | "MCP tools" => Some("tools"),
        "Skills" | "Custom agents" => Some("skills"),
        "Messages" => Some("messages"),
        _ => None,
    }
}

fn entry<'a>(rows: &'a mut Vec<(&'static str, f64)>, name: &'static str) -> &'a mut f64 {
    let index = rows
        .iter()
        .position(|(known, _)| *known == name)
        .unwrap_or_else(|| {
            rows.push((name, 0.0));
            rows.len() - 1
        });
    &mut rows[index].1
}

fn decode(value: &Value) -> Option<Usage> {
    let total = count(value, "totalTokens")?;
    let mut rows = Vec::new();
    for row in value.get("categories")?.as_array()? {
        let name = text(row, "name")?;
        let tokens = count(row, "tokens")?;
        let deferred = match row.get("isDeferred") {
            None => false,
            Some(deferred) => deferred.as_bool()?,
        };
        if let Some(name) = category(name).filter(|_| !deferred) {
            *entry(&mut rows, name) += tokens;
        }
    }
    let tool_results = match value.get("messageBreakdown") {
        None => 0.0,
        Some(parts) => count(parts, "toolCallTokens")? + count(parts, "toolResultTokens")?,
    };
    Some(Usage {
        total,
        rows,
        tool_results,
    })
}

pub fn read(value: &Value) -> Option<Value> {
    let Some(mut usage) = decode(value) else {
        return Some(Value::Null);
    };
    let counted: f64 = usage.rows.iter().map(|(_, tokens)| tokens).sum();
    let excess = counted - usage.total;
    let has_messages = usage.rows.iter().any(|(name, _)| *name == "messages");
    if excess > 0.0 {
        if !has_messages {
            return None;
        }
        *entry(&mut usage.rows, "messages") -= excess;
    }
    let messages = usage
        .rows
        .iter()
        .find(|(name, _)| *name == "messages")
        .map_or(0.0, |(_, tokens)| *tokens);
    if messages < 0.0 {
        return None;
    }
    let tool_results = messages.min(usage.tool_results);
    if tool_results > 0.0 {
        *entry(&mut usage.rows, "toolResults") = tool_results;
        *entry(&mut usage.rows, "messages") -= tool_results;
    }
    if excess < 0.0 {
        usage.rows.push(("other", -excess));
    }
    Some(
        usage
            .rows
            .into_iter()
            .filter(|(_, tokens)| *tokens > 0.0)
            .map(|(category, tokens)| json!({ "category": category, "tokens": tokens }))
            .collect(),
    )
}
