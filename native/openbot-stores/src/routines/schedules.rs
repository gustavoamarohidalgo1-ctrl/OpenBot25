use super::schedule::{
    self, NextSpec, Occurrences, Problem, Zone, cron_fields, has_runs_too_close, has_valid_fields, is_kind,
    lenient_spec, next_valid, parse_iso_ms, parse_zone, schedule_cron_spec, spaced_spec, validated_spec,
};
use super::{input_text, input_text_with, unavailable};
use crate::clock;
use crate::failure::{Failure, Outcome};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

const DAY_MS: i64 = 86_400_000;
const WINDOW_MARGIN_MS: i64 = 6 * DAY_MS;
const SEARCH_MS: i64 = 1834 * DAY_MS;
const MINIMUM_INTERVAL_MINUTES: i64 = 3;
const MISSED_COUNT_LIMIT: i64 = 999;
const TIME_ZONE_REASON: &str = "timeZone";
pub const MISSED_WALK_LIMIT: i64 = MISSED_COUNT_LIMIT + 1;

pub struct Schedules<'a> {
    db: &'a Connection,
}

pub fn date_millis(db: &Connection, text: &str) -> Outcome<Option<i64>> {
    if let Some(millis) = clock::millis_from_iso(text) {
        return Ok(Some(millis));
    }
    let millis: Option<f64> =
        db.prepare_cached("SELECT openbot_date_millis(?) AS millis")?.query_row([text], |row| row.get("millis"))?;
    Ok(millis.map(|millis| millis as i64))
}

pub fn instant(db: &Connection, text: &str) -> Outcome<i64> {
    date_millis(db, text)?.ok_or_else(|| Failure::message("Invalid time value"))
}

pub fn outside_window() -> Failure {
    Failure::message("outside window")
}

fn known_zones() -> &'static Mutex<HashMap<String, Arc<Zone>>> {
    static ZONES: OnceLock<Mutex<HashMap<String, Arc<Zone>>>> = OnceLock::new();
    ZONES.get_or_init(Mutex::default)
}

fn problem_failure(problem: Problem) -> Failure {
    let minutes = json!({ "minutes": MINIMUM_INTERVAL_MINUTES });
    match problem {
        Problem::OutOfRange => unavailable(),
        Problem::Invalid => input_text("error.backend.routineScheduleInvalid"),
        Problem::TooShort => input_text_with("error.backend.routineIntervalTooShort", minutes),
        Problem::TooShortFixed => input_text_with("error.backend.routineIntervalTooShortFixed", minutes),
        Problem::TooOften => input_text_with("error.backend.routineCronTooOften", minutes),
        Problem::CronFields => input_text("error.backend.routineCronFields"),
        Problem::CronStep(label) => cron_message(label, "step"),
        Problem::CronRange(label) => cron_message(label, "range"),
        Problem::CronValue(label) => {
            input_text_with("error.backend.routineCronValueInvalid", json!({ "field": label }))
        }
        Problem::CronEmpty(label) => input_text_with("error.backend.routineCronFieldEmpty", json!({ "field": label })),
        Problem::AnchorInvalid => input_text("error.backend.routineAnchorInvalid"),
        Problem::OncePassed => input_text("error.backend.routineOncePassed"),
        Problem::NoOccurrence => input_text("error.backend.routineNoOccurrence"),
    }
}

fn cron_message(label: &str, part: &str) -> Failure {
    Failure::refusal(super::INPUT_REASON, json!(format!("The cron {label} {part} is invalid.")))
}

fn in_window(zone: &Zone, from: i64, to: i64) -> Outcome<()> {
    let (start, end) = zone.window();
    if from >= start + WINDOW_MARGIN_MS && to <= end - WINDOW_MARGIN_MS { Ok(()) } else { Err(outside_window()) }
}

fn saved_cron_problem(expression: &str) -> Result<(), Problem> {
    let is_decimal = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    for (label, source) in cron_fields(expression)? {
        for segment in source.split(',') {
            let mut parts = segment.split('/');
            let range = parts.next().unwrap_or("");
            let step = parts.next();
            let has_valid_range = range == "*" || range.split('-').all(is_decimal);
            if parts.next().is_some() || !has_valid_range || !step.is_none_or(is_decimal) {
                return Err(Problem::CronValue(label));
            }
        }
    }
    Ok(())
}

fn once_guess(schedule: &Value) -> Option<i64> {
    let part = |key: &str| schedule.get(key).and_then(Value::as_str);
    parse_iso_ms(&format!("{}T{}Z", part("date")?, part("time")?))
}

impl<'a> Schedules<'a> {
    pub fn new(db: &'a Connection) -> Schedules<'a> {
        Schedules { db }
    }

    fn zone(&self, timezone: &str) -> Outcome<Arc<Zone>> {
        let known = known_zones().lock().map_err(|_| unavailable())?.get(timezone).cloned();
        if let Some(zone) = known {
            return Ok(zone);
        }
        let offsets: String = self
            .db
            .prepare_cached("SELECT openbot_time_zone(?) AS offsets")?
            .query_row([timezone], |row| row.get("offsets"))?;
        let offsets: Value = serde_json::from_str(&offsets)?;
        if let Some(problem) = offsets.get("problem") {
            return Err(Failure::refusal(TIME_ZONE_REASON, problem.clone()));
        }
        let zone = parse_zone(&offsets).map(Arc::new).ok_or_else(unavailable)?;
        known_zones().lock().map_err(|_| unavailable())?.insert(timezone.to_string(), zone.clone());
        Ok(zone)
    }

    fn is_readable_date(&self, text: &str) -> Outcome<bool> {
        Ok(date_millis(self.db, text)?.is_some())
    }

    pub fn is_valid(&self, schedule: &Value) -> Outcome<bool> {
        if !has_valid_fields(schedule) {
            return Ok(false);
        }
        match schedule.get("anchorAt").and_then(Value::as_str) {
            Some(anchor) if is_kind(schedule, "interval") => self.is_readable_date(anchor),
            _ => Ok(true),
        }
    }

    pub fn normalized(&self, schedule: &Value, now: &str) -> Outcome<Value> {
        let mut schedule = schedule.clone();
        if !is_kind(&schedule, "interval") {
            return Ok(schedule);
        }
        let is_readable = match schedule.get("anchorAt").and_then(Value::as_str) {
            Some(anchor) => self.is_readable_date(anchor)?,
            None => false,
        };
        if !is_readable {
            schedule["anchorAt"] = json!(now);
        }
        Ok(schedule)
    }

    pub fn validate_stored(&self, schedule: &Value, timezone: &str) -> Outcome<Arc<Zone>> {
        if !self.is_valid(schedule)? {
            return Err(problem_failure(Problem::Invalid));
        }
        let zone = self.zone(timezone).map_err(|failure| match failure {
            Failure::Refusal { .. } => input_text("error.backend.routineTimezoneInvalid"),
            other => other,
        })?;
        spaced_spec(schedule, &zone).map_err(problem_failure)?;
        Ok(zone)
    }

    pub fn validate(&self, schedule: &Value, timezone: &str, stored: Option<&Value>) -> Outcome<()> {
        let zone = self.validate_stored(schedule, timezone)?;
        if stored.map(Value::to_string) == Some(schedule.to_string()) {
            return Ok(());
        }
        if let Some(expression) = schedule.get("expression").and_then(Value::as_str)
            && is_kind(schedule, "custom")
        {
            saved_cron_problem(expression).map_err(problem_failure)?;
        }
        let repeats = schedule.get("time").is_some_and(|time| is_kind(time, "every"));
        if is_kind(schedule, "advanced") && repeats {
            let spec = schedule_cron_spec(schedule).map_err(problem_failure)?;
            if has_runs_too_close(&spec, &zone).map_err(problem_failure)? {
                return Err(problem_failure(Problem::TooShortFixed));
            }
        }
        Ok(())
    }

    pub fn next(&self, schedule: &Value, timezone: &str, after: i64) -> Outcome<i64> {
        let zone = self.zone(timezone)?;
        in_window(&zone, after, after + SEARCH_MS)?;
        let found = validated_spec(schedule, &zone).and_then(|spec| next_valid(&spec, &zone, after));
        match found {
            Err(Problem::Invalid) if self.is_valid(schedule)? => Err(unavailable()),
            Err(Problem::OutOfRange) if once_guess(schedule).is_some_and(|guess| guess < after) => {
                Err(problem_failure(Problem::OncePassed))
            }
            found => found.map_err(problem_failure),
        }
    }

    pub fn first(&self, schedule: &Value, timezone: &str, now: i64) -> Outcome<i64> {
        if !is_kind(schedule, "once") {
            return self.next(schedule, timezone, now);
        }
        let zone = self.zone(timezone)?;
        let guess = once_guess(schedule).ok_or_else(outside_window)?;
        in_window(&zone, guess, guess)?;
        match lenient_spec(schedule) {
            Ok(NextSpec::Once { date, time }) => schedule::once_instant(&date, &time, &zone).map_err(problem_failure),
            _ => Err(unavailable()),
        }
    }

    pub fn require_once_ahead(&self, schedule: &Value, timezone: &str, now: i64) -> Outcome<()> {
        if is_kind(schedule, "once") {
            self.next(schedule, timezone, now)?;
        }
        Ok(())
    }

    pub fn missed(&self, schedule: &Value, timezone: &str, first: i64, now: i64) -> Outcome<Occurrences> {
        let zone = self.validate_stored(schedule, timezone)?;
        in_window(&zone, first.min(now), first.max(now) + SEARCH_MS)?;
        lenient_spec(schedule)
            .and_then(|spec| Occurrences::find(&spec, &zone, first, now, MISSED_WALK_LIMIT))
            .map_err(|_| unavailable())
    }
}
