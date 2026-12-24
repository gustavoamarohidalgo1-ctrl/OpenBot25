use serde_json::Value;
use std::collections::BTreeSet;

const DAY_MS: i64 = 86_400_000;
const MINUTE_MS: i64 = 60_000;
const MAX_SEARCH_DAYS: i64 = 366 * 5;
const MAX_GAP_MINUTES: i64 = 3 * 60;
const MIN_INTERVAL_MS: i64 = 3 * 60_000;
const CRON_EXPRESSION_LIMIT: usize = 255;
const CRON_LABELS: [&str; 5] = ["minute", "hour", "day", "month", "weekday"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    OutOfRange,
    Invalid,
    TooShort,
    TooShortFixed,
    CronFields,
    CronStep(&'static str),
    CronRange(&'static str),
    CronValue(&'static str),
    CronEmpty(&'static str),
    TooOften,
    AnchorInvalid,
    OncePassed,
    NoOccurrence,
}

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
pub struct CronField {
    values: Vec<i64>,
    wildcard: bool,
}

#[derive(Clone, Debug)]
pub struct CronSpec {
    minute: CronField,
    hour: CronField,
    day: CronField,
    month: CronField,
    weekday: CronField,
    exact_times: Option<BTreeSet<(i64, i64)>>,
}

#[derive(Clone, Debug)]
pub enum NextSpec {
    Once { date: String, time: String },
    Interval { amount: i64, unit_ms: i64, anchor_at: String },
    Cron(Box<CronSpec>),
}

pub struct Zone {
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
    pub fn window(&self) -> (i64, i64) {
        (self.window_start, self.window_end)
    }

    fn offset_at(&self, instant: i64) -> Result<i64, Problem> {
        if instant < self.window_start || instant >= self.window_end {
            return Err(Problem::OutOfRange);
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

    fn zoned_parts(&self, instant: i64) -> Result<Parts, Problem> {
        let local = instant + self.offset_at(instant)?;
        Ok(utc_parts(local))
    }

    fn candidates(&self, parts: &Parts) -> Result<Vec<i64>, Problem> {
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
    year >= 100 && civil_from_days(days_from_civil(year, month, day)) == (year, month, day)
}

pub fn parse_iso_ms(value: &str) -> Option<i64> {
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

fn cron_number(text: &str) -> Option<i64> {
    let radix = match text.get(..2) {
        Some("0x" | "0X") => 16,
        Some("0o" | "0O") => 8,
        Some("0b" | "0B") => 2,
        _ => 10,
    };
    let number = match (text, radix) {
        ("", _) => Some(0.0),
        (_, 10) => text.parse::<f64>().ok(),
        _ if text[2..].chars().all(|digit| digit.is_digit(radix)) => {
            i64::from_str_radix(&text[2..], radix).ok().map(|value| value as f64)
        }
        _ => None,
    };
    number.filter(|value| value.fract() == 0.0).map(|value| value as i64)
}

fn parse_cron_field(
    source: &str,
    minimum: i64,
    maximum: i64,
    label: &'static str,
    sunday_alias: bool,
) -> Result<CronField, Problem> {
    let wildcard = source == "*";
    let mut result = BTreeSet::new();
    for segment in source.split(',') {
        let mut split = segment.split('/');
        let range_source = split.next().unwrap_or("");
        let step = split.next().map_or(Some(1), cron_number).filter(|step| *step >= 1);
        let step = step.ok_or(Problem::CronStep(label))?;
        let bounds = if range_source == "*" {
            Some((minimum, maximum))
        } else if range_source.contains('-') {
            let parts: Vec<&str> = range_source.split('-').collect();
            if parts.len() != 2 {
                return Err(Problem::CronRange(label));
            }
            cron_number(parts[0]).zip(cron_number(parts[1]))
        } else {
            cron_number(range_source).map(|single| (single, single))
        };
        let allowed_maximum = if sunday_alias { 7 } else { maximum };
        let (start, end) = bounds
            .filter(|(start, end)| *start >= minimum && *end <= allowed_maximum && end >= start)
            .ok_or(Problem::CronValue(label))?;
        let mut value = start;
        while value <= end {
            result.insert(if sunday_alias && value == 7 { 0 } else { value });
            value = value.saturating_add(step);
        }
    }
    if result.is_empty() {
        return Err(Problem::CronEmpty(label));
    }
    Ok(CronField { values: result.into_iter().collect(), wildcard })
}

pub fn cron_fields(expression: &str) -> Result<[(&'static str, &str); 5], Problem> {
    let is_space = |character: char| {
        character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}')
    };
    let values: Vec<&str> = expression.split(is_space).filter(|part| !part.is_empty()).collect();
    let values: [&str; 5] = values.try_into().map_err(|_| Problem::CronFields)?;
    Ok(std::array::from_fn(|index| (CRON_LABELS[index], values[index])))
}

fn parse_cron(expression: &str) -> Result<CronSpec, Problem> {
    let [minute, hour, day, month, weekday] = cron_fields(expression)?;
    Ok(CronSpec {
        minute: parse_cron_field(minute.1, 0, 59, minute.0, false)?,
        hour: parse_cron_field(hour.1, 0, 23, hour.0, false)?,
        day: parse_cron_field(day.1, 1, 31, day.0, false)?,
        month: parse_cron_field(month.1, 1, 12, month.0, false)?,
        weekday: parse_cron_field(weekday.1, 0, 6, weekday.0, true)?,
        exact_times: None,
    })
}

pub fn schedule_cron_spec(schedule: &Value) -> Result<CronSpec, Problem> {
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
        _ => Err(Problem::Invalid),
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

pub fn has_valid_fields(schedule: &Value) -> bool {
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
                && as_str(schedule.get("anchorAt").unwrap_or(&Value::Null)).is_some()
        }
        "advanced" => {
            let months = schedule.get("months").and_then(Value::as_array);
            months.is_some_and(|items| !items.is_empty() && items.iter().all(|month| int_in(month, 1, 12)))
                && valid_day_selection(schedule.get("days").unwrap_or(&Value::Null))
                && valid_time_selection(schedule.get("time").unwrap_or(&Value::Null))
        }
        "custom" => as_str(schedule.get("expression").unwrap_or(&Value::Null))
            .is_some_and(|text| !text.is_empty() && text.encode_utf16().count() <= CRON_EXPRESSION_LIMIT),
        "once" => {
            as_str(schedule.get("date").unwrap_or(&Value::Null)).is_some_and(valid_date)
                && as_str(schedule.get("time").unwrap_or(&Value::Null)).is_some_and(valid_time)
        }
        _ => false,
    }
}

fn next_cron_occurrence(spec: &CronSpec, zone: &Zone, after_ms: i64) -> Result<i64, Problem> {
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
    Err(Problem::NoOccurrence)
}

pub fn has_runs_too_close(spec: &CronSpec, zone: &Zone) -> Result<bool, Problem> {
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

pub fn once_instant(date: &str, time: &str, zone: &Zone) -> Result<i64, Problem> {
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
    Err(Problem::NoOccurrence)
}

pub fn validated_spec(schedule: &Value, zone: &Zone) -> Result<NextSpec, Problem> {
    let has_anchor = |schedule: &Value| {
        schedule.get("anchorAt").and_then(as_str).is_some_and(|text| parse_iso_ms(text).is_some())
    };
    if !has_valid_fields(schedule) || (is_kind(schedule, "interval") && !has_anchor(schedule)) {
        return Err(Problem::Invalid);
    }
    spaced_spec(schedule, zone)
}

pub fn is_kind(schedule: &Value, kind: &str) -> bool {
    schedule.get("kind").and_then(as_str) == Some(kind)
}

pub fn spaced_spec(schedule: &Value, zone: &Zone) -> Result<NextSpec, Problem> {
    let kind = as_str(schedule.get("kind").unwrap_or(&Value::Null)).unwrap_or("");
    if kind == "interval" {
        let amount = as_int(schedule.get("amount").unwrap_or(&Value::Null)).unwrap_or(0);
        let unit = as_str(schedule.get("unit").unwrap_or(&Value::Null)).unwrap_or("");
        if interval_ms(amount, unit) < MIN_INTERVAL_MS {
            return Err(Problem::TooShort);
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
                return Err(Problem::TooShortFixed);
            }
        }
    }
    if kind == "custom" {
        let spec = schedule_cron_spec(schedule)?;
        if has_runs_too_close(&spec, zone)? {
            return Err(Problem::TooOften);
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

pub fn next_valid(spec: &NextSpec, zone: &Zone, after_ms: i64) -> Result<i64, Problem> {
    match spec {
        NextSpec::Once { date, time } => {
            let due = once_instant(date, time, zone)?;
            if after_ms < due {
                Ok(due)
            } else {
                Err(Problem::OncePassed)
            }
        }
        NextSpec::Interval { unit_ms, anchor_at, .. } => {
            let duration = match spec {
                NextSpec::Interval { amount, .. } => amount * unit_ms,
                _ => 0,
            };
            if duration <= 0 {
                return Err(Problem::AnchorInvalid);
            }
            let anchor = parse_iso_ms(anchor_at).ok_or(Problem::AnchorInvalid)?;
            if after_ms < anchor {
                return Ok(anchor);
            }
            let elapsed = after_ms - anchor;
            Ok(anchor + (elapsed.div_euclid(duration) + 1) * duration)
        }
        NextSpec::Cron(cron) => next_cron_occurrence(cron, zone, after_ms),
    }
}

pub fn lenient_spec(schedule: &Value) -> Result<NextSpec, Problem> {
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

pub fn number_field(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(as_int)
}

pub fn parse_zone(offsets: &Value) -> Option<Zone> {
    let mut transitions = offsets
        .get("transitions")?
        .as_array()?
        .iter()
        .map(|entry| match entry.as_array()?.as_slice() {
            [at, offset] => as_int(at).zip(as_int(offset)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    transitions.sort_unstable();
    Some(Zone {
        window_start: number_field(offsets, "windowStartMs")?,
        window_end: number_field(offsets, "windowEndMs")?,
        base_offset: number_field(offsets, "baseOffsetMs")?,
        transitions,
    })
}

pub struct Occurrences {
    pub count: i64,
    pub truncated: bool,
    pub previous: Option<i64>,
    pub last: i64,
    pub next: i64,
}

impl Occurrences {
    pub fn find(
        spec: &NextSpec,
        zone: &Zone,
        first: i64,
        now: i64,
        limit: i64,
    ) -> Result<Self, Problem> {
        let mut next = next_valid(spec, zone, first)?;
        if next <= first || limit < 2 {
            return Err(Problem::Invalid);
        }
        if let NextSpec::Interval {
            amount, unit_ms, ..
        } = spec
            && next <= now
        {
            let duration = amount.checked_mul(*unit_ms).ok_or(Problem::AnchorInvalid)?;
            let steps = (now - next) / duration;
            let count = steps + 2;
            let last = next + steps * duration;
            let previous = if steps == 0 { first } else { last - duration };
            return Ok(Self {
                count: count.min(limit),
                truncated: count > limit,
                previous: Some(previous),
                last,
                next: last.checked_add(duration).ok_or(Problem::AnchorInvalid)?,
            });
        }
        let mut previous = None;
        let mut last = first;
        let mut count = 1;
        while next <= now && count < limit {
            previous = Some(last);
            last = next;
            count += 1;
            next = next_valid(spec, zone, last)?;
        }
        if next > now {
            return Ok(Self {
                count,
                truncated: false,
                previous,
                last,
                next,
            });
        }
        for span in [DAY_MS / 24, DAY_MS, 32 * DAY_MS, 400 * DAY_MS, i64::MAX] {
            let start = now.saturating_sub(span).max(last);
            let mut newest = (start == last).then_some(last);
            let mut before = if start == last { previous } else { None };
            let mut cursor = next_valid(spec, zone, start)?;
            while cursor <= now {
                before = newest;
                newest = Some(cursor);
                cursor = next_valid(spec, zone, cursor)?;
            }
            if let (Some(previous), Some(last)) = (before, newest) {
                return Ok(Self {
                    count,
                    truncated: true,
                    previous: Some(previous),
                    last,
                    next: cursor,
                });
            }
        }
        Err(Problem::Invalid)
    }
}

