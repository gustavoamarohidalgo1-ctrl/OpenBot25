use crate::js_text::{
    flag_field, input_fields, list_field, number_field, optional_text, reply, text_field,
};
use serde_json::{Map, Value, json};

type Fields = Map<String, Value>;

const NAMED_ONLY: &str = "Pass name with profile named, and only then.";
const NO_PROFILES: &str = "This OpenBot has no browser profiles.";
const PROFILE_NEEDS_PERSON: &str = "Only a person's message, in your OpenBot chat or a thread they opened, can change a browser profile. Tell the user that they can change it in the agent's settings, Advanced, Browser profile.";
const PROFILE_NEEDS_ADMIN: &str = "A server member who is not an owner or admin sent this request. Only an owner or admin can change a browser profile or its proxy, and a member does not see the Browser profile setting. Tell the user to ask an owner or admin of the server to change it.";
const PROFILE_MOVED: &str = "The moved agents start with no open tabs. A new profile has no sign-ins: the user signs in once in it, and request_takeover can hand them the page.";
const DELETE_SELF: &str = "You cannot delete yourself. Remove your id and retry for the others. To delete you, the user opens your menu in the sidebar and selects Delete agent.";
const DELETE_NEEDS_PERSON: &str = "Only a person's message, in your OpenBot chat or a thread they opened, can delete an agent. Do not retry in this turn: tell the user to send the request there as a new message, or to delete the agent from its menu in the sidebar.";
const DELETE_INCOMPLETE: &str = "Tell the user which agents were not deleted, and why. Do not delete their folders or files another way.";
const FOLDERS_ADDED: &str = "The agent can change files in the added folders from its next turn.";
const CHROME_PREFIX_UNITS: usize = 7;

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    let value = match op {
        "agentToolRules.approvalAnswer" => approval_answer(input)?,
        "agentToolRules.browserProfileRefusal" => browser_profile_refusal(input)?,
        "agentToolRules.browserProfilePlan" => browser_profile_plan(input)?,
        "agentToolRules.browserProfileResult" => browser_profile_result(input)?,
        "agentToolRules.deleteAgentRefusal" => delete_agent_refusal(input)?,
        "agentToolRules.deleteAgentResult" => delete_agent_result(input)?,
        "agentToolRules.folderAddResult" => folder_add_result(input)?,
        "agentToolRules.dashboardChangeResult" => dashboard_change_result(input)?,
        "agentToolRules.channelUpdatePlan" => channel_update_plan(input)?,
        "agentToolRules.historySearchOrder" => history_search_order(input)?,
        "agentToolRules.mediaGenerationMark" => media_generation_mark(input)?,
        "agentToolRules.attachedFilesResult" => attached_files_result(input)?,
        "agentToolRules.chromeRoute" => chrome_route(input)?,
        "agentToolRules.chromeSnapshotTab" => chrome_snapshot_tab(input)?,
        "agentToolRules.chromeScriptSnapshot" => chrome_script_snapshot(input)?,
        _ => return Err("unknownOperation".to_string()),
    };
    Ok(reply(value))
}

fn record(value: &Value) -> Result<&Fields, String> {
    value.as_object().ok_or_else(|| "invalidRecord".to_string())
}

fn text_items<'a>(input: &'a Fields, key: &str) -> Result<Vec<&'a str>, String> {
    list_field(input, key)?
        .iter()
        .map(|item| item.as_str().ok_or_else(|| format!("invalidField:{key}")))
        .collect()
}

fn succeeded(items: &[Value]) -> Result<usize, String> {
    let mut count = 0;
    for item in items {
        if flag_field(record(item)?, "ok")? {
            count += 1;
        }
    }
    Ok(count)
}

fn approval_answer(input: &Fields) -> Result<Value, String> {
    let (cancelled, declined) = match text_field(input, "tool")? {
        "browserProfile" => (
            "Nobody answered the card, so no browser profile changed.",
            "The user selected Deny, so no browser profile changed. Do not change it another way, and do not ask again for this request.",
        ),
        "folders" => (
            "Nobody answered the card, so nothing changed.",
            "The user selected Deny, so nothing changed. Do not add these folders another way, and do not ask again for this request.",
        ),
        "deleteAgent" => (
            "Nobody answered the card, so no agent was deleted.",
            "The user selected Deny, so no agent was deleted. Do not delete them another way, and do not ask again for this request.",
        ),
        _ => return Err("invalidField:tool".to_string()),
    };
    Ok(match optional_text(input, "decision")? {
        Some("accept") => Value::Null,
        Some("cancel") => json!({ "status": "cancelled", "next": cancelled }),
        _ => json!({ "status": "declined", "next": declined }),
    })
}

fn browser_profile_refusal(input: &Fields) -> Result<Value, String> {
    let named = flag_field(input, "named")?;
    let has_name = flag_field(input, "hasName")?;
    let has_profiles = flag_field(input, "hasProfiles")?;
    let by_person = flag_field(input, "requestedByPerson")?;
    let can_administer = flag_field(input, "requestersCanAdminister")?;
    let refusal = if named != has_name {
        Some(NAMED_ONLY)
    } else if !has_profiles {
        Some(NO_PROFILES)
    } else if by_person {
        None
    } else if can_administer {
        Some(PROFILE_NEEDS_PERSON)
    } else {
        Some(PROFILE_NEEDS_ADMIN)
    };
    Ok(refusal.map_or(Value::Null, Value::from))
}

fn comparable_name(decomposed: &str) -> String {
    decomposed
        .chars()
        .filter(|ch| !('\u{300}'..='\u{36f}').contains(ch))
        .collect::<String>()
        .to_lowercase()
}

enum ProfileTarget<'a> {
    Shared,
    Own,
    Saved { index: usize, id: &'a str },
    New,
}

fn profile_target(input: &Fields) -> Result<ProfileTarget<'_>, String> {
    let Some(name) = optional_text(input, "decomposedName")? else {
        return Ok(if text_field(input, "profile")? == "own" {
            ProfileTarget::Own
        } else {
            ProfileTarget::Shared
        });
    };
    let wanted = comparable_name(name);
    for (index, item) in list_field(input, "profiles")?.iter().enumerate() {
        let profile = record(item)?;
        if comparable_name(text_field(profile, "decomposedName")?) == wanted {
            return Ok(ProfileTarget::Saved {
                index,
                id: text_field(profile, "id")?,
            });
        }
    }
    Ok(ProfileTarget::New)
}

fn already_uses(target: &ProfileTarget, agent: &Fields) -> Result<bool, String> {
    let current = optional_text(agent, "profileId")?;
    let own_session = flag_field(agent, "ownSession")?;
    Ok(match target {
        ProfileTarget::New => false,
        ProfileTarget::Saved { id, .. } => current == Some(id),
        ProfileTarget::Own => current.is_none() && own_session,
        ProfileTarget::Shared => current.is_none() && !own_session,
    })
}

fn browser_profile_plan(input: &Fields) -> Result<Value, String> {
    let target = profile_target(input)?;
    let saved_count = list_field(input, "profiles")?.len() as f64;
    let is_new = matches!(target, ProfileTarget::New);
    let mut moving = Vec::new();
    let mut unchanged = Vec::new();
    for (index, item) in list_field(input, "agents")?.iter().enumerate() {
        let agent = record(item)?;
        if already_uses(&target, agent)? {
            unchanged.push(
                json!({ "agentId": text_field(agent, "id")?, "ok": true, "unchanged": true }),
            );
        } else {
            moving.push(index);
        }
    }
    let (kind, saved) = match target {
        ProfileTarget::Shared => ("shared", None),
        ProfileTarget::Own => ("own", None),
        ProfileTarget::Saved { index, .. } => ("named", Some(index)),
        ProfileTarget::New => ("new", None),
    };
    Ok(json!({
        "kind": kind,
        "saved": saved,
        "limitReached": is_new && saved_count >= number_field(input, "limit")?,
        "moving": moving,
        "unchanged": unchanged,
    }))
}

fn browser_profile_result(input: &Fields) -> Result<Value, String> {
    let moved = list_field(input, "moved")?;
    let unchanged = list_field(input, "unchanged")?;
    if moved.is_empty() {
        return Ok(json!({ "status": "unchanged", "results": unchanged }));
    }
    let count = succeeded(moved)?;
    let mut result = Map::new();
    result.insert("status".to_string(), "changed".into());
    if flag_field(input, "created")? {
        result.insert("created".to_string(), true.into());
    }
    result.insert("moved".to_string(), count.into());
    result.insert("failed".to_string(), (moved.len() - count).into());
    result.insert("results".to_string(), [moved, unchanged].concat().into());
    result.insert("next".to_string(), PROFILE_MOVED.into());
    Ok(Value::Object(result))
}

fn delete_agent_refusal(input: &Fields) -> Result<Value, String> {
    let own_id = text_field(input, "ownId")?;
    let refusal = if text_items(input, "agentIds")?.contains(&own_id) {
        Some(DELETE_SELF)
    } else if !flag_field(input, "requestedByPerson")? {
        Some(DELETE_NEEDS_PERSON)
    } else {
        None
    };
    Ok(refusal.map_or(Value::Null, Value::from))
}

fn delete_agent_result(input: &Fields) -> Result<Value, String> {
    let results = list_field(input, "results")?;
    let deleted = succeeded(results)?;
    let failed = results.len() - deleted;
    let mut result = Map::new();
    result.insert("status".to_string(), "deleted".into());
    result.insert("deleted".to_string(), deleted.into());
    result.insert("failed".to_string(), failed.into());
    result.insert("results".to_string(), results.into());
    if failed > 0 {
        result.insert("next".to_string(), DELETE_INCOMPLETE.into());
    }
    Ok(Value::Object(result))
}

fn folder_add_result(input: &Fields) -> Result<Value, String> {
    let added = list_field(input, "added")?;
    let replaced = list_field(input, "replaced")?;
    let skipped = [
        list_field(input, "notPlanned")?,
        list_field(input, "notGranted")?,
    ]
    .concat();
    let changed = !added.is_empty();
    let status = if changed { "changed" } else { "unchanged" };
    let mut result = Map::new();
    result.insert("status".to_string(), status.into());
    result.insert("added".to_string(), added.into());
    if !replaced.is_empty() {
        result.insert("replacedByParentFolder".to_string(), replaced.into());
    }
    if !skipped.is_empty() {
        result.insert("notAdded".to_string(), skipped.into());
    }
    if changed {
        result.insert("next".to_string(), FOLDERS_ADDED.into());
    }
    Ok(Value::Object(result))
}

fn dashboard_change_result(input: &Fields) -> Result<Value, String> {
    let card_id = text_field(input, "cardId")?;
    let cards = list_field(input, "cards")?;
    let mut position = None;
    for (index, item) in cards.iter().enumerate() {
        if text_field(record(item)?, "id")? == card_id {
            position = Some(index);
            break;
        }
    }
    let mut result = Map::new();
    result.insert("cardId".to_string(), card_id.into());
    match text_field(input, "type")? {
        "move" => {
            let place = position.map_or(0, |index| index + 1);
            result.insert("position".to_string(), place.into());
        }
        "remove" => {
            result.insert("removed".to_string(), true.into());
        }
        "add" | "update" | "resize" => {
            if let Some(index) = position {
                let card = record(&cards[index])?;
                for key in ["cols", "rows"] {
                    let size = card.get(key).ok_or_else(|| format!("invalidField:{key}"))?;
                    result.insert(key.to_string(), size.clone());
                }
            }
        }
        _ => return Err("invalidField:type".to_string()),
    }
    Ok(Value::Object(result))
}

fn channel_update_plan(input: &Fields) -> Result<Value, String> {
    let requested = match input.get("archived") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(flag)) => Some(*flag),
        Some(_) => return Err("invalidField:archived".to_string()),
    };
    let is_archived = flag_field(input, "isArchived")?;
    let edits = !text_items(input, "editedFields")?.is_empty();
    let restore = requested == Some(false) && is_archived;
    let picture = match text_field(input, "image")? {
        "set" => "set",
        "clear" => "clear",
        "keep" if flag_field(input, "setsIcon")? => "clear",
        "keep" => "keep",
        _ => return Err("invalidField:image".to_string()),
    };
    Ok(json!({
        "blockedByRunningTask":
            requested == Some(true) && !is_archived && flag_field(input, "hasRunningTask")?,
        "checkBeforeRestore": restore && edits,
        "restore": restore,
        "save": edits,
        "picture": picture,
        "archive": requested == Some(true),
    }))
}

fn history_search_order(input: &Fields) -> Result<Value, String> {
    let current = text_field(input, "currentThreadId")?;
    let mut first = Vec::new();
    let mut others = Vec::new();
    let mut recent = 0;
    for (index, item) in list_field(input, "threads")?.iter().enumerate() {
        let thread = record(item)?;
        if flag_field(thread, "recent")? {
            recent += 1;
        }
        if text_field(thread, "threadId")? == current {
            first.push(Some(index));
        } else {
            others.push(Some(index));
        }
    }
    if first.is_empty() {
        first.push(None);
    }
    first.extend(others);
    Ok(json!({
        "order": first,
        "more": f64::from(recent) >= number_field(input, "pageSize")?,
    }))
}

fn media_generation_mark(input: &Fields) -> Result<Value, String> {
    let status = optional_text(input, "status")?;
    let has_error = flag_field(input, "hasError")?;
    let has_attachments = flag_field(input, "hasAttachments")?;
    let interrupted = status == Some("interrupted");
    let missing = !interrupted && !has_attachments;
    let error = match (interrupted, missing) {
        _ if has_error => None,
        (true, _) => Some("interrupted"),
        (_, true) => Some("missing"),
        _ => None,
    };
    Ok(json!({ "error": error, "failed": missing && status == Some("completed") }))
}

fn named_files(items: &[Value]) -> Result<Vec<Value>, String> {
    items
        .iter()
        .map(|item| {
            let file = record(item)?;
            Ok(json!({ "id": text_field(file, "id")?, "name": text_field(file, "name")? }))
        })
        .collect()
}

fn attached_files_result(input: &Fields) -> Result<Value, String> {
    let shown = named_files(list_field(input, "alreadyShown")?)?;
    let mut result = Map::new();
    result.insert("status".to_string(), "attached".into());
    if let Some(message_id) = optional_text(input, "messageId")? {
        result.insert("messageId".to_string(), message_id.into());
    }
    let attachments = named_files(list_field(input, "attachments")?)?;
    result.insert("attachments".to_string(), attachments.into());
    if !shown.is_empty() {
        result.insert("alreadyShown".to_string(), shown.into());
    }
    match input.get("folder") {
        None | Some(Value::Null) => {}
        Some(folder @ Value::Object(_)) => {
            result.insert("folder".to_string(), folder.clone());
        }
        Some(_) => return Err("invalidField:folder".to_string()),
    }
    Ok(Value::Object(result))
}

struct ChromeTab<'a> {
    member_key: &'a str,
    chrome: &'a str,
    tab: &'a str,
}

fn split_tab_id(tab_id: &str) -> Option<ChromeTab<'_>> {
    let mut units = 0;
    let mut start = tab_id.len();
    for (at, ch) in tab_id.char_indices() {
        if units >= CHROME_PREFIX_UNITS {
            start = at;
            break;
        }
        units += ch.len_utf16();
    }
    if units > CHROME_PREFIX_UNITS {
        return None;
    }
    let mut parts = tab_id[start..].splitn(3, ':');
    Some(ChromeTab {
        member_key: parts.next().unwrap_or(""),
        chrome: parts.next().unwrap_or(""),
        tab: parts.next().unwrap_or(""),
    })
}

fn chrome_route(input: &Fields) -> Result<Value, String> {
    let sharers = list_field(input, "sharers")?;
    let nowhere = json!({ "sharer": null, "chrome": "", "tab": "" });
    if text_field(input, "tool")? == "open" {
        let Some(sharer) = sharers.first() else {
            return Ok(nowhere);
        };
        let chrome = optional_text(record(sharer)?, "firstChrome")?.unwrap_or("");
        return Ok(json!({ "sharer": 0, "chrome": chrome, "tab": "" }));
    }
    let Some(target) = optional_text(input, "tabId")?.and_then(split_tab_id) else {
        return Ok(nowhere);
    };
    for (index, sharer) in sharers.iter().enumerate() {
        if text_field(record(sharer)?, "key")? == target.member_key {
            return Ok(json!({ "sharer": index, "chrome": target.chrome, "tab": target.tab }));
        }
    }
    Ok(nowhere)
}

fn chrome_snapshot_tab(input: &Fields) -> Result<Value, String> {
    let tool = text_field(input, "tool")?;
    let kind = text_field(input, "kind")?;
    let waits_for_time = kind == "wait_for" && flag_field(input, "waitsForTime")?;
    let always = matches!(tool, "open" | "navigate" | "wait_for") && !waits_for_time;
    let requested = flag_field(input, "snapshotRequested")?
        && matches!(tool, "click" | "type" | "press" | "scroll");
    let tab = if kind == "open" {
        optional_text(input, "openedTabId")?
    } else {
        Some(text_field(input, "tabId")?)
    };
    Ok(tab
        .filter(|id| (always || requested) && !id.is_empty())
        .map_or(Value::Null, Value::from))
}

fn chrome_script_snapshot(input: &Fields) -> Result<Value, String> {
    let stopped = matches!(
        text_field(input, "status")?,
        "tab_closed" | "user_control" | "dialog"
    );
    let source = if stopped || !flag_field(input, "finalSnapshot")? {
        "none"
    } else if !flag_field(input, "hasRead")? {
        "take"
    } else if flag_field(input, "valueIsRead")? {
        "readWithoutText"
    } else {
        "read"
    };
    Ok(source.into())
}
