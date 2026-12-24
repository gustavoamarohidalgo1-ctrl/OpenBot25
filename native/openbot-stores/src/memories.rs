use crate::args::{Args, given, reply};
use crate::catalog::{mutation, query};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::js_text::{js_trim, utf16_len};
use crate::limits;
use crate::memory_search;
use crate::orchestration::{Event, dispatch, transaction};
use rusqlite::{Connection, OptionalExtension, Params, Row, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

const SITE_MEMORIES: i64 = 5;
const PAGE_SIZE: usize = 25;
const SEARCH_RESULTS: i64 = 5;
const SELECTION_REASON: &str = "memorySelection";

struct Tables {
    table: &'static str,
    owner_column: &'static str,
    owner_key: &'static str,
    aggregate_type: &'static str,
    limit: i64,
    limit_message: &'static str,
    has_site: bool,
    has_selections: bool,
    names_owner: bool,
}

static AGENT: Tables = Tables {
    table: "projection_agent_memories",
    owner_column: "agent_id",
    owner_key: "agentId",
    aggregate_type: "agent-memory",
    limit: limits::AGENT_MEMORIES,
    limit_message: "error.backend.agentMemoryLimit",
    has_site: true,
    has_selections: true,
    names_owner: true,
};

static CHANNEL: Tables = Tables {
    table: "projection_channel_memories",
    owner_column: "channel_id",
    owner_key: "channelId",
    aggregate_type: "channel-memory",
    limit: limits::CHANNEL_MEMORIES,
    limit_message: "error.backend.channelMemoryLimit",
    has_site: false,
    has_selections: false,
    names_owner: true,
};

static MESSAGING: Tables = Tables {
    table: "projection_messaging_memories",
    owner_column: "connection_id",
    owner_key: "connectionId",
    aggregate_type: "messaging-memory",
    limit: limits::MESSAGING_MEMORIES,
    limit_message: "error.messaging.memoryLimit",
    has_site: false,
    has_selections: false,
    names_owner: false,
};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Origin {
    Automatic,
    Manual,
}

impl Origin {
    fn parse(text: &str) -> Outcome<Origin> {
        match text {
            "automatic" => Ok(Origin::Automatic),
            "manual" => Ok(Origin::Manual),
            _ => Err(Failure::message("Invalid memory origin.")),
        }
    }

    fn text(self) -> &'static str {
        match self {
            Origin::Automatic => "automatic",
            Origin::Manual => "manual",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Memory {
    id: String,
    text: String,
    origin: Origin,
    source_turn_id: Option<String>,
    created_at: String,
    updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    site: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Inclusion {
    Essential,
    Searchable,
}

impl Inclusion {
    fn parse(text: &str) -> Outcome<Inclusion> {
        match text {
            "essential" => Ok(Inclusion::Essential),
            "searchable" => Ok(Inclusion::Searchable),
            _ => Err(Failure::message("Invalid memory inclusion.")),
        }
    }

    fn text(self) -> &'static str {
        match self {
            Inclusion::Essential => "essential",
            Inclusion::Searchable => "searchable",
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    memory_id: String,
    inclusion: Inclusion,
    user_controlled: bool,
    revision: i64,
}

#[derive(Default)]
struct Save {
    memory_id: Option<String>,
    text: String,
    origin: Option<Origin>,
    source_turn_id: Option<String>,
    command_id: Option<String>,
    limit: Option<i64>,
    site: Option<Option<String>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AutomaticSave {
    memory_id: Option<String>,
    text: String,
    source_turn_id: Option<String>,
    command_id: Option<String>,
    #[serde(default, deserialize_with = "given")]
    expected_updated_at: Option<Option<String>>,
    #[serde(default, deserialize_with = "given")]
    expected_selection_revision: Option<Option<f64>>,
    #[serde(default, deserialize_with = "given")]
    site: Option<Option<String>>,
    limit: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RequestedInclusion {
    Automatic,
    Essential,
    Searchable,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SelectionChange {
    memory_id: String,
    inclusion: RequestedInclusion,
    expected_revision: f64,
}

fn selection_failure(key: &str) -> Failure {
    Failure::text(key).because(SELECTION_REASON)
}

fn conflict() -> Failure {
    selection_failure("error.backend.memorySelectionConflict")
}

fn over_budget() -> Failure {
    selection_failure("error.backend.memoryEssentialBudget")
}

fn is_space(character: char) -> bool {
    character.is_whitespace() || character == '\u{feff}'
}

fn normalized(text: &str) -> String {
    text.split(is_space).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ").to_lowercase()
}

fn valid_text(text: &str) -> Outcome<&str> {
    let text = text.trim_matches(is_space);
    if text.is_empty() {
        return Err(Failure::text("error.backend.memoryTextRequired"));
    }
    if utf16_len(text) > limits::MEMORY_TEXT {
        return Err(Failure::text("error.backend.memoryTextTooLong"));
    }
    Ok(text)
}

fn context_bytes<'a>(memories: impl IntoIterator<Item = &'a Memory>) -> Outcome<usize> {
    let entries: Vec<Value> = memories
        .into_iter()
        .map(|memory| {
            let mut entry = json!({ "id": memory.id, "text": memory.text, "origin": memory.origin });
            if let Some(site) = &memory.site {
                entry["site"] = json!(site);
            }
            entry
        })
        .collect();
    let body = serde_json::to_string(&entries)?;
    Ok(format!("<agent_memories count=\"{}\">\n{body}\n</agent_memories>", entries.len()).len())
}

struct Store<'a> {
    db: &'a Connection,
    tables: &'static Tables,
}

impl Store<'_> {
    fn columns(&self) -> &'static str {
        if self.tables.has_site {
            "memory_id, text, origin, source_turn_id, created_at, updated_at, site"
        } else {
            "memory_id, text, origin, source_turn_id, created_at, updated_at"
        }
    }

    fn select(&self, name: &str) -> String {
        query(name, &[self.columns(), self.tables.table, self.tables.owner_column])
    }

    fn memory(&self, row: &Row<'_>) -> rusqlite::Result<(Memory, String)> {
        let site: Option<String> = if self.tables.has_site { row.get("site")? } else { None };
        let memory = Memory {
            id: row.get("memory_id")?,
            text: row.get("text")?,
            origin: Origin::Manual,
            source_turn_id: row.get("source_turn_id")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            site: site.filter(|site| !site.is_empty()),
        };
        Ok((memory, row.get("origin")?))
    }

    fn read(&self, name: &str, params: impl Params) -> Outcome<Vec<Memory>> {
        let mut statement = self.db.prepare_cached(&self.select(name))?;
        let rows: Vec<(Memory, String)> =
            statement.query_map(params, |row| self.memory(row))?.collect::<rusqlite::Result<_>>()?;
        rows.into_iter().map(|(memory, origin)| Ok(Memory { origin: Origin::parse(&origin)?, ..memory })).collect()
    }

    fn list(&self, owner: &str) -> Outcome<Vec<Memory>> {
        self.read("memoryStore.list", [owner])
    }

    fn get(&self, owner: &str, id: &str) -> Outcome<Option<Memory>> {
        Ok(self.read("memoryStore.get", [owner, id])?.pop())
    }

    fn find_normalized(&self, owner: &str, text: &str) -> Outcome<Option<Memory>> {
        Ok(self.read("memoryStore.findByNormalizedText", [owner, text])?.into_iter().next())
    }

    fn count(&self, owner: &str) -> Outcome<i64> {
        let sql = query("memoryStore.count", &[self.tables.table, self.tables.owner_column]);
        Ok(self.db.prepare_cached(&sql)?.query_row([owner], |row| row.get("count"))?)
    }

    fn selections(&self, owner: &str) -> Outcome<Vec<Selection>> {
        let mut statement = self.db.prepare_cached(&query("agentMemoryStore.listSelections", &[]))?;
        let rows: Vec<(String, String, i64, i64)> = statement
            .query_map([owner], |row| {
                Ok((row.get("memory_id")?, row.get("inclusion")?, row.get("user_controlled")?, row.get("revision")?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows.into_iter()
            .map(|(memory_id, inclusion, user_controlled, revision)| {
                let inclusion = Inclusion::parse(&inclusion)?;
                Ok(Selection { memory_id, inclusion, user_controlled: user_controlled == 1, revision })
            })
            .collect()
    }

    fn selection(&self, owner: &str, memory_id: &str) -> Outcome<Option<Selection>> {
        Ok(self.selections(owner)?.into_iter().find(|selection| selection.memory_id == memory_id))
    }

    fn essential_ids(&self, owner: &str) -> Outcome<HashSet<String>> {
        let essential = self.selections(owner)?.into_iter().filter(|entry| entry.inclusion == Inclusion::Essential);
        Ok(essential.map(|entry| entry.memory_id).collect())
    }

    fn used_bytes(&self, owner: &str) -> Outcome<usize> {
        let essential = self.essential_ids(owner)?;
        context_bytes(self.list(owner)?.iter().filter(|memory| essential.contains(&memory.id)))
    }

    fn check_budget(&self, owner: &str) -> Outcome<()> {
        if self.used_bytes(owner)? > limits::MEMORY_CONTEXT_BYTES { Err(over_budget()) } else { Ok(()) }
    }

    fn selection_state(&self, owner: &str) -> Outcome {
        Ok(json!({
            "selections": self.selections(owner)?,
            "usedBytes": self.used_bytes(owner)?,
            "budgetBytes": limits::MEMORY_CONTEXT_BYTES,
        }))
    }

    fn change_selection(&self, name: &str, id: &str, inclusion: Inclusion, user_controlled: bool) -> Outcome<()> {
        let values = params![inclusion.text(), user_controlled, id];
        self.db.prepare_cached(&mutation(name, &[]))?.execute(values)?;
        Ok(())
    }

    fn owned(&self, owner: &str, memory: Memory) -> Outcome {
        let mut value = serde_json::to_value(memory)?;
        if self.tables.names_owner {
            value[self.tables.owner_key] = json!(owner);
        }
        Ok(value)
    }

    fn owned_list(&self, owner: &str, memories: Vec<Memory>) -> Outcome {
        memories.into_iter().map(|memory| self.owned(owner, memory)).collect::<Outcome<Vec<_>>>().map(Value::from)
    }

    fn event<'a>(&self, id: &'a str, change: &str, payload: Value) -> Event<'a> {
        Event {
            aggregate_type: self.tables.aggregate_type,
            aggregate_id: id,
            event_type: format!("{}.{change}", self.tables.aggregate_type),
            occurred_at: None,
            payload,
        }
    }

    fn deletion<'a>(&self, owner: &str, id: &'a str) -> Event<'a> {
        let mut payload = Map::new();
        payload.insert(self.tables.owner_key.to_string(), json!(owner));
        payload.insert("memoryId".to_string(), json!(id));
        self.event(id, "deleted", Value::Object(payload))
    }

    fn forget_history(&self, db: &Connection, id: &str, before: i64) -> Outcome<()> {
        for name in ["memoryStore.deleteOrchestrationCommandReceipts", "memoryStore.deleteOrchestrationEvents"] {
            db.prepare_cached(&mutation(name, &[]))?.execute(params![self.tables.aggregate_type, id, before])?;
        }
        Ok(())
    }

    fn delete(&self, owner: &str, id: &str) -> Outcome<()> {
        let command = format!("{}:delete:{}", self.tables.aggregate_type, clock::uuid());
        dispatch(self.db, &command, &[self.deletion(owner, id)], |db, sequences| {
            self.forget_history(db, id, sequences[0])?;
            let names = [self.tables.table, self.tables.owner_column];
            db.prepare_cached(&mutation("memoryStore.deleteByOwnerAndId", &names))?.execute([owner, id])?;
            Ok(true)
        })?;
        Ok(())
    }

    fn delete_expected(&self, owner: &str, id: &str, expected_updated_at: Option<Option<&str>>) -> Outcome<bool> {
        let Some(memory) = self.get(owner, id)? else {
            return Ok(false);
        };
        if expected_updated_at.is_some_and(|expected| expected != Some(&memory.updated_at)) {
            return Ok(false);
        }
        self.delete(owner, id)?;
        Ok(true)
    }

    fn clear(&self, owner: &str) -> Outcome<usize> {
        let memories = self.list(owner)?;
        if memories.is_empty() {
            return Ok(0);
        }
        let events: Vec<Event<'_>> = memories.iter().map(|memory| self.deletion(owner, &memory.id)).collect();
        let command = format!("{}:clear:{}", self.tables.aggregate_type, clock::uuid());
        dispatch(self.db, &command, &events, |db, sequences| {
            for (memory, sequence) in memories.iter().zip(sequences) {
                self.forget_history(db, &memory.id, *sequence)?;
            }
            let names = [self.tables.table, self.tables.owner_column];
            db.prepare_cached(&mutation("memoryStore.deleteByOwner", &names))?.execute([owner])?;
            Ok(memories.len())
        })
    }

    fn save(&self, owner: &str, input: Save) -> Outcome<Memory> {
        if self.tables.has_selections {
            transaction(self.db, |_| self.save_with_selection(owner, input))
        } else {
            self.save_entry(owner, input)
        }
    }

    fn save_with_selection(&self, owner: &str, input: Save) -> Outcome<Memory> {
        let Some(id) = input.memory_id.clone() else {
            return self.save_entry(owner, input);
        };
        let text = js_trim(&input.text);
        let duplicate = self.list(owner)?.into_iter().find(|memory| memory.id != id && memory.text == text);
        let Some(duplicate) = duplicate else {
            self.check_changed_text(owner, &id, text, input.origin)?;
            return self.save_entry(owner, input);
        };
        let merged = merged_selection(self.selection(owner, &id)?, self.selection(owner, &duplicate.id)?)?;
        let saved = self.save_entry(owner, input)?;
        self.change_selection(
            "agentMemoryStore.updateAgentMemorySelectionsForSave",
            &saved.id,
            merged.inclusion,
            merged.user_controlled,
        )?;
        self.check_budget(owner)?;
        Ok(saved)
    }

    fn check_changed_text(&self, owner: &str, id: &str, text: &str, origin: Option<Origin>) -> Outcome<()> {
        let essential = self.essential_ids(owner)?;
        if !essential.contains(id) {
            return Ok(());
        }
        let mut memories = self.list(owner)?;
        memories.retain(|memory| essential.contains(&memory.id));
        if let Some(memory) = memories.iter_mut().find(|memory| memory.id == id) {
            memory.text = text.to_string();
            memory.origin = origin.unwrap_or(Origin::Manual);
        }
        if context_bytes(&memories)? > limits::MEMORY_CONTEXT_BYTES { Err(over_budget()) } else { Ok(()) }
    }

    fn save_entry(&self, owner: &str, input: Save) -> Outcome<Memory> {
        let text = valid_text(&input.text)?;
        let key = normalized(text);
        let same = self.find_normalized(owner, &key)?;
        if let Some(same) = same.filter(|same| Some(&same.id) != input.memory_id.as_ref()) {
            return self.keep_same(owner, same, input);
        }
        let stored = match &input.memory_id {
            Some(id) => {
                Some(self.get(owner, id)?.ok_or_else(|| Failure::text("error.backend.memoryGone"))?)
            }
            None => None,
        };
        if stored.is_none()
            && let Some(limit) = input.limit
            && self.count(owner)? >= limit
        {
            return Err(Failure::text_with(self.tables.limit_message, json!({ "limit": limit })));
        }
        let memory = changed_memory(stored.as_ref(), text, &input, self.tables.has_site)?;
        self.store(owner, &key, &memory, stored.is_some(), input.command_id)?;
        Ok(memory)
    }

    fn keep_same(&self, owner: &str, same: Memory, input: Save) -> Outcome<Memory> {
        if let Some(id) = &input.memory_id {
            self.delete_expected(owner, id, None)?;
        }
        match input.site {
            Some(site) if self.tables.has_site && site != same.site => self.save(
                owner,
                Save {
                    memory_id: Some(same.id),
                    text: same.text,
                    origin: Some(same.origin),
                    source_turn_id: same.source_turn_id,
                    site: Some(site),
                    ..Save::default()
                },
            ),
            _ => Ok(same),
        }
    }

    fn store(
        &self,
        owner: &str,
        key: &str,
        memory: &Memory,
        exists: bool,
        command_id: Option<String>,
    ) -> Outcome<()> {
        let kind = self.tables.aggregate_type;
        let change = if exists { "updated" } else { "created" };
        let command = command_id.unwrap_or_else(|| format!("{kind}:{kind}.{change}:{}", clock::uuid()));
        let mut payload = serde_json::to_value(memory)?;
        payload[self.tables.owner_key] = json!(owner);
        let event = self.event(&memory.id, change, json!({ "memory": payload }));
        dispatch(self.db, &command, &[event], |db, sequences| {
            let names = [self.tables.table, self.tables.owner_column];
            let values: [&dyn rusqlite::ToSql; 9] = [
                &memory.id,
                &owner,
                &memory.text,
                &key,
                &memory.origin.text(),
                &memory.source_turn_id,
                &memory.created_at,
                &memory.updated_at,
                &sequences[0],
            ];
            if self.tables.has_site {
                let site: [&dyn rusqlite::ToSql; 1] = [&memory.site];
                db.prepare_cached(&mutation("memoryStore.upsertWithSite", &names))?
                    .execute(params_from_iter(values.into_iter().chain(site)))?;
            } else {
                db.prepare_cached(&mutation("memoryStore.upsert", &names))?.execute(params_from_iter(values))?;
            }
            Ok(memory.clone())
        })?;
        Ok(())
    }

    fn save_automatic(&self, owner: &str, input: AutomaticSave) -> Outcome<Option<Memory>> {
        let id = input.memory_id.filter(|id| !id.is_empty());
        if let (Some(id), Some(expected)) = (&id, input.expected_selection_revision) {
            let revision = self.selection(owner, id)?.map(|selection| selection.revision as f64);
            if revision != expected {
                return Ok(None);
            }
        }
        if let (Some(id), Some(expected)) = (&id, input.expected_updated_at)
            && self.get(owner, id)?.map(|memory| memory.updated_at) != Some(expected.unwrap_or_default())
        {
            return Ok(None);
        }
        let save = Save {
            memory_id: id,
            text: input.text,
            origin: Some(Origin::Automatic),
            source_turn_id: input.source_turn_id,
            command_id: input.command_id,
            limit: Some(input.limit.unwrap_or(self.tables.limit)),
            site: input.site,
        };
        self.save(owner, save).map(Some)
    }

    fn duplicate(&self, from: &str, to: &str) -> Outcome<Vec<Memory>> {
        transaction(self.db, |_| {
            let selections: HashMap<String, Selection> =
                self.selections(from)?.into_iter().map(|entry| (entry.memory_id.clone(), entry)).collect();
            let mut copies = Vec::new();
            let mut changes = Vec::new();
            for memory in self.list(from)? {
                let copy = self.save(
                    to,
                    Save {
                        text: memory.text,
                        origin: Some(memory.origin),
                        site: Some(memory.site),
                        ..Save::default()
                    },
                )?;
                if let Some(selection) = selections.get(&memory.id) {
                    changes.push((copy.id.clone(), selection));
                }
                copies.push(copy);
            }
            for (id, selection) in changes {
                let name = "agentMemoryStore.updateAgentMemorySelections";
                self.change_selection(name, &id, selection.inclusion, selection.user_controlled)?;
            }
            self.check_budget(to)?;
            Ok(copies)
        })
    }

    fn set_inclusions(&self, owner: &str, changes: &[SelectionChange], actor: &str) -> Outcome {
        transaction(self.db, |db| {
            let mut selections = self.selections(owner)?;
            let updates = planned_inclusions(&mut selections, changes, actor)?;
            let essential: HashSet<&str> = selections
                .iter()
                .filter(|entry| entry.inclusion == Inclusion::Essential)
                .map(|entry| entry.memory_id.as_str())
                .collect();
            let memories = self.list(owner)?;
            let used = context_bytes(memories.iter().filter(|memory| essential.contains(memory.id.as_str())))?;
            if used > limits::MEMORY_CONTEXT_BYTES {
                return Err(over_budget());
            }
            let sql = mutation("agentMemoryStore.updateAgentMemorySelectionsForSetInclusions", &[]);
            for index in updates {
                let Selection { memory_id, inclusion, user_controlled, revision } = &selections[index];
                db.prepare_cached(&sql)?.execute(params![inclusion.text(), user_controlled, revision, memory_id])?;
            }
            self.selection_state(owner)
        })
    }

    fn initialize_selection(&self, owner: &str) -> Outcome<()> {
        transaction(self.db, |db| {
            let sql = query("agentMemorySelection.initializeAgentMemorySelection", &[]);
            let rows: Vec<(Memory, String, Option<String>, Option<i64>)> = db
                .prepare_cached(&sql)?
                .query_map([owner], |row| {
                    let memory = Memory {
                        id: row.get("memory_id")?,
                        text: row.get("text")?,
                        origin: Origin::Manual,
                        source_turn_id: None,
                        created_at: String::new(),
                        updated_at: String::new(),
                        site: None,
                    };
                    Ok((memory, row.get("origin")?, row.get("inclusion")?, row.get("user_controlled")?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut chosen = Vec::new();
            let mut open = Vec::new();
            for (memory, origin, inclusion, user_controlled) in rows {
                let memory = Memory { origin: Origin::parse(&origin)?, ..memory };
                if user_controlled != Some(1) {
                    open.push(memory);
                } else if inclusion.as_deref() == Some("essential") {
                    chosen.push(memory);
                }
            }
            let sql = mutation("agentMemorySelection.upsertAgentMemorySelections", &[]);
            for memory in open {
                let id = memory.id.clone();
                chosen.push(memory);
                let fits = context_bytes(&chosen)? <= limits::MEMORY_CONTEXT_BYTES;
                if !fits {
                    chosen.pop();
                }
                let inclusion = if fits { Inclusion::Essential } else { Inclusion::Searchable };
                db.prepare_cached(&sql)?.execute([id.as_str(), inclusion.text()])?;
            }
            self.check_budget(owner)
        })
    }

    fn ids(&self, sql: &str, params: impl Params) -> Outcome<Vec<String>> {
        let mut statement = self.db.prepare(sql)?;
        Ok(statement.query_map(params, |row| row.get("memory_id"))?.collect::<rusqlite::Result<_>>()?)
    }

    fn for_sites(&self, owner: &str, sites: &[&str], limit: i64) -> Outcome<Vec<Memory>> {
        if sites.is_empty() {
            return Ok(Vec::new());
        }
        let sql = query("agentMemoryStore.listForSites", &[&crate::catalog::placeholders(sites.len())]);
        let texts = std::iter::once(&owner).chain(sites).map(|text| text as &dyn rusqlite::ToSql);
        let limit: [&dyn rusqlite::ToSql; 1] = [&limit];
        let ids = self.ids(&sql, params_from_iter(texts.chain(limit)))?;
        let found = ids.iter().map(|id| self.get(owner, id)).collect::<Outcome<Vec<_>>>()?;
        Ok(found.into_iter().flatten().collect())
    }

    fn retrieved(&self, owner: &str, id: &str) -> Outcome {
        let (Some(memory), Some(selection)) = (self.get(owner, id)?, self.selection(owner, id)?) else {
            return Err(selection_failure("error.backend.memoryGone"));
        };
        let mut value = self.owned(owner, memory)?;
        value["inclusion"] = json!(selection.inclusion);
        value["userControlled"] = json!(selection.user_controlled);
        value["revision"] = json!(selection.revision);
        Ok(value)
    }

    fn search(&self, owner: &str, text: &str, limit: i64) -> Outcome {
        let terms = memory_search::terms(text);
        if utf16_len(text) > 256 || terms.is_empty() || !(1..=10).contains(&limit) {
            return Err(selection_failure("error.backend.memorySearchQuery"));
        }
        let size = usize::try_from(limit).unwrap_or(0);
        let sql = query("agentMemoryStore.search", &[]);
        let mut ids = self.ids(&sql, params![memory_search::match_query(&terms), owner, limit + 1])?;
        if ids.len() <= size {
            let mut seen: HashSet<String> = ids.iter().cloned().collect();
            ids.extend(self.unspaced_matches(owner, &terms)?.into_iter().filter(|id| seen.insert(id.clone())));
        }
        let mut found = Vec::new();
        let mut has_more = ids.len() > size;
        for id in ids.iter().take(size) {
            found.push(self.retrieved(owner, id)?);
            if json!({ "memories": found, "hasMore": false }).to_string().len() > limits::MEMORY_CONTEXT_BYTES {
                found.pop();
                has_more = true;
                break;
            }
        }
        Ok(json!({ "memories": found, "hasMore": has_more }))
    }

    fn unspaced_matches(&self, owner: &str, terms: &[&str]) -> Outcome<Vec<String>> {
        let terms = memory_search::unspaced_terms(terms);
        let sql = query(
            "agentMemoryStore.searchProjectionAgentMemories",
            &[&vec!["text LIKE ?"; terms.len()].join(" OR ")],
        );
        let values = std::iter::once(owner.to_string()).chain(terms.iter().map(|term| format!("%{}%", term.text)));
        let mut statement = self.db.prepare(&sql)?;
        let rows: Vec<(String, String)> = statement
            .query_map(params_from_iter(values), |row| Ok((row.get("memory_id")?, row.get("text")?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows.into_iter().filter(|(_, text)| terms.iter().any(|term| term.is_in(text))).map(|(id, _)| id).collect())
    }

    fn page(&self, owner: &str, after: Option<&str>) -> Outcome {
        let ids = self.ids(&query("agentMemoryStore.listPage", &[]), params![owner, after, after])?;
        let mut found = Vec::new();
        let mut has_more = ids.len() > PAGE_SIZE;
        for id in ids.iter().take(PAGE_SIZE) {
            found.push(self.retrieved(owner, id)?);
            let page = json!({ "memories": found, "hasMore": true, "nextCursor": id });
            if page.to_string().len() > limits::MEMORY_CONTEXT_BYTES {
                found.pop();
                has_more = true;
                break;
            }
        }
        let next = if has_more { found.last().map(|memory| memory["id"].clone()) } else { None };
        Ok(json!({ "memories": found, "hasMore": has_more, "nextCursor": next }))
    }
}

fn changed_memory(stored: Option<&Memory>, text: &str, input: &Save, has_site: bool) -> Outcome<Memory> {
    let now = clock::now_iso();
    let updated_at = match stored {
        Some(stored) if now <= stored.updated_at => {
            let before = clock::millis_from_iso(&stored.updated_at)
                .ok_or_else(|| Failure::message("Invalid time value"))?;
            clock::iso_from_millis(before + 1)
        }
        _ => now.clone(),
    };
    let site = match &input.site {
        Some(site) => site.clone(),
        None => stored.and_then(|stored| stored.site.clone()),
    };
    Ok(Memory {
        id: stored.map_or_else(clock::uuid, |stored| stored.id.clone()),
        text: text.to_string(),
        origin: input.origin.unwrap_or(Origin::Manual),
        source_turn_id: input.source_turn_id.clone(),
        created_at: stored.map_or(now, |stored| stored.created_at.clone()),
        updated_at,
        site: site.filter(|site| has_site && !site.is_empty()),
    })
}

fn merged_selection(source: Option<Selection>, target: Option<Selection>) -> Outcome<Selection> {
    let (Some(source), Some(target)) = (source, target) else {
        return Err(selection_failure("error.backend.memoryGone"));
    };
    match (source.user_controlled, target.user_controlled) {
        (true, true) if source.inclusion != target.inclusion => Err(conflict()),
        (_, true) => Ok(target),
        (true, false) => Ok(source),
        (false, false) if source.inclusion == Inclusion::Essential => {
            Ok(Selection { inclusion: Inclusion::Essential, ..target })
        }
        (false, false) => Ok(target),
    }
}

fn planned_inclusions(
    selections: &mut [Selection],
    changes: &[SelectionChange],
    actor: &str,
) -> Outcome<Vec<usize>> {
    if changes.len() > 25 {
        return Err(conflict());
    }
    let positions: HashMap<String, usize> =
        selections.iter().enumerate().map(|(index, entry)| (entry.memory_id.clone(), index)).collect();
    let mut seen = HashSet::new();
    for change in changes {
        let index = *positions.get(&change.memory_id).ok_or_else(conflict)?;
        let selection = &mut selections[index];
        if !seen.insert(index) || selection.revision as f64 != change.expected_revision {
            return Err(conflict());
        }
        let is_automatic = change.inclusion == RequestedInclusion::Automatic;
        if actor == "agent" && (selection.user_controlled || is_automatic) {
            return Err(selection_failure("error.backend.memorySelectionUserControlled"));
        }
        match change.inclusion {
            RequestedInclusion::Automatic => {}
            RequestedInclusion::Essential => selection.inclusion = Inclusion::Essential,
            RequestedInclusion::Searchable => selection.inclusion = Inclusion::Searchable,
        }
        selection.user_controlled = actor == "user" && !is_automatic;
        selection.revision += 1;
    }
    Ok(changes.iter().filter_map(|change| positions.get(&change.memory_id).copied()).collect())
}

fn tables(kind: &str) -> Outcome<&'static Tables> {
    match kind {
        "agent" => Ok(&AGENT),
        "channel" => Ok(&CHANNEL),
        "messaging" => Ok(&MESSAGING),
        _ => Err(Failure::message("Unknown memory owner.")),
    }
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    let tables = tables(args.text(0)?)?;
    let store = Store { db, tables };
    let owner = args.text(1)?;
    match name {
        "list" => store.owned_list(owner, store.list(owner)?),
        "get" => match store.get(owner, args.text(2)?)? {
            Some(memory) => store.owned(owner, memory),
            None => Ok(Value::Null),
        },
        "count" => reply(store.count(owner)?),
        "createManual" => {
            let limit = if args.is_missing(3) { tables.limit } else { args.integer(3)? };
            let input = Save { text: args.text(2)?.to_string(), limit: Some(limit), ..Save::default() };
            store.owned(owner, store.save(owner, input)?)
        }
        "updateManual" => {
            let input = Save {
                memory_id: Some(args.text(2)?.to_string()),
                text: args.text(3)?.to_string(),
                ..Save::default()
            };
            store.owned(owner, store.save(owner, input)?)
        }
        "saveAutomatic" => match store.save_automatic(owner, args.parse(2)?)? {
            Some(memory) => store.owned(owner, memory),
            None => Ok(Value::Null),
        },
        "delete" => {
            let expected = if args.is_given(3) { Some(args.optional_text(3)?) } else { None };
            reply(store.delete_expected(owner, args.text(2)?, expected)?)
        }
        "clear" => reply(store.clear(owner)?),
        _ if tables.has_selections => run_selection(&store, name, owner, args),
        _ => Err(Failure::unknown(name)),
    }
}

fn run_selection(store: &Store<'_>, name: &str, owner: &str, args: &Args) -> Outcome {
    match name {
        "duplicate" => {
            let to = args.text(2)?;
            store.owned_list(to, store.duplicate(owner, to)?)
        }
        "listSelections" => reply(store.selections(owner)?),
        "getSelection" => reply(store.selection(owner, args.text(2)?)?),
        "selectionState" => store.selection_state(owner),
        "setInclusions" => store.set_inclusions(owner, &args.parse::<Vec<SelectionChange>>(2)?, args.text(3)?),
        "initializeSelection" => reply(store.initialize_selection(owner)?),
        "forSites" => {
            let limit = if args.is_missing(3) { SITE_MEMORIES } else { args.integer(3)? };
            store.owned_list(owner, store.for_sites(owner, &args.texts(2)?, limit)?)
        }
        "search" => {
            let limit = if args.is_missing(3) { SEARCH_RESULTS } else { args.integer(3).unwrap_or(0) };
            store.search(owner, args.text(2)?, limit)
        }
        "listPage" => store.page(owner, args.optional_text(2)?),
        _ => Err(Failure::unknown(name)),
    }
}
