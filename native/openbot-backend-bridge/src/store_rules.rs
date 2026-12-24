use crate::js_text::{
    flag_field, input_fields, js_trim, list_field, number_field, optional_text, reply, text_field,
    utf16_len,
};
use serde_json::{Map, Value, json};

type Fields = Map<String, Value>;

struct UsageRow<'a> {
    id: &'a str,
    order: f64,
    off: bool,
    connecting: bool,
    sign_in_pending: bool,
    available: bool,
    accounts: bool,
}

struct ThreadOwner<'a> {
    id: &'a str,
    legacy_id: String,
    has_thread: bool,
}

fn records<'a>(input: &'a Fields, key: &str) -> Result<Vec<&'a Fields>, String> {
    list_field(input, key)?
        .iter()
        .map(|item| {
            item.as_object()
                .ok_or_else(|| format!("invalidField:{key}"))
        })
        .collect()
}

fn usage_rows(input: &Fields) -> Result<Vec<UsageRow<'_>>, String> {
    let mut rows = records(input, "providers")?
        .into_iter()
        .map(|row| {
            Ok(UsageRow {
                id: text_field(row, "id")?,
                order: number_field(row, "order")?,
                off: flag_field(row, "off")?,
                connecting: flag_field(row, "connecting")?,
                sign_in_pending: flag_field(row, "signInPending")?,
                available: flag_field(row, "available")?,
                accounts: flag_field(row, "accounts")?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    rows.sort_by(|left, right| left.order.total_cmp(&right.order));
    Ok(rows)
}

fn usage_targets(input: &Fields) -> Result<Value, String> {
    let only = optional_text(input, "only")?;
    let mut rows = usage_rows(input)?;
    rows.retain(|row| !(row.off || row.connecting && row.sign_in_pending));
    let has =
        |id: &str, test: fn(&UsageRow) -> bool| rows.iter().any(|row| row.id == id && test(row));
    let targets = rows
        .iter()
        .filter(|row| only.is_none_or(|id| id == row.id))
        .filter_map(|row| {
            let available = has(row.id, |other| other.available);
            let connecting = has(row.id, |other| other.connecting);
            (available || row.accounts)
                .then(|| json!({ "id": row.id, "connecting": connecting, "available": available }))
        })
        .collect();
    Ok(Value::Array(targets))
}

fn account_usage_targets(input: &Fields) -> Result<Value, String> {
    let targets = usage_rows(input)?
        .iter()
        .filter(|row| !row.off && !row.connecting)
        .map(|row| Value::from(row.id))
        .collect();
    Ok(Value::Array(targets))
}

fn start_order(input: &Fields) -> Result<Value, String> {
    let preferred = text_field(input, "preferred")?;
    let drivers = records(input, "drivers")?
        .into_iter()
        .map(|driver| {
            let id = text_field(driver, "id")?;
            let cli = optional_text(driver, "cliProvider")?.unwrap_or(id);
            Ok((id, flag_field(driver, "starts")?, cli == "pi"))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let first = drivers
        .iter()
        .find(|(id, starts, _)| *starts && *id == preferred)
        .or_else(|| drivers.iter().find(|(_, starts, _)| *starts))
        .map(|(id, _, _)| *id);
    let mut rest: Vec<_> = drivers
        .iter()
        .filter(|(id, _, _)| Some(*id) != first)
        .collect();
    rest.sort_by_key(|(_, _, uses_pi)| *uses_pi);
    let others_follow = rest.iter().any(|(_, starts, _)| *starts);
    let rest: Vec<&str> = rest.into_iter().map(|(id, _, _)| *id).collect();
    Ok(json!({ "first": first, "rest": rest, "othersFollow": others_follow }))
}

fn is_uuid_v4(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            14 => byte == b'4',
            19 => matches!(byte, b'8' | b'9' | b'a' | b'b' | b'A' | b'B'),
            _ => byte.is_ascii_hexdigit(),
        })
}

fn legacy_agent_id(id: &str) -> String {
    match id.strip_prefix("agent-").filter(|rest| is_uuid_v4(rest)) {
        Some(rest) => format!("bot-{rest}"),
        None => id.to_string(),
    }
}

fn adopt_threads(input: &Fields) -> Result<Value, String> {
    let mut owners = records(input, "agents")?
        .into_iter()
        .map(|agent| {
            let id = text_field(agent, "id")?;
            Ok(ThreadOwner {
                id,
                legacy_id: legacy_agent_id(id),
                has_thread: flag_field(agent, "hasThread")?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let threads = records(input, "threads")?;
    let mut adopted = Vec::new();
    for thread in &threads {
        let wanted = text_field(thread, "agentId")?;
        let thread_id = text_field(thread, "threadId")?;
        let found = owners
            .iter()
            .position(|owner| owner.id == wanted)
            .or_else(|| owners.iter().position(|owner| owner.legacy_id == wanted));
        let Some(index) = found.filter(|index| !owners[*index].has_thread) else {
            continue;
        };
        owners[index].has_thread = !thread_id.is_empty();
        adopted.push(json!({ "agentIndex": index, "threadId": thread_id }));
    }
    let unclaimed = threads.len() - adopted.len();
    Ok(json!({ "adopted": adopted, "unclaimed": unclaimed }))
}

fn routine_field_issue(input: &Fields) -> Result<Value, String> {
    let name = text_field(input, "name")?;
    let instruction = text_field(input, "instruction")?;
    let too_long = |text: &str, key: &str| -> Result<bool, String> {
        Ok(utf16_len(text) as f64 > number_field(input, key)?)
    };
    let issue = if js_trim(name).is_empty() {
        Some("nameRequired")
    } else if too_long(name, "nameLimit")? {
        Some("nameTooLong")
    } else if js_trim(instruction).is_empty() {
        Some("instructionRequired")
    } else if too_long(instruction, "instructionLimit")? {
        Some("instructionTooLong")
    } else {
        None
    };
    Ok(json!(issue))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let value = match request.get("op").and_then(Value::as_str).unwrap_or("") {
        "storeRules.usageTargets" => usage_targets(input)?,
        "storeRules.accountUsageTargets" => account_usage_targets(input)?,
        "storeRules.startOrder" => start_order(input)?,
        "storeRules.adoptThreads" => adopt_threads(input)?,
        "storeRules.routineFieldIssue" => routine_field_issue(input)?,
        _ => return Err("unknownOperation".to_string()),
    };
    Ok(reply(value))
}
