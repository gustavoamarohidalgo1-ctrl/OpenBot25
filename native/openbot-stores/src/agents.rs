use crate::agent_files::{self, Folders};
use crate::agent_profiles::{self as profiles, Agent, text};
use crate::args::{Args, reply};
use crate::failure::{Failure, Outcome};
use crate::orchestration::{Event, command_value, dispatch};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

fn command(operation_id: &str) -> String {
    format!("agent-duplication:{operation_id}")
}

fn committed(db: &Connection, operation_id: &str) -> Outcome<Option<Value>> {
    if !profiles::is_uuid(operation_id) {
        return Err(Failure::message("Invalid agent duplication operation id."));
    }
    command_value(db, &command(operation_id))
}

fn commit(db: &Connection, args: &Args) -> Outcome {
    let folders: Folders = args.parse(0)?;
    let (agent, layout, operation_id, source) = (args.value(1), args.value(2), args.text(3)?, args.text(4)?);
    let id = agent.get("id").and_then(Value::as_str).unwrap_or("");
    let marker = folders.marker(id, &args.texts(5)?);
    if !marker.is_some_and(|marker| marker.operation_id == operation_id && marker.source_agent_id == source) {
        return Err(Failure::message("This agent duplication marker is invalid."));
    }
    let events = [Event {
        aggregate_type: "agent-duplications",
        aggregate_id: id,
        event_type: "agent-duplication.committed".to_string(),
        occurred_at: None,
        payload: json!({ "sourceAgentId": source, "duplicateAgentId": id }),
    }];
    let stored: Value = dispatch(db, &command(operation_id), &events, |_, _| {
        Ok(json!({ "sourceAgentId": source, "result": { "agent": agent, "layout": layout } }))
    })?;
    let _ = std::fs::remove_file(folders.duplication(id));
    profiles::receipt(&stored, source)
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "isDuplicationCommitted" => reply(committed(db, args.text(0)?)?.is_some()),
        "committedDuplication" => match committed(db, args.text(0)?)? {
            Some(stored) => profiles::receipt(&stored, args.text(1)?),
            None => Ok(Value::Null),
        },
        "commitDuplication" => commit(db, args),
        _ => Err(Failure::unknown(name)),
    }
}

fn duplicate(source: &Agent, names: &[&str], agents: &str, avatars: &Path) -> Outcome {
    let avatar = profiles::avatar(source, avatars)?;
    let mut agent = profiles::duplicate(source, names, agents, avatar.as_ref())?;
    let workspace = PathBuf::from(text(source, "workspacePath"));
    agent_files::moved_folders(&mut agent, &workspace);
    let files = json!({
        "id": agent["id"],
        "source": workspace,
        "target": agent["workspacePath"],
        "avatar": avatar.map(|avatar| avatar.path),
    });
    Ok(json!({ "agent": agent, "files": files }))
}

pub fn run_files(name: &str, args: &Args) -> Outcome {
    match name {
        "create" => reply(profiles::create(&args.parse(0)?, args.text(1)?)?),
        "localAgent" => {
            let (name, title) = (args.optional_text(1)?, args.optional_text(2)?);
            reply(profiles::local_agent(args.text(0)?, name, title, args.text(3)?)?)
        }
        "update" => profiles::update(&args.parse(0)?, &args.parse(1)?, args.optional_text(2)?),
        "reviewed" => reply(profiles::reviewed(&args.parse(0)?, &args.parse(1)?)),
        "withOverrides" => {
            let overrides = args.value(2);
            reply(profiles::with_overrides(args.parse(0)?, args.text(1)?, overrides, args.optional_text(3)?)?)
        }
        "duplicate" => duplicate(&args.parse(0)?, &args.texts(1)?, args.text(2)?, Path::new(args.text(3)?)),
        "duplicateName" => reply(profiles::duplicate_name(args.text(0)?, &args.texts(1)?)?),
        "avatar" => reply(profiles::avatar(&args.parse(0)?, Path::new(args.text(1)?))?),
        "newAvatar" => profiles::new_avatar(args.text(0)?, Path::new(args.text(1)?), args.text(2)?),
        "readStored" => profiles::read_stored(args.list(0)?, &args.parse::<Vec<_>>(1)?),
        "readRoster" => profiles::read_roster(args.list(0)?, &args.parse::<Vec<_>>(1)?, &args.texts(2)?),
        "readLegacy" => profiles::read_legacy(args.value(0), &args.parse::<Vec<_>>(1)?),
        "adoptThreads" => profiles::adopt_threads(args.parse(0)?, args.parse(1)?),
        _ => agent_files::run(name, args),
    }
}
