use super::cells::{Cells, all, change, one};
use super::records::{RecordTrigger, Routine};
use super::webhooks::{Receipt, run_instruction};
use super::{Store, Tables, needed, object, unavailable};
use crate::args::{Args, reply};
use crate::catalog::{mutation, placeholders, query};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::js_text::{number_value, utf16_len};
use crate::limits;
use crate::orchestration::{Event, dispatch};
use crate::sql_value;
use rusqlite::{Connection, params, params_from_iter};
use serde::Serialize;
use serde_json::{Map, Value, json};

pub const RUN_STATUSES: &[&str] =
    &["queued", "running", "needs-attention", "succeeded", "failed", "interrupted", "cancelled"];
pub const RUN_SOURCES: &[&str] = &["test", "script", "webhook"];
const RUN_KINDS: &[&str] = &["scheduled", "manual"];
const RUNS_PAGE: f64 = 50.0;
const SKIPPED_ROWS: usize = 20;
const IMPORTED_KEYS: [&str; 7] = ["kind", "source", "scheduledFor", "routineName", "instruction", "status", "error"];

#[derive(Serialize)]
struct MissedRuns {
    count: Value,
    until: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    id: String,
    routine_id: String,
    owner_id: String,
    trigger_id: Option<String>,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<&'static str>,
    scheduled_for: String,
    routine_name: String,
    instruction: String,
    handle_id: Option<String>,
    status: &'static str,
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    missed: Option<MissedRuns>,
    created_at: String,
    updated_at: String,
}

pub struct RunSource<'v> {
    pub routine_id: &'v str,
    pub owner: &'v str,
    pub name: &'v str,
    pub instruction: &'v str,
}

struct NewRun<'v> {
    id: &'v str,
    source: RunSource<'v>,
    trigger_id: Option<&'v str>,
    start: &'v str,
    scheduled_for: &'v str,
}

impl<'v> RunSource<'v> {
    pub fn read(routine: &'v Map<String, Value>, owner_key: &str) -> Outcome<RunSource<'v>> {
        Ok(RunSource {
            routine_id: needed(routine, "id")?,
            owner: needed(routine, owner_key)?,
            name: needed(routine, "name")?,
            instruction: needed(routine, "instruction")?,
        })
    }

    pub fn of(routine: &'v Routine) -> RunSource<'v> {
        let fields = &routine.fields;
        RunSource {
            routine_id: &fields.id,
            owner: &fields.owner_id,
            name: &fields.name,
            instruction: &fields.instruction,
        }
    }
}

fn kind_and_source(start: &str) -> (&'static str, Option<&str>) {
    if start == "scheduled" { ("scheduled", None) } else { ("manual", Some(start)) }
}

impl Store<'_> {
    fn run_columns(&self) -> String {
        format!(
            "run_id, routine_id, {}, trigger_id, run_kind, scheduled_for, routine_name, instruction, {}, status, \
             error, missed_count, missed_until, run_source, created_at, updated_at",
            self.tables.owner_column, self.tables.handle_column
        )
    }

    fn run_of(&self, row: &Cells<'_, '_>) -> Outcome<Run> {
        let source = match row.optional_text("run_source")? {
            Some(_) => Some(row.known("run_source", RUN_SOURCES)?),
            None => None,
        };
        let missed = match row.optional_number("missed_count")? {
            Some(_) => {
                Some(MissedRuns { count: row.number_value("missed_count")?, until: row.optional_text("missed_until")? })
            }
            None => None,
        };
        Ok(Run {
            id: row.text("run_id")?,
            routine_id: row.text("routine_id")?,
            owner_id: row.text(self.tables.owner_column)?,
            trigger_id: row.optional_text("trigger_id")?,
            kind: row.known("run_kind", RUN_KINDS)?,
            source,
            scheduled_for: row.text("scheduled_for")?,
            routine_name: row.text("routine_name")?,
            instruction: row.text("instruction")?,
            handle_id: row.optional_text(self.tables.handle_column)?,
            status: row.known("status", RUN_STATUSES)?,
            error: row.optional_text("error")?,
            missed,
            created_at: row.text("created_at")?,
            updated_at: row.text("updated_at")?,
        })
    }

    fn run_view(&self, owned: Value) -> Outcome<Value> {
        let Value::Object(mut run) = owned else { return Err(unavailable()) };
        let owner = run.shift_remove("ownerId").ok_or_else(unavailable)?;
        let handle = run.shift_remove("handleId").unwrap_or(Value::Null);
        if self.tables.is_agent() {
            run.insert(self.tables.owner_key.to_string(), owner);
            run.insert(self.tables.handle_key.to_string(), handle);
            return Ok(Value::Object(run));
        }
        let status = run.shift_remove("status").ok_or_else(unavailable)?;
        if status == "interrupted" {
            return Err(Failure::message("The stored channel routine run status is invalid."));
        }
        run.insert(self.tables.owner_key.to_string(), owner);
        run.insert(self.tables.handle_key.to_string(), handle);
        run.insert("status".to_string(), status);
        Ok(Value::Object(run))
    }

    fn select_run(&self, name: &str, fragments: &[&str]) -> String {
        let columns = self.run_columns();
        let mut texts = vec![columns.as_str(), self.tables.run_table];
        texts.extend(fragments);
        query(name, &texts)
    }

    fn runs(&self, sql: &str, params: impl rusqlite::Params) -> Outcome<Value> {
        let found = all(self.db, sql, params, |row| self.run_of(row))?;
        found.into_iter().map(|run| self.run_view(reply(run)?)).collect::<Outcome<Vec<_>>>().map(Value::Array)
    }

    fn list_runs(&self, owner: &str, routine_id: &str, limit: f64, with_skipped: bool) -> Outcome<Value> {
        let condition = if with_skipped { "" } else { " AND missed_count IS NULL" };
        let sql = self.select_run("routineStore.listRunRows", &[self.tables.owner_column, condition]);
        self.runs(&sql, params![routine_id, owner, limit.clamp(1.0, limits::ROUTINE_RUNS_PAGE)])
    }

    fn failed_runs(&self, owner: &str, handles: &[&str]) -> Outcome<Value> {
        if handles.is_empty() {
            return Ok(json!([]));
        }
        let fragments = [self.tables.owner_column, self.tables.handle_column, &placeholders(handles.len())];
        let sql = self.select_run("routineStore.failedRunRowsForHandles", &fragments);
        self.runs(&sql, params_from_iter(std::iter::once(owner).chain(handles.iter().copied())))
    }

    fn owned_run(&self, run_id: &str) -> Outcome<Option<Run>> {
        one(self.db, &self.select_run("routineStore.runRow", &[]), [run_id], |row| self.run_of(row))
    }

    fn needed_run(&self, run_id: &str) -> Outcome<Run> {
        self.owned_run(run_id)?.ok_or_else(|| Failure::message("The routine run no longer exists."))
    }

    fn insert_run(&self, db: &Connection, run: &NewRun<'_>, sequence: i64) -> Outcome<()> {
        let Tables { run_table, owner_column, handle_column, .. } = self.tables;
        let (kind, source) = kind_and_source(run.start);
        let now = clock::now_iso();
        change(
            db,
            &mutation("routineStore.insertRun", &[run_table, owner_column, handle_column]),
            params![
                run.id,
                run.source.routine_id,
                run.source.owner,
                run.trigger_id,
                kind,
                source,
                run.scheduled_for,
                run.source.name,
                run.source.instruction,
                now,
                now,
                sequence
            ],
        )?;
        Ok(())
    }

    fn created_event<'e>(&self, run: &NewRun<'e>) -> Event<'e> {
        let (kind, source) = kind_and_source(run.start);
        let mut payload = json!({ "runId": run.id, "triggerId": run.trigger_id, "kind": kind });
        if let Some(source) = source {
            payload["source"] = json!(source);
        }
        payload["scheduledFor"] = json!(run.scheduled_for);
        self.run_event(run.source.routine_id, "run-created", payload)
    }

    fn create_run(
        &self,
        source: RunSource<'_>,
        trigger_id: Option<&str>,
        start: &str,
        scheduled_for: &str,
    ) -> Outcome<Value> {
        if start != "scheduled" && !RUN_SOURCES.contains(&start) {
            return Err(unavailable());
        }
        let prefix = self.tables.prefix;
        let command_id = match trigger_id.filter(|id| !id.is_empty()) {
            Some(trigger_id) => format!("{prefix}-run:scheduled:{trigger_id}:{scheduled_for}"),
            None => format!("{prefix}-run:manual:{}:{}", source.routine_id, clock::uuid()),
        };
        let run = NewRun { id: &clock::uuid(), source, trigger_id, start, scheduled_for };
        dispatch(self.db, &command_id, &[self.created_event(&run)], |db, sequences| {
            self.insert_run(db, &run, sequences[0])?;
            reply(self.needed_run(run.id)?)
        })
    }

    fn receive_webhook(&self, owner: &str, routine_id: &str, event: &Map<String, Value>) -> Outcome<Value> {
        let Some(record) = self.record(owner, routine_id)? else { return Ok(json!({ "kind": "gone" })) };
        let RecordTrigger::Webhook(webhook) = &record.trigger else {
            return Ok(json!({ "kind": "gone" }));
        };
        let received_at = needed(event, "receivedAt")?;
        let receipt = Receipt {
            owner_kind: self.tables.owner_kind,
            routine_id,
            delivery_id: needed(event, "deliveryId")?,
            event_type: needed(event, "eventType")?,
            received_at,
        };
        if receipt.is_stored(self.db)? {
            return Ok(json!({ "kind": "duplicate" }));
        }
        let reason = if record.fields.active { webhook.mismatch(event)? } else { Some("inactive") };
        if let Some(reason) = reason {
            receipt.insert(self.db, "ignored", Some(reason), None)?;
            return Ok(json!({ "kind": "ignored", "reason": reason }));
        }
        let instruction = run_instruction(&record.fields.instruction, routine_id, event)?;
        if utf16_len(&instruction) > limits::MESSAGE_TEXT {
            return Ok(json!({ "kind": "too-large" }));
        }
        let source = RunSource { routine_id, owner, name: &record.fields.name, instruction: &instruction };
        let run = NewRun { id: &clock::uuid(), source, trigger_id: None, start: "webhook", scheduled_for: received_at };
        let command_id = format!("{}-run:webhook:{routine_id}:{}", self.tables.prefix, clock::uuid());
        let started: Value = dispatch(self.db, &command_id, &[self.created_event(&run)], |db, sequences| {
            receipt.insert(db, "started", None, Some(run.id))?;
            self.insert_run(db, &run, sequences[0])?;
            Ok(json!({ "kind": "started", "run": self.needed_run(run.id)? }))
        })?;
        Ok(json!({ "kind": "started", "run": self.run_view(started["run"].clone())? }))
    }

    fn import_runs(&self, owner: &str, routine_id: &str, runs: &[Value]) -> Outcome<Vec<String>> {
        if runs.is_empty() {
            return Ok(Vec::new());
        }
        let run_ids: Vec<String> = runs.iter().map(|_| clock::uuid()).collect();
        let events: Vec<Event<'_>> = runs
            .iter()
            .zip(&run_ids)
            .map(|(run, run_id)| {
                let payload =
                    json!({ "runId": run_id, "status": run.get("status"), "scheduledFor": run.get("scheduledFor") });
                self.run_event(routine_id, "run-imported", payload)
            })
            .collect();
        let command_id = format!("{}-run:import:{routine_id}:{}", self.tables.prefix, clock::uuid());
        dispatch(self.db, &command_id, &events, |db, sequences| {
            let sql = mutation("routineStore.insertImportedRun", &[self.tables.run_table, self.tables.owner_column]);
            for ((run, run_id), sequence) in runs.iter().zip(&run_ids).zip(sequences) {
                let missed = run.get("missed").unwrap_or(&Value::Null);
                let stored = IMPORTED_KEYS.iter().map(|key| run.get(key));
                let ends = [missed.get("count"), missed.get("until"), run.get("createdAt"), run.get("updatedAt")];
                let values = [json!(run_id), json!(routine_id), json!(owner)]
                    .into_iter()
                    .chain(stored.chain(ends).map(|value| value.cloned().unwrap_or(Value::Null)))
                    .chain([json!(sequence)]);
                change(db, &sql, params_from_iter(values.map(|value| sql_value(&value))))?;
            }
            Ok(run_ids)
        })
    }

    fn change_run(
        &self,
        run_id: &str,
        name: &str,
        write: impl FnOnce(&Connection, i64, &str) -> Outcome<usize>,
    ) -> Outcome<Value> {
        let current = self.needed_run(run_id)?;
        let command_id = format!("{}-run:update:{run_id}:{}", self.tables.prefix, clock::uuid());
        let events = [self.run_event(&current.routine_id, name, json!({ "runId": run_id }))];
        dispatch(self.db, &command_id, &events, |db, sequences| {
            write(db, sequences[0], &clock::now_iso())?;
            reply(self.needed_run(run_id)?)
        })
    }

    fn attach_handle(&self, run_id: &str, handle_id: &str) -> Outcome<Value> {
        let sql = mutation("routineStore.attachHandle", &[self.tables.run_table, self.tables.handle_column]);
        self.change_run(run_id, "run-queued", |db, sequence, now| {
            change(db, &sql, params![handle_id, now, sequence, run_id])
        })
    }

    fn update_run(&self, args: &Args) -> Outcome<Value> {
        let (run_id, status, error) = (args.text(1)?, args.text(2)?, args.optional_text(3)?);
        let current = self.needed_run(run_id)?;
        let is_same = current.status == status && current.error.as_deref() == error;
        if is_same && !args.has_lone_surrogates() {
            return reply(current);
        }
        let sql = mutation("routineStore.updateRun", &[self.tables.run_table]);
        self.change_run(run_id, &format!("run-{status}"), |db, sequence, now| {
            change(db, &sql, params![status, error, now, sequence, run_id])
        })
    }

    fn run_for_handle(&self, handle_id: &str) -> Outcome<Value> {
        let sql = self.select_run("routineStore.runForHandleRow", &[self.tables.handle_column]);
        self.optional_view(one(self.db, &sql, [handle_id], |row| self.run_of(row))?)
    }

    fn optional_view(&self, run: Option<Run>) -> Outcome<Value> {
        run.map_or(Ok(Value::Null), |run| self.run_view(reply(run)?))
    }

    fn skipped_before(&self, run: &Map<String, Value>) -> Outcome<Value> {
        let Tables { run_table, owner_column, owner_key, .. } = self.tables;
        let created_at = needed(run, "createdAt")?;
        let rows = all(
            self.db,
            &query("routineStore.skippedRowsBefore", &[run_table, owner_column]),
            params![
                needed(run, "routineId")?,
                needed(run, owner_key)?,
                created_at,
                created_at,
                needed(run, "id")?,
                SKIPPED_ROWS
            ],
            |row| Ok((row.optional_number("missed_count")?, row.optional_text("error")?)),
        )?;
        let skipped: Vec<Value> = rows
            .iter()
            .map_while(|(count, error)| count.map(|count| json!({ "count": number_value(count), "error": error })))
            .collect();
        let complete = skipped.len() < rows.len() || skipped.len() < SKIPPED_ROWS;
        Ok(json!({ "rows": skipped, "complete": complete }))
    }

    fn queued_runs(&self) -> Outcome<Value> {
        let without_delivery = format!("AND {} IS NULL", self.tables.handle_column);
        let condition = if self.tables.is_agent() { &without_delivery } else { "" };
        self.runs(&self.select_run("routineStore.queuedRunRows", &[condition]), [])
    }

    pub fn run_occurrence(&self, name: &str, args: &Args) -> Outcome {
        let owner_column = self.tables.owner_column;
        match name {
            "listRuns" => {
                let limit = if args.is_missing(3) { RUNS_PAGE } else { args.number(3)? };
                self.list_runs(args.text(1)?, args.text(2)?, limit, args.flag(4)?)
            }
            "pendingRuns" => self.queued_runs(),
            "activeRuns" => {
                let sql = self.select_run("routineStore.activeRunRows", &[owner_column]);
                self.runs(&sql, [args.text(2)?, args.text(1)?])
            }
            "openRuns" => self.runs(&self.select_run("routineStore.openRunRows", &[owner_column]), [args.text(1)?]),
            "failedRunsForRequests" => self.failed_runs(args.text(1)?, &args.texts(2)?),
            "channelsWithOpenRuns" => {
                let sql = query("routineStore.ownersWithOpenRuns", &[owner_column, self.tables.run_table]);
                reply(all(self.db, &sql, [], |row| row.text(owner_column))?)
            }
            "createRun" => {
                let source = RunSource::read(object(args.value(1))?, self.tables.owner_key)?;
                self.run_view(self.create_run(source, args.optional_text(2)?, args.text(3)?, args.text(4)?)?)
            }
            "receiveWebhook" => self.receive_webhook(args.text(1)?, args.text(2)?, object(args.value(3))?),
            "importRuns" => reply(self.import_runs(args.text(1)?, args.text(2)?, args.list(3)?)?),
            "attachDelivery" | "attachRequest" => self.run_view(self.attach_handle(args.text(1)?, args.text(2)?)?),
            "updateRunStatus" => self.run_view(self.update_run(args)?),
            "runForDelivery" | "runForRequest" => self.run_for_handle(args.text(1)?),
            "run" => self.optional_view(self.owned_run(args.text(1)?)?),
            "skippedBefore" => self.skipped_before(object(args.value(1))?),
            _ => self.run_schedule(name, args),
        }
    }
}
