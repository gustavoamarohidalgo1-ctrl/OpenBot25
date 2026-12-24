use crate::js_text::{
    flag_field, input_fields, list_field, number_field, optional_text, record_field, reply,
    text_field, utf16_compare,
};
use serde_json::{Map, Value, json};
use std::cmp::Ordering;

const DAY_MS: i64 = 86_400_000;
const LATEST_MS: i64 = 8_640_000_000_000_000;
const FIRST_RETRY_MS: f64 = 60_000.0;
const LONGEST_RETRY_MS: f64 = 900_000.0;
const TEAMMATE_ANSWER_WAIT_MS: f64 = 86_400_000.0;

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let value = match request.get("op").and_then(Value::as_str).unwrap_or("") {
        "crmWorkflowRules.activityEntries" => activity_entries(input)?,
        "crmWorkflowRules.chatOutputChoice" => chat_output_choice(input)?,
        "crmWorkflowRules.postOutcome" => post_outcome(input)?,
        "crmWorkflowRules.teammateWait" => teammate_wait(input)?,
        _ => return Err("unknownOperation".to_string()),
    };
    Ok(reply(value))
}

fn amount_text(minor: &Value, digits: usize, currency: &str) -> Option<String> {
    let raw = minor.as_i64()?.to_string();
    let padded = format!(
        "{}{raw}",
        "0".repeat((digits + 1).saturating_sub(raw.len()))
    );
    if digits == 0 {
        return Some(format!("{padded} {currency}"));
    }
    let (whole, fraction) = padded.split_at(padded.len() - digits);
    Some(format!("{whole}.{fraction} {currency}"))
}

fn visible_details(
    activity: &Map<String, Value>,
    hidden_marker: &str,
) -> Result<Option<Map<String, Value>>, String> {
    let mut details = record_field(activity, "details")?.clone();
    if flag_field(activity, "hideFromTo")? {
        for key in ["from", "to"] {
            details.insert(key.to_string(), Value::from(hidden_marker));
        }
    }
    for key in list_field(activity, "drop")?
        .iter()
        .filter_map(Value::as_str)
    {
        details.shift_remove(key);
    }
    let Some(currency) = optional_text(&details, "currency").ok().flatten() else {
        return Ok(Some(details));
    };
    let currency = currency.to_string();
    let digits = activity
        .get("digits")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidField:digits".to_string())? as usize;
    for key in list_field(activity, "amountKeys")?
        .iter()
        .filter_map(Value::as_str)
    {
        let Some(minor) = details.get(key).filter(|value| value.is_number()) else {
            continue;
        };
        let Some(text) = amount_text(minor, digits, &currency) else {
            return Ok(None);
        };
        let shown_key = if key == "amountMinor" { "amount" } else { key };
        details.insert(shown_key.to_string(), Value::String(text));
    }
    if details.get("field").and_then(Value::as_str) == Some("amountMinor") {
        details.insert("field".to_string(), Value::from("amount"));
    }
    details.shift_remove("amountMinor");
    details.shift_remove("currency");
    Ok(Some(details))
}

fn actor_label(actor: &Map<String, Value>) -> Result<Value, String> {
    if text_field(actor, "kind")? == "person" {
        return Ok(Value::from(
            optional_text(actor, "name")?.unwrap_or("owner"),
        ));
    }
    Ok(optional_text(actor, "id")?.map_or(Value::Null, Value::from))
}

fn is_shown(key: &str, value: &Value) -> bool {
    key != "__proto__" && !value.is_null() && value.as_str() != Some("")
}

fn activity_entries(input: &Map<String, Value>) -> Result<Value, String> {
    let hidden_marker = text_field(input, "hiddenMarker")?;
    let mut entries = Vec::new();
    for item in list_field(input, "activities")? {
        let activity = item
            .as_object()
            .ok_or_else(|| "invalidField:activities".to_string())?;
        let Some(details) = visible_details(activity, hidden_marker)? else {
            return Ok(Value::Null);
        };
        let mut entry = Map::new();
        entry.insert("at".to_string(), Value::from(text_field(activity, "at")?));
        entry.insert(
            "kind".to_string(),
            Value::from(text_field(activity, "kind")?),
        );
        entry.insert(
            "by".to_string(),
            actor_label(record_field(activity, "actor")?)?,
        );
        entry.insert(
            "proposedBy".to_string(),
            optional_text(activity, "proposedBy")?.map_or(Value::Null, Value::from),
        );
        entry.extend(details);
        entry.retain(|key, value| is_shown(key, value));
        entries.push(Value::Object(entry));
    }
    Ok(Value::Array(entries))
}

struct Choice<'a> {
    action: &'a str,
    connected: bool,
    answers_origin: bool,
    needs_place: bool,
    place_present: bool,
    has_body: bool,
    has_input: bool,
}

fn refusal(choice: &Choice) -> Option<&'static str> {
    if !choice.connected || (choice.action != "post" && !choice.answers_origin) {
        return Some("noMessage");
    }
    if choice.action == "post" && choice.needs_place && !choice.place_present {
        return Some("placeMissing");
    }
    if choice.action != "react" && !choice.has_body && choice.has_input {
        return Some("eventText");
    }
    None
}

fn known_action(input: &Map<String, Value>) -> Result<&str, String> {
    let actions = list_field(input, "actions")?;
    Ok(optional_text(input, "action")?
        .filter(|action| actions.iter().any(|known| known.as_str() == Some(*action)))
        .unwrap_or("reply"))
}

fn emoji_index(input: &Map<String, Value>) -> Result<usize, String> {
    let emoji = optional_text(input, "emoji")?;
    Ok(list_field(input, "emojiValues")?
        .iter()
        .position(|known| emoji.is_some() && known.as_str() == emoji)
        .unwrap_or(0))
}

fn chat_output_choice(input: &Map<String, Value>) -> Result<Value, String> {
    let chosen = text_field(input, "connection")?;
    let uses_origin = chosen.is_empty() || chosen == text_field(input, "useOrigin")?;
    let origin_present = flag_field(input, "originPresent")?;
    let choice = Choice {
        action: known_action(input)?,
        connected: !uses_origin || origin_present,
        answers_origin: uses_origin || flag_field(input, "chosenIsOrigin")?,
        needs_place: flag_field(input, "needsPlace")?,
        place_present: flag_field(input, "placePresent")?,
        has_body: flag_field(input, "hasBody")?,
        has_input: flag_field(input, "hasInput")?,
    };
    Ok(json!({
        "action": choice.action,
        "emojiIndex": emoji_index(input)?,
        "usesOrigin": uses_origin,
        "refusal": refusal(&choice),
    }))
}

fn iso_text(epoch_ms: f64) -> Option<String> {
    let whole = epoch_ms.trunc();
    if !whole.is_finite() || whole.abs() > LATEST_MS as f64 {
        return None;
    }
    let total = whole as i64;
    let (year, month, day) = civil_date(total.div_euclid(DAY_MS));
    let clock = total.rem_euclid(DAY_MS);
    let year_text = match year {
        0..=9999 => format!("{year:04}"),
        _ if year < 0 => format!("-{:06}", -year),
        _ => format!("+{year:06}"),
    };
    Some(format!(
        "{year_text}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        clock / 3_600_000,
        clock / 60_000 % 60,
        clock / 1000 % 60,
        clock % 1000
    ))
}

fn civil_date(epoch_day: i64) -> (i64, i64, i64) {
    let shifted = epoch_day + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn retry_delay(attempts: f64) -> f64 {
    LONGEST_RETRY_MS.min(FIRST_RETRY_MS * (attempts - 1.0).max(0.0).exp2())
}

fn moment(epoch_ms: f64) -> Result<String, String> {
    iso_text(epoch_ms).ok_or_else(|| "invalidTime".to_string())
}

fn ended(status: &str, reason: &str) -> Value {
    json!({ "kind": "end", "status": status, "reason": reason })
}

fn post_outcome(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(match text_field(input, "failure")? {
        "not-running" => {
            let attempts = number_field(input, "attempts")? + 1.0;
            let next = moment(number_field(input, "atMs")? + retry_delay(attempts))?;
            if utf16_compare(&next, text_field(input, "expiresAt")?) == Ordering::Less {
                json!({ "kind": "retry", "nextAt": next })
            } else {
                ended("failed", "expired")
            }
        }
        "gone" => ended("failed", "connection-gone"),
        "refused" => ended("failed", "refused"),
        "unknown" => ended("uncertain", "send-failed"),
        _ => json!({ "kind": "none" }),
    })
}

fn teammate_wait(input: &Map<String, Value>) -> Result<Value, String> {
    let earliest = optional_text(input, "waitEndsAt")?;
    let waited_since = moment(number_field(input, "atMs")? - TEAMMATE_ANSWER_WAIT_MS)?;
    if utf16_compare(text_field(input, "endedAt")?, &waited_since) != Ordering::Greater {
        return Ok(json!({ "waits": false, "waitEndsAt": earliest }));
    }
    let ends_at = moment(number_field(input, "endedAtMs")? + TEAMMATE_ANSWER_WAIT_MS)?;
    let kept = earliest
        .filter(|known| !known.is_empty() && utf16_compare(&ends_at, known) != Ordering::Less)
        .unwrap_or(&ends_at);
    Ok(json!({ "waits": true, "waitEndsAt": kept }))
}
