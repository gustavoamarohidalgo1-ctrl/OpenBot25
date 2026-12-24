use crate::args::{Args, reply};
use crate::catalog::{mutation, query};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::js_json;
use crate::orchestration::{Event, dispatch, supersede_aggregate_events};
use crate::reading::pricing::{TOKEN_NAMES, Tokens, Use, estimated, tokens};
use crate::reading::usage_report;
use indexmap::IndexMap;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

const KEY_ONLY_PROVIDERS: [&str; 3] = ["inception", "deepseek", "openrouter"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    agent_id: String,
    session_id: String,
    turn_id: String,
    provider: String,
    model: String,
    counter_id: String,
    tokens: Value,
    baseline: bool,
    reported_cost: Option<f64>,
    occurred_at: Option<String>,
    last_request_input_tokens: Option<f64>,
    request_tokens: Option<Vec<Counted>>,
    previous_tokens: Option<Counted>,
    #[serde(default)]
    cost_counter_id: String,
    #[serde(default)]
    zero_cost_unpriced: Option<bool>,
}

struct Counted(Tokens);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SkillLoad {
    agent_id: String,
    session_id: String,
    turn_id: String,
    item_id: String,
    provider: String,
    model: String,
    skill: String,
    tokens: Option<f64>,
    occurred_at: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SentMessage {
    id: String,
    author: String,
    status: String,
    item_type: Option<String>,
    turn_id: Option<String>,
    created_at: String,
}

struct Count {
    checkpoint: Tokens,
    delta: Tokens,
    cost: Option<f64>,
    reported_delta: Option<f64>,
    probes_session: bool,
    is_recorded: bool,
}

impl<'de> Deserialize<'de> for Counted {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Counted, D::Error> {
        let value = Value::deserialize(input)?;
        tokens(&value).map(Counted).map_err(|_| serde::de::Error::custom("Invalid usage tokens."))
    }
}

fn token_fields(Tokens(counts): Tokens) -> Map<String, Value> {
    TOKEN_NAMES.iter().zip(counts).map(|(name, count)| (name.to_string(), json!(count))).collect()
}

fn count(sample: &Sample, current: Tokens, stored: Option<Tokens>, previous_cost: Option<f64>) -> Count {
    let before = stored.or(sample.previous_tokens.as_ref().map(|previous| previous.0).filter(|_| !sample.baseline));
    let (mut checkpoint, mut delta) = (current, current);
    if let Some(Tokens(before)) = before {
        for (index, prior) in before.into_iter().enumerate() {
            let now = current.0[index];
            delta.0[index] = now.zip(prior).map(|(now, prior)| (now - prior).max(0.0));
            checkpoint.0[index] = match (now, prior) {
                (Some(now), Some(prior)) => Some(now.max(prior)),
                (now, prior) => now.or(prior),
            };
        }
    }
    let is_separate = !sample.cost_counter_id.is_empty();
    let has_start = is_separate || before.is_none() || previous_cost.is_some();
    Count {
        checkpoint,
        delta,
        cost: sample.reported_cost.map(|cost| cost.max(previous_cost.unwrap_or(0.0))).or(previous_cost),
        reported_delta: sample
            .reported_cost
            .filter(|_| has_start)
            .map(|cost| (cost - previous_cost.unwrap_or(0.0)).max(0.0))
            .filter(|cost| sample.zero_cost_unpriced != Some(true) || *cost != 0.0),
        probes_session: is_separate && sample.reported_cost.is_some() && previous_cost.is_none(),
        is_recorded: (before.is_some() || !sample.baseline) && sample.turn_id != "baseline",
    }
}

fn cost_basis(provider: &str) -> &'static str {
    match provider {
        "opencode" => "OpenCode session cost report; API-equivalent rates, not subscription charges",
        "grok" => "Grok CLI prompt cost report",
        "acp" => "Custom agent session cost report",
        _ if provider == "pi" || KEY_ONLY_PROVIDERS.contains(&provider) => {
            "Pi session cost report; rates of Pi's model list, not subscription charges"
        }
        _ => {
            "Claude SDK list-price estimate; https://platform.claude.com/docs/en/about-claude/pricing; verified 2026-09-07"
        }
    }
}

fn checkpoint(db: &Connection, agent_id: &str, counter_id: &str) -> Outcome<Option<Value>> {
    let sql = query("agentUsage.recordAgentUsageCheckpoints", &[]);
    let text: Option<String> =
        db.prepare_cached(&sql)?.query_row([agent_id, counter_id], |row| row.get("tokens_json")).optional()?;
    Ok(text.map(|text| serde_json::from_str(&text)).transpose()?)
}

fn save_checkpoint(db: &Connection, agent_id: &str, counter_id: &str, fields: Map<String, Value>) -> Outcome<()> {
    let sql = mutation("agentUsage.upsertAgentUsageCheckpoints", &[]);
    db.prepare_cached(&sql)?.execute(params![agent_id, counter_id, js_json::text(&fields)?])?;
    Ok(())
}

fn exists(db: &Connection, name: &str, agent_id: &str, id: &str) -> Outcome<bool> {
    Ok(db.prepare_cached(&query(name, &[]))?.exists([agent_id, id])?)
}

fn turn_activity(session_id: &str, turn_id: &str) -> String {
    format!("turn:{session_id}:{turn_id}")
}

fn write_record(db: &Connection, sample: &Sample, current: Tokens, digest: &str) -> Outcome<()> {
    let agent_id = &sample.agent_id;
    let previous = checkpoint(db, agent_id, &sample.counter_id)?;
    let has_cost_counter = !sample.cost_counter_id.is_empty();
    let cost_checkpoint = if has_cost_counter { checkpoint(db, agent_id, &sample.cost_counter_id)? } else { previous.clone() };
    let previous_cost = cost_checkpoint.and_then(|fields| fields.get("reportedCost")?.as_f64());
    let stored = previous.as_ref().map(tokens).transpose()?;
    let count = count(sample, current, stored, previous_cost);
    let mut fields = token_fields(count.checkpoint);
    if !has_cost_counter {
        fields.insert("reportedCost".to_string(), json!(count.cost));
    }
    save_checkpoint(db, agent_id, &sample.counter_id, fields)?;
    let has_unknown_start =
        count.probes_session && exists(db, "agentUsage.recordAgentUsageRecords", agent_id, &sample.session_id)?;
    if has_cost_counter && sample.reported_cost.is_some() {
        let fields = Map::from_iter([("reportedCost".to_string(), json!(count.cost))]);
        save_checkpoint(db, agent_id, &sample.cost_counter_id, fields)?;
    }
    if !count.is_recorded {
        return Ok(());
    }
    let occurred_at = match &sample.occurred_at {
        Some(at) => at.clone(),
        None => db
            .prepare_cached(&query("agentUsage.recordAgentUsageActivity", &[]))?
            .query_row([agent_id, &turn_activity(&sample.session_id, &sample.turn_id)], |row| row.get("occurred_at"))
            .optional()?
            .unwrap_or_else(clock::now_iso),
    };
    let estimate = match count.reported_delta.filter(|_| !has_unknown_start) {
        Some(cost) => Some((cost, cost_basis(&sample.provider).to_string())),
        None => estimated(&Use {
            provider: &sample.provider,
            model: &sample.model,
            tokens: count.delta,
            last_request_input: sample.last_request_input_tokens,
            requests: sample.request_tokens.as_ref().map(|requests| requests.iter().map(|request| request.0).collect()),
            occurred_at: &occurred_at,
        })?,
    };
    let (cost, basis) = estimate.unzip();
    db.prepare_cached(&mutation("agentUsage.insertAgentUsageRecords", &[]))?.execute(params![
        agent_id,
        digest,
        sample.session_id,
        sample.turn_id,
        sample.provider,
        sample.model,
        occurred_at,
        js_json::text(&token_fields(count.delta))?,
        cost,
        basis,
        clock::now_iso(),
    ])?;
    Ok(())
}

fn record(db: &Connection, sample: &Sample) -> Outcome<()> {
    let (agent_id, current) = (&sample.agent_id, tokens(&sample.tokens)?);
    let identity = json!([sample.counter_id, sample.turn_id, token_fields(current), sample.reported_cost]);
    let digest: String =
        Sha256::digest(js_json::text(&identity)?.as_str()).iter().map(|byte| format!("{byte:02x}")).collect();
    let events = [Event {
        aggregate_type: "agent-usage",
        aggregate_id: agent_id,
        event_type: "usage.recorded".to_string(),
        occurred_at: None,
        payload: json!({ "digest": digest }),
    }];
    dispatch(db, &format!("analytics:{agent_id}:{digest}"), &events, |db, sequences| {
        supersede_aggregate_events(db, "agent-usage", agent_id, sequences[0])?;
        if exists(db, "agentUsage.record", agent_id, &digest)? {
            return Ok(());
        }
        write_record(db, sample, current, &digest)
    })
}

fn record_skill_load(db: &Connection, load: &SkillLoad) -> Outcome<()> {
    let cost = match load.tokens {
        None => None,
        Some(count) => estimated(&Use {
            provider: &load.provider,
            model: &load.model,
            tokens: Tokens([Some(count), Some(0.0), Some(0.0), Some(0.0)]),
            last_request_input: None,
            requests: None,
            occurred_at: &load.occurred_at,
        })?,
    };
    db.prepare_cached(&mutation("agentUsage.insertAgentUsageSkillLoads", &[]))?.execute(params![
        load.agent_id,
        json!([load.session_id, load.item_id, load.skill]).to_string(),
        load.session_id,
        load.turn_id,
        load.provider,
        load.model,
        load.skill,
        load.tokens,
        cost.map(|(cost, _)| cost),
        load.occurred_at,
    ])?;
    Ok(())
}

fn record_message(db: &Connection, args: &Args) -> Outcome<()> {
    let message: SentMessage = args.parse(1)?;
    let is_shown = match message.author.as_str() {
        "user" => true,
        "assistant" => {
            message.status == "completed"
                && matches!(message.item_type.as_deref(), None | Some("" | "agentMessage" | "final_answer"))
        }
        _ => false,
    };
    if is_shown {
        let sql = mutation("agentUsage.insertAgentUsageActivityForRecordUsageMessage", &[]);
        db.prepare_cached(&sql)?.execute(params![
            args.text(0)?,
            format!("message:{}", message.id),
            message.turn_id.unwrap_or_default(),
            args.text(2)?,
            args.text(3)?,
            message.author,
            message.created_at,
            message.created_at,
        ])?;
    }
    Ok(())
}

pub fn row_tokens(row: &Row<'_>) -> Outcome<Tokens> {
    tokens(&serde_json::from_str(&row.get::<_, String>("tokens_json")?)?)
}

pub fn row_cost(row: &Row<'_>, tokens: Option<Tokens>) -> Outcome<Option<f64>> {
    if let Some(cost) = row.get("estimated_cost_usd")? {
        return Ok(Some(cost));
    }
    let Some(tokens) = tokens else { return Ok(None) };
    let (provider, model, occurred_at): (String, String, String) =
        (row.get("provider")?, row.get("model")?, row.get("occurred_at")?);
    let usage = Use {
        provider: &provider,
        model: &model,
        tokens,
        last_request_input: None,
        requests: None,
        occurred_at: &occurred_at,
    };
    Ok(estimated(&usage)?.map(|(cost, _)| cost))
}

fn turn_models(db: &Connection, args: &Args) -> Outcome {
    let mut statement = db.prepare_cached(&query("agentUsage.readTurn", &[]))?;
    let mut rows = statement.query([args.text(0)?, args.text(2)?, args.text(1)?])?;
    let mut models: IndexMap<(String, String), Tokens> = IndexMap::new();
    while let Some(row) = rows.next()? {
        let model = models.entry((row.get("provider")?, row.get("model")?)).or_insert(Tokens([Some(0.0); 4]));
        for (sum, count) in model.0.iter_mut().zip(row_tokens(row)?.0) {
            *sum = sum.zip(count).map(|(sum, count)| sum + count);
        }
    }
    Ok(models
        .into_iter()
        .map(|((provider, model), tokens)| json!({ "provider": provider, "model": model, "tokens": token_fields(tokens) }))
        .collect())
}

fn turn_totals(db: &Connection, args: &Args) -> Outcome {
    let mut statement = db.prepare_cached(&query("agentUsage.readTurnTotals", &[]))?;
    let mut rows = statement.query([args.text(0)?, args.text(2)?, args.text(1)?])?;
    let mut totals: Option<(f64, f64, Option<f64>)> = None;
    while let Some(row) = rows.next()? {
        let (sum, cached, cost) = totals.unwrap_or((0.0, 0.0, Some(0.0)));
        let tokens = row_tokens(row)?;
        let row_cost = row_cost(row, Some(tokens))?;
        totals = Some((
            tokens.0.iter().flatten().fold(sum, |sum, count| sum + count),
            cached + tokens.0[1].unwrap_or(0.0),
            cost.zip(row_cost).map(|(cost, part)| cost + part),
        ));
    }
    reply(totals.map(|(tokens, cached, cost)| json!({ "tokens": tokens, "cachedInput": cached, "costUsd": cost })))
}

fn change_turn(db: &Connection, name: &str, args: &Args) -> Outcome<()> {
    let (agent_id, session_id, turn_id) = (args.text(0)?, args.text(1)?, args.text(2)?);
    let activity_id = turn_activity(session_id, turn_id);
    if name == "reroute" {
        let sql = mutation("agentUsage.updateAgentUsageActivity", &[]);
        db.prepare_cached(&sql)?.execute([args.text(3)?, agent_id, &activity_id])?;
        return Ok(());
    }
    let sql = mutation("agentUsage.insertAgentUsageActivity", &[]);
    let (provider, model, now) = (args.text(3)?, args.text(4)?, clock::now_iso());
    db.prepare_cached(&sql)?.execute([agent_id, &activity_id, session_id, turn_id, provider, model, &now])?;
    Ok(())
}

fn turn_model(db: &Connection, args: &Args) -> Outcome {
    let activity_id = turn_activity(args.text(1)?, args.text(2)?);
    let sql = query("agentUsage.turnModel", &[]);
    let model: Option<String> =
        db.prepare_cached(&sql)?.query_row([args.text(0)?, &activity_id], |row| row.get("model")).optional()?;
    reply(model)
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "collectionStartedAt" => reply(usage_report::collection_started_at(db)?),
        "record" => reply(record(db, &args.parse(0)?)?),
        "recordSkillLoad" => reply(record_skill_load(db, &args.parse(0)?)?),
        "recordMessage" => reply(record_message(db, args)?),
        "startTurn" | "reroute" => reply(change_turn(db, name, args)?),
        "turnModel" => turn_model(db, args),
        "readTurn" => turn_models(db, args),
        "readTurnTotals" => turn_totals(db, args),
        "report" => usage_report::report(db, args),
        _ => Err(Failure::unknown(name)),
    }
}
