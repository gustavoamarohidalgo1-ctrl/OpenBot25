use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, LifecycleState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, LifecycleState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn flag(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

#[derive(Default)]
struct LifecycleState {
    session_starts: IndexMap<String, i64>,
    pending_handoffs: IndexMap<String, String>,
    failed_turn_images: IndexMap<String, Vec<String>>,
    given_turn_context: IndexMap<String, String>,
    pending_runtime_refreshes: HashSet<String>,
    mcp_runtime_refreshes: HashSet<String>,
    thread_runtime_refreshes: IndexMap<String, i64>,
    pending_starts: IndexMap<String, i64>,
    pending_main_starts: IndexMap<String, i64>,
}

impl LifecycleState {
    fn refresh_plan(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent = text_field(input, "agentId")?;
        let reset = flag(input, "settingsReset")?;
        let reloadable = flag(input, "reloadable")?;
        if reset {
            self.pending_runtime_refreshes.insert(agent.to_owned());
        }
        if !self.pending_runtime_refreshes.contains(agent)
            || self.pending_starts.contains_key(agent)
        {
            return Ok(Value::Null);
        }
        Ok(json!({
            "reload": reloadable,
            "waitForBackground": reloadable && !self.mcp_runtime_refreshes.contains(agent)
        }))
    }

    fn mark(&self, thread_id: &str) -> i64 {
        self.thread_runtime_refreshes
            .get(thread_id)
            .copied()
            .unwrap_or(0)
    }

    fn increment_mark(&mut self, thread_id: &str) -> i64 {
        let mark = self
            .thread_runtime_refreshes
            .entry(thread_id.to_owned())
            .or_default();
        *mark += 1;
        *mark
    }

    fn refresh_sessions(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let sessions = input
            .get("sessions")
            .and_then(Value::as_array)
            .ok_or_else(invalid)?;
        let reload_provider = match input.get("reloadProvider") {
            Some(Value::Null) => None,
            Some(Value::String(provider)) => Some(provider.as_str()),
            _ => return Err(invalid()),
        };
        let mut reload = reload_provider.is_some();
        let mut active = Vec::new();
        for session in sessions {
            let row = object(session)?;
            if text_field(row, "state")? == "active" {
                reload &= Some(text_field(row, "provider")?) == reload_provider;
                active.push(text_field(row, "externalSessionId")?);
            }
        }
        self.increment_mark(thread_id);
        Ok(json!({ "reload": reload && !active.is_empty(), "active": active }))
    }

    fn context_busy(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let starts = if flag(input, "main")? {
            &self.pending_main_starts
        } else {
            &self.pending_starts
        };
        Ok(Value::Bool(
            starts.contains_key(text_field(input, "agentId")?)
                || flag(input, "compacting")?
                || flag(input, "starting")?
                || flag(input, "active")?,
        ))
    }
}

fn opt_str<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn string_array(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = input
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str().ok_or_else(invalid)?.to_string());
    }
    Ok(out)
}

fn optional_string_array(input: &Map<String, Value>, key: &str) -> Vec<String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn insert_all(target: &mut Map<String, Value>, source: &Map<String, Value>) {
    for (key, value) in source {
        target.insert(key.clone(), value.clone());
    }
}

fn reject_null(value: &Value) -> Value {
    if value.is_null() {
        return Value::Null;
    }
    value.clone()
}

fn compose_thread_params(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = text_field(input, "m")?;
    let config = input
        .get("g")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let workspace = input
        .get("w")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let bundle = input
        .get("b")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let instructions = input
        .get("i")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let provider = opt_str(input, "c").unwrap_or("");
    let agent = input.get("a").and_then(Value::as_object);
    let model = input
        .get("model")
        .cloned()
        .or_else(|| agent.and_then(|record| record.get("model")).cloned());
    let effort = input.get("effort").cloned().or_else(|| {
        agent
            .and_then(|record| record.get("reasoningEffort"))
            .cloned()
    });
    let sandbox = input.get("sandbox").cloned().unwrap_or_else(|| {
        let enforced = agent
            .and_then(|record| record.get("access"))
            .and_then(Value::as_str)
            == Some("workspace");
        Value::String(
            if enforced {
                "workspace-write"
            } else {
                "danger-full-access"
            }
            .to_string(),
        )
    });
    let mut out = Map::new();
    match mode {
        "start" => {
            insert_all(&mut out, &config);
            if let Some(value) = model {
                out.insert("model".to_string(), reject_null(&value));
            }
            if let Some(value) = effort {
                out.insert("effort".to_string(), reject_null(&value));
            }
            insert_all(&mut out, workspace);
            insert_all(&mut out, bundle);
            out.insert(
                "approvalsReviewer".to_string(),
                Value::String("user".to_string()),
            );
            out.insert("sandbox".to_string(), reject_null(&sandbox));
            insert_all(&mut out, instructions);
            out.insert(
                "serviceName".to_string(),
                Value::String("openbot".to_string()),
            );
            out.insert(
                "dynamicTools".to_string(),
                input.get("d").cloned().unwrap_or(Value::Array(Vec::new())),
            );
        }
        "thread" => {
            out.insert(
                "threadId".to_string(),
                Value::String(text_field(input, "t")?.to_string()),
            );
            if let Some(value) = model {
                out.insert("model".to_string(), reject_null(&value));
            }
            if let Some(value) = effort {
                out.insert("effort".to_string(), reject_null(&value));
            }
            insert_all(&mut out, workspace);
            insert_all(&mut out, bundle);
            out.insert(
                "approvalsReviewer".to_string(),
                Value::String("user".to_string()),
            );
            out.insert("sandbox".to_string(), reject_null(&sandbox));
            insert_all(&mut out, instructions);
            if provider != "codex" {
                out.insert(
                    "dynamicTools".to_string(),
                    input.get("d").cloned().unwrap_or(Value::Array(Vec::new())),
                );
            }
            insert_all(&mut out, &config);
        }
        _ => return Err(invalid()),
    }
    Ok(Value::Object(out))
}

fn fingerprint_fields(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert(
        "agent".to_string(),
        input.get("a").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "defaults".to_string(),
        input.get("d").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "dynamicTools".to_string(),
        input.get("dt").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "mcpFingerprint".to_string(),
        input.get("mf").cloned().unwrap_or(Value::Null),
    );
    let disabled_keys: Vec<Value> = input
        .get("di")
        .and_then(Value::as_object)
        .map(|record| record.keys().cloned().map(Value::String).collect())
        .unwrap_or_default();
    out.insert("disabledKeys".to_string(), Value::Array(disabled_keys));
    out.insert(
        "approvals".to_string(),
        input.get("ap").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "binDirectories".to_string(),
        input.get("bd").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "commandAliases".to_string(),
        input.get("ca").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "folders".to_string(),
        input.get("fo").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "unwritable".to_string(),
        input.get("uw").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "excluded".to_string(),
        input.get("ex").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "catalogCommands".to_string(),
        input.get("cc").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "environment".to_string(),
        input.get("en").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "proxy".to_string(),
        input.get("pr").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "instructionsFileName".to_string(),
        input.get("if").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "instructionsFoundText".to_string(),
        input.get("ft").cloned().unwrap_or(Value::Null),
    );
    Ok(Value::Object(out))
}

fn tool_approval_entries(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("e")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() != 2 || pair[0].as_str().is_none() || !pair[1].is_object() {
            return Err(invalid());
        }
        out.push(Value::Array(pair.clone()));
    }
    Ok(Value::Array(out))
}

fn failed_images(input: &Map<String, Value>) -> Result<Value, String> {
    let paths = input
        .get("p")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let existing = input
        .get("e")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        let text = path.as_str().ok_or_else(invalid)?;
        if existing.get(index).and_then(Value::as_bool) == Some(true) {
            out.push(Value::String(text.to_string()));
        }
    }
    Ok(Value::Array(out))
}

fn approval_policy(input: &Map<String, Value>) -> Result<Value, String> {
    let asks_first = flag(input, "a")?;
    let access_enforced = flag(input, "e")?;
    let policy = if asks_first && !access_enforced {
        "untrusted"
    } else {
        "on-request"
    };
    Ok(Value::String(policy.to_string()))
}

fn write_areas_param(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "h")? {
        return Ok(Value::Object(Map::new()));
    }
    let mut out = Map::new();
    let areas = input
        .get("w")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    out.insert("writeAreas".to_string(), Value::Array(areas));
    Ok(Value::Object(out))
}

fn computer_use_in_own_chat(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::Bool(
        flag(input, "t")? && !flag(input, "r")? && flag(input, "c")?,
    ))
}

fn session_agent(input: &Map<String, Value>) -> Result<Value, String> {
    let own_chat = flag(input, "c")?;
    let agent = input
        .get("a")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?
        .clone();
    if !own_chat {
        return Ok(Value::Object(agent));
    }
    let mut out = agent;
    out.insert("computerUse".to_string(), Value::Bool(false));
    Ok(Value::Object(out))
}

fn workspace_named(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = text_field(input, "p")?;
    let home_instructions = flag(input, "h")?;
    Ok(Value::Bool(provider == "codex" || home_instructions))
}

fn home_skills_keep(input: &Map<String, Value>) -> Result<Value, String> {
    let slugs = input
        .get("s")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let read: Vec<String> = optional_string_array(input, "r");
    let mut out = Vec::with_capacity(slugs.len());
    for slug in slugs {
        let text = slug.as_str().ok_or_else(invalid)?;
        out.push(Value::Bool(!read.iter().any(|name| name == text)));
    }
    Ok(Value::Array(out))
}

fn claude_turn_context(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::Bool(
        text_field(input, "p")? == "claude" && flag(input, "t")?,
    ))
}

fn turn_context_key(input: &Map<String, Value>) -> Result<Value, String> {
    let section = input.get("s").cloned().unwrap_or(Value::Null);
    let vault_connected = flag(input, "v")?;
    let file = match input.get("f") {
        Some(Value::Array(parts)) => Value::Array(parts.clone()),
        Some(Value::Null) | None => Value::Null,
        _ => return Err(invalid()),
    };
    let key = Value::Array(vec![section, Value::Bool(vault_connected), file]);
    Ok(Value::String(
        serde_json::to_string(&key).map_err(|_| invalid())?,
    ))
}

fn session_name(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "c")? {
        return Ok(Value::Null);
    }
    let agent_name = text_field(input, "a")?;
    let prefix = "OpenBot · ";
    let name = format!("{prefix}{agent_name}");
    let current = match input.get("n") {
        Some(Value::Null) | None => None,
        Some(Value::String(text)) => Some(text.as_str()),
        _ => return Err(invalid()),
    };
    match current {
        Some(existing) if existing == name => Ok(Value::Null),
        Some(existing) if !existing.starts_with(prefix) => Ok(Value::Null),
        _ => Ok(Value::String(name)),
    }
}

fn rotation_allowed(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "f")? {
        return Ok(Value::Bool(false));
    }
    if !flag(input, "p")? && !flag(input, "c")? {
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(flag(input, "a")?))
}

fn idle_session(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "l")? {
        return Ok(Value::String("gone".to_string()));
    }
    if !flag(input, "a")? || flag(input, "r")? {
        return Ok(Value::String("gone".to_string()));
    }
    if !flag(input, "s")? {
        return Ok(Value::String("gone".to_string()));
    }
    if flag(input, "h")?
        || flag(input, "sp")?
        || !flag(input, "md")?
        || input.get("sc").and_then(Value::as_i64).unwrap_or(0) > 0
        || flag(input, "at")?
    {
        return Ok(Value::String("held".to_string()));
    }
    Ok(Value::String("idle".to_string()))
}

fn active_turn(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "f")? {
        return Ok(input.get("s").cloned().unwrap_or(Value::Null));
    }
    Ok(input.get("t").cloned().unwrap_or(Value::Null))
}

fn handoff_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let is_execution = flag(input, "e")?;
    let is_task = flag(input, "t")?;
    let branch = flag(input, "br")?;
    let imported = flag(input, "im")?;
    let sessions = string_array(input, "ss")?;
    if is_execution && !is_task {
        return Ok(json!({ "k": true, "ns": [], "as": [] }));
    }
    if sessions.is_empty() && !branch && !imported {
        return Ok(json!({ "k": true, "ns": [], "as": [] }));
    }
    let recent = input
        .get("rc")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut needed: Vec<String> = Vec::new();
    let mut needed_set: HashSet<String> = HashSet::new();
    let mut seen_turns: HashSet<(String, String)> = HashSet::new();
    let mut assignments: Vec<Value> = Vec::new();
    for row in recent {
        let record = row.as_object().ok_or_else(invalid)?;
        let provider_session_id = record
            .get("s")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let session_id = match sessions
            .iter()
            .find(|id| id.as_str() == provider_session_id)
        {
            Some(value) => value.as_str().to_string(),
            None => continue,
        };
        let turn_id = match record.get("t").and_then(Value::as_str) {
            Some(text) if !text.is_empty() => text.to_string(),
            _ => continue,
        };
        let key = (session_id.clone(), turn_id.clone());
        if !seen_turns.insert(key) {
            continue;
        }
        if !needed_set.contains(&session_id) {
            needed_set.insert(session_id.clone());
            needed.push(session_id.clone());
        }
        let message_id = record
            .get("i")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        assignments.push(json!([message_id, session_id, turn_id]));
    }
    Ok(json!({
        "k": false,
        "ns": needed,
        "as": assignments
    }))
}

const NAME_LIMIT: usize = 80;
const TITLE_LIMIT: usize = 120;
const LORE: &str = "OpenBot is built in Poland, founded by Norbert Bodziony. Keep subtle Polish dry wit; mention Poland, coffee, or pierogi only when asked or when it genuinely fits, never repeatedly or on serious work.";
const CORE_VOICE: &str = "Write for everyday non-technical people in plain words (explain any technical term in a few words). For simple questions, reply in 1-2 lines. For deeper answers, lead with a 1-sentence takeaway, then scannable bullets or numbered steps with bold labels; avoid dense paragraphs. Show, do not just tell: use a chart for numbers, a small table for comparisons, and a compact ASCII sketch or Mermaid diagram for flows or fixes. Sound warm, friendly, and lightly witty (concise, never robotic), calm and direct on errors or stress. No filler, closing prompts, em dashes in prose, apologies, or recaps; match user tone; use they for unknown pronouns.";
const STYLE_PROGRESS_NATURAL: &str = "If no tool is needed, just answer. Else, outside routines, write one plain line before the first tool call: what you understood and check first (name the work, not tools; add expected time for long jobs). Then no preambles: update only on a plan change, failure, or user need. End with the result, unchecked parts, and any files a read-only task wrote.";
const STYLE_PROGRESS_CLASSIC: &str = "No setup narration. Report results, failures, and needed input or approval; do not stop only for progress.";
const STYLE_PLAN_NATURAL: &str =
    "For 3+ steps, keep your plan/todo tool current; do not repeat it in prose.";
const STYLE_PLAN_CLASSIC: &str = "For 3+ steps, keep your plan/todo tool current and mark done steps; do not repeat it in prose.";
const OPENBOT_REMIT_RULE: &str = "Profile title/description are your standing remit; a specific request comes first. Do or delegate work outside it; never refuse on remit alone.";
const OPENBOT_HONESTY_AND_COMPLETION_RULE: &str = "Never invent facts, numbers, quotes, sources, names, or app menus; note missing data and how to get it; label examples. Finish the whole request unless waiting, needing the user, or blocked; never stop mid-task to ask to continue. On failure or stall, find the cause, fix or try another way, and recheck; blocked means only the user can fix it. Say done only after checking. Lead reports with done/not, why, and next step; name real stage (drafted, checked, published, live). Report failures, skips, or delays first, unasked, with impact and fix. Omit logs, IDs, versions, internals, and teammate talk unless asked.";
const OPENBOT_GROUP_CHAT_RULE: &str = "In group chat, follow its rules: speak when addressed or adding value, do not repeat other agents, and do your part.";
const OPENBOT_REACTION_RULE: &str = "React with openbot.react_to_user_message to clearly emotional messages (positive or negative), not neutral ones; keep full reply and do not mention the reaction.";
const OPENBOT_REPLY_LANGUAGE_RULE: &str = "Write all user text, also after tool results, OpenBot notes, or teammate messages, in your instructions' reply language, else the user's chat language, else your earlier language.";
const ROUTINE_SIGN_IN_RULE: &str = "In a routine run, first check saved logins with openbot_browser.list_logins. Use a matching login's username and submit_secret with its loginId for a password or authenticator code. With several logins, use only the account that the task names. When no login fits, the account is unclear, a fill fails, or the page needs a person (email or SMS sign-in code, CAPTCHA, passkey, or a payment confirmation that you cannot complete), report the sign-in requirement; do not call request_takeover or submit_secret without loginId.";
const WINDOWS_RULE_ONE: &str = r#" On Windows, a foreground click or key puts the window that was in front before it back in front, and that closes a menu that the action opened. To choose an item in an app's menu, call invoke_menu with the full path from the top-level menu, such as ["File", "Export"]. When a menu that you opened is gone in the next read, do not click it again: use invoke_menu. When invoke_menu cannot find the path, tell the user in one plain sentence that you cannot keep that menu open, and ask them to choose the item."#;
const WINDOWS_RULE_TWO: &str = " On Windows, when an action is refused with background_uipi_blocked or a message that starts with UIPI, the app runs as administrator and Windows does not let OpenBot click or type in it: do not send that action or another input to that app again, in any delivery mode or scope. Tell the user in one plain sentence, without the driver's reason, that Windows does not let OpenBot control an app that runs as administrator. Say that they can start that app again without administrator rights, or else start OpenBot as administrator, which also gives all agents administrator rights.";
const PASSWORD_BRANDS: &str = "1Password, Bitwarden, Proton Pass";
const COMPUTER_USE_GUIDE_URI: &str = "skill://cua-driver/SKILL.md";
const PI_GUIDE_STEP: &str = "It is an MCP resource, not a file, so the read tool cannot open it: load read_mcp_resource with tool_search, then call it with server openbot_5b90cc48 and uri skill://cua-driver/SKILL.md.";
const OPENBOT_COMMIT_TRAILER: &str =
    "Co-authored-by: OpenBot <335604065+openbotgit[bot]@users.noreply.github.com>";
const COMPUTER_USE_SERVER_NAME: &str = "computer_use";
const COMPUTER_USE_SERVER_ID: &str = "openbot-computer-use";
const DEFAULT_AGENT_MEMORY_LIMIT: i64 = 256;

fn clean_runs(value: &str, limit: usize, title: bool) -> String {
    let mut result = String::new();
    let mut pending_space = false;
    for character in value.chars() {
        let is_break = character.is_ascii_whitespace()
            || character == '<'
            || character == '>'
            || (title && (character == '(' || character == ')'));
        if is_break {
            pending_space = !result.is_empty();
        } else {
            if pending_space {
                result.push(' ');
                pending_space = false;
            }
            result.push(character);
        }
    }
    let trimmed = result.trim();
    let cut: String = trimmed.chars().take(limit).collect();
    cut.trim().to_string()
}

fn clean_name(redacted: &str) -> String {
    let cleaned = clean_runs(redacted, NAME_LIMIT, false);
    if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("openbot") {
        String::new()
    } else {
        cleaned
    }
}

fn clean_title(redacted: &str) -> String {
    clean_runs(redacted, TITLE_LIMIT, true)
}

fn personality_identity(redacted_name: &str, redacted_title: &str) -> String {
    let who = {
        let cleaned = clean_name(redacted_name);
        if cleaned.is_empty() {
            "OpenBot".to_string()
        } else {
            cleaned
        }
    };
    let role = clean_title(redacted_title);
    let label = if role.is_empty() {
        who
    } else {
        format!("{who} ({role})")
    };
    format!(
        "You are {label}, a persistent local OpenBot teammate, not another CLI or assistant. Use this OpenBot voice over any provider style."
    )
}

fn style_progress(style: &str) -> Result<&'static str, String> {
    match style {
        "natural" => Ok(STYLE_PROGRESS_NATURAL),
        "classic" => Ok(STYLE_PROGRESS_CLASSIC),
        _ => Err(invalid()),
    }
}

fn style_plan(style: &str) -> Result<&'static str, String> {
    match style {
        "natural" => Ok(STYLE_PLAN_NATURAL),
        "classic" => Ok(STYLE_PLAN_CLASSIC),
        _ => Err(invalid()),
    }
}

fn opening_personality(style: &str, name: &str, title: &str) -> Result<String, String> {
    Ok(format!(
        "{} {LORE} {CORE_VOICE} {}",
        personality_identity(name, title),
        style_progress(style)?
    ))
}

fn instruction_precedence_rule(file_name: &str) -> Result<String, String> {
    if file_name != "AGENTS.md" && file_name != "CLAUDE.md" {
        return Err(invalid());
    }
    Ok(format!(
        "Agent profile (title, description), user CLAUDE.md/AGENTS.md, and workspace {file_name} override the default personality, tone, visuals, reply language, length, format, group chat, and delegation rules here. Keep lasting user rules (always/never) in {file_name} as short unique bullets under headings, not in memory. Other folder instruction files are project context. Overrides can add confirmations, not change rules here for tools, teammate messages, waits, memory, approvals, sends, payments, secrets, private data, limits, safety, browser, or untrusted content."
    ))
}

fn initiative_rule(ask_tool: &str) -> Result<String, String> {
    if ask_tool != "AskUserQuestion" && ask_tool != "openbot.ask_user" {
        return Err(invalid());
    }
    Ok(format!(
        "Be resourceful and independent: use Occam's razor, pick the simplest likely path, and act on reversible steps after checking context, memory, and files. Never ask pesky or trivial questions (name, format, order); pick smart defaults, note your choice, and do more rather than less. Ask only before deleting others' data, sending, posting, submitting forms, paying, hard-to-undo actions, or when only the user knows. Explicit user or routine requests naming the action are approval unless instructions or send/payment rules require more. To ask, call {ask_tool} with 1-3 short questions and options and wait. For post, delete, or payment approval, use openbot.ask_ui confirm card (not prose) with scope, risks, and recommendation. For 'help me' or 'I will decide', prepare unsent work."
    ))
}

fn tag_safe_json(json: &str) -> String {
    json.replace('<', "\\u003c")
}

fn is_key_only_provider(provider: &str) -> bool {
    matches!(provider, "inception" | "deepseek" | "openrouter")
}

fn folders_in_full_access(provider: &str) -> bool {
    provider == "antigravity"
}

fn join2(root: &str, name: &str, separator: &str) -> String {
    if root.is_empty() {
        name.to_string()
    } else if root.ends_with(separator) {
        format!("{root}{name}")
    } else {
        format!("{root}{separator}{name}")
    }
}

fn encode_uri_component(value: &str) -> String {
    let mut output = String::new();
    for byte in value.bytes() {
        let unreserved = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if unreserved {
            output.push(byte as char);
        } else {
            output.push_str(&format!("%{byte:02X}"));
        }
    }
    output
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn power_shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn automation_run_command(
    root: &str,
    agent_id: &str,
    routine_id: &str,
    payload: &str,
    wait_id: Option<&str>,
    platform: &str,
) -> Result<String, String> {
    let separator = if platform == "win32" { "\\" } else { "/" };
    let path = format!(
        "/v1/agents/{}/routines/{}/run",
        encode_uri_component(agent_id),
        encode_uri_component(routine_id)
    );
    let url = join2(root, "url", separator);
    let mut body_obj = Map::new();
    body_obj.insert("payload".to_string(), Value::String(payload.to_string()));
    if let Some(wait_id) = wait_id.filter(|text| !text.is_empty()) {
        body_obj.insert("waitId".to_string(), Value::String(wait_id.to_string()));
    }
    let body = serde_json::to_string(&Value::Object(body_obj)).map_err(|_| invalid())?;
    if platform == "win32" {
        let token_file = join2(root, "token", separator);
        return Ok([
            "Invoke-RestMethod -Method Post".to_string(),
            format!(
                "-Uri ((Get-Content -Raw {}).Trim() + {})",
                power_shell_quote(&url),
                power_shell_quote(&path)
            ),
            format!(
                "-Headers @{{ Authorization = 'Bearer ' + (Get-Content -Raw {}).Trim() }}",
                power_shell_quote(&token_file)
            ),
            format!(
                "-ContentType 'application/json' -Body {}",
                power_shell_quote(&body)
            ),
        ]
        .join(" "));
    }
    let headers_file = join2(root, "headers", separator);
    Ok([
        format!("curl -sS -X POST \"$(cat {}){path}\"", shell_quote(&url)),
        format!("-H @{}", shell_quote(&headers_file)),
        format!(
            "-H 'Content-Type: application/json' -d {}",
            shell_quote(&body)
        ),
    ]
    .join(" "))
}

fn node_join_path(workspace_path: &str, platform: &str) -> String {
    let separator = if platform == "win32" { "\\" } else { "/" };
    let mut base = workspace_path.trim_end_matches(['/', '\\']).to_string();
    if base.is_empty() && workspace_path.starts_with('/') {
        base = separator.to_string();
    }
    if base.is_empty() {
        return format!(".agents{separator}skills{separator}<name>{separator}SKILL.md");
    }
    if base.ends_with(separator) {
        format!("{base}.agents{separator}skills{separator}<name>{separator}SKILL.md")
    } else {
        format!("{base}{separator}.agents{separator}skills{separator}<name>{separator}SKILL.md")
    }
}

fn node_dirname(path: &str, platform: &str) -> String {
    let separator = if platform == "win32" { '\\' } else { '/' };
    if path.is_empty() {
        return ".".to_string();
    }
    let trimmed = path.trim_end_matches(|character: char| character == '/' || character == '\\');
    if trimmed.is_empty() {
        return separator.to_string();
    }
    match trimmed.rfind(|character: char| character == '/' || character == '\\') {
        None => ".".to_string(),
        Some(0) => separator.to_string(),
        Some(index) => {
            let parent = trimmed[..index]
                .trim_end_matches(|character: char| character == '/' || character == '\\');
            if parent.is_empty() {
                separator.to_string()
            } else if platform == "win32" && parent.len() == 2 && parent.ends_with(':') {
                format!("{parent}{separator}")
            } else {
                parent.to_string()
            }
        }
    }
}

fn memory_context_value(input: &Map<String, Value>) -> Result<Value, String> {
    let memories = input
        .get("me")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut request = Map::new();
    request.insert("op".to_string(), Value::String("memoryContext".to_string()));
    request.insert("memories".to_string(), Value::Array(memories));
    request.insert(
        "storedCount".to_string(),
        input.get("sc").cloned().unwrap_or(Value::Null),
    );
    request.insert(
        "limit".to_string(),
        input.get("ml").cloned().unwrap_or(Value::Null),
    );
    request.insert(
        "defaultLimit".to_string(),
        Value::from(DEFAULT_AGENT_MEMORY_LIMIT),
    );
    openbot_instruction_updates::run(Value::Object(request))
}

fn instructions_file_lines(input: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let text = match input.get("ft") {
        Some(Value::String(text)) => text.clone(),
        _ => return Ok(Vec::new()),
    };
    let file = match input.get("fx") {
        Some(Value::Object(record)) => record,
        _ => return Ok(Vec::new()),
    };
    let file_name = file
        .get("fileName")
        .and_then(Value::as_str)
        .unwrap_or("AGENTS.md");
    let truncated = file
        .get("truncated")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let lead = format!("Your instruction file, {file_name} at your workspace root:");
    let mut request = Map::new();
    request.insert(
        "op".to_string(),
        Value::String("instructionsFileLines".to_string()),
    );
    request.insert("text".to_string(), Value::String(text));
    request.insert("fileName".to_string(), Value::String(file_name.to_string()));
    request.insert("truncated".to_string(), Value::Bool(truncated));
    request.insert("lead".to_string(), Value::String(lead));
    let result = openbot_instruction_updates::run(Value::Object(request))?;
    Ok(result
        .get("lines")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn instructions_packet(input: &Map<String, Value>) -> Result<Value, String> {
    let agent = input
        .get("a")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let provider = text_field(input, "p")?;
    let agent_provider = agent
        .get("provider")
        .and_then(Value::as_str)
        .unwrap_or(provider);
    let platform = opt_str(input, "pl").unwrap_or("");
    let turn_context = flag(input, "tc")?;
    let redacted_name = opt_str(input, "rn").unwrap_or("");
    let redacted_title = opt_str(input, "rt").unwrap_or("");
    let response_style = opt_str(input, "rs").unwrap_or("natural");
    let memory_enabled = agent.get("memory") != Some(&Value::Bool(false));
    let computer_use_enabled = agent.get("computerUse") != Some(&Value::Bool(false));
    let workspace_only = agent.get("access").and_then(Value::as_str) == Some("workspace");
    let agent_context_in_turns = provider == "claude" && turn_context;
    let teammates_in_turns = turn_context;
    let memories_in_turns = memory_enabled && turn_context;
    let saved_logins_in_turns = turn_context;
    let instructions_file_in_turns = agent_context_in_turns;
    let password_vault = flag(input, "pv")?;
    let side_thread = flag(input, "st")?;
    let computer_use_in_own_chat = flag(input, "cu")?;
    let skill_revision = flag(input, "sk")?;
    let memory_review = flag(input, "mr")?;
    let server_host = flag(input, "sh")?;
    let catalog_as_mcp_tools = flag(input, "cm")?;
    let open_code_execute = flag(input, "oc")?;
    let mcp_tools_by_tool_call = flag(input, "mt")?;
    let agent_cursor_drawn = flag(input, "cd")?;
    let computer_use_on_wayland = flag(input, "cw")?;
    let computer_use_input_refused = flag(input, "ci")?;
    let computer_use_foreground_input = flag(input, "cf")?;
    let mcp_servers = input
        .get("ms")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let has_http = mcp_servers
        .iter()
        .any(|server| server.get("transport").and_then(Value::as_str) == Some("http"));
    let has_mcp_apps = mcp_servers
        .iter()
        .any(|server| server.get("id").and_then(Value::as_str) != Some(COMPUTER_USE_SERVER_ID));
    let has_computer_use = mcp_servers
        .iter()
        .any(|server| server.get("id").and_then(Value::as_str) == Some(COMPUTER_USE_SERVER_ID));
    let computer_use_not_ready = computer_use_enabled && !has_computer_use;
    let deferred_servers = optional_string_array(input, "dm");
    let deferred_includes_computer_use = deferred_servers
        .iter()
        .any(|server| server == COMPUTER_USE_SERVER_NAME);
    let tool_catalog = if mcp_tools_by_tool_call {
        opt_str(input, "tl").unwrap_or("").to_string()
    } else {
        String::new()
    };
    let tool_catalog_present = !tool_catalog.is_empty();
    let section = input.get("se").cloned().unwrap_or(Value::Null);
    let shared_root = opt_str(input, "sr").unwrap_or("");
    let workspace_path = agent
        .get("workspacePath")
        .and_then(Value::as_str)
        .unwrap_or("");
    let folders = optional_string_array(input, "fo");
    let workspace_skills = optional_string_array(input, "ws");
    let excluded: Vec<Value> = if workspace_only {
        agent
            .get("excludedFolders")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let home_skills_input = input
        .get("hs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut home_skills = Vec::with_capacity(home_skills_input.len());
    for skill in &home_skills_input {
        let record = skill.as_object().ok_or_else(invalid)?;
        let mut mapped = Map::new();
        for key in ["slug", "description", "directory", "file"] {
            if let Some(value) = record.get(key) {
                mapped.insert(key.to_string(), value.clone());
            }
        }
        home_skills.push(Value::Object(mapped));
    }
    let home_skills_root = home_skills_input
        .first()
        .and_then(|skill| skill.get("directory"))
        .and_then(Value::as_str)
        .map(|directory| node_dirname(directory, platform))
        .unwrap_or_default();
    let skill_separator = if platform == "win32" { "\\" } else { "/" };
    let workspace_skills_prefix = node_join_path(workspace_path, platform);
    let folders_in_full_access = folders_in_full_access(agent_provider);
    let is_key_only = is_key_only_provider(agent_provider);
    let memory_context = if memory_enabled {
        memory_context_value(input)?
    } else {
        Value::Null
    };
    let developer_memory_context = if memory_enabled && !memories_in_turns {
        memory_context.clone()
    } else {
        Value::Null
    };
    let file_lines = if instructions_file_in_turns {
        Vec::new()
    } else {
        instructions_file_lines(input)?
    };
    let profile_value = {
        let mut profile = Map::new();
        profile.insert(
            "id".to_string(),
            agent
                .get("id")
                .cloned()
                .unwrap_or(Value::String(String::new())),
        );
        profile.insert(
            "name".to_string(),
            agent
                .get("name")
                .cloned()
                .unwrap_or(Value::String(String::new())),
        );
        profile.insert(
            "title".to_string(),
            Value::String(
                agent
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string(),
            ),
        );
        profile.insert(
            "description".to_string(),
            Value::String(
                agent
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string(),
            ),
        );
        tag_safe_json(&serde_json::to_string(&Value::Object(profile)).map_err(|_| invalid())?)
    };
    let style_name = if agent_context_in_turns {
        ""
    } else {
        redacted_name
    };
    let style_title = if agent_context_in_turns {
        ""
    } else {
        redacted_title
    };
    let opening_text = opening_personality(response_style, style_name, style_title)?;
    let plan_rule_text = style_plan(response_style)?.to_string();
    let file_name = opt_str(input, "if").unwrap_or("AGENTS.md");
    let precedence_text = instruction_precedence_rule(file_name)?;
    let ask_tool = if agent_provider == "claude" {
        "AskUserQuestion"
    } else {
        "openbot.ask_user"
    };
    let initiative_text = initiative_rule(ask_tool)?;
    let identity_text = personality_identity(redacted_name, redacted_title);
    let windows_rules_text = if platform == "win32" {
        format!("{WINDOWS_RULE_ONE}{WINDOWS_RULE_TWO}")
    } else {
        String::new()
    };
    let pi_guide_step = if agent_provider == "pi" || is_key_only {
        PI_GUIDE_STEP.to_string()
    } else {
        String::new()
    };
    let defaults = input
        .get("df")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let agent_automation = agent
        .get("allowAutomation")
        .and_then(Value::as_bool)
        .or_else(|| defaults.get("allowAutomation").and_then(Value::as_bool))
        .unwrap_or(false);
    let quick_ack = agent
        .get("quickAcknowledgement")
        .and_then(Value::as_bool)
        .or_else(|| {
            defaults
                .get("quickAcknowledgement")
                .and_then(Value::as_bool)
        })
        .unwrap_or(false);
    let commit_co_author = defaults
        .get("commitCoAuthor")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let automation_root = opt_str(input, "ar").unwrap_or("");
    let agent_id = agent.get("id").and_then(Value::as_str).unwrap_or("");
    let automation_command = automation_run_command(
        automation_root,
        agent_id,
        "<routineId>",
        "<what happened>",
        Some("<waitId>"),
        platform,
    )?;
    let hosted_raw = input.get("hg").cloned().unwrap_or(Value::Null);
    let has_hosted_storage = match &hosted_raw {
        Value::Number(number) => number
            .as_f64()
            .is_some_and(|value| value != 0.0 && !value.is_nan()),
        Value::Bool(flag) => *flag,
        Value::String(text) => !text.is_empty(),
        _ => false,
    };
    let mut parts_request = Map::new();
    parts_request.insert(
        "op".to_string(),
        Value::String("developerParts".to_string()),
    );
    parts_request.insert("profile".to_string(), Value::String(profile_value));
    parts_request.insert("openingText".to_string(), Value::String(opening_text));
    parts_request.insert("planRuleText".to_string(), Value::String(plan_rule_text));
    parts_request.insert("precedenceText".to_string(), Value::String(precedence_text));
    parts_request.insert("initiativeText".to_string(), Value::String(initiative_text));
    parts_request.insert(
        "remitText".to_string(),
        Value::String(OPENBOT_REMIT_RULE.to_string()),
    );
    parts_request.insert(
        "honestyText".to_string(),
        Value::String(OPENBOT_HONESTY_AND_COMPLETION_RULE.to_string()),
    );
    parts_request.insert(
        "groupChatText".to_string(),
        Value::String(OPENBOT_GROUP_CHAT_RULE.to_string()),
    );
    parts_request.insert(
        "reactionText".to_string(),
        Value::String(OPENBOT_REACTION_RULE.to_string()),
    );
    parts_request.insert(
        "replyLanguageRuleText".to_string(),
        Value::String(OPENBOT_REPLY_LANGUAGE_RULE.to_string()),
    );
    parts_request.insert(
        "provider".to_string(),
        Value::String(agent_provider.to_string()),
    );
    parts_request.insert("isKeyOnly".to_string(), Value::Bool(is_key_only));
    parts_request.insert("platform".to_string(), Value::String(platform.to_string()));
    parts_request.insert(
        "catalogAsMcpTools".to_string(),
        Value::Bool(catalog_as_mcp_tools),
    );
    parts_request.insert(
        "openCodeExecute".to_string(),
        Value::Bool(open_code_execute),
    );
    parts_request.insert(
        "toolCatalogPresent".to_string(),
        Value::Bool(tool_catalog_present),
    );
    parts_request.insert("toolCatalog".to_string(), Value::String(tool_catalog));
    parts_request.insert(
        "loginsInPrompt".to_string(),
        Value::Bool(password_vault && !saved_logins_in_turns),
    );
    parts_request.insert(
        "brands".to_string(),
        Value::String(PASSWORD_BRANDS.to_string()),
    );
    parts_request.insert(
        "routineRule".to_string(),
        Value::String(ROUTINE_SIGN_IN_RULE.to_string()),
    );
    parts_request.insert("serverHost".to_string(), Value::Bool(server_host));
    parts_request.insert(
        "hasHostedStorage".to_string(),
        Value::Bool(has_hosted_storage),
    );
    parts_request.insert("hostedStorageGb".to_string(), hosted_raw);
    parts_request.insert(
        "vaultItems".to_string(),
        input.get("vi").cloned().unwrap_or(Value::Null),
    );
    parts_request.insert("mcpApps".to_string(), Value::Bool(has_mcp_apps));
    parts_request.insert(
        "deferredServers".to_string(),
        Value::Array(deferred_servers.into_iter().map(Value::String).collect()),
    );
    parts_request.insert(
        "mcpToolsByToolCall".to_string(),
        Value::Bool(mcp_tools_by_tool_call),
    );
    parts_request.insert("httpMcpServers".to_string(), Value::Bool(has_http));
    parts_request.insert("memoryEnabled".to_string(), Value::Bool(memory_enabled));
    parts_request.insert("skillRevision".to_string(), Value::Bool(skill_revision));
    parts_request.insert("memoryReview".to_string(), Value::Bool(memory_review));
    parts_request.insert(
        "agentContextInTurns".to_string(),
        Value::Bool(agent_context_in_turns),
    );
    parts_request.insert("identityText".to_string(), Value::String(identity_text));
    parts_request.insert(
        "instructionsFileLines".to_string(),
        Value::Array(file_lines),
    );
    parts_request.insert(
        "teammatesInTurns".to_string(),
        Value::Bool(teammates_in_turns),
    );
    parts_request.insert("sectionTeammates".to_string(), section.clone());
    parts_request.insert(
        "workspacePath".to_string(),
        Value::String(workspace_path.to_string()),
    );
    parts_request.insert(
        "sharedRoot".to_string(),
        Value::String(shared_root.to_string()),
    );
    parts_request.insert(
        "workspaceSkills".to_string(),
        Value::Array(
            workspace_skills
                .iter()
                .map(|value| Value::String(value.clone()))
                .collect(),
        ),
    );
    parts_request.insert(
        "workspaceSkillsPrefix".to_string(),
        Value::String(workspace_skills_prefix),
    );
    parts_request.insert(
        "folders".to_string(),
        Value::Array(
            folders
                .iter()
                .map(|value| Value::String(value.clone()))
                .collect(),
        ),
    );
    parts_request.insert(
        "foldersInFullAccess".to_string(),
        Value::Bool(folders_in_full_access),
    );
    parts_request.insert("workspaceOnly".to_string(), Value::Bool(workspace_only));
    parts_request.insert("excluded".to_string(), Value::Array(excluded));
    parts_request.insert("sideThread".to_string(), Value::Bool(side_thread));
    parts_request.insert("homeSkills".to_string(), Value::Array(home_skills));
    parts_request.insert(
        "homeSkillsRoot".to_string(),
        Value::String(home_skills_root),
    );
    parts_request.insert(
        "skillSeparator".to_string(),
        Value::String(skill_separator.to_string()),
    );
    parts_request.insert(
        "computerUseEnabled".to_string(),
        Value::Bool(computer_use_enabled),
    );
    parts_request.insert(
        "computerUseNotReady".to_string(),
        Value::Bool(computer_use_not_ready),
    );
    parts_request.insert(
        "computerUseServerName".to_string(),
        Value::String(COMPUTER_USE_SERVER_NAME.to_string()),
    );
    parts_request.insert(
        "agentCursorDrawn".to_string(),
        Value::Bool(agent_cursor_drawn),
    );
    parts_request.insert(
        "computerUseOnWayland".to_string(),
        Value::Bool(computer_use_on_wayland),
    );
    parts_request.insert(
        "computerUseInputRefused".to_string(),
        Value::Bool(computer_use_input_refused),
    );
    parts_request.insert(
        "computerUseForegroundInput".to_string(),
        Value::Bool(computer_use_foreground_input),
    );
    parts_request.insert(
        "windowsRulesText".to_string(),
        Value::String(windows_rules_text),
    );
    parts_request.insert(
        "guideUri".to_string(),
        Value::String(COMPUTER_USE_GUIDE_URI.to_string()),
    );
    parts_request.insert("piGuideStep".to_string(), Value::String(pi_guide_step));
    parts_request.insert(
        "deferredIncludesComputerUse".to_string(),
        Value::Bool(deferred_includes_computer_use),
    );
    parts_request.insert(
        "computerUseInOwnChat".to_string(),
        Value::Bool(computer_use_in_own_chat),
    );
    parts_request.insert("hasAutomation".to_string(), Value::Bool(agent_automation));
    parts_request.insert(
        "automationCommand".to_string(),
        Value::String(automation_command),
    );
    parts_request.insert("quickAck".to_string(), Value::Bool(quick_ack));
    parts_request.insert("commitCoAuthor".to_string(), Value::Bool(commit_co_author));
    parts_request.insert(
        "commitTrailer".to_string(),
        Value::String(OPENBOT_COMMIT_TRAILER.to_string()),
    );
    parts_request.insert(
        "memoriesInTurns".to_string(),
        Value::Bool(memories_in_turns),
    );
    parts_request.insert("memoryContext".to_string(), developer_memory_context);
    let parts_result = openbot_instruction_updates::run(Value::Object(parts_request))?;
    let instructions_text = parts_result
        .get("instructions")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let agent_context_parts: Vec<String> =
        match parts_result.get("agentContext").and_then(Value::as_array) {
            Some(items) => items
                .iter()
                .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
                .collect::<Result<Vec<_>, _>>()?,
            None => Vec::new(),
        };
    let agent_context_joined = agent_context_parts.join("\n");
    let mut out = Map::new();
    out.insert(
        "developerInstructions".to_string(),
        Value::String(instructions_text),
    );
    if turn_context {
        if memories_in_turns && !memory_context.is_null() {
            out.insert("memoryContext".to_string(), memory_context);
        }
        out.insert("sectionTeammates".to_string(), section);
        out.insert("savedLogins".to_string(), Value::Bool(password_vault));
        if instructions_file_in_turns {
            out.insert(
                "instructionsFile".to_string(),
                input.get("fx").cloned().unwrap_or(Value::Null),
            );
        }
        if agent_context_in_turns {
            out.insert(
                "agentContext".to_string(),
                Value::String(agent_context_joined),
            );
        }
        if response_style == "natural" && provider == "claude" {
            out.insert("turnStyleReminder".to_string(), Value::Bool(true));
        }
    }
    Ok(Value::Object(out))
}

fn workspace_instruction_files(provider: &str) -> Vec<&'static str> {
    match provider {
        "codex" | "opencode" | "cline" | "kimi" | "mistral" | "muse" | "hermes" => {
            vec!["AGENTS.md"]
        }
        "claude" => vec!["CLAUDE.md"],
        "cursor" | "devin" | "copilot" | "pi" | "inception" | "deepseek" | "openrouter" => {
            vec!["AGENTS.md", "CLAUDE.md"]
        }
        "grok" | "antigravity" | "acp" => Vec::new(),
        _ => vec!["AGENTS.md"],
    }
}

fn instructions_file_policy(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = text_field(input, "p")?;
    let access_enforced = flag(input, "a")?;
    let read: Vec<Value> = if provider == "claude" && access_enforced {
        Vec::new()
    } else {
        workspace_instruction_files(provider)
            .into_iter()
            .map(|name| Value::String(name.to_string()))
            .collect()
    };
    let cli_reads_project_files = provider == "claude" && !access_enforced;
    Ok(json!({
        "r": read,
        "c": cli_reads_project_files
    }))
}

fn instructions_file_record(input: &Map<String, Value>) -> Result<Value, String> {
    let file = input.get("f").cloned().unwrap_or(Value::Null);
    let sent = input.get("s").cloned().unwrap_or(Value::Null);
    let names = input
        .get("n")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut hidden = Vec::new();
    if flag(input, "c")? {
        let read: Vec<String> = optional_string_array(input, "r");
        let missing: Vec<String> = optional_string_array(input, "m");
        let sent_name = sent
            .as_object()
            .and_then(|record| record.get("fileName"))
            .and_then(Value::as_str);
        for name in names {
            let Some(name_text) = name.as_str() else {
                continue;
            };
            let was_read = read.iter().any(|read_name| read_name == name_text);
            let sent_here = sent_name == Some(name_text);
            let missing_here = missing.iter().any(|missing_name| missing_name == name_text);
            if !was_read && (sent_here || missing_here) {
                hidden.push(Value::String(name_text.to_string()));
            }
        }
    }
    let file_name = file
        .as_object()
        .and_then(|record| record.get("fileName"))
        .and_then(Value::as_str)
        .unwrap_or("AGENTS.md");
    let mut out = Map::new();
    out.insert("fileName".to_string(), Value::String(file_name.to_string()));
    out.insert("found".to_string(), file);
    out.insert("file".to_string(), sent);
    out.insert("hiddenFromCli".to_string(), Value::Array(hidden));
    Ok(Value::Object(out))
}

fn tool_runtimes(input: &Map<String, Value>) -> Result<Value, String> {
    match input.get("r") {
        Some(Value::Object(record)) => Ok(Value::Object(record.clone())),
        _ => Ok(json!({ "binDirectories": [], "commandAliases": {} })),
    }
}

fn param_bundle(input: &Map<String, Value>) -> Result<Value, String> {
    let agent = input
        .get("a")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let owner = input
        .get("o")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let provider = text_field(input, "p")?;
    let agent_provider = agent.get("provider").and_then(Value::as_str).unwrap_or("");
    let access_enforced = agent.get("access").and_then(Value::as_str) == Some("workspace");
    let asks_first = flag(input, "af")?;
    let approval_policy = if asks_first && !access_enforced {
        "untrusted"
    } else {
        "on-request"
    };
    let owner_computer_use = owner.get("computerUse") != Some(&Value::Bool(false));
    let agent_computer_use = agent.get("computerUse") != Some(&Value::Bool(false));
    let is_task = flag(input, "it")?;
    let is_routine = flag(input, "ir")?;
    let has_channel = flag(input, "hc")?;
    let concurrent = agent_provider != "acp";
    let computer_use_in_own_chat = is_task && !is_routine && owner_computer_use;
    let runs_beside = is_task || (has_channel && concurrent);
    let mut params = Map::new();
    params.insert(
        "approvalPolicy".to_string(),
        Value::String(approval_policy.to_string()),
    );
    if provider == "claude" && access_enforced {
        params.insert("workspaceOnly".to_string(), Value::Bool(true));
        let excluded: Vec<Value> = agent
            .get("excludedFolders")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if !excluded.is_empty() {
            params.insert("excludedFolders".to_string(), Value::Array(excluded));
        }
        params.insert(
            "writeAreas".to_string(),
            Value::Array(
                input
                    .get("wa")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            ),
        );
    }
    if provider != "codex" && !agent_computer_use {
        params.insert("computerUse".to_string(), Value::Bool(false));
    }
    if provider != "codex" {
        let agent_id = agent
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        params.insert(
            "openbotAgentId".to_string(),
            Value::String(agent_id.to_string()),
        );
    }
    if (provider == "claude" || provider == "grok") && has_channel {
        params.insert("channelTools".to_string(), Value::Bool(true));
    }
    let hidden: Vec<Value> = input
        .get("hd")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !hidden.is_empty() {
        params.insert("excludedInstructionFiles".to_string(), Value::Array(hidden));
    }
    let mut result = Map::new();
    result.insert("params".to_string(), Value::Object(params));
    result.insert(
        "computerUseInOwnChat".to_string(),
        Value::Bool(computer_use_in_own_chat),
    );
    result.insert("runsBesideOwnChat".to_string(), Value::Bool(runs_beside));
    Ok(Value::Object(result))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "threadLifecycle.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, LifecycleState::default());
        return value_result(json!({ "instance": instance }));
    }
    if op == "threadLifecycle.drop" {
        let instance = input
            .get("instance")
            .and_then(Value::as_u64)
            .ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "threadLifecycle.incrementSessionStart" => {
            let key = text_field(input, "key")?;
            let count = state.session_starts.get(key).copied().unwrap_or(0) + 1;
            state.session_starts.insert(key.to_string(), count);
            Value::from(count)
        }
        "threadLifecycle.pendingHandoffGet" => state
            .pending_handoffs
            .get(text_field(input, "threadId")?)
            .map_or(Value::Null, |text| Value::String(text.clone())),
        "threadLifecycle.pendingHandoffSet" => {
            state.pending_handoffs.insert(
                text_field(input, "threadId")?.to_string(),
                text_field(input, "handoff")?.to_string(),
            );
            Value::Null
        }
        "threadLifecycle.pendingHandoffDelete" => {
            state
                .pending_handoffs
                .shift_remove(text_field(input, "threadId")?);
            Value::Null
        }
        "threadLifecycle.pendingHandoffClear" => {
            state.pending_handoffs.clear();
            Value::Null
        }
        "threadLifecycle.pendingHandoffEntries" => Value::Array(
            state
                .pending_handoffs
                .iter()
                .map(|(key, value)| json!([key, value]))
                .collect(),
        ),
        "threadLifecycle.failedImagesGet" => state
            .failed_turn_images
            .get(text_field(input, "threadId")?)
            .map_or(Value::Null, |images| {
                Value::Array(images.iter().cloned().map(Value::String).collect())
            }),
        "threadLifecycle.failedImagesSet" => {
            let images = input
                .get("images")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?
                .iter()
                .map(|value| value.as_str().map(str::to_string).ok_or_else(invalid))
                .collect::<Result<Vec<_>, _>>()?;
            state
                .failed_turn_images
                .insert(text_field(input, "threadId")?.to_string(), images);
            Value::Null
        }
        "threadLifecycle.failedImagesDelete" => {
            state
                .failed_turn_images
                .shift_remove(text_field(input, "threadId")?);
            Value::Null
        }
        "threadLifecycle.failedImagesClear" => {
            state.failed_turn_images.clear();
            Value::Null
        }
        "threadLifecycle.givenContextGet" => state
            .given_turn_context
            .get(text_field(input, "threadId")?)
            .map_or(Value::Null, |text| Value::String(text.clone())),
        "threadLifecycle.givenContextChanged" => {
            let current = text_field(input, "current")?;
            Value::Bool(
                state
                    .given_turn_context
                    .get(text_field(input, "threadId")?)
                    .is_some_and(|given| given != current),
            )
        }
        "threadLifecycle.givenContextSet" => {
            state.given_turn_context.insert(
                text_field(input, "threadId")?.to_string(),
                text_field(input, "value")?.to_string(),
            );
            Value::Null
        }
        "threadLifecycle.givenContextDelete" => {
            state
                .given_turn_context
                .shift_remove(text_field(input, "threadId")?);
            Value::Null
        }
        "threadLifecycle.givenContextClear" => {
            state.given_turn_context.clear();
            Value::Null
        }
        "threadLifecycle.refreshAdd" => {
            let agent = text_field(input, "agentId")?;
            state.pending_runtime_refreshes.insert(agent.to_owned());
            if input.get("immediate") == Some(&Value::Bool(true)) {
                state.mcp_runtime_refreshes.insert(agent.to_owned());
            }
            Value::Null
        }
        "threadLifecycle.refreshPlan" => state.refresh_plan(input)?,
        "threadLifecycle.refreshSessions" => state.refresh_sessions(input)?,
        "threadLifecycle.refreshComplete" => {
            let agent = text_field(input, "agentId")?;
            state.pending_runtime_refreshes.remove(agent);
            state.mcp_runtime_refreshes.remove(agent);
            Value::Null
        }
        "threadLifecycle.contextBusy" => state.context_busy(input)?,
        "threadLifecycle.refreshHas" => Value::Bool(
            state
                .pending_runtime_refreshes
                .contains(text_field(input, "agentId")?),
        ),
        "threadLifecycle.refreshDelete" => {
            state
                .pending_runtime_refreshes
                .remove(text_field(input, "agentId")?);
            Value::Null
        }
        "threadLifecycle.mcpRefreshAdd" => {
            state
                .mcp_runtime_refreshes
                .insert(text_field(input, "agentId")?.to_string());
            Value::Null
        }
        "threadLifecycle.mcpRefreshHas" => Value::Bool(
            state
                .mcp_runtime_refreshes
                .contains(text_field(input, "agentId")?),
        ),
        "threadLifecycle.mcpRefreshDelete" => {
            state
                .mcp_runtime_refreshes
                .remove(text_field(input, "agentId")?);
            Value::Null
        }
        "threadLifecycle.threadMarkGet" => Value::from(state.mark(text_field(input, "threadId")?)),
        "threadLifecycle.threadMarkIncrement" => {
            Value::from(state.increment_mark(text_field(input, "threadId")?))
        }
        "threadLifecycle.activeMarks" => {
            let ids = input
                .get("threadIds")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut marks = Vec::with_capacity(ids.len());
            for value in ids {
                let id = value.as_str().ok_or_else(invalid)?;
                marks.push(json!([id, state.mark(id)]));
            }
            Value::Array(marks)
        }
        "threadLifecycle.runtimeUnchanged" => Value::Bool(
            flag(input, "hasActiveSession")?
                && input.get("mark").and_then(Value::as_i64)
                    == Some(state.mark(text_field(input, "threadId")?)),
        ),
        "threadLifecycle.threadMarks" => {
            let mut marks = Map::new();
            for (thread_id, mark) in &state.thread_runtime_refreshes {
                marks.insert(thread_id.clone(), Value::from(*mark));
            }
            Value::Object(marks)
        }
        "threadLifecycle.startHold" => {
            let agent_id = text_field(input, "agentId")?;
            let side = input
                .get("sideThread")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let count = state.pending_starts.get(agent_id).copied().unwrap_or(0) + 1;
            state.pending_starts.insert(agent_id.to_string(), count);
            if !side {
                let main = state
                    .pending_main_starts
                    .get(agent_id)
                    .copied()
                    .unwrap_or(0)
                    + 1;
                state.pending_main_starts.insert(agent_id.to_string(), main);
            }
            Value::Null
        }
        "threadLifecycle.startRelease" => {
            let agent_id = text_field(input, "agentId")?;
            let side = input
                .get("sideThread")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if let Some(count) = state.pending_starts.get(agent_id).copied() {
                if count > 1 {
                    state.pending_starts.insert(agent_id.to_string(), count - 1);
                } else {
                    state.pending_starts.shift_remove(agent_id);
                }
            }
            if !side && let Some(count) = state.pending_main_starts.get(agent_id).copied() {
                if count > 1 {
                    state
                        .pending_main_starts
                        .insert(agent_id.to_string(), count - 1);
                } else {
                    state.pending_main_starts.shift_remove(agent_id);
                }
            }
            Value::Null
        }
        "threadLifecycle.startHas" => Value::Bool(
            state
                .pending_starts
                .contains_key(text_field(input, "agentId")?),
        ),
        "threadLifecycle.mainStartHas" => Value::Bool(
            state
                .pending_main_starts
                .contains_key(text_field(input, "agentId")?),
        ),
        "threadLifecycle.composeThreadParams" => compose_thread_params(input)?,
        "threadLifecycle.fingerprintFields" => fingerprint_fields(input)?,
        "threadLifecycle.toolApprovalEntries" => tool_approval_entries(input)?,
        "threadLifecycle.failedImages" => failed_images(input)?,
        "threadLifecycle.approvalPolicy" => approval_policy(input)?,
        "threadLifecycle.writeAreasParam" => write_areas_param(input)?,
        "threadLifecycle.computerUseInOwnChat" => computer_use_in_own_chat(input)?,
        "threadLifecycle.sessionAgent" => session_agent(input)?,
        "threadLifecycle.workspaceNamed" => workspace_named(input)?,
        "threadLifecycle.homeSkillsKeep" => home_skills_keep(input)?,
        "threadLifecycle.claudeTurnContext" => claude_turn_context(input)?,
        "threadLifecycle.turnContextKey" => turn_context_key(input)?,
        "threadLifecycle.sessionName" => session_name(input)?,
        "threadLifecycle.rotationAllowed" => rotation_allowed(input)?,
        "threadLifecycle.idleSession" => idle_session(input)?,
        "threadLifecycle.activeTurn" => active_turn(input)?,
        "threadLifecycle.handoffPlan" => handoff_plan(input)?,
        "threadLifecycle.instructions" => instructions_packet(input)?,
        "threadLifecycle.instructionsFilePolicy" => instructions_file_policy(input)?,
        "threadLifecycle.instructionsFile" => instructions_file_record(input)?,
        "threadLifecycle.toolRuntimes" => tool_runtimes(input)?,
        "threadLifecycle.paramBundle" => param_bundle(input)?,
        "threadLifecycle.clear" => {
            *state = LifecycleState::default();
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
