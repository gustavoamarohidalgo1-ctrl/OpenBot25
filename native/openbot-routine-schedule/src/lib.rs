mod missed;

use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const DAY_MS: i64 = 86_400_000;
const MINUTE_MS: i64 = 60_000;
const MAX_SEARCH_DAYS: i64 = 366 * 5;
const MAX_GAP_MINUTES: i64 = 3 * 60;
const MIN_INTERVAL_MS: i64 = 3 * 60_000;
const CRON_EXPRESSION_LIMIT: usize = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Parts {
    year: i64,
    month: i64,
    day: i64,
    weekday: i64,
    hour: i64,
    minute: i64,
}

#[derive(Clone, Debug)]
struct CronField {
    values: Vec<i64>,
    wildcard: bool,
}

#[derive(Clone, Debug)]
struct CronSpec {
    minute: CronField,
    hour: CronField,
    day: CronField,
    month: CronField,
    weekday: CronField,
    exact_times: Option<BTreeSet<(i64, i64)>>,
}

#[derive(Clone, Debug)]
enum NextSpec {
    Once { date: String, time: String },
    Interval { amount: i64, unit_ms: i64, anchor_at: String },
    Cron(Box<CronSpec>),
}

struct Zone {
    window_start: i64,
    window_end: i64,
    base_offset: i64,
    transitions: Vec<(i64, i64)>,
}

fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = floor_div(y, 400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = floor_div(z, 146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { y + 1 } else { y }, month, day)
}

fn weekday_from_days(days: i64) -> i64 {
    (days + 4).rem_euclid(7)
}

fn utc_ms(year: i64, month: i64, day: i64, hour: i64, minute: i64) -> i64 {
    days_from_civil(year, month, day) * DAY_MS + hour * 3_600_000 + minute * MINUTE_MS
}

fn utc_parts(ms: i64) -> Parts {
    let days = floor_div(ms, DAY_MS);
    let tod = ms - days * DAY_MS;
    let (year, month, day) = civil_from_days(days);
    Parts {
        year,
        month,
        day,
        weekday: weekday_from_days(days),
        hour: tod / 3_600_000,
        minute: (tod % 3_600_000) / MINUTE_MS,
    }
}

impl Zone {
    fn offset_at(&self, instant: i64) -> Result<i64, String> {
        if instant < self.window_start || instant >= self.window_end {
            return Err("outOfRange".to_string());
        }
        let mut offset = self.base_offset;
        for &(at, value) in &self.transitions {
            if instant >= at {
                offset = value;
            } else {
                break;
            }
        }
        Ok(offset)
    }

    fn zoned_parts(&self, instant: i64) -> Result<Parts, String> {
        let local = instant + self.offset_at(instant)?;
        Ok(utc_parts(local))
    }

    fn candidates(&self, parts: &Parts) -> Result<Vec<i64>, String> {
        let approximate = utc_ms(parts.year, parts.month, parts.day, parts.hour, parts.minute);
        let mut offsets = BTreeSet::new();
        for hours in [-18i64, 0, 18] {
            let instant = approximate + hours * 3_600_000;
            let local = self.zoned_parts(instant)?;
            offsets.insert(utc_ms(local.year, local.month, local.day, local.hour, local.minute) - instant);
        }
        let mut result = Vec::new();
        for offset in offsets {
            let candidate = approximate - offset;
            if self.zoned_parts(candidate)? == *parts {
                result.push(candidate);
            }
        }
        result.sort_unstable();
        Ok(result)
    }
}

fn parse_time(value: &str) -> (i64, i64) {
    let mut split = value.split(':');
    let hour = split.next().and_then(|part| part.parse::<i64>().ok()).unwrap_or(-1);
    let minute = split.next().and_then(|part| part.parse::<i64>().ok()).unwrap_or(-1);
    (hour, minute)
}

fn valid_time(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' {
        return false;
    }
    if !bytes.iter().enumerate().all(|(index, byte)| index == 2 || byte.is_ascii_digit()) {
        return false;
    }
    let (hour, minute) = parse_time(value);
    (0..=23).contains(&hour) && (0..=59).contains(&minute)
}

fn valid_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    if !bytes.iter().enumerate().all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit()) {
        return false;
    }
    let year: i64 = value[0..4].parse().unwrap_or(-1);
    let month: i64 = value[5..7].parse().unwrap_or(-1);
    let day: i64 = value[8..10].parse().unwrap_or(-1);
    civil_from_days(days_from_civil(year, month, day)) == (year, month, day)
}

fn parse_iso_ms(value: &str) -> Option<i64> {
    let (date_part, time_part) = match value.split_once('T') {
        Some((date, time)) => (date, Some(time)),
        None => (value, None),
    };
    let mut date_split = date_part.split('-');
    let year: i64 = date_split.next()?.parse().ok()?;
    let month: i64 = date_split.next()?.parse().ok()?;
    let day: i64 = date_split.next()?.parse().ok()?;
    if date_split.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (hour, minute, second, zone_offset_ms) = match time_part {
        Some(time) => {
            let (clock, offset) = if let Some(stripped) = time.strip_suffix('Z') {
                (stripped, 0i64)
            } else if time.len() > 6 && (&time[time.len() - 6..time.len() - 5] == "+" || &time[time.len() - 6..time.len() - 5] == "-") && time.as_bytes()[time.len() - 3] == b':' {
                let sign: i64 = if time.as_bytes()[time.len() - 6] == b'-' { -1 } else { 1 };
                let zh: i64 = time[time.len() - 5..time.len() - 3].parse().ok()?;
                let zm: i64 = time[time.len() - 2..].parse().ok()?;
                (&time[..time.len() - 6], sign * (zh * 3_600_000 + zm * MINUTE_MS))
            } else if time.len() > 5 && (&time[time.len() - 5..time.len() - 4] == "+" || &time[time.len() - 5..time.len() - 4] == "-") {
                let sign: i64 = if time.as_bytes()[time.len() - 5] == b'-' { -1 } else { 1 };
                let zh: i64 = time[time.len() - 4..time.len() - 2].parse().ok()?;
                let zm: i64 = time[time.len() - 2..].parse().ok()?;
                (&time[..time.len() - 5], sign * (zh * 3_600_000 + zm * MINUTE_MS))
            } else {
                (time, 0i64)
            };
            let mut clock_split = clock.split(':');
            let hour: i64 = clock_split.next()?.parse().ok()?;
            let minute: i64 = clock_split.next()?.parse().ok()?;
            let second_part = clock_split.next().unwrap_or("0");
            let (second_text, _fraction) = match second_part.split_once('.') {
                Some((whole, fraction)) => (whole, fraction),
                None => (second_part, ""),
            };
            let second: i64 = second_text.parse().ok()?;
            if clock_split.next().is_some() || hour > 23 || minute > 59 || second > 60 {
                return None;
            }
            (hour, minute, second, offset)
        }
        None => (0, 0, 0, 0),
    };
    Some(utc_ms(year, month, day, hour, minute) + second * 1000 - zone_offset_ms)
}

fn int_in(value: &Value, minimum: i64, maximum: i64) -> bool {
    match value.as_i64() {
        Some(number) => (minimum..=maximum).contains(&number),
        None => match value.as_f64() {
            Some(number) => number.fract() == 0.0 && (minimum..=maximum).contains(&(number as i64)),
            None => false,
        },
    }
}

fn as_int(value: &Value) -> Option<i64> {
    match value.as_i64() {
        Some(number) => Some(number),
        None => value.as_f64().and_then(|number| {
            if number.fract() == 0.0 && number.is_finite() {
                Some(number as i64)
            } else {
                None
            }
        }),
    }
}

fn as_str(value: &Value) -> Option<&str> {
    value.as_str()
}

fn field(values: Vec<i64>) -> CronField {
    let mut unique: Vec<i64> = BTreeSet::from_iter(values).into_iter().collect();
    unique.sort_unstable();
    CronField { values: unique, wildcard: false }
}

fn stepped(minimum: i64, maximum: i64, step: i64) -> Vec<i64> {
    let mut result = Vec::new();
    let mut value = minimum;
    while value <= maximum {
        result.push(value);
        value += step;
    }
    result
}

fn wildcard_field(minimum: i64, maximum: i64) -> CronField {
    CronField { values: stepped(minimum, maximum, 1), wildcard: true }
}

fn cron_number(text: &str) -> Result<i64, String> {
    let radix = match text.get(..2) {
        Some("0x" | "0X") => 16,
        Some("0o" | "0O") => 8,
        Some("0b" | "0B") => 2,
        _ => 10,
    };
    let number = match (text, radix) {
        ("", _) => Some(0.0),
        (_, 10) => text.parse::<f64>().ok(),
        _ if text[2..].chars().all(|digit| digit.is_digit(radix)) => i64::from_str_radix(&text[2..], radix).ok().map(|value| value as f64),
        _ => None,
    };
    match number {
        Some(value) if value.fract() == 0.0 => Ok(value as i64),
        _ => Err("cronInvalid".to_string()),
    }
}

fn parse_cron_field(source: &str, minimum: i64, maximum: i64, sunday_alias: bool) -> Result<CronField, String> {
    let wildcard = source == "*";
    let mut result = BTreeSet::new();
    for segment in source.split(',') {
        let mut split = segment.split('/');
        let range_source = split.next().unwrap_or("");
        let step = split.next().map_or(Ok(1), cron_number)?;
        if step < 1 {
            return Err("cronInvalid".to_string());
        }
        let (start, end) = if range_source == "*" {
            (minimum, maximum)
        } else if range_source.contains('-') {
            let parts: Vec<&str> = range_source.split('-').collect();
            if parts.len() != 2 {
                return Err("cronInvalid".to_string());
            }
            (cron_number(parts[0])?, cron_number(parts[1])?)
        } else {
            let single = cron_number(range_source)?;
            (single, single)
        };
        let allowed_maximum = if sunday_alias { 7 } else { maximum };
        if start < minimum || end > allowed_maximum || end < start {
            return Err("cronInvalid".to_string());
        }
        let mut value = start;
        while value <= end {
            result.insert(if sunday_alias && value == 7 { 0 } else { value });
            value = value.saturating_add(step);
        }
    }
    if result.is_empty() {
        return Err("cronEmpty".to_string());
    }
    Ok(CronField { values: result.into_iter().collect(), wildcard })
}

fn parse_cron(expression: &str) -> Result<CronSpec, String> {
    let is_space = |character: char| character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}');
    let values: Vec<&str> = expression.split(is_space).filter(|part| !part.is_empty()).collect();
    if values.len() != 5 {
        return Err("cronFields".to_string());
    }
    Ok(CronSpec {
        minute: parse_cron_field(values[0], 0, 59, false)?,
        hour: parse_cron_field(values[1], 0, 23, false)?,
        day: parse_cron_field(values[2], 1, 31, false)?,
        month: parse_cron_field(values[3], 1, 12, false)?,
        weekday: parse_cron_field(values[4], 0, 6, true)?,
        exact_times: None,
    })
}

fn schedule_cron_spec(schedule: &Value) -> Result<CronSpec, String> {
    let kind = as_str(schedule.get("kind").unwrap_or(&Value::Null)).unwrap_or("");
    match kind {
        "hourly" => {
            let minute = as_int(schedule.get("minute").unwrap_or(&Value::Null)).unwrap_or(-1);
            Ok(CronSpec {
                minute: field(vec![minute]),
                hour: wildcard_field(0, 23),
                day: wildcard_field(1, 31),
                month: wildcard_field(1, 12),
                weekday: wildcard_field(0, 6),
                exact_times: None,
            })
        }
        "daily" | "weekdays" | "weekly" | "monthly" => {
            let time = as_str(schedule.get("time").unwrap_or(&Value::Null)).unwrap_or("");
            let (hour, minute) = parse_time(time);
            let weekday = if kind == "weekly" {
                field(vec![as_int(schedule.get("weekday").unwrap_or(&Value::Null)).unwrap_or(-1)])
            } else if kind == "weekdays" {
                field(vec![1, 2, 3, 4, 5])
            } else {
                wildcard_field(0, 6)
            };
            let day = if kind == "monthly" {
                field(vec![as_int(schedule.get("day").unwrap_or(&Value::Null)).unwrap_or(-1)])
            } else {
                wildcard_field(1, 31)
            };
            Ok(CronSpec {
                minute: field(vec![minute]),
                hour: field(vec![hour]),
                day,
                month: wildcard_field(1, 12),
                weekday,
                exact_times: None,
            })
        }
        "advanced" => {
            let days = schedule.get("days").cloned().unwrap_or(Value::Null);
            let days_kind = as_str(days.get("kind").unwrap_or(&Value::Null)).unwrap_or("");
            let day_values = |value: &Value| -> Vec<i64> {
                value.as_array().map(|items| items.iter().filter_map(as_int).collect()).unwrap_or_default()
            };
            let day = if days_kind == "days-of-month" {
                field(day_values(days.get("days").unwrap_or(&Value::Null)))
            } else {
                wildcard_field(1, 31)
            };
            let weekday = if days_kind == "days-of-week" {
                field(day_values(days.get("days").unwrap_or(&Value::Null)))
            } else {
                wildcard_field(0, 6)
            };
            let months = field(day_values(schedule.get("months").unwrap_or(&Value::Null)));
            let time = schedule.get("time").cloned().unwrap_or(Value::Null);
            let time_kind = as_str(time.get("kind").unwrap_or(&Value::Null)).unwrap_or("");
            if time_kind == "every" {
                let amount = as_int(time.get("amount").unwrap_or(&Value::Null)).unwrap_or(1);
                let unit = as_str(time.get("unit").unwrap_or(&Value::Null)).unwrap_or("");
                let minutes = if unit == "minutes" { stepped(0, 59, amount) } else { vec![0] };
                let hours = if unit == "hours" { stepped(0, 23, amount) } else { stepped(0, 23, 1) };
                Ok(CronSpec { minute: field(minutes), hour: field(hours), day, month: months, weekday, exact_times: None })
            } else {
                let time_text = as_str(time.get("time").unwrap_or(&Value::Null)).unwrap_or("");
                let (hour, minute) = parse_time(time_text);
                let mut exact = BTreeSet::new();
                exact.insert((hour, minute));
                Ok(CronSpec {
                    minute: field(vec![minute]),
                    hour: field(vec![hour]),
                    day,
                    month: months,
                    weekday,
                    exact_times: Some(exact),
                })
            }
        }
        "custom" => parse_cron(as_str(schedule.get("expression").unwrap_or(&Value::Null)).unwrap_or("")),
        _ => Err("invalidSchedule".to_string()),
    }
}

fn interval_ms(amount: i64, unit: &str) -> i64 {
    let unit_ms = if unit == "minutes" {
        MINUTE_MS
    } else if unit == "hours" {
        3_600_000
    } else {
        DAY_MS
    };
    amount * unit_ms
}

fn valid_day_selection(value: &Value) -> bool {
    let kind = match as_str(value.get("kind").unwrap_or(&Value::Null)) {
        Some(kind) => kind,
        None => return false,
    };
    if kind == "every-day" {
        return true;
    }
    let days = match value.get("days").and_then(Value::as_array) {
        Some(days) if !days.is_empty() => days,
        _ => return false,
    };
    match kind {
        "days-of-week" => days.iter().all(|day| int_in(day, 0, 6)),
        "days-of-month" => days.iter().all(|day| int_in(day, 1, 31)),
        _ => false,
    }
}

fn valid_time_selection(value: &Value) -> bool {
    let kind = match as_str(value.get("kind").unwrap_or(&Value::Null)) {
        Some(kind) => kind,
        None => return false,
    };
    if kind == "at-time" {
        return as_str(value.get("time").unwrap_or(&Value::Null)).is_some_and(valid_time);
    }
    kind == "every"
        && int_in(value.get("amount").unwrap_or(&Value::Null), 1, 100_000)
        && matches!(as_str(value.get("unit").unwrap_or(&Value::Null)), Some("minutes") | Some("hours"))
}

fn valid_schedule_shape(schedule: &Value) -> bool {
    if !schedule.is_object() {
        return false;
    }
    let kind = match as_str(schedule.get("kind").unwrap_or(&Value::Null)) {
        Some(kind) => kind,
        None => return false,
    };
    match kind {
        "hourly" => int_in(schedule.get("minute").unwrap_or(&Value::Null), 0, 59),
        "daily" | "weekdays" => as_str(schedule.get("time").unwrap_or(&Value::Null)).is_some_and(valid_time),
        "weekly" => {
            int_in(schedule.get("weekday").unwrap_or(&Value::Null), 0, 6)
                && as_str(schedule.get("time").unwrap_or(&Value::Null)).is_some_and(valid_time)
        }
        "monthly" => {
            int_in(schedule.get("day").unwrap_or(&Value::Null), 1, 31)
                && as_str(schedule.get("time").unwrap_or(&Value::Null)).is_some_and(valid_time)
        }
        "interval" => {
            int_in(schedule.get("amount").unwrap_or(&Value::Null), 1, 100_000)
                && matches!(as_str(schedule.get("unit").unwrap_or(&Value::Null)), Some("minutes") | Some("hours") | Some("days"))
                && as_str(schedule.get("anchorAt").unwrap_or(&Value::Null)).is_some_and(|text| parse_iso_ms(text).is_some())
        }
        "advanced" => {
            let months = schedule.get("months").and_then(Value::as_array);
            months.is_some_and(|items| !items.is_empty() && items.iter().all(|month| int_in(month, 1, 12)))
                && valid_day_selection(schedule.get("days").unwrap_or(&Value::Null))
                && valid_time_selection(schedule.get("time").unwrap_or(&Value::Null))
        }
        "custom" => as_str(schedule.get("expression").unwrap_or(&Value::Null))
            .is_some_and(|text| !text.is_empty() && text.chars().count() <= CRON_EXPRESSION_LIMIT),
        "once" => {
            as_str(schedule.get("date").unwrap_or(&Value::Null)).is_some_and(valid_date)
                && as_str(schedule.get("time").unwrap_or(&Value::Null)).is_some_and(valid_time)
        }
        _ => false,
    }
}

fn next_cron_occurrence(spec: &CronSpec, zone: &Zone, after_ms: i64) -> Result<i64, String> {
    let start = zone.zoned_parts(after_ms)?;
    let start_days = days_from_civil(start.year, start.month, start.day);
    let repeated_start = zone.candidates(&start)?.len() > 1;
    for offset in 0..=MAX_SEARCH_DAYS {
        let days = start_days + offset;
        let (year, month, day) = civil_from_days(days);
        let weekday = weekday_from_days(days);
        if !spec.month.values.contains(&month) {
            continue;
        }
        let day_matches = spec.day.values.contains(&day);
        let weekday_matches = spec.weekday.values.contains(&weekday);
        let calendar_matches = if spec.day.wildcard && spec.weekday.wildcard {
            true
        } else if spec.day.wildcard {
            weekday_matches
        } else if spec.weekday.wildcard {
            day_matches
        } else {
            day_matches || weekday_matches
        };
        if !calendar_matches {
            continue;
        }
        let mut repeated_candidate: Option<i64> = None;
        for &hour in &spec.hour.values {
            for &minute in &spec.minute.values {
                if spec.exact_times.as_ref().is_some_and(|exact| !exact.contains(&(hour, minute))) {
                    continue;
                }
                if offset == 0 && (hour < start.hour || (hour == start.hour && minute < start.minute)) && !repeated_start {
                    continue;
                }
                let parts = Parts { year, month, day, weekday, hour, minute };
                for (index, candidate) in zone.candidates(&parts)?.into_iter().enumerate() {
                    if candidate <= after_ms {
                        continue;
                    }
                    if index == 0 {
                        return Ok(match repeated_candidate {
                            Some(previous) if previous < candidate => previous,
                            _ => candidate,
                        });
                    }
                    repeated_candidate = Some(match repeated_candidate {
                        Some(previous) => previous.min(candidate),
                        None => candidate,
                    });
                }
            }
        }
        if let Some(candidate) = repeated_candidate {
            return Ok(candidate);
        }
    }
    Err("noOccurrence".to_string())
}

fn has_runs_too_close(spec: &CronSpec, zone: &Zone) -> Result<bool, String> {
    let zone = &Zone { window_end: i64::MAX, transitions: zone.transitions.clone(), ..*zone };
    let reference = utc_ms(2026, 1, 1, 0, 0);
    let mut previous = next_cron_occurrence(spec, zone, reference)?;
    for _ in 0..200 {
        let next = next_cron_occurrence(spec, zone, previous)?;
        if next - previous < MIN_INTERVAL_MS {
            return Ok(true);
        }
        previous = next;
    }
    Ok(false)
}

fn once_instant(date: &str, time: &str, zone: &Zone) -> Result<i64, String> {
    let mut date_split = date.split('-');
    let year: i64 = date_split.next().and_then(|part| part.parse().ok()).unwrap_or(-1);
    let month: i64 = date_split.next().and_then(|part| part.parse().ok()).unwrap_or(-1);
    let day: i64 = date_split.next().and_then(|part| part.parse().ok()).unwrap_or(-1);
    let (hour, minute) = parse_time(time);
    let start = utc_ms(year, month, day, hour, minute);
    for step in 0..=MAX_GAP_MINUTES {
        let parts = utc_parts(start + step * MINUTE_MS);
        if let Some(candidate) = zone.candidates(&parts)?.first() {
            return Ok(*candidate);
        }
    }
    Err("noOccurrence".to_string())
}

fn validated_spec(schedule: &Value, zone: &Zone) -> Result<NextSpec, String> {
    if !valid_schedule_shape(schedule) {
        return Err("invalidSchedule".to_string());
    }
    let kind = as_str(schedule.get("kind").unwrap_or(&Value::Null)).unwrap_or("");
    if kind == "interval" {
        let amount = as_int(schedule.get("amount").unwrap_or(&Value::Null)).unwrap_or(0);
        let unit = as_str(schedule.get("unit").unwrap_or(&Value::Null)).unwrap_or("");
        if interval_ms(amount, unit) < MIN_INTERVAL_MS {
            return Err("tooShort".to_string());
        }
        return Ok(NextSpec::Interval {
            amount,
            unit_ms: interval_ms(1, unit),
            anchor_at: as_str(schedule.get("anchorAt").unwrap_or(&Value::Null)).unwrap_or("").to_string(),
        });
    }
    if kind == "advanced" {
        let time = schedule.get("time").cloned().unwrap_or(Value::Null);
        if as_str(time.get("kind").unwrap_or(&Value::Null)) == Some("every") {
            let amount = as_int(time.get("amount").unwrap_or(&Value::Null)).unwrap_or(0);
            let unit = as_str(time.get("unit").unwrap_or(&Value::Null)).unwrap_or("");
            if interval_ms(amount, unit) < MIN_INTERVAL_MS {
                return Err("tooShortFixed".to_string());
            }
        }
    }
    if kind == "custom" {
        let spec = schedule_cron_spec(schedule)?;
        if has_runs_too_close(&spec, zone)? {
            return Err("tooOften".to_string());
        }
        return Ok(NextSpec::Cron(Box::new(spec)));
    }
    if kind == "once" {
        return Ok(NextSpec::Once {
            date: as_str(schedule.get("date").unwrap_or(&Value::Null)).unwrap_or("").to_string(),
            time: as_str(schedule.get("time").unwrap_or(&Value::Null)).unwrap_or("").to_string(),
        });
    }
    Ok(NextSpec::Cron(Box::new(schedule_cron_spec(schedule)?)))
}

fn next_valid(spec: &NextSpec, zone: &Zone, after_ms: i64) -> Result<i64, String> {
    match spec {
        NextSpec::Once { date, time } => {
            let due = once_instant(date, time, zone)?;
            if after_ms < due {
                Ok(due)
            } else {
                Err("oncePassed".to_string())
            }
        }
        NextSpec::Interval { unit_ms, anchor_at, .. } => {
            let duration = match spec {
                NextSpec::Interval { amount, .. } => amount * unit_ms,
                _ => 0,
            };
            if duration <= 0 {
                return Err("anchorInvalid".to_string());
            }
            let anchor = parse_iso_ms(anchor_at).ok_or_else(|| "anchorInvalid".to_string())?;
            if after_ms < anchor {
                return Ok(anchor);
            }
            let elapsed = after_ms - anchor;
            Ok(anchor + (elapsed.div_euclid(duration) + 1) * duration)
        }
        NextSpec::Cron(cron) => next_cron_occurrence(cron, zone, after_ms),
    }
}

fn next_routine(schedule: &Value, zone: &Zone, after_ms: i64) -> Result<i64, String> {
    let spec = validated_spec(schedule, zone)?;
    next_valid(&spec, zone, after_ms)
}

fn lenient_spec(schedule: &Value) -> Result<NextSpec, String> {
    let kind = as_str(schedule.get("kind").unwrap_or(&Value::Null)).unwrap_or("");
    match kind {
        "once" => Ok(NextSpec::Once {
            date: as_str(schedule.get("date").unwrap_or(&Value::Null)).unwrap_or("").to_string(),
            time: as_str(schedule.get("time").unwrap_or(&Value::Null)).unwrap_or("").to_string(),
        }),
        "interval" => Ok(NextSpec::Interval {
            amount: as_int(schedule.get("amount").unwrap_or(&Value::Null)).unwrap_or(0),
            unit_ms: interval_ms(1, as_str(schedule.get("unit").unwrap_or(&Value::Null)).unwrap_or("")),
            anchor_at: as_str(schedule.get("anchorAt").unwrap_or(&Value::Null)).unwrap_or("").to_string(),
        }),
        _ => Ok(NextSpec::Cron(Box::new(schedule_cron_spec(schedule)?))),
    }
}

fn number_field(value: &Value, key: &str) -> Result<i64, String> {
    value.get(key).and_then(as_int).ok_or_else(|| "invalidRequest".to_string())
}

fn parse_zone(request: &Value) -> Result<Zone, String> {
    let transitions_value = request.get("transitions").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    let mut transitions = Vec::new();
    for entry in transitions_value {
        let pair = entry.as_array().ok_or_else(|| "invalidRequest".to_string())?;
        if pair.len() != 2 {
            return Err("invalidRequest".to_string());
        }
        transitions.push((as_int(&pair[0]).ok_or_else(|| "invalidRequest".to_string())?, as_int(&pair[1]).ok_or_else(|| "invalidRequest".to_string())?));
    }
    transitions.sort_unstable();
    Ok(Zone {
        window_start: number_field(request, "windowStartMs")?,
        window_end: number_field(request, "windowEndMs")?,
        base_offset: number_field(request, "baseOffsetMs")?,
        transitions,
    })
}

fn run_simple_ops(request: &Value) -> Result<Option<Value>, String> {
    let op = as_str(request.get("op").unwrap_or(&Value::Null)).unwrap_or("");
    let mut result = Map::new();
    match op {
        "prepareSchedules" => {
            let graph = request.get("graph").and_then(Value::as_object).cloned().unwrap_or_default();
            let mut out = graph.clone();
            if request.get("anySchedule") == Some(&Value::Bool(true)) {
                let prepared = request.get("prepared").and_then(Value::as_array).cloned().unwrap_or_default();
                if let Some(nodes) = out.get_mut("nodes").and_then(Value::as_array_mut) {
                    for entry in &prepared {
                        let index = entry.get("index").and_then(Value::as_i64).unwrap_or(-1);
                        if index < 0 {
                            continue;
                        }
                        if let Some(node) = nodes.get_mut(index as usize).and_then(Value::as_object_mut) {
                            node.insert(
                                "schedule".to_string(),
                                entry.get("schedule").cloned().unwrap_or(Value::Null),
                            );
                        }
                    }
                }
            }
            result.insert("value".to_string(), Value::String(Value::Object(out).to_string()));
        }
        "queuedRunReason" => {
            let hold = as_str(request.get("hold").unwrap_or(&Value::Null)).unwrap_or("");
            let known = request
                .get("knownReasons")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let found = known.iter().find_map(|entry| {
                let pair = entry.as_array()?;
                if pair.len() == 2 && pair[0].as_str() == Some(hold) {
                    pair[1].as_str().map(str::to_string)
                } else {
                    None
                }
            });
            result.insert(
                "value".to_string(),
                Value::String(found.unwrap_or_else(|| format!("Waiting in the agent's queue ({hold})."))),
            );
        }
        "waitWakeKey" => {
            let run_delivery_id = as_str(request.get("runDeliveryId").unwrap_or(&Value::Null))
                .ok_or_else(|| "invalidRequest".to_string())?;
            let task_id = as_str(request.get("taskId").unwrap_or(&Value::Null)).unwrap_or("chat");
            result.insert(
                "value".to_string(),
                Value::String(format!("routine-wait:{run_delivery_id}:{task_id}")),
            );
        }
        "skippedRuns" => {
            let scheduled_for = as_str(request.get("scheduledFor").unwrap_or(&Value::Null))
                .ok_or_else(|| "invalidRequest".to_string())?;
            let until = as_str(request.get("until").unwrap_or(&Value::Null)).map(str::to_string);
            let count = request.get("count").and_then(Value::as_u64).ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(|| "invalidRequest".to_string())?;
            let mut skipped = Map::new();
            skipped.insert("scheduledFor".to_string(), Value::String(scheduled_for.to_string()));
            if let Some(until) = until {
                skipped.insert("until".to_string(), Value::String(until));
            }
            if count > limit {
                skipped.insert("moreThan".to_string(), Value::from(limit));
            } else {
                skipped.insert("count".to_string(), Value::from(count));
            }
            result.insert("skipped".to_string(), Value::Object(skipped));
        }
        "checkingKey" => {
            let agent_id = as_str(request.get("agentId").unwrap_or(&Value::Null))
                .ok_or_else(|| "invalidRequest".to_string())?;
            let routine_id = as_str(request.get("routineId").unwrap_or(&Value::Null))
                .ok_or_else(|| "invalidRequest".to_string())?;
            result.insert(
                "value".to_string(),
                Value::String(format!("{agent_id}\u{0}{routine_id}")),
            );
        }
        _ => return Ok(None),
    }
    Ok(Some(Value::Object(result)))
}

fn rs_op_retries_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let eligible = flag("runFound")
        && flag("runScheduled")
        && !flag("runHasSource")
        && flag("runStatusEligible")
        && flag("routineFound")
        && flag("missedRunOnce")
        && flag("triggerIsSchedule")
        && flag("triggerIdMatches")
        && !flag("routineUpdatedAfterRun");
    let retries = if !eligible {
        false
    } else if flag("triggerOnce") {
        true
    } else {
        flag("routineActive") && flag("nextRunInFuture") && !flag("hasLaterScheduled")
    };
    let mut out = Map::new();
    out.insert("retries".to_string(), Value::Bool(retries));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn rs_op_mutation_route(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let use_direct = record.get("recordConversationEventFalse") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("useDirect".to_string(), Value::Bool(use_direct));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn rs_op_transition_retry_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("");
    let current_status = text("currentStatus");
    let target = text("targetStatus");
    let proceed = flag("deliveryIdPresent")
        && flag("currentFound")
        && current_status != target
        && ((target == "running" && current_status == "needs-attention")
            || (target == "needs-attention" && current_status == "running"));
    let mut out = Map::new();
    out.insert("proceed".to_string(), Value::Bool(proceed));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn upcoming_occurrences(
    schedule: &Value,
    zone: &Zone,
    from_ms: i64,
    window_ms: i64,
    limit: usize,
) -> Result<Vec<i64>, String> {
    let end_ms = from_ms.saturating_add(window_ms);
    let mut occurrences: Vec<i64> = Vec::new();
    let spec = lenient_spec(schedule)?;
    if let NextSpec::Once { date, time } = &spec {
        let at = once_instant(date, time, zone)?;
        if at > from_ms && at < end_ms {
            occurrences.push(at);
        }
        return Ok(occurrences);
    }
    let mut after = from_ms;
    while occurrences.len() < limit {
        let next = next_valid(&spec, zone, after)?;
        if next >= end_ms {
            break;
        }
        occurrences.push(next);
        after = next.saturating_add(1);
    }
    Ok(occurrences)
}

fn run(request: Value) -> Result<Value, String> {
    if let Some(simple) = run_simple_ops(&request)? {
        return Ok(simple);
    }
    let op = as_str(request.get("op").unwrap_or(&Value::Null)).unwrap_or("").to_string();
    match op.as_str() {
        "transitionRetryDecision" => return rs_op_transition_retry_decision(&request),
        "routineMutationRoute" => return rs_op_mutation_route(&request),
        "retriesAfterRestart" => return rs_op_retries_decision(&request),
        _ => {}
    }
    let schedule = request.get("schedule").cloned().ok_or_else(|| "invalidRequest".to_string())?;
    let zone = parse_zone(&request)?;
    let mut result = Map::new();
    match op.as_str() {
        "next" => {
            let after_ms = number_field(&request, "afterMs")?;
            result.insert("nextMs".to_string(), Value::Number(next_routine(&schedule, &zone, after_ms)?.into()));
        }
        "nextValid" => {
            let after_ms = number_field(&request, "afterMs")?;
            let spec = lenient_spec(&schedule)?;
            result.insert("nextMs".to_string(), Value::Number(next_valid(&spec, &zone, after_ms)?.into()));
        }
        "onceInstant" => {
            let date = as_str(schedule.get("date").unwrap_or(&Value::Null)).unwrap_or("").to_string();
            let time = as_str(schedule.get("time").unwrap_or(&Value::Null)).unwrap_or("").to_string();
            result.insert("nextMs".to_string(), Value::Number(once_instant(&date, &time, &zone)?.into()));
        }
        "collapse" => return missed::resolve(&request, &zone, &validated_spec(&schedule, &zone)?, true),
        "missed" => return missed::resolve(&request, &zone, &lenient_spec(&schedule)?, false),
        "upcomingOccurrences" => {
            let from_ms = number_field(&request, "fromMs")?;
            let window_ms = request
                .get("windowMs")
                .and_then(Value::as_f64)
                .map(|value| value as i64)
                .unwrap_or(7 * 24 * 60 * 60 * 1000);
            let limit = request
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(400)
                .min(10_000) as usize;
            let occurrences = upcoming_occurrences(&schedule, &zone, from_ms, window_ms, limit)?;
            result.insert(
                "occurrences".to_string(),
                Value::Array(
                    occurrences
                        .into_iter()
                        .map(|value| Value::Number(value.into()))
                        .collect(),
                ),
            );
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_routine_schedule_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_routine_schedule_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        let report_error = value.get("reportScheduleError").and_then(Value::as_bool) == Some(true);
        match run(value) {
            Err(code) if report_error => Ok(serde_json::json!({
                "ok": true, "result": { "scheduleError": code }
            }).to_string()),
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
