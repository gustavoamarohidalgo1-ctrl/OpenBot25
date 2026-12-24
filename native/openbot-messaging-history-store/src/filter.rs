use serde_json::{Map, Value};

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}')
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted = if month <= 2 { year - 1 } else { year };
    let era = if adjusted >= 0 { adjusted } else { adjusted - 399 } / 400;
    let year_of_era = adjusted - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn parse_iso_seconds(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return None;
    }
    let digits = |start: usize, len: usize| -> Option<i64> {
        let part = text.get(start..start + len)?;
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse::<i64>().ok()
    };
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let year = digits(0, 4)?;
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    let hour = digits(11, 2)?;
    let minute = digits(14, 2)?;
    let second = digits(17, 2)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 || second > 59 {
        return None;
    }
    let mut index = 19;
    let mut millis: i64 = 0;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return None;
        }
        let fraction = &text[start..(start + 3).min(index)];
        let mut padded = fraction.to_string();
        while padded.len() < 3 {
            padded.push('0');
        }
        millis = padded.parse::<i64>().ok()?;
    }
    let offset_seconds: i64 = match bytes.get(index) {
        Some(b'Z') => {
            index += 1;
            0
        }
        Some(b'+') | Some(b'-') => {
            let sign: i64 = if bytes[index] == b'-' { -1 } else { 1 };
            index += 1;
            let tz_hour = digits(index, 2)?;
            index += 2;
            let tz_minute = if bytes.get(index) == Some(&b':') {
                index += 1;
                digits(index, 2)?
            } else {
                digits(index, 2)?
            };
            index += 2;
            if tz_hour > 23 || tz_minute > 59 {
                return None;
            }
            sign * (tz_hour * 3_600 + tz_minute * 60)
        }
        _ => return None,
    };
    if index != bytes.len() {
        return None;
    }
    if hour == 24 && (minute != 0 || second != 0 || millis != 0) {
        return None;
    }
    let days = days_from_civil(year, month, 1) + (day - 1);
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_seconds;
    Some((seconds * 1_000 + millis) as f64 / 1_000.0)
}

pub fn matches_history_filter(entry: &Map<String, Value>, filter: &Map<String, Value>) -> Result<bool, String> {
    let sent_at = entry.get("sentAt").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let author_name = entry.get("authorName").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let text = entry.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    if let Some(before) = filter.get("before").and_then(Value::as_str).filter(|item| !item.is_empty()) {
        let sent = parse_iso_seconds(sent_at).ok_or_else(|| "invalidRequest".to_string())?;
        let limit = parse_iso_seconds(before).ok_or_else(|| "invalidRequest".to_string())?;
        if sent >= limit {
            return Ok(false);
        }
    }
    let haystack = format!("{author_name}\n{text}").to_lowercase();
    let query = filter.get("query").and_then(Value::as_str).unwrap_or("");
    for word in query.split(is_js_space).filter(|word| !word.is_empty()).take(8) {
        if !haystack.contains(&word.to_lowercase()) {
            return Ok(false);
        }
    }
    Ok(true)
}
