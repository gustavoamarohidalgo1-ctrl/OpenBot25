mod cells;
mod flows;
mod records;
mod results;
mod runs;
#[path = "../../openbot-routine-schedule/src/schedule.rs"]
mod schedule;
mod schedules;
mod skipped;
pub mod webhooks;

use crate::args::{Args, reply};
use crate::catalog::{mutation, query};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::js_json;
use crate::js_text::{js_trim, utf16_len};
use crate::limits;
use crate::orchestration::{Event, command_result, dispatch};
use cells::{change, one};
use records::{Routine, is_check_script_name};
use rusqlite::{Connection, params};
use schedule::is_kind;
use schedules::{Schedules, instant};
use serde_json::{Map, Value, json};

const INPUT_REASON: &str = "routineInput";
const HIDDEN_PAUSE: &str = "routine:hidden-agent-pause:v1";

struct Tables {
    owner_kind: &'static str,
    routine_table: &'static str,
    trigger_table: &'static str,
    webhook_table: &'static str,
    run_table: &'static str,
    owner_column: &'static str,
    owner_key: &'static str,
    handle_column: &'static str,
    handle_key: &'static str,
    routine_aggregate: &'static str,
    run_aggregate: &'static str,
    prefix: &'static str,
    limit_message: &'static str,
    has_run_options: bool,
}

static AGENT: Tables = Tables {
    owner_kind: "agent",
    routine_table: "projection_agent_routines",
    trigger_table: "projection_routine_triggers",
    webhook_table: "projection_routine_webhooks",
    run_table: "projection_routine_runs",
    owner_column: "agent_id",
    owner_key: "agentId",
    handle_column: "delivery_id",
    handle_key: "deliveryId",
    routine_aggregate: "agent-routine",
    run_aggregate: "routine-run",
    prefix: "routine",
    limit_message: "error.backend.agentRoutineLimit",
    has_run_options: true,
};

static CHANNEL: Tables = Tables {
    owner_kind: "channel",
    routine_table: "projection_channel_routines",
    trigger_table: "projection_channel_routine_triggers",
    webhook_table: "projection_channel_routine_webhooks",
    run_table: "projection_channel_routine_runs",
    owner_column: "channel_id",
    owner_key: "channelId",
    handle_column: "request_message_id",
    handle_key: "requestMessageId",
    routine_aggregate: "channel-routine",
    run_aggregate: "channel-routine-run",
    prefix: "channel-routine",
    limit_message: "error.backend.channelRoutineLimit",
    has_run_options: false,
};

impl Tables {
    fn is_agent(&self) -> bool {
        self.owner_kind == AGENT.owner_kind
    }
}

fn tables(kind: &str) -> Outcome<&'static Tables> {
    match kind {
        "agent" => Ok(&AGENT),
        "channel" => Ok(&CHANNEL),
        _ => Err(Failure::message("Unknown routine owner.")),
    }
}

fn unavailable() -> Failure {
    Failure::message("Native operation is unavailable.")
}

fn input_text(key: &str) -> Failure {
    Failure::text(key).because(INPUT_REASON)
}

fn input_text_with(key: &str, params: Value) -> Failure {
    Failure::text_with(key, params).because(INPUT_REASON)
}

fn gone() -> Failure {
    input_text("error.backend.routineGone")
}

fn text_of<'v>(record: &'v Map<String, Value>, key: &str) -> Option<&'v str> {
    record.get(key).and_then(Value::as_str)
}

fn needed<'v>(record: &'v Map<String, Value>, key: &str) -> Outcome<&'v str> {
    text_of(record, key).ok_or_else(unavailable)
}

fn object(value: &Value) -> Outcome<&Map<String, Value>> {
    value.as_object().ok_or_else(unavailable)
}

fn now_text(args: &Args, index: usize) -> Outcome<String> {
    Ok(args.optional_text(index)?.map_or_else(clock::now_iso, str::to_string))
}

fn validate_fields(name: &str, instruction: &str) -> Outcome<()> {
    let key = if js_trim(name).is_empty() {
        "error.backend.routineNameRequired"
    } else if utf16_len(name) > limits::ROUTINE_NAME {
        "error.backend.routineNameTooLong"
    } else if js_trim(instruction).is_empty() {
        "error.backend.routineInstructionRequired"
    } else if utf16_len(instruction) > limits::ROUTINE_INSTRUCTION {
        "error.backend.routineInstructionTooLong"
    } else {
        return Ok(());
    };
    Err(input_text(key))
}

fn limit_policy(schedule: &Value, requested: Option<&str>) -> String {
    if is_kind(schedule, "once") { "wait" } else { requested.unwrap_or("wait") }.to_string()
}

fn default_missed_policy(schedule: &Value) -> &'static str {
    if is_kind(schedule, "once") { "run-once" } else { "skip" }
}

struct Saved<'v> {
    name: &'v str,
    instruction: &'v str,
    active: bool,
    limit_policy: String,
    missed_policy: String,
}

struct Placed<'v> {
    routine_id: &'v str,
    timezone: &'v str,
    schedule: &'v Value,
    now: &'v str,
    sequence: i64,
}

struct Store<'a> {
    db: &'a Connection,
    tables: &'static Tables,
    schedules: Schedules<'a>,
}

impl<'a> Store<'a> {
    fn new(db: &'a Connection, tables: &'static Tables) -> Store<'a> {
        Store { db, tables, schedules: Schedules::new(db) }
    }

    fn event<'e>(&self, routine_id: &'e str, name: &str, payload: Value) -> Event<'e> {
        self.event_of(self.tables.routine_aggregate, routine_id, name, payload)
    }

    fn run_event<'e>(&self, routine_id: &'e str, name: &str, payload: Value) -> Event<'e> {
        self.event_of(self.tables.run_aggregate, routine_id, name, payload)
    }

    fn event_of<'e>(&self, aggregate_type: &'e str, aggregate_id: &'e str, name: &str, payload: Value) -> Event<'e> {
        let event_type = format!("{}.{name}", self.tables.prefix);
        Event { aggregate_type, aggregate_id, event_type, occurred_at: None, payload }
    }

    fn view(&self, owned: Value) -> Outcome<Value> {
        let Value::Object(mut routine) = owned else { return Err(unavailable()) };
        let owner = routine.shift_remove("ownerId").ok_or_else(unavailable)?;
        routine.insert(self.tables.owner_key.to_string(), owner);
        Ok(Value::Object(routine))
    }

    fn view_all(&self, routines: Vec<Routine>) -> Outcome<Value> {
        routines.into_iter().map(|routine| self.view(reply(routine)?)).collect::<Outcome<Vec<_>>>().map(Value::Array)
    }

    fn owned_input<'v>(&self, input: &'v Value) -> Outcome<(&'v str, Map<String, Value>)> {
        let input = object(input)?;
        let owner = needed(input, self.tables.owner_key)?;
        let mut payload = input.clone();
        payload.shift_remove(self.tables.owner_key);
        payload.insert("ownerId".to_string(), json!(owner));
        Ok((owner, payload))
    }

    fn validate_check_script(&self, check_script: Option<&Value>) -> Outcome<()> {
        let is_valid = match check_script {
            None | Some(Value::Null) => true,
            Some(Value::String(name)) => self.tables.has_run_options && is_check_script_name(name),
            Some(_) => false,
        };
        if is_valid { Ok(()) } else { Err(input_text("error.backend.routineCheckScriptInvalid")) }
    }

    fn require_below_limit(&self, owner: &str) -> Outcome<()> {
        let Tables { routine_table, owner_column, limit_message, .. } = self.tables;
        let sql = query("routineStore.assertBelowLimit", &[routine_table, owner_column, &self.has_trigger()]);
        let count = one(self.db, &sql, [owner], |row| row.integer("count"))?.unwrap_or(0);
        if count >= limits::AGENT_ROUTINES {
            return Err(input_text_with(limit_message, json!({ "limit": limits::AGENT_ROUTINES })));
        }
        Ok(())
    }

    fn write_run_in(&self, db: &Connection, routine_id: &str, run_in: &str) -> Outcome<()> {
        if self.tables.has_run_options {
            change(db, &mutation("routineStore.writeRunIn", &[self.tables.routine_table]), [run_in, routine_id])?;
        }
        Ok(())
    }

    fn write_check_script(&self, db: &Connection, routine_id: &str, check_script: Option<&str>) -> Outcome<()> {
        if self.tables.has_run_options {
            let sql = mutation("routineStore.writeCheckScript", &[self.tables.routine_table]);
            change(db, &sql, params![check_script, routine_id])?;
        }
        Ok(())
    }

    fn delete_triggers(&self, db: &Connection, routine_id: &str) -> Outcome<()> {
        change(db, &mutation("routineStore.deleteTriggers", &[self.tables.trigger_table]), [routine_id])?;
        Ok(())
    }

    fn insert_trigger(&self, db: &Connection, placed: &Placed<'_>) -> Outcome<()> {
        let Placed { routine_id, timezone, schedule, now, sequence } = *placed;
        let first = self.schedules.first(schedule, timezone, instant(self.db, now)?)?;
        change(
            db,
            &mutation("routineStore.insertTrigger", &[self.tables.trigger_table]),
            params![
                clock::uuid(),
                routine_id,
                js_json::text(schedule)?,
                clock::iso_from_millis(first),
                now,
                now,
                sequence
            ],
        )?;
        Ok(())
    }

    fn next_iso(&self, schedule: &Value, timezone: &str, after: i64) -> Outcome<String> {
        Ok(clock::iso_from_millis(self.schedules.next(schedule, timezone, after)?))
    }

    fn create(&self, input: &Value, now: &str) -> Outcome<Value> {
        let (owner, payload) = self.owned_input(input)?;
        let (name, instruction) = (needed(&payload, "name")?, needed(&payload, "instruction")?);
        let timezone = needed(&payload, "timezone")?;
        let requested = payload.get("schedule").ok_or_else(unavailable)?;
        validate_fields(name, instruction)?;
        self.schedules.validate(requested, timezone, None)?;
        self.validate_check_script(payload.get("checkScript"))?;
        self.require_below_limit(owner)?;
        let schedule = self.schedules.normalized(requested, now)?;
        let active = payload.get("active") == Some(&Value::Bool(true));
        if active {
            self.schedules.require_once_ahead(&schedule, timezone, instant(self.db, now)?)?;
        }
        let saved = Saved {
            name: js_trim(name),
            instruction: js_trim(instruction),
            active,
            limit_policy: match payload.get("limitPolicy") {
                Some(policy) if !is_kind(&schedule, "once") => policy.as_str().ok_or_else(unavailable)?.to_string(),
                _ => "wait".to_string(),
            },
            missed_policy: text_of(&payload, "missedPolicy")
                .unwrap_or_else(|| default_missed_policy(&schedule))
                .to_string(),
        };
        let routine_id = clock::uuid();
        let command_id = format!("{}:create:{routine_id}", self.tables.prefix);
        let events = [self.event(&routine_id, "created", Value::Object(payload.clone()))];
        dispatch(self.db, &command_id, &events, |db, sequences| {
            let sequence = sequences[0];
            change(
                db,
                &mutation("routineStore.insertRoutine", &[self.tables.routine_table, self.tables.owner_column]),
                params![
                    routine_id,
                    owner,
                    saved.name,
                    saved.instruction,
                    saved.active,
                    timezone,
                    saved.limit_policy,
                    saved.missed_policy,
                    now,
                    now,
                    sequence
                ],
            )?;
            self.write_run_in(db, &routine_id, text_of(&payload, "runIn").unwrap_or("chat"))?;
            if let Some(check_script) = text_of(&payload, "checkScript") {
                self.write_check_script(db, &routine_id, Some(check_script))?;
            }
            self.insert_trigger(db, &Placed { routine_id: &routine_id, timezone, schedule: &schedule, now, sequence })?;
            reply(self.require(owner, &routine_id)?)
        })
    }

    fn update(&self, input: &Value, now: &str) -> Outcome<Value> {
        let (owner, payload) = self.owned_input(input)?;
        let routine_id = needed(&payload, "routineId")?;
        let current = self.routine(owner, routine_id)?.ok_or_else(gone)?;
        let fields = &current.fields;
        let name = text_of(&payload, "name").unwrap_or(&fields.name);
        let instruction = text_of(&payload, "instruction").unwrap_or(&fields.instruction);
        let requested = payload.get("schedule").filter(|schedule| !schedule.is_null());
        let schedule = self.schedules.normalized(requested.unwrap_or(&current.trigger.schedule), now)?;
        validate_fields(name, instruction)?;
        self.schedules.validate(&schedule, &fields.timezone, Some(&current.trigger.schedule))?;
        let check_script = payload.get("checkScript");
        self.validate_check_script(check_script)?;
        let active = payload.get("active").and_then(Value::as_bool).unwrap_or(fields.active);
        let is_reactivated = active && !fields.active;
        let saved = Saved {
            name: js_trim(name),
            instruction: js_trim(instruction),
            active,
            limit_policy: limit_policy(
                &schedule,
                Some(text_of(&payload, "limitPolicy").unwrap_or(fields.limit_policy)),
            ),
            missed_policy: text_of(&payload, "missedPolicy").unwrap_or(fields.missed_policy).to_string(),
        };
        if active && (requested.is_some() || is_reactivated) {
            self.schedules.require_once_ahead(&schedule, &fields.timezone, instant(self.db, now)?)?;
        }
        let command_id = format!("{}:update:{routine_id}:{}", self.tables.prefix, clock::uuid());
        let events = [self.event(routine_id, "updated", Value::Object(payload.clone()))];
        dispatch(self.db, &command_id, &events, |db, sequences| {
            let sequence = sequences[0];
            change(
                db,
                &mutation("routineStore.updateRoutine", &[self.tables.routine_table, self.tables.owner_column]),
                params![
                    saved.name,
                    saved.instruction,
                    saved.active,
                    saved.limit_policy,
                    saved.missed_policy,
                    now,
                    sequence,
                    routine_id,
                    owner
                ],
            )?;
            if let Some(run_in) = text_of(&payload, "runIn") {
                self.write_run_in(db, routine_id, run_in)?;
            }
            if let Some(check_script) = check_script {
                self.write_check_script(db, routine_id, check_script.as_str())?;
            }
            if requested.is_some() {
                self.delete_triggers(db, routine_id)?;
                let timezone = &fields.timezone;
                self.insert_trigger(db, &Placed { routine_id, timezone, schedule: &schedule, now, sequence })?;
            } else if is_reactivated {
                let next = self.next_iso(&schedule, &fields.timezone, instant(self.db, now)?)?;
                self.write_next_run(db, &current.trigger.id, routine_id, &next, now, sequence)?;
            }
            reply(self.require(owner, routine_id)?)
        })
    }

    fn write_next_run(
        &self,
        db: &Connection,
        trigger_id: &str,
        routine_id: &str,
        next: &str,
        now: &str,
        sequence: i64,
    ) -> Outcome<()> {
        change(
            db,
            &mutation("routineStore.advanceTrigger", &[self.tables.trigger_table]),
            params![next, now, sequence, trigger_id, routine_id],
        )?;
        Ok(())
    }

    fn delete(&self, owner: &str, routine_id: &str) -> Outcome<()> {
        if self.record(owner, routine_id)?.is_none() {
            return Err(gone());
        }
        let command_id = format!("{}:delete:{routine_id}:{}", self.tables.prefix, clock::uuid());
        let events = [self.event(routine_id, "deleted", json!({ "ownerId": owner }))];
        dispatch(self.db, &command_id, &events, |db, _| {
            webhooks::revoke(db, self.tables.owner_kind, &[routine_id], true, &clock::now_iso())?;
            change(
                db,
                &mutation("routineStore.deleteRoutine", &[self.tables.routine_table, self.tables.owner_column]),
                [routine_id, owner],
            )?;
            Ok(())
        })
    }

    fn duplicate(&self, from: &str, to: &str, now: &str) -> Outcome<Value> {
        let mut copies = Vec::new();
        for routine in self.routines(from)? {
            let fields = &routine.fields;
            let mut input = json!({
                self.tables.owner_key: to,
                "name": fields.name,
                "instruction": fields.instruction,
                "active": fields.active,
                "timezone": fields.timezone,
                "schedule": routine.trigger.schedule,
                "limitPolicy": fields.limit_policy,
                "missedPolicy": fields.missed_policy,
            });
            if let Some(run_in) = fields.run_in {
                input["runIn"] = json!(run_in);
            }
            if let Some(check_script) = &fields.check_script {
                input["checkScript"] = json!(check_script);
            }
            copies.push(json!([fields.id, self.view(self.create(&input, now)?)?]));
        }
        Ok(Value::Array(copies))
    }

    fn pause_hidden(&self, agent_ids: &[&str], now: &str) -> Outcome<Vec<String>> {
        if command_result(self.db, HIDDEN_PAUSE)?.is_some() {
            return Ok(Vec::new());
        }
        let mut routine_ids = Vec::new();
        for agent_id in agent_ids {
            let records = self.records(agent_id)?;
            routine_ids
                .extend(records.into_iter().filter(|record| record.fields.active).map(|record| record.fields.id));
        }
        let event = Event {
            aggregate_type: "agent-hidden-routine-pause",
            aggregate_id: HIDDEN_PAUSE,
            event_type: "routine.hidden-agents-paused".to_string(),
            occurred_at: None,
            payload: json!({ "agentIds": agent_ids, "routineIds": routine_ids }),
        };
        dispatch(self.db, HIDDEN_PAUSE, &[event], |db, sequences| {
            let sql = mutation("routineStore.pauseHiddenRoutines", &[self.tables.routine_table]);
            for routine_id in &routine_ids {
                change(db, &sql, params![now, sequences[0], routine_id])?;
            }
            Ok(())
        })?;
        Ok(routine_ids)
    }

    fn mark_paused(&self, routine_id: &str, paused_by_run: &Value) -> Outcome<()> {
        let scheduled_for = needed(object(paused_by_run)?, "scheduledFor")?;
        let command_id = format!("{}:paused-by-run:{routine_id}:{}", self.tables.prefix, clock::uuid());
        let events = [self.event(routine_id, "paused-by-run", json!({ "scheduledFor": scheduled_for }))];
        dispatch(self.db, &command_id, &events, |db, sequences| {
            let sql = mutation("routineStore.markPausedByRun", &[self.tables.routine_table]);
            change(db, &sql, params![sequences[0], routine_id])?;
            Ok(())
        })
    }

    fn run(&self, name: &str, args: &Args) -> Outcome {
        match name {
            "list" => self.view_all(self.routines(args.text(1)?)?),
            "get" => match self.routine(args.text(1)?, args.text(2)?)? {
                Some(routine) => self.view(reply(routine)?),
                None => Ok(Value::Null),
            },
            "listRecords" => reply(self.records(args.text(1)?)?),
            "getRecord" => reply(self.record(args.text(1)?, args.text(2)?)?),
            "create" => self.view(self.create(args.value(1), &now_text(args, 2)?)?),
            "update" => self.view(self.update(args.value(1), &now_text(args, 2)?)?),
            "saveRecord" => self.save_record(args.text(1)?, args.optional_text(2)?, args.value(3), &now_text(args, 4)?),
            "delete" => reply(self.delete(args.text(1)?, args.text(2)?)?),
            "duplicate" => self.duplicate(args.text(1)?, args.text(2)?, &now_text(args, 3)?),
            "pauseForAgentsHiddenBeforeWork" => reply(self.pause_hidden(&args.texts(1)?, &now_text(args, 2)?)?),
            "markPausedByRun" => reply(self.mark_paused(args.text(1)?, args.value(2))?),
            _ => self.run_occurrence(name, args),
        }
    }
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match args.text(0)? {
        "flows" => flows::run(db, name, args),
        "results" => results::run(db, name, args),
        "webhooks" => webhooks::run(db, name, args),
        kind => Store::new(db, tables(kind)?).run(name, args),
    }
}

pub fn run_files(name: &str, _args: &Args) -> Outcome {
    Err(Failure::unknown(name))
}
