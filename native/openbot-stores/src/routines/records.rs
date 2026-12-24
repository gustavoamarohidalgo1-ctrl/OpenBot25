use super::cells::{Cells, all, change, one};
use super::schedules::instant;
use super::webhooks::{self, Webhook};
use super::{
    Placed, Store, default_missed_policy, gone, limit_policy, needed, object, text_of, unavailable, validate_fields,
};
use crate::args::reply;
use crate::catalog::{mutation, query};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::js_text::js_trim;
use crate::orchestration::dispatch;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::{Map, Value, json};

const LIMIT_POLICIES: &[&str] = &["wait", "skip"];
const MISSED_POLICIES: &[&str] = &["skip", "run-once"];
const RUN_PLACES: &[&str] = &["chat", "thread"];
const CHECK_SCRIPT_NAME: usize = 128;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PausedByRun {
    scheduled_for: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fields {
    pub id: String,
    pub owner_id: String,
    pub name: String,
    pub instruction: String,
    pub active: bool,
    pub timezone: String,
    pub limit_policy: &'static str,
    pub missed_policy: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_in: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_script: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    paused_by_run: Option<PausedByRun>,
    pub created_at: String,
    updated_at: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trigger {
    pub id: String,
    routine_id: String,
    pub schedule: Value,
    pub next_run_at: String,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize)]
pub struct Routine {
    #[serde(flatten)]
    pub fields: Fields,
    pub trigger: Trigger,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum RecordTrigger {
    Schedule(Trigger),
    Webhook(Webhook),
}

#[derive(Serialize)]
pub struct Record {
    #[serde(flatten)]
    pub fields: Fields,
    pub trigger: RecordTrigger,
}

pub fn is_check_script_name(name: &str) -> bool {
    let is_word = |character: char| character.is_ascii_alphanumeric() || character == '_';
    name.len() <= CHECK_SCRIPT_NAME
        && !name.contains("..")
        && name.starts_with(is_word)
        && name.chars().all(|character| is_word(character) || matches!(character, '.' | '-'))
}

fn number_at(text: &str, start: usize, count: usize) -> Option<u32> {
    let part = text.get(start..start + count)?;
    part.bytes().all(|byte| byte.is_ascii_digit()).then(|| part.parse().ok())?
}

fn is_date_text(text: &str) -> bool {
    let has_marks = text.get(4..5) == Some("-") && text.get(7..8) == Some("-");
    let has_date = number_at(text, 0, 4).is_some()
        && number_at(text, 5, 2).is_some_and(|month| (1..=12).contains(&month))
        && number_at(text, 8, 2).is_some_and(|day| (1..=31).contains(&day));
    has_marks && has_date && text.get(10..).is_some_and(|rest| rest.is_empty() || is_time_text(rest))
}

fn is_time_text(rest: &str) -> bool {
    let Some(time) = rest.strip_prefix('T').filter(|time| time.get(2..3) == Some(":")) else { return false };
    let Some((hour, minute)) = number_at(time, 0, 2).zip(number_at(time, 3, 2)) else { return false };
    let Some(mut rest) = time.get(5..) else { return false };
    let mut second = 0;
    if rest.starts_with(':') {
        let Some(found) = number_at(rest, 1, 2) else { return false };
        second = found;
        rest = &rest[3..];
    }
    let mut has_fraction = false;
    if let Some(fraction) = rest.strip_prefix('.') {
        let end = fraction.find(|character: char| !character.is_ascii_digit()).unwrap_or(fraction.len());
        if end == 0 {
            return false;
        }
        has_fraction = fraction[..end].bytes().any(|byte| byte != b'0');
        rest = &fraction[end..];
    }
    let is_clock = hour <= 24 && minute <= 59 && second <= 59;
    is_clock && (hour < 24 || (minute == 0 && second == 0 && !has_fraction)) && is_offset_text(rest)
}

fn is_offset_text(rest: &str) -> bool {
    let has_offset = rest.len() == 6 && rest.starts_with(['+', '-']) && rest.get(3..4) == Some(":");
    rest.is_empty() || rest == "Z" || (has_offset && number_at(rest, 1, 2).is_some() && number_at(rest, 4, 2).is_some())
}

fn paused_by_run(payload: Option<String>) -> Option<PausedByRun> {
    let payload: Value = serde_json::from_str(&payload?).ok()?;
    let scheduled_for = payload.get("scheduledFor")?.as_str().filter(|text| is_date_text(text))?;
    Some(PausedByRun { scheduled_for: scheduled_for.to_string() })
}

struct RecordPlan<'v> {
    id: &'v str,
    owner: &'v str,
    current: Option<&'v Record>,
    input: &'v Map<String, Value>,
    timezone: &'v str,
    now: &'v str,
}

impl Store<'_> {
    fn routine_columns(&self) -> String {
        let tables = self.tables;
        let options = if tables.has_run_options { "run_in, check_script, " } else { "" };
        format!(
            "routine_id, {}, name, instruction, active, timezone, limit_policy, missed_policy, {options}\
             created_at, updated_at, (SELECT payload_json FROM orchestration_events \
             WHERE sequence = {}.last_event_sequence AND event_type = '{}.paused-by-run') AS paused_by_run",
            tables.owner_column, tables.routine_table, tables.prefix
        )
    }

    fn has_schedule(&self) -> String {
        let (trigger_table, routine_table) = (self.tables.trigger_table, self.tables.routine_table);
        format!("EXISTS (SELECT 1 FROM {trigger_table} WHERE routine_id = {routine_table}.routine_id)")
    }

    pub fn has_trigger(&self) -> String {
        let (webhook_table, routine_table) = (self.tables.webhook_table, self.tables.routine_table);
        format!(
            "({} OR EXISTS (SELECT 1 FROM {webhook_table} WHERE routine_id = {routine_table}.routine_id))",
            self.has_schedule()
        )
    }

    fn fields(&self, row: &Cells<'_, '_>) -> Outcome<Fields> {
        let has_options = self.tables.has_run_options;
        let active = row.number("active")? == 1.0;
        let check_script = if has_options { row.optional_text("check_script")? } else { None };
        Ok(Fields {
            id: row.text("routine_id")?,
            owner_id: row.text(self.tables.owner_column)?,
            name: row.text("name")?,
            instruction: row.text("instruction")?,
            active,
            timezone: row.text("timezone")?,
            limit_policy: row.known("limit_policy", LIMIT_POLICIES)?,
            missed_policy: row.known("missed_policy", MISSED_POLICIES)?,
            run_in: if has_options { Some(row.known("run_in", RUN_PLACES)?) } else { None },
            check_script: check_script.filter(|name| is_check_script_name(name)),
            paused_by_run: if active { None } else { paused_by_run(row.optional_text("paused_by_run")?) },
            created_at: row.text("created_at")?,
            updated_at: row.text("updated_at")?,
        })
    }

    fn trigger(&self, routine_id: &str) -> Outcome<Trigger> {
        let sql = query("routineStore.scheduleTrigger", &[self.tables.trigger_table]);
        let trigger = one(self.db, &sql, [routine_id], |row| {
            Ok(Trigger {
                id: row.text("trigger_id")?,
                routine_id: routine_id.to_string(),
                schedule: serde_json::from_str(&row.text("schedule_json")?).map_err(|_| unavailable())?,
                next_run_at: row.text("next_run_at")?,
                created_at: row.text("created_at")?,
                updated_at: row.text("updated_at")?,
            })
        })?
        .ok_or_else(|| Failure::message("The routine trigger projection could not be read."))?;
        if self.schedules.is_valid(&trigger.schedule)? { Ok(trigger) } else { Err(unavailable()) }
    }

    pub fn routine_of(&self, row: &Cells<'_, '_>) -> Outcome<Routine> {
        let fields = self.fields(row)?;
        let trigger = self.trigger(&fields.id)?;
        Ok(Routine { fields, trigger })
    }

    fn record_of(&self, row: &Cells<'_, '_>) -> Outcome<Record> {
        let fields = self.fields(row)?;
        let trigger = match webhooks::webhook(self.db, self.tables.webhook_table, &fields.id)? {
            Some(webhook) => RecordTrigger::Webhook(webhook),
            None => RecordTrigger::Schedule(self.trigger(&fields.id)?),
        };
        Ok(Record { fields, trigger })
    }

    fn select(&self, name: &str, condition: &str) -> String {
        query(name, &[&self.routine_columns(), self.tables.routine_table, self.tables.owner_column, condition])
    }

    pub fn routines(&self, owner: &str) -> Outcome<Vec<Routine>> {
        let sql = self.select("routineStore.listRoutines", &self.has_schedule());
        all(self.db, &sql, [owner], |row| self.routine_of(row))
    }

    pub fn routine(&self, owner: &str, routine_id: &str) -> Outcome<Option<Routine>> {
        let sql = self.select("routineStore.getRecord", &self.has_schedule());
        one(self.db, &sql, [routine_id, owner], |row| self.routine_of(row))
    }

    pub fn require(&self, owner: &str, routine_id: &str) -> Outcome<Routine> {
        self.routine(owner, routine_id)?.ok_or_else(|| Failure::message("The routine projection could not be read."))
    }

    pub fn active_routines(&self) -> Outcome<Vec<Routine>> {
        let columns = self.routine_columns();
        let sql = query("routineStore.allActive", &[&columns, self.tables.routine_table, &self.has_schedule()]);
        all(self.db, &sql, [], |row| self.routine_of(row))
    }

    pub fn records(&self, owner: &str) -> Outcome<Vec<Record>> {
        let sql = self.select("routineStore.listRoutines", &self.has_trigger());
        all(self.db, &sql, [owner], |row| self.record_of(row))
    }

    pub fn record(&self, owner: &str, routine_id: &str) -> Outcome<Option<Record>> {
        let sql = self.select("routineStore.getRecord", &self.has_trigger());
        one(self.db, &sql, [routine_id, owner], |row| self.record_of(row))
    }

    pub fn save_record(&self, owner: &str, routine_id: Option<&str>, input: &Value, now: &str) -> Outcome<Value> {
        let input = object(input)?;
        validate_fields(needed(input, "name")?, needed(input, "instruction")?)?;
        let current = match routine_id {
            Some(routine_id) => Some(self.record(owner, routine_id)?.ok_or_else(gone)?),
            None => {
                self.require_below_limit(owner)?;
                None
            }
        };
        let new_id = clock::uuid();
        let plan = RecordPlan {
            id: current.as_ref().map_or(&new_id, |record| &record.fields.id),
            owner,
            current: current.as_ref(),
            input,
            timezone: needed(input, "timezone")?,
            now,
        };
        let trigger = object(input.get("trigger").ok_or_else(unavailable)?)?;
        if text_of(trigger, "kind") == Some("schedule") {
            self.save_scheduled(&plan, trigger.get("schedule").ok_or_else(unavailable)?)
        } else {
            self.save_webhook(&plan, trigger)
        }
    }

    fn save_scheduled(&self, plan: &RecordPlan<'_>, requested: &Value) -> Outcome<Value> {
        let RecordPlan { id, current, timezone, now, .. } = *plan;
        let schedule = self.schedules.normalized(requested, now)?;
        let stored = match current.map(|record| &record.trigger) {
            Some(RecordTrigger::Schedule(trigger)) => Some(&trigger.schedule),
            _ => None,
        };
        self.schedules.validate(&schedule, timezone, stored)?;
        let was_active = current.is_some_and(|record| record.fields.active);
        let is_unchanged = current.is_some_and(|record| record.fields.timezone == timezone)
            && stored.map(Value::to_string) == Some(schedule.to_string());
        let active = plan.input.get("active") == Some(&Value::Bool(true));
        if active && !(was_active && is_unchanged) {
            self.schedules.require_once_ahead(&schedule, timezone, instant(self.db, now)?)?;
        }
        let limit = limit_policy(&schedule, plan.policy("limitPolicy", |fields| fields.limit_policy));
        let missed = plan
            .policy("missedPolicy", |fields| fields.missed_policy)
            .unwrap_or_else(|| default_missed_policy(&schedule));
        let trigger = json!({ "kind": "schedule", "schedule": schedule });
        self.write_record(plan, &limit, missed, trigger, |db, sequence| {
            if current.is_some_and(|record| matches!(record.trigger, RecordTrigger::Webhook(_))) {
                webhooks::revoke(db, self.tables.owner_kind, &[id], false, now)?;
            }
            if !is_unchanged {
                self.delete_triggers(db, id)?;
                return self
                    .insert_trigger(db, &Placed { routine_id: id, timezone, schedule: &schedule, now, sequence });
            }
            if active && !was_active {
                let next = self.next_iso(&schedule, timezone, instant(self.db, now)?)?;
                let sql = mutation("routineStore.advanceTriggerByRoutine", &[self.tables.trigger_table]);
                change(db, &sql, params![next, now, sequence, id])?;
            }
            Ok(())
        })
    }

    fn save_webhook(&self, plan: &RecordPlan<'_>, trigger: &Map<String, Value>) -> Outcome<Value> {
        let RecordPlan { id, current, now, .. } = *plan;
        let event_type = text_of(trigger, "eventType");
        let secret = text_of(trigger, "secretCiphertext");
        let filters = trigger.get("filters").ok_or_else(unavailable)?;
        webhooks::validate(event_type, filters.as_array().ok_or_else(unavailable)?.len())?;
        let limit = plan.policy("limitPolicy", |fields| fields.limit_policy).unwrap_or("wait");
        let missed = plan.policy("missedPolicy", |fields| fields.missed_policy).unwrap_or("skip");
        let event = json!({ "kind": "webhook", "eventType": event_type, "filters": filters });
        self.write_record(plan, limit, missed, event, |db, sequence| {
            let webhook_table = self.tables.webhook_table;
            if current.is_some_and(|record| matches!(record.trigger, RecordTrigger::Webhook(_))) {
                let sql = mutation("routineStore.updateWebhookTrigger", &[webhook_table]);
                change(db, &sql, params![event_type, filters.to_string(), secret, now, sequence, id])?;
                return Ok(());
            }
            self.delete_triggers(db, id)?;
            let sql = mutation("routineStore.insertWebhookTrigger", &[webhook_table]);
            let route_id = clock::uuid();
            change(db, &sql, params![id, route_id, event_type, filters.to_string(), secret, now, now, sequence])?;
            Ok(())
        })
    }

    fn write_record(
        &self,
        plan: &RecordPlan<'_>,
        limit_policy: &str,
        missed_policy: &str,
        trigger: Value,
        write_trigger: impl FnOnce(&Connection, i64) -> Outcome<()>,
    ) -> Outcome<Value> {
        let RecordPlan { id, owner, current, input, timezone, now } = *plan;
        let run_in = plan.policy("runIn", |fields| fields.run_in.unwrap_or("chat")).unwrap_or("chat");
        let mut payload = json!({
            "ownerId": owner,
            "name": input.get("name"),
            "instruction": input.get("instruction"),
            "active": input.get("active"),
            "timezone": timezone,
            "limitPolicy": limit_policy,
            "missedPolicy": missed_policy,
        });
        if self.tables.has_run_options {
            payload["runIn"] = json!(run_in);
        }
        payload["trigger"] = trigger;
        let (command, event) = if current.is_some() { ("update", "updated") } else { ("create", "created") };
        let command_id = format!("{}:{command}:{id}:{}", self.tables.prefix, clock::uuid());
        dispatch(self.db, &command_id, &[self.event(id, event, payload)], |db, sequences| {
            let sequence = sequences[0];
            change(
                db,
                &mutation("routineStore.upsertRoutine", &[self.tables.routine_table, self.tables.owner_column]),
                params![
                    id,
                    owner,
                    js_trim(needed(input, "name")?),
                    js_trim(needed(input, "instruction")?),
                    input.get("active") == Some(&Value::Bool(true)),
                    timezone,
                    limit_policy,
                    missed_policy,
                    current.map_or(now, |record| &record.fields.created_at),
                    now,
                    sequence
                ],
            )?;
            self.write_run_in(db, id, run_in)?;
            write_trigger(db, sequence)?;
            let saved = self.record(owner, id)?;
            reply(saved.ok_or_else(|| Failure::message("The routine projection could not be read."))?)
        })
    }
}

impl<'v> RecordPlan<'v> {
    fn policy(&self, key: &str, stored: impl Fn(&Fields) -> &'static str) -> Option<&'v str> {
        text_of(self.input, key).or_else(|| self.current.map(|record| stored(&record.fields)))
    }
}
