use crate::args::Args;
use crate::catalog::query;
use crate::clock::{iso_from_millis, millis_from_iso};
use crate::failure::{Failure, Outcome};
use crate::reading::dates::date_millis;
use crate::reading::pricing::{TOKEN_NAMES, Tokens};
use crate::reading::unavailable;
use crate::reading::usage::{row_cost, row_tokens};
use indexmap::IndexMap;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};
use serde_json::{Map, Value, json};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashSet};

const DAY: i64 = 86_400_000;
const SLOT: i64 = 15 * 60 * 1000;

#[derive(Default)]
struct Bucket {
    tokens: Tokens,
    processed: f64,
    cost: Option<f64>,
    unpriced: i64,
    incomplete: i64,
    user_messages: i64,
    assistant_messages: i64,
    sessions: HashSet<String>,
    turns: HashSet<String>,
    usage_turns: HashSet<String>,
}

#[derive(Default)]
struct Skill {
    loads: i64,
    tokens: f64,
    cost: Option<f64>,
    agents: HashSet<String>,
}

struct Usage {
    tokens: Tokens,
    cost: Option<f64>,
}

enum Entry {
    Record(Usage),
    Turn,
    UserMessage,
    AssistantMessage,
}

#[derive(Default)]
struct Report {
    totals: Bucket,
    days: BTreeMap<String, Bucket>,
    models: IndexMap<(String, String), Bucket>,
    agents: IndexMap<String, Bucket>,
    cells: BTreeMap<(String, String), Bucket>,
    skills: IndexMap<String, Skill>,
    updated_at: Option<String>,
}

struct Dates<'a> {
    db: &'a Connection,
    known: &'a Map<String, Value>,
    missing: BTreeSet<i64>,
}

fn add(sum: &mut Option<f64>, amount: f64) {
    *sum = Some(sum.unwrap_or(0.0) + amount);
}

fn share(part: f64, total: f64) -> f64 {
    if total == 0.0 { 0.0 } else { part / total }
}

fn most_first(left: f64, right: f64) -> Ordering {
    right.partial_cmp(&left).unwrap_or(Ordering::Equal)
}

impl Bucket {
    fn add(&mut self, entry: &Entry, session: &str, turn: &str) {
        match entry {
            Entry::UserMessage => self.user_messages += 1,
            Entry::AssistantMessage => self.assistant_messages += 1,
            Entry::Turn => {
                self.turns.insert(turn.to_string());
                self.sessions.insert(session.to_string());
            }
            Entry::Record(usage) => {
                self.sessions.insert(session.to_string());
                self.add_usage(usage, turn);
            }
        }
    }

    fn add_usage(&mut self, usage: &Usage, turn: &str) {
        let Tokens(counts) = usage.tokens;
        for (sum, count) in self.tokens.0.iter_mut().zip(counts) {
            if let Some(count) = count {
                add(sum, count);
                self.processed += count;
            }
        }
        if counts.iter().any(Option::is_some) {
            self.usage_turns.insert(turn.to_string());
        }
        self.incomplete += i64::from(counts.iter().any(Option::is_none));
        match usage.cost {
            Some(cost) => add(&mut self.cost, cost),
            None => self.unpriced += 1,
        }
    }

    fn fields(&self) -> Map<String, Value> {
        let tokens = TOKEN_NAMES.iter().zip(self.tokens.0).map(|(name, count)| (*name, json!(count)));
        let counts = [
            ("processedTokens", json!(self.processed)),
            ("estimatedCostUsd", json!(self.cost)),
            ("sessions", json!(self.sessions.len())),
            ("userMessages", json!(self.user_messages)),
            ("assistantMessages", json!(self.assistant_messages)),
            ("turns", json!(self.turns.len())),
            ("missingUsageTurns", json!(self.turns.difference(&self.usage_turns).count())),
            ("unpricedRecords", json!(self.unpriced)),
            ("incompleteRecords", json!(self.incomplete)),
        ];
        tokens.chain(counts).map(|(name, value)| (name.to_string(), value)).collect()
    }

    fn with(&self, extra: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
        let mut fields = self.fields();
        fields.extend(extra.into_iter().map(|(name, value)| (name.to_string(), value)));
        Value::Object(fields)
    }
}

impl Dates<'_> {
    fn of(&mut self, occurred_at: &str) -> Outcome<Option<String>> {
        let millis = date_millis(self.db, occurred_at)?.ok_or_else(|| Failure::message("Invalid time value"))?;
        let slot = millis.div_euclid(SLOT);
        let date = self.known.get(&slot.to_string()).and_then(Value::as_str);
        if date.is_none() {
            self.missing.insert(slot);
        }
        Ok(date.map(str::to_string))
    }
}

impl Report {
    fn new(first: i64, last: i64) -> Report {
        let days = (first..=last).step_by(DAY as usize);
        Report {
            days: days.map(|day| (iso_from_millis(day)[..10].to_string(), Bucket::default())).collect(),
            ..Report::default()
        }
    }

    fn add(&mut self, row: &Row<'_>, date: &str, updated_at: String, entry: &Entry) -> Outcome<()> {
        let Some(day) = self.days.get_mut(date) else { return Ok(()) };
        if self.updated_at.as_ref().is_none_or(|known| updated_at > *known) {
            self.updated_at = Some(updated_at);
        }
        let text = |name: &str| row.get::<_, String>(name);
        let (agent_id, provider, model) = (text("agent_id")?, text("provider")?, text("model")?);
        let session = [agent_id.as_str(), &provider, &text("session_id")?].join("\0");
        let turn = [session.as_str(), &text("turn_id")?].join("\0");
        if matches!(entry, Entry::Record(_)) {
            self.cells.entry((date.to_string(), provider.clone())).or_default().add(entry, "", "");
        }
        let model = self.models.entry((provider, model)).or_default();
        for bucket in [&mut self.totals, day, model, self.agents.entry(agent_id).or_default()] {
            bucket.add(entry, &session, &turn);
        }
        Ok(())
    }

    fn add_skill(&mut self, row: &Row<'_>, date: &str) -> Outcome<()> {
        let count: Option<f64> = row.get("tokens")?;
        let cost = row_cost(row, count.map(|count| Tokens([Some(count), Some(0.0), Some(0.0), Some(0.0)])))?;
        if self.days.contains_key(date) {
            let skill = self.skills.entry(row.get("skill")?).or_default();
            skill.loads += 1;
            skill.tokens += count.unwrap_or(0.0);
            if let Some(cost) = cost.filter(|_| count.is_some()) {
                add(&mut skill.cost, cost);
            }
            skill.agents.insert(row.get("agent_id")?);
        }
        Ok(())
    }

    fn into_fields(mut self) -> Vec<(&'static str, Value)> {
        let processed = self.totals.processed;
        self.models.sort_by(|_, left, _, right| most_first(left.processed, right.processed));
        self.agents.sort_by(|left_id, left, right_id, right| {
            most_first(left.processed, right.processed).then_with(|| left_id.cmp(right_id))
        });
        self.skills.sort_by(|left_name, left, right_name, right| {
            most_first(left.tokens, right.tokens)
                .then_with(|| right.loads.cmp(&left.loads))
                .then_with(|| left_name.cmp(right_name))
        });
        let skill_tokens: f64 = self.skills.values().map(|skill| skill.tokens).sum();
        let of_total = |bucket: &Bucket| ("share", json!(share(bucket.processed, processed)));
        let daily = self.days.iter().map(|(date, bucket)| bucket.with([("date", json!(date))]));
        let models = self.models.iter().map(|((provider, model), bucket)| {
            bucket.with([("provider", json!(provider)), ("model", json!(model)), of_total(bucket)])
        });
        let agents = self.agents.iter().map(|(id, bucket)| bucket.with([("agentId", json!(id)), of_total(bucket)]));
        let cells = self.cells.iter().map(|((date, provider), bucket)| {
            json!({
                "date": date,
                "provider": provider,
                "processedTokens": bucket.processed,
                "cachedInput": bucket.tokens.0[1],
                "estimatedCostUsd": bucket.cost,
            })
        });
        let skills = self.skills.iter().map(|(name, skill)| {
            json!({
                "skill": name,
                "loads": skill.loads,
                "tokens": skill.tokens,
                "estimatedCostUsd": skill.cost,
                "agents": skill.agents.len(),
                "share": share(skill.tokens, skill_tokens),
            })
        });
        vec![
            ("updatedAt", json!(self.updated_at)),
            ("totals", Value::Object(self.totals.fields())),
            ("daily", daily.collect()),
            ("models", models.collect()),
            ("agents", agents.collect()),
            ("providerDaily", cells.collect()),
            ("skills", skills.collect()),
        ]
    }
}

pub fn collection_started_at(db: &Connection) -> Outcome<String> {
    db.prepare_cached(&query("usageReport.usageCollectionStartedAt", &[]))?
        .query_row([], |row| row.get("applied_at"))
        .optional()?
        .ok_or_else(|| Failure::message("Analytics schema is unavailable."))
}

fn each_row(
    db: &Connection,
    table: &str,
    agent_id: Option<&str>,
    [start, end]: [&str; 2],
    mut work: impl FnMut(&Row<'_>, String) -> Outcome<()>,
) -> Outcome<()> {
    let name = if agent_id.is_some() { "readUsageReportRows" } else { "readUsageReportRowsWHERE" };
    let mut statement = db.prepare(&query(&format!("usageReport.{name}"), &[table]))?;
    let mut rows = statement.query(params_from_iter(agent_id.into_iter().chain([start, end])))?;
    while let Some(row) = rows.next()? {
        work(row, row.get("occurred_at")?)?;
    }
    Ok(())
}

pub fn report(db: &Connection, args: &Args) -> Outcome {
    let input = args.value(0).as_object().ok_or_else(unavailable)?;
    let day = |name: &str| {
        let day = input.get(name).and_then(Value::as_str).unwrap_or_default();
        millis_from_iso(&format!("{day}T00:00:00.000Z")).ok_or_else(unavailable)
    };
    let (first, last) = (day("startDate")?, day("endDate")?);
    let (start, end) = (iso_from_millis(first - DAY), iso_from_millis(last + 2 * DAY));
    let range = [start.as_str(), end.as_str()];
    let agent_id = input.get("agentId").and_then(Value::as_str);
    let none = Map::new();
    let mut dates = Dates { db, known: args.value(1).as_object().unwrap_or(&none), missing: BTreeSet::new() };
    let mut report = Report::new(first, last);
    each_row(db, "agent_usage_records", agent_id, range, |row, occurred_at| {
        let Some(date) = dates.of(&occurred_at)? else { return Ok(()) };
        let tokens = row_tokens(row)?;
        let entry = Entry::Record(Usage { tokens, cost: row_cost(row, Some(tokens))? });
        report.add(row, &date, row.get("recorded_at")?, &entry)
    })?;
    each_row(db, "agent_usage_activity", agent_id, range, |row, occurred_at| {
        let entry = match row.get::<_, String>("kind")?.as_str() {
            "turn" => Entry::Turn,
            "user" => Entry::UserMessage,
            _ => Entry::AssistantMessage,
        };
        let Some(date) = dates.of(&occurred_at)? else { return Ok(()) };
        report.add(row, &date, occurred_at, &entry)
    })?;
    each_row(db, "agent_usage_skill_loads", agent_id, range, |row, occurred_at| {
        let Some(date) = dates.of(&occurred_at)? else { return Ok(()) };
        report.add_skill(row, &date)
    })?;
    if !dates.missing.is_empty() {
        return Ok(json!({ "slots": dates.missing }));
    }
    let mut fields = input.clone();
    fields.insert("collectionStartedAt".to_string(), Value::String(collection_started_at(db)?));
    fields.extend(report.into_fields().into_iter().map(|(name, value)| (name.to_string(), value)));
    Ok(json!({ "report": fields }))
}
