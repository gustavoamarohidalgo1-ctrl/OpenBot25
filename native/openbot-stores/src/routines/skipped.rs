use super::cells::{all, change, one};
use super::records::Routine;
use super::runs::RunSource;
use super::schedule::is_kind;
use super::schedules::{MISSED_WALK_LIMIT, date_millis, instant, outside_window};
use super::{Store, needed, now_text, object, unavailable};
use crate::args::{Args, reply};
use crate::catalog::{mutation, query};
use crate::clock::{self, iso_from_millis};
use crate::failure::{Failure, Outcome};
use crate::js_text::{js_number_text, number_value};
use crate::orchestration::dispatch;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct HoldWindow {
    since: String,
    until: String,
}

struct Skipped<'v> {
    source: RunSource<'v>,
    trigger_id: &'v str,
    first: i64,
    until: i64,
    count: i64,
    next: Option<i64>,
    reason: Option<&'v str>,
}

struct LatestRun {
    id: String,
    trigger_id: Option<String>,
    status: String,
    error: Option<String>,
    missed_count: Option<f64>,
    last_skipped: String,
}

impl Store<'_> {
    fn due(&self, now: &str, excluded: &[&str]) -> Outcome<Value> {
        let tables = self.tables;
        let options = if tables.has_run_options { ["routine.run_in, ", "routine.check_script, "] } else { ["", ""] };
        let fragments = [tables.owner_column, options[0], options[1], tables.trigger_table, tables.routine_table];
        let sql = query("routineStore.dueRoutines", &fragments);
        let due = all(self.db, &sql, [now], |row| self.routine_of(row))?;
        due.into_iter()
            .filter(|routine| !excluded.contains(&routine.fields.owner_id.as_str()))
            .map(|routine| {
                let trigger = &routine.trigger;
                let mut entry = json!({
                    "routine": null,
                    "triggerId": trigger.id,
                    "nextRunAt": trigger.next_run_at,
                    "schedule": trigger.schedule,
                });
                entry["routine"] = self.view(reply(routine)?)?;
                Ok(entry)
            })
            .collect::<Outcome<Vec<_>>>()
            .map(Value::Array)
    }

    fn next_due_at(&self, excluded: &[&str]) -> Outcome<Option<String>> {
        let tables = self.tables;
        let fragments = [tables.owner_column, tables.trigger_table, tables.routine_table];
        let rows = all(self.db, &query("routineStore.nextDueAt", &fragments), [], |row| {
            Ok((row.text(tables.owner_column)?, row.text("next_run_at")?))
        })?;
        Ok(rows.into_iter().find(|(owner, _)| !excluded.contains(&owner.as_str())).map(|(_, next)| next))
    }

    fn advance_trigger(&self, routine_id: &str, trigger_id: &str, next: &str) -> Outcome<()> {
        let sql = query("routineStore.advanceTrigger", &[self.tables.trigger_table]);
        let current = one(self.db, &sql, [trigger_id, routine_id], |row| {
            Ok((row.text("next_run_at")?, row.number("last_event_sequence")?))
        })?;
        let Some((_, last_sequence)) = current.filter(|(stored, _)| stored != next) else { return Ok(()) };
        let sequence = js_number_text(last_sequence);
        let command_id = format!("{}-trigger:advance:{trigger_id}:{sequence}:{next}", self.tables.prefix);
        let payload = json!({ "triggerId": trigger_id, "nextRunAt": next });
        dispatch(self.db, &command_id, &[self.event(routine_id, "trigger-advanced", payload)], |db, sequences| {
            self.write_next_run(db, trigger_id, routine_id, next, &clock::now_iso(), sequences[0])
        })
    }

    fn complete_trigger(&self, routine_id: &str, trigger_id: &str, now: &str) -> Outcome<()> {
        let command_id = format!("{}-trigger:complete:{trigger_id}", self.tables.prefix);
        let events = [self.event(routine_id, "trigger-completed", json!({ "triggerId": trigger_id }))];
        dispatch(self.db, &command_id, &events, |db, sequences| {
            let sql = mutation("routineStore.completeRoutine", &[self.tables.routine_table]);
            change(db, &sql, params![now, sequences[0], routine_id])?;
            Ok(())
        })
    }

    fn latest_scheduled_run(&self, trigger_id: &str, from: &str) -> Outcome<Option<String>> {
        let sql = query("routineStore.latestScheduledRun", &[self.tables.run_table]);
        Ok(one(self.db, &sql, [trigger_id, from], |row| row.optional_text("scheduled_for"))?.flatten())
    }

    fn skip_missed(&self, now: &str, held: Option<&HoldWindow>) -> Outcome<()> {
        let now_ms = instant(self.db, now)?;
        let held = match held {
            Some(window) => Some(instant(self.db, &window.since)?..=instant(self.db, &window.until)?),
            None => None,
        };
        for routine in self.active_routines()? {
            let trigger = &routine.trigger;
            let due = date_millis(self.db, &trigger.next_run_at)?.ok_or_else(unavailable)?;
            let is_held = held.as_ref().is_some_and(|window| window.contains(&due));
            if is_kind(&trigger.schedule, "once") {
                if !is_held && due <= now_ms {
                    self.settle_once(&routine, due, now)?;
                }
            } else {
                self.skip_repeated(&routine, due, now_ms, is_held)?;
            }
        }
        Ok(())
    }

    fn next_after(&self, schedule: &Value, timezone: &str, last: &str) -> Outcome<i64> {
        let last = date_millis(self.db, last)?.ok_or_else(outside_window)?;
        self.schedules.next(schedule, timezone, last)
    }

    fn settle_once(&self, routine: &Routine, due: i64, now: &str) -> Outcome<()> {
        let trigger = &routine.trigger;
        if self.latest_scheduled_run(&trigger.id, &trigger.next_run_at)?.is_some() {
            return self.complete_trigger(&routine.fields.id, &trigger.id, now);
        }
        if routine.fields.missed_policy == "run-once" {
            return Ok(());
        }
        self.record_missed(&Skipped {
            source: RunSource::of(routine),
            trigger_id: &trigger.id,
            first: due,
            until: due,
            count: 1,
            next: None,
            reason: None,
        })
    }

    fn skip_repeated(&self, routine: &Routine, due: i64, now: i64, is_held: bool) -> Outcome<()> {
        let trigger = &routine.trigger;
        let (schedule, timezone) = (&trigger.schedule, &routine.fields.timezone);
        let advance = |next: i64| self.advance_trigger(&routine.fields.id, &trigger.id, &iso_from_millis(next));
        if due > now {
            let next = self.schedules.next(schedule, timezone, now)?;
            return if is_held { Ok(()) } else { advance(next) };
        }
        let first = match self.latest_scheduled_run(&trigger.id, &trigger.next_run_at)? {
            Some(ran) => self.next_after(schedule, timezone, &ran)?,
            None => due,
        };
        if first > now {
            return if is_held { Ok(()) } else { advance(first) };
        }
        let missed = self.schedules.missed(schedule, timezone, first, now)?;
        if is_held {
            return Ok(());
        }
        let (until, count, next) = if routine.fields.missed_policy == "run-once" {
            let Some(previous) = missed.previous else { return Ok(()) };
            (previous, if missed.truncated { missed.count } else { missed.count - 1 }, missed.last)
        } else {
            (missed.last, missed.count, missed.next)
        };
        self.record_missed(&Skipped {
            source: RunSource::of(routine),
            trigger_id: &trigger.id,
            first,
            until,
            count,
            next: Some(next),
            reason: None,
        })
    }

    fn record_missed(&self, skipped: &Skipped<'_>) -> Outcome<()> {
        let Skipped { source, trigger_id, count, reason, .. } = skipped;
        let run_id = clock::uuid();
        let scheduled_for = iso_from_millis(skipped.first);
        let until = (*count > 1).then(|| iso_from_millis(skipped.until));
        let next = skipped.next.map(iso_from_millis);
        let missed = json!({
            "runId": run_id,
            "triggerId": trigger_id,
            "scheduledFor": scheduled_for,
            "until": until,
            "count": count,
        });
        let ended = match &next {
            Some(next) => {
                self.event(source.routine_id, "trigger-advanced", json!({ "triggerId": trigger_id, "nextRunAt": next }))
            }
            None => self.event(source.routine_id, "trigger-completed", json!({ "triggerId": trigger_id })),
        };
        let events = [self.run_event(source.routine_id, "run-missed", missed), ended];
        let command = if reason.is_some_and(|reason| !reason.is_empty()) { "skipped" } else { "missed" };
        let command_id = format!("{}-trigger:{command}:{trigger_id}:{scheduled_for}", self.tables.prefix);
        dispatch(self.db, &command_id, &events, |db, sequences| {
            let now = clock::now_iso();
            change(
                db,
                &mutation("routineStore.insertMissedRun", &[self.tables.run_table, self.tables.owner_column]),
                params![
                    run_id,
                    source.routine_id,
                    source.owner,
                    trigger_id,
                    scheduled_for,
                    source.name,
                    source.instruction,
                    reason,
                    count,
                    until,
                    now,
                    now,
                    sequences[0]
                ],
            )?;
            if let Some(next) = next {
                return self.write_next_run(db, trigger_id, source.routine_id, &next, &now, sequences[1]);
            }
            let sql = mutation("routineStore.completeRoutine", &[self.tables.routine_table]);
            change(db, &sql, params![now, sequences[1], source.routine_id])?;
            Ok(())
        })
    }

    fn latest_run(&self, source: &RunSource<'_>) -> Outcome<Option<LatestRun>> {
        let sql = query("routineStore.skipOccurrenceRow", &[self.tables.run_table, self.tables.owner_column]);
        one(self.db, &sql, [source.routine_id, source.owner], |row| {
            let missed_until = row.optional_text("missed_until")?;
            Ok(LatestRun {
                id: row.text("run_id")?,
                trigger_id: row.optional_text("trigger_id")?,
                status: row.text("status")?,
                error: row.optional_text("error")?,
                missed_count: row.optional_number("missed_count")?,
                last_skipped: match missed_until {
                    Some(until) => until,
                    None => row.text("scheduled_for")?,
                },
            })
        })
    }

    fn skip_occurrences(&self, args: &Args) -> Outcome<()> {
        let routine = object(args.value(1))?;
        let trigger = object(routine.get("trigger").ok_or_else(unavailable)?)?;
        let schedule = trigger.get("schedule").ok_or_else(unavailable)?;
        let timezone = needed(routine, "timezone")?;
        let date = |index: usize| instant(self.db, args.text(index)?);
        let (due, until, next) = (date(2)?, date(3)?, date(4)?);
        let reason = args.text(5)?;
        let skipped = Skipped {
            source: RunSource::read(routine, self.tables.owner_key)?,
            trigger_id: needed(trigger, "id")?,
            first: due,
            until,
            count: self.schedules.missed(schedule, timezone, due, until)?.count,
            next: Some(next),
            reason: Some(reason),
        };
        if let Some(run) = self.latest_run(&skipped.source)?
            && let Some(count) = run.missed_count
            && run.trigger_id.as_deref() == Some(skipped.trigger_id)
            && run.status == "cancelled"
            && run.error.as_deref() == Some(reason)
            && !args.has_lone_surrogates()
            && self.next_after(schedule, timezone, &run.last_skipped)? == due
        {
            return self.extend_skipped(&skipped, &run.id, count + skipped.count as f64, next);
        }
        self.record_missed(&skipped)
    }

    fn extend_skipped(&self, skipped: &Skipped<'_>, run_id: &str, count: f64, next: i64) -> Outcome<()> {
        let Skipped { source, trigger_id, .. } = skipped;
        let count = count.min(MISSED_WALK_LIMIT as f64);
        let (until, next) = (iso_from_millis(skipped.until), iso_from_millis(next));
        let missed = json!({ "runId": run_id, "triggerId": trigger_id, "until": until, "count": number_value(count) });
        let advanced = json!({ "triggerId": trigger_id, "nextRunAt": next });
        let events = [
            self.run_event(source.routine_id, "run-missed", missed),
            self.event(source.routine_id, "trigger-advanced", advanced),
        ];
        let command_id = format!("{}-trigger:skipped:{trigger_id}:{until}", self.tables.prefix);
        dispatch(self.db, &command_id, &events, |db, sequences| {
            let now = clock::now_iso();
            let sql = mutation("routineStore.markRunMissed", &[self.tables.run_table]);
            change(db, &sql, params![count, until, now, sequences[0], run_id])?;
            self.write_next_run(db, trigger_id, source.routine_id, &next, &now, sequences[1])
        })
    }

    pub fn run_schedule(&self, name: &str, args: &Args) -> Outcome {
        let excluded = |index: usize| if args.is_missing(index) { Ok(Vec::new()) } else { args.texts(index) };
        match name {
            "due" => self.due(&now_text(args, 1)?, &excluded(2)?),
            "nextDueAt" => reply(self.next_due_at(&excluded(1)?)?),
            "advanceTrigger" => reply(self.advance_trigger(args.text(1)?, args.text(2)?, args.text(3)?)?),
            "completeTrigger" => reply(self.complete_trigger(args.text(1)?, args.text(2)?, &now_text(args, 3)?)?),
            "skipMissed" => {
                let held: Option<HoldWindow> = args.parse(2)?;
                reply(self.skip_missed(&now_text(args, 1)?, held.as_ref())?)
            }
            "skipOccurrences" => reply(self.skip_occurrences(args)?),
            _ => Err(Failure::unknown(name)),
        }
    }
}
