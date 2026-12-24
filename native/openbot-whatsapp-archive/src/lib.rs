use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}


fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted_year = if month <= 2 { year - 1 } else { year };
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 { month_prime + 3 } else { month_prime - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn format_epoch_ms(value: i64) -> Option<String> {
    let days = value.div_euclid(86_400_000);
    let within = value.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    if !(0..=9999).contains(&year) {
        return None;
    }
    let hour = within / 3_600_000;
    let minute = (within % 3_600_000) / 60_000;
    let second = (within % 60_000) / 1_000;
    let millis = within % 1_000;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z"
    ))
}

fn archive_cutoff(now_ms: f64, keep_ms: f64) -> String {
    format_epoch_ms((now_ms - keep_ms) as i64).unwrap_or_default()
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn kept_since(sent_ms: Option<f64>, now_ms: f64) -> String {
    let now = now_ms as i64;
    let chosen = match sent_ms {
        Some(value) if value.is_finite() => (value as i64).min(now),
        _ => now,
    };
    format_epoch_ms(chosen).unwrap_or_default()
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "archiveCutoff" => {
            let now_ms = field_number(&request, "nowMs").ok_or_else(|| "invalidRequest".to_string())?;
            let keep_ms = field_number(&request, "keepMs").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(archive_cutoff(now_ms, keep_ms))
        }
        "keptSince" => {
            let now_ms = field_number(&request, "nowMs").ok_or_else(|| "invalidRequest".to_string())?;
            let sent_ms = request.get("sentAtMs").and_then(Value::as_f64);
            string_result(kept_since(sent_ms, now_ms))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_since_clamps_future_and_uses_now_for_missing_or_invalid() {
        let now = 1_767_225_600_000.0;
        assert_eq!(
            kept_since(Some(now - 5_000.0), now),
            "2025-12-31T23:59:55.000Z"
        );
        assert_eq!(
            kept_since(Some(now + 5_000.0), now),
            "2026-01-01T00:00:00.000Z"
        );
        assert_eq!(kept_since(None, now), "2026-01-01T00:00:00.000Z");
        assert_eq!(kept_since(Some(f64::NAN), now), "2026-01-01T00:00:00.000Z");
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_whatsapp_archive_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_whatsapp_archive_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
