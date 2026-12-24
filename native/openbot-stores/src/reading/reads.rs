use crate::args::{Args, reply};
use crate::catalog::{mutation, query};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::orchestration::{Event, dispatch, supersede_aggregate_events};
use crate::reading::conversation::{Exclusions, change_sequence, supported_cursor};
use crate::reading::memo;
use crate::reading::order::{KEYS, KEYS_DESC, OrderKey, bound, key_of, source};
use crate::reading::unavailable;
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, Params, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

const NEVER_UNREAD: [&str; 12] = [
    "commentary",
    "plan",
    "subagents",
    "memory-changes",
    "plan-continuation",
    "no-answer-notice",
    "turn-failure-notice",
    "instructions-change",
    "routine_quiet_answer",
    "agent_attachment",
    "agent-exchange",
    "context-reset",
];
const NEVER_UNREAD_PREFIXES: [&str; 9] = [
    "visual-reply:",
    "skill-event:",
    "routine-event:",
    "routine-run-event:",
    "hosted-site-event:",
    "marketplace-suggestion:",
    "setting-link:",
    "model-switch:",
    "sign-in-failure:",
];

static UNREAD_FILTER: LazyLock<String> = LazyLock::new(|| {
    std::iter::once("author != 'user'".to_string())
        .chain(NEVER_UNREAD.iter().map(|kind| format!("COALESCE(item_type, '') != '{kind}'")))
        .chain(NEVER_UNREAD_PREFIXES.iter().map(|prefix| format!("COALESCE(item_type, '') NOT LIKE '{prefix}%'")))
        .collect::<Vec<_>>()
        .join(" AND ")
});

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadState {
    unread_count: u64,
    first_unread_message_id: Option<String>,
    through_message_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    thread_id: Option<String>,
    messages: Vec<SnapshotMessage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotMessage {
    id: String,
    author: String,
    item_type: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Load,
    Read,
    Unread,
}

struct Reader<'a> {
    db: &'a Connection,
    member_id: &'a str,
    thread_id: &'a str,
}

fn counts_as_unread(message: &SnapshotMessage) -> bool {
    message.author != "user"
        && message.item_type.as_deref().is_none_or(|kind| {
            !NEVER_UNREAD.contains(&kind) && !NEVER_UNREAD_PREFIXES.iter().any(|prefix| kind.starts_with(prefix))
        })
}

fn missing_boundary() -> Failure {
    Failure::text("error.backend.readBoundaryUnavailable")
}

impl Snapshot {
    fn position(&self, id: &str) -> Option<usize> {
        self.messages.iter().position(|message| message.id == id)
    }

    fn state(&self, through: Option<&str>) -> Outcome<ReadState> {
        if through == Some("") {
            return Err(unavailable());
        }
        let start = through.and_then(|id| self.position(id)).map_or(0, |index| index + 1);
        let mut unread = self.messages[start..].iter().filter(|message| counts_as_unread(message));
        let first = unread.next().map(|message| message.id.clone());
        Ok(ReadState {
            unread_count: u64::from(first.is_some()) + unread.count() as u64,
            first_unread_message_id: first,
            through_message_id: through.map(str::to_string),
        })
    }

    fn next_cursor(
        &self,
        action: Action,
        stored: Option<Option<String>>,
        requested: Option<&str>,
        baseline: Option<String>,
    ) -> Outcome<Option<String>> {
        match action {
            Action::Unread => Ok(None),
            Action::Load => {
                let is_new = stored.is_none();
                let candidate = stored.unwrap_or(baseline);
                let is_stale = candidate
                    .as_deref()
                    .is_some_and(|id| (!is_new || !id.is_empty()) && self.position(id).is_none());
                Ok(if is_stale { self.messages.last().map(|message| message.id.clone()) } else { candidate })
            }
            Action::Read => {
                let target = requested.filter(|id| !id.is_empty());
                let boundary = target.and_then(|id| self.position(id));
                if target.is_some() && boundary.is_none() {
                    return Err(missing_boundary());
                }
                let stored = stored.flatten();
                let prior = stored.as_deref().filter(|id| !id.is_empty()).and_then(|id| self.position(id));
                Ok(if prior > boundary { stored } else { requested.map(str::to_string) })
            }
        }
    }
}

fn message_id(db: &Connection, sql: &str, values: impl Params) -> Outcome<Option<String>> {
    Ok(db.prepare_cached(sql)?.query_row(values, |row| row.get("message_id")).optional()?)
}

impl Reader<'_> {
    fn stored(&self) -> Outcome<Option<Option<String>>> {
        self.cursor("conversationReadStore.storedCursor", params![self.thread_id, self.member_id])
    }

    fn baseline(&self) -> Outcome<Option<String>> {
        Ok(self.cursor("conversationReadStore.migrationCursor", [self.thread_id])?.flatten())
    }

    fn cursor(&self, name: &str, values: impl Params) -> Outcome<Option<Option<String>>> {
        let mut statement = self.db.prepare_cached(&query(name, &[]))?;
        Ok(statement.query_row(values, |row| row.get("through_message_id")).optional()?)
    }

    fn has_message(&self, id: &str) -> Outcome<bool> {
        let sql = query("conversationReadStore.messageExists", &[]);
        Ok(self.db.prepare_cached(&sql)?.exists([self.thread_id, id])?)
    }

    fn latest(&self) -> Outcome<Option<String>> {
        message_id(self.db, &query("conversationReadStore.latestMessageId", &[&source(), KEYS_DESC]), [self.thread_id])
    }

    fn known_or_latest(&self, cursor: Option<String>, keep_empty: bool) -> Outcome<Option<String>> {
        match cursor.as_deref() {
            Some("") if keep_empty => Ok(cursor),
            Some(id) if !self.has_message(id)? => self.latest(),
            _ => Ok(cursor),
        }
    }

    fn save(&self, through: Option<&str>, event: &str) -> Outcome<()> {
        if self.stored()?.is_some_and(|stored| stored.as_deref() == through) {
            return Ok(());
        }
        let (thread_id, member_id, updated_at) = (self.thread_id, self.member_id, clock::now_iso());
        let id = format!("{thread_id}:{member_id}");
        let command = format!("thread-read:{event}:{id}:{}", clock::uuid());
        let events = [Event {
            aggregate_type: "thread-read",
            aggregate_id: &id,
            event_type: format!("thread-read.{event}"),
            occurred_at: Some(updated_at.clone()),
            payload: json!({ "threadId": thread_id, "memberId": member_id, "throughMessageId": through }),
        }];
        dispatch(self.db, &command, &events, |db, sequences| {
            supersede_aggregate_events(db, "thread-read", &id, sequences[0])?;
            let sql = mutation("conversationReadStore.upsertThreadReads", &[]);
            db.prepare_cached(&sql)?.execute(params![thread_id, member_id, through, updated_at])?;
            Ok(())
        })
    }

    fn state(&self, through: Option<&str>) -> Outcome<ReadState> {
        if !self.db.is_autocommit() {
            return self.count_unread(through);
        }
        let sequence = change_sequence(self.db, self.thread_id)?;
        memo::unread(self.db, self.thread_id, sequence, through, || self.count_unread(through))
    }

    fn count_unread(&self, through: Option<&str>) -> Outcome<ReadState> {
        let id = through.filter(|id| !id.is_empty());
        let boundary = id.map(|id| key_of(self.db, self.thread_id, id)).transpose()?.flatten();
        let after = boundary.as_ref().map(|_| format!("AND ({KEYS}) > (?, ?, ?, ?, ?, ?, ?)")).unwrap_or_default();
        let sql = query("conversationReadStore.unreadStateFromDatabase", &[&source(), &after, &UNREAD_FILTER, KEYS]);
        let values = match &boundary {
            Some(key) => bound(&[self.thread_id], key, None),
            None => vec![SqlValue::Text(self.thread_id.to_string())],
        };
        let first = self
            .db
            .prepare_cached(&sql)?
            .query_row(params_from_iter(values), |row| Ok((row.get("message_id")?, row.get("unread_count")?)))
            .optional()?;
        let (first, count) = first.map_or((None, 0), |(first, count): (String, i64)| (Some(first), count as u64));
        Ok(ReadState {
            unread_count: count,
            first_unread_message_id: first,
            through_message_id: through.map(str::to_string),
        })
    }

    fn supported(&self, state: ReadState, exclusions: &Exclusions) -> Outcome<ReadState> {
        let through = supported_cursor(self.db, self.thread_id, state.through_message_id.as_deref(), exclusions)?;
        Ok(ReadState { through_message_id: through, ..state })
    }

    fn load(&self) -> Outcome<ReadState> {
        let stored = self.stored()?;
        let through = match &stored {
            None => self.known_or_latest(self.baseline()?, true)?,
            Some(cursor) => self.known_or_latest(cursor.clone(), false)?,
        };
        if stored != Some(through.clone()) {
            self.save(through.as_deref(), "initialized")?;
        }
        self.state(through.as_deref())
    }

    fn mark_read(&self, requested: Option<&str>) -> Outcome<ReadState> {
        let target = requested.filter(|id| !id.is_empty());
        let key = target.map(|id| key_of(self.db, self.thread_id, id)).transpose()?.flatten();
        if target.is_some() && key.is_none() {
            return self.load();
        }
        let stored = self.stored()?.flatten().filter(|id| !id.is_empty());
        let keeps_stored = match (&stored, &key) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(stored), Some(key)) => self.is_after(stored, key)?,
        };
        let through = if keeps_stored { stored.as_deref() } else { requested };
        self.save(through, "marked")?;
        self.state(through)
    }

    fn is_after(&self, candidate: &str, boundary: &OrderKey) -> Outcome<bool> {
        let sql = query("conversationReadStore.isAfter", &[&source(), KEYS]);
        let values = bound(&[self.thread_id, candidate], boundary, None);
        Ok(self.db.prepare_cached(&sql)?.exists(params_from_iter(values))?)
    }

    fn mark_unread(&self, from: Option<&str>) -> Outcome<ReadState> {
        let through = match from.filter(|id| !id.is_empty()) {
            None => None,
            Some(id) => {
                let key = key_of(self.db, self.thread_id, id)?.ok_or_else(missing_boundary)?;
                let sql = query("conversationReadStore.messageBefore", &[&source(), KEYS, KEYS_DESC]);
                message_id(self.db, &sql, params_from_iter(bound(&[self.thread_id], &key, None)))?
            }
        };
        self.save(through.as_deref(), "marked")?;
        self.state(through.as_deref())
    }
}

fn from_snapshot(db: &Connection, args: &Args, action: Action) -> Outcome<ReadState> {
    let snapshot: Snapshot = args.parse(1)?;
    let Some(thread_id) = snapshot.thread_id.as_deref().filter(|id| !id.is_empty()) else {
        return Ok(ReadState::default());
    };
    let reader = Reader { db, member_id: args.text(0)?, thread_id };
    let stored = reader.stored()?;
    let baseline = if action == Action::Load && stored.is_none() { reader.baseline()? } else { None };
    let through = snapshot.next_cursor(action, stored, args.optional_text(2)?, baseline)?;
    reader.save(through.as_deref(), if action == Action::Load { "initialized" } else { "marked" })?;
    let state = snapshot.state(through.as_deref())?;
    if action == Action::Read { reader.supported(state, &Exclusions::from_args(args, 3)?) } else { Ok(state) }
}

fn in_thread(
    db: &Connection,
    args: &Args,
    exclusions: usize,
    work: impl FnOnce(&Reader<'_>) -> Outcome<ReadState>,
) -> Outcome {
    let Some(thread_id) = args.optional_text(1)?.filter(|id| !id.is_empty()) else {
        return reply(ReadState::default());
    };
    let reader = Reader { db, member_id: args.text(0)?, thread_id };
    let state = work(&reader)?;
    reply(reader.supported(state, &Exclusions::from_args(args, exclusions)?)?)
}

fn list(db: &Connection, args: &Args) -> Outcome {
    let exclusions = Exclusions::from_args(args, 2)?;
    let mut states = Map::new();
    for agent in args.list(1)? {
        let [id, thread_id] = [&agent[0], &agent[1]].map(|field| field.as_str().unwrap_or_default());
        let state = if thread_id.is_empty() {
            ReadState::default()
        } else {
            let reader = Reader { db, member_id: args.text(0)?, thread_id };
            reader.supported(reader.load()?, &exclusions)?
        };
        states.insert(id.to_string(), serde_json::to_value(state)?);
    }
    Ok(Value::Object(states))
}

fn adopt(db: &Connection, source_id: &str, member_id: &str) -> Outcome {
    if source_id != member_id {
        let rows: Vec<(String, Option<String>)> = db
            .prepare(&query("conversationReadStore.adoptMemberState", &[]))?
            .query_map([source_id], |row| Ok((row.get("thread_id")?, row.get("through_message_id")?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (thread_id, cursor) in rows {
            let reader = Reader { db, member_id, thread_id: &thread_id };
            if reader.stored()?.is_none() {
                reader.save(cursor.as_deref(), "initialized")?;
            }
        }
    }
    Ok(Value::Null)
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "listStates" => list(db, args),
        "readStateForThread" => in_thread(db, args, 2, |reader| reader.load()),
        "markReadForThread" => {
            let requested = args.optional_text(2)?;
            in_thread(db, args, 3, |reader| reader.mark_read(requested))
        }
        "markUnreadForThread" => {
            let from = args.optional_text(2)?;
            in_thread(db, args, 3, |reader| reader.mark_unread(from))
        }
        "adoptMemberState" => adopt(db, args.text(0)?, args.text(1)?),
        "readState" => reply(from_snapshot(db, args, Action::Load)?),
        "markRead" => reply(from_snapshot(db, args, Action::Read)?),
        "markUnread" => reply(from_snapshot(db, args, Action::Unread)?),
        _ => Err(Failure::unknown(name)),
    }
}
