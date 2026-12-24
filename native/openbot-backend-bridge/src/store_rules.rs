use crate::js_text::{
    flag_field, input_fields, list_field, number_field, optional_text, reply, text_field,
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

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let value = match request.get("op").and_then(Value::as_str).unwrap_or("") {
        "storeRules.usageTargets" => usage_targets(input)?,
        "storeRules.accountUsageTargets" => account_usage_targets(input)?,
        "storeRules.startOrder" => start_order(input)?,
        _ => return Err("unknownOperation".to_string()),
    };
    Ok(reply(value))
}
