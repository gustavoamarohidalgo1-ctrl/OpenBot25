use crate::failure::{Failure, Outcome};
use crate::js_text::{is_js_space, js_truthy, utf16_len, utf16_slice};
use crate::{clock, limits};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub type Agent = Map<String, Value>;
type Check = fn(&Value) -> bool;

const DEFAULT_PROVIDER: &str = "codex";
const DEFAULT_ACCOUNT: &str = "default";
const NO_PREVIEW: &str = "No messages yet";
const AVATAR_HUES: [i64; 10] = [0, 30, 55, 100, 150, 185, 215, 245, 280, 320];
const LEAST_SATURATION: f64 = 0.15;
const PICTURES: [(&str, &str); 3] = [("image/png", "png"), ("image/jpeg", "jpg"), ("image/webp", "webp")];
const PROVIDER_MODELS: [(&str, &str); 18] = [
    ("codex", "gpt-6-luna"),
    ("claude", "claude-haiku-5-5"),
    ("grok", "grok-4.7"),
    ("opencode", ""),
    ("antigravity", ""),
    ("cursor", ""),
    ("cline", ""),
    ("pi", ""),
    ("muse", ""),
    ("inception", "mercury-3"),
    ("deepseek", "deepseek-v4-pro"),
    ("openrouter", "anthropic/claude-sonnet-5.5"),
    ("hermes", ""),
    ("acp", ""),
    ("kimi", ""),
    ("devin", ""),
    ("copilot", ""),
    ("mistral", ""),
];
const EFFORTS: [&str; 8] = ["none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra"];
const SPEECH_VOICES: [&str; 10] = ["F1", "F2", "F3", "F4", "F5", "M1", "M2", "M3", "M4", "M5"];
const LIVE_VOICES: [&str; 25] = [
    "juniper", "maple", "spruce", "ember", "vale", "breeze", "arbor", "sol", "cove", "aube", "bubbie", "haetsal",
    "hanul", "himari", "leher", "miko", "neer", "porto", "rindo", "rio", "rivage", "selva", "sonna", "tinta", "viola",
];
const LEGACY_SHAPES: [&str; 8] = ["blob", "pebble", "squircle", "tablet", "wedge", "hex", "cloud", "teardrop"];
const LEGACY_COLORS: [&str; 11] =
    ["black", "brown", "red", "orange", "yellow", "green", "cyan", "blue", "violet", "magenta", "gray"];

const REQUIRED: bool = true;
const OPTIONAL: bool = false;
const PROFILE_FIELDS: [(&str, bool, Check); 17] = [
    ("id", REQUIRED, is_agent_id),
    ("name", REQUIRED, Value::is_string),
    ("title", REQUIRED, Value::is_string),
    ("description", REQUIRED, Value::is_string),
    ("notifications", REQUIRED, Value::is_boolean),
    ("model", REQUIRED, is_model),
    ("reasoningEffort", REQUIRED, is_effort),
    ("threadId", REQUIRED, is_text_or_null),
    ("workspacePath", REQUIRED, Value::is_string),
    ("preview", REQUIRED, Value::is_string),
    ("updatedAt", REQUIRED, is_text_or_null),
    ("avatarSeed", REQUIRED, is_avatar_seed),
    ("avatarHue", REQUIRED, is_hue_or_null),
    ("avatarColor", OPTIONAL, is_color),
    ("chatColor", OPTIONAL, is_color),
    ("liveVoice", OPTIONAL, is_live_voice),
    ("spokenVoice", OPTIONAL, is_speech_voice),
];
const SETTING_FIELDS: [(&str, bool, Check); 23] = [
    ("provider", OPTIONAL, is_provider),
    ("access", OPTIONAL, is_access),
    ("additionalFolders", OPTIONAL, are_folders),
    ("excludedFolders", OPTIONAL, are_folders),
    ("computerUse", OPTIONAL, Value::is_boolean),
    ("allowAutomation", OPTIONAL, Value::is_boolean),
    ("allowNewChat", OPTIONAL, Value::is_boolean),
    ("quickAcknowledgement", OPTIONAL, Value::is_boolean),
    ("memory", OPTIONAL, is_false),
    ("ownBrowserSession", OPTIONAL, Value::is_boolean),
    ("browserProfileId", OPTIONAL, is_browser_profile),
    ("fastMode", OPTIONAL, Value::is_boolean),
    ("ultrafast", OPTIONAL, Value::is_boolean),
    ("busyMessageMode", OPTIONAL, is_busy_mode),
    ("taskLimit", OPTIONAL, is_task_limit),
    ("providerAccountId", OPTIONAL, is_account),
    ("backupModels", OPTIONAL, are_backup_models),
    ("usageLimitReturn", OPTIONAL, is_usage_limit_return),
    ("pendingRuntime", OPTIONAL, is_pending_runtime),
    ("pinnedAccountId", OPTIONAL, is_account),
    ("hiddenAt", OPTIONAL, Value::is_string),
    ("sessionSettingOverrides", OPTIONAL, are_setting_overrides),
    ("sessionSettingResets", OPTIONAL, are_setting_resets),
];

fn is_text(value: &Value, check: impl FnOnce(&str) -> bool) -> bool {
    value.as_str().is_some_and(check)
}

fn is_list(value: &Value, limit: usize, check: Check) -> bool {
    value.as_array().is_some_and(|items| items.len() <= limit && items.iter().all(check))
}

fn is_missing_or(record: &Agent, key: &str, check: Check) -> bool {
    record.get(key).is_none_or(check)
}

fn has(record: &Agent, key: &str, check: Check) -> bool {
    record.get(key).is_some_and(check)
}

fn has_length(text: &str, limit: usize) -> bool {
    !text.is_empty() && utf16_len(text) <= limit
}

fn is_lower_hex(text: &str) -> bool {
    text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_text_or_null(value: &Value) -> bool {
    value.is_string() || value.is_null()
}

fn is_false(value: &Value) -> bool {
    *value == Value::Bool(false)
}

pub fn is_uuid(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            14 => byte == b'4',
            19 => matches!(byte, b'8' | b'9' | b'a' | b'b' | b'A' | b'B'),
            _ => byte.is_ascii_hexdigit(),
        })
}

pub fn is_generated_id(id: &str) -> bool {
    id.strip_prefix("agent-").or_else(|| id.strip_prefix("bot-")).is_some_and(is_uuid)
}

pub fn legacy_id(id: &str) -> String {
    match id.strip_prefix("agent-") {
        Some(rest) if is_uuid(rest) => format!("bot-{rest}"),
        _ => id.to_string(),
    }
}

pub fn same_agent<'a>(ids: &[&'a str], wanted: &str) -> Option<&'a str> {
    ids.iter().find(|id| **id == wanted).or_else(|| ids.iter().find(|id| legacy_id(id) == wanted)).copied()
}

pub fn check_id(id: &str) -> Outcome<()> {
    let valid = id.len() <= 64
        && !id.is_empty()
        && !id.starts_with('-')
        && id.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'));
    require(valid, "Invalid agent id.")
}

fn is_agent_id(value: &Value) -> bool {
    is_text(value, |id| check_id(id).is_ok())
}

fn is_provider(value: &Value) -> bool {
    is_text(value, |text| PROVIDER_MODELS.iter().any(|(provider, _)| *provider == text))
}

fn is_model(value: &Value) -> bool {
    is_text(value, |text| {
        text.len() <= 160
            && text.starts_with(|first: char| first.is_ascii_alphanumeric())
            && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"._:/[],=-".contains(&byte))
    })
}

fn is_effort(value: &Value) -> bool {
    is_text(value, |text| EFFORTS.contains(&text))
}

fn is_access(value: &Value) -> bool {
    is_text(value, |text| matches!(text, "full" | "workspace"))
}

fn is_folder(value: &Value) -> bool {
    is_text(value, |text| has_length(text, 4096))
}

fn are_folders(value: &Value) -> bool {
    is_list(value, 32, is_folder)
}

fn is_browser_profile(value: &Value) -> bool {
    is_text(value, |text| text.len() == 32 && is_lower_hex(text))
}

fn is_busy_mode(value: &Value) -> bool {
    is_text(value, |text| matches!(text, "queue" | "steer"))
}

fn is_task_limit(value: &Value) -> bool {
    value.as_f64().is_some_and(|limit| limit.fract() == 0.0 && (1.0..=4.0).contains(&limit))
}

fn is_account(value: &Value) -> bool {
    is_text(value, |text| {
        let id = text.strip_prefix('a').is_some_and(|rest| rest.len() == 16 && is_lower_hex(rest));
        text == DEFAULT_ACCOUNT || id
    })
}

fn is_color(value: &Value) -> bool {
    is_text(value, |text| text.strip_prefix('#').is_some_and(|rest| rest.len() == 6 && is_lower_hex(rest)))
}

fn is_hue(value: &Value) -> bool {
    value.as_f64().is_some_and(|hue| AVATAR_HUES.iter().any(|known| *known as f64 == hue))
}

fn is_hue_or_null(value: &Value) -> bool {
    value.is_null() || is_hue(value)
}

fn is_avatar_seed(value: &Value) -> bool {
    is_text(value, |text| {
        has_length(text, 128)
            && text.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b':' | b'-'))
    })
}

fn is_live_voice(value: &Value) -> bool {
    is_text(value, |text| LIVE_VOICES.contains(&text))
}

fn is_speech_voice(value: &Value) -> bool {
    is_text(value, |text| SPEECH_VOICES.contains(&text))
}

fn is_record(value: &Value, check: impl FnOnce(&Agent) -> bool) -> bool {
    value.as_object().is_some_and(check)
}

fn is_model_choice(record: &Agent) -> bool {
    has(record, "provider", is_provider)
        && has(record, "model", is_model)
        && is_missing_or(record, "providerAccountId", is_account)
}

fn is_backup_model(value: &Value) -> bool {
    is_record(value, |choice| is_model_choice(choice) && is_missing_or(choice, "reasoningEffort", is_effort))
}

fn are_backup_models(value: &Value) -> bool {
    is_record(value, |models| {
        has(models, "automatic", Value::is_boolean)
            && has(models, "order", |order| is_list(order, 8, is_backup_model))
    })
}

fn is_pending_runtime(value: &Value) -> bool {
    is_record(value, |runtime| is_model_choice(runtime) && has(runtime, "reasoningEffort", is_effort))
}

fn is_usage_limit_return(value: &Value) -> bool {
    is_pending_runtime(value)
        && is_record(value, |runtime| {
            is_missing_or(runtime, "cause", Value::is_string)
                && is_missing_or(runtime, "fastMode", Value::is_boolean)
                && is_missing_or(runtime, "ultrafast", Value::is_boolean)
        })
}

fn is_setting(value: &Value) -> bool {
    value.is_boolean() || is_text(value, |text| utf16_len(text) <= 4096)
}

fn are_setting_overrides(value: &Value) -> bool {
    let values_fit = |settings: &Agent| {
        settings.len() <= 64 && settings.iter().all(|(key, value)| has_length(key, 256) && is_setting(value))
    };
    is_record(value, |overrides| {
        overrides.len() <= 32
            && overrides.iter().all(|(identity, settings)| has_length(identity, 160) && is_record(settings, values_fit))
    })
}

fn are_setting_resets(value: &Value) -> bool {
    is_list(value, 32, |reset| is_text(reset, |text| has_length(text, 160)))
}

fn marketplace_source(value: &Value) -> Option<Value> {
    let source = value.as_object()?;
    let field = |key: &str, check: Check| source.get(key).filter(|value| check(value));
    let texts: Check = |value| is_list(value, usize::MAX, Value::is_string);
    let version: Check = |value| value.as_f64().is_some_and(|number| number.fract() == 0.0 && number > 0.0);
    Some(json!({
        "listingId": field("listingId", Value::is_string).or_else(|| field("agentId", Value::is_string))?,
        "versionId": field("versionId", Value::is_string)?,
        "version": field("version", version)?,
        "skillIds": field("skillIds", texts)?,
        "routineIds": field("routineIds", texts)?,
    }))
}

fn is_stored(record: &Agent, hidden_is_readable: bool) -> bool {
    let fields_fit = PROFILE_FIELDS.iter().chain(&SETTING_FIELDS).all(|(key, required, check)| {
        record.get(*key).map_or(!*required, check)
    });
    fields_fit
        && (hidden_is_readable || !record.contains_key("hiddenAt"))
        && is_missing_or(record, "marketplaceSource", |source| marketplace_source(source).is_some())
}

pub fn text<'a>(agent: &'a Agent, key: &str) -> &'a str {
    agent.get(key).and_then(Value::as_str).unwrap_or("")
}

fn title_from_id(id: &str) -> String {
    let title = |part: &str| {
        let mut letters = part.chars();
        letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
    };
    id.split('-').map(title).collect::<Vec<_>>().join(" ")
}

fn provider_of_model(model: &str) -> &'static str {
    if model.starts_with("claude-") {
        "claude"
    } else if model.starts_with("grok-") {
        "grok"
    } else {
        DEFAULT_PROVIDER
    }
}

fn unusable() -> Failure {
    Failure::message("Native operation is unavailable.")
}

fn require(valid: bool, message: &str) -> Outcome<()> {
    if valid { Ok(()) } else { Err(Failure::message(message)) }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Avatar {
    pub path: PathBuf,
    pub mime_type: String,
    pub version: String,
}

fn percent_decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut parts = text.split('%');
    bytes.extend(parts.next()?.bytes());
    for part in parts {
        let digits = part.get(..2).filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()))?;
        bytes.push(u8::from_str_radix(digits, 16).ok()?);
        bytes.extend(part[2..].bytes());
    }
    String::from_utf8(bytes).ok()
}

pub fn avatar(agent: &Agent, avatars: &Path) -> Outcome<Option<Avatar>> {
    let (id, url) = (text(agent, "id"), text(agent, "avatarUrl"));
    let Some((scheme, address)) = url.split_once("://") else {
        return require(!url.contains(|letter| letter <= ' '), "Native operation is unavailable.").map(|()| None);
    };
    if url.contains(|letter| letter <= ' ') || address.split('/').next().is_some_and(|host| host.contains('@')) {
        return Err(unusable());
    }
    let address = address.split('#').next().unwrap_or("");
    let (place, query) = address.split_once('?').unwrap_or((address, ""));
    let (host, path) = place.split_once('/').unwrap_or((place, ""));
    let owner = path.split('/').find(|segment| !segment.is_empty()).and_then(percent_decoded);
    let value = |wanted: &str| {
        query
            .split('&')
            .filter_map(|pair| {
                let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                Some((percent_decoded(&key.replace('+', " "))?, percent_decoded(&value.replace('+', " "))?))
            })
            .find_map(|(key, value)| (key == wanted).then_some(value))
            .unwrap_or_default()
    };
    let (version, mime_type) = (value("v"), value("type"));
    let known = scheme.eq_ignore_ascii_case("openbot-avatar")
        && host.eq_ignore_ascii_case("agent")
        && owner.as_deref() == Some(id)
        && is_uuid(&version);
    let extension = PICTURES.iter().find(|(known, _)| *known == mime_type).filter(|_| known);
    Ok(extension.map(|(_, extension)| Avatar {
        path: avatars.join(id).join(format!("{version}.{extension}")),
        mime_type,
        version,
    }))
}

pub fn avatar_url(id: &str, version: &str, mime_type: &str) -> String {
    format!("openbot-avatar://agent/{id}?v={version}&type={}", mime_type.replace('/', "%2F"))
}

pub fn new_avatar(id: &str, avatars: &Path, mime_type: &str) -> Outcome {
    let extension = PICTURES.iter().find(|(known, _)| *known == mime_type).ok_or_else(unusable)?.1;
    let folder = avatars.join(id);
    let version = clock::uuid();
    let path = folder.join(format!("{version}.{extension}"));
    Ok(json!({ "folder": folder, "path": path, "url": avatar_url(id, &version, mime_type) }))
}

fn normalized(mut agent: Agent) -> Outcome<Agent> {
    let is_empty = |agent: &Agent, key: &str| agent.get(key).is_none_or(Value::is_null);
    if is_empty(&agent, "provider") {
        let provider = provider_of_model(text(&agent, "model"));
        agent.insert("provider".to_string(), json!(provider));
    }
    if is_empty(&agent, "access") {
        agent.insert("access".to_string(), json!("full"));
    }
    if is_empty(&agent, "computerUse") {
        agent.insert("computerUse".to_string(), json!(true));
    }
    if avatar(&agent, Path::new(""))?.is_none() {
        agent.insert("avatarUrl".to_string(), Value::Null);
    }
    if let Some(source) = agent.get("marketplaceSource") {
        let source = marketplace_source(source);
        agent.insert("marketplaceSource".to_string(), source.ok_or_else(unusable)?);
    }
    Ok(agent)
}

fn readable_folders(value: Option<&Value>) -> Value {
    let folders = value.and_then(Value::as_array).into_iter().flatten();
    folders.filter(|folder| is_folder(folder)).take(32).cloned().collect()
}

fn fallback(stored: &Agent, key: &str) -> Option<Value> {
    let provider = stored.get("provider").filter(|provider| is_provider(provider)).and_then(Value::as_str);
    let wanted = provider.unwrap_or(DEFAULT_PROVIDER);
    let model = || PROVIDER_MODELS.iter().find(|(provider, _)| *provider == wanted).map(|(_, model)| *model);
    Some(match key {
        "name" => json!(title_from_id(text(stored, "id"))),
        "title" | "description" => json!(""),
        "notifications" | "computerUse" => json!(true),
        "model" => json!(model()),
        "reasoningEffort" => json!("low"),
        "preview" => json!(NO_PREVIEW),
        "updatedAt" | "avatarHue" => Value::Null,
        "avatarSeed" => json!(text(stored, "id")),
        "access" => json!("full"),
        "additionalFolders" | "excludedFolders" => readable_folders(stored.get(key)),
        "hiddenAt" => json!(clock::now_iso()),
        _ => return None,
    })
}

fn read(stored: &Agent, hidden_is_readable: bool) -> Outcome<(Agent, Vec<&'static str>)> {
    let mut agent = Agent::new();
    let mut repaired = Vec::new();
    let mut keep = |agent: &mut Agent, (key, required, check): &(&'static str, bool, Check)| {
        let value = stored.get(*key);
        if value.is_none() && !required {
            return;
        }
        let readable = value.filter(|value| check(value) && (*key != "hiddenAt" || hidden_is_readable));
        if readable.is_none() {
            repaired.push(*key);
        }
        if let Some(value) = readable.cloned().or_else(|| fallback(stored, key)) {
            agent.insert(key.to_string(), value);
        }
    };
    PROFILE_FIELDS.iter().for_each(|field| keep(&mut agent, field));
    let picture = stored.get("avatarUrl").filter(|url| url.is_string()).cloned();
    agent.insert("avatarUrl".to_string(), picture.unwrap_or(Value::Null));
    SETTING_FIELDS.iter().for_each(|field| keep(&mut agent, field));
    for key in ["additionalFolders", "excludedFolders"] {
        if agent.get(key).and_then(Value::as_array).is_some_and(Vec::is_empty) {
            agent.shift_remove(key);
        }
    }
    if !(js_truthy(agent.get("fastMode")) && js_truthy(agent.get("ultrafast"))) {
        agent.shift_remove("ultrafast");
    }
    if let Some(source) = stored.get("marketplaceSource") {
        match marketplace_source(source) {
            Some(source) => drop(agent.insert("marketplaceSource".to_string(), source)),
            None => repaired.push("marketplaceSource"),
        }
    }
    Ok((normalized(agent)?, repaired))
}

fn unreadable_field(stored: &Agent) -> Option<&'static str> {
    [("id", is_agent_id as Check), ("workspacePath", Value::is_string), ("threadId", is_text_or_null)]
        .into_iter()
        .find_map(|(key, check)| (!has(stored, key, check)).then_some(key))
}

fn unreadable(stored: Option<&Agent>) -> Option<Failure> {
    let field = stored.map_or(Some("profile"), unreadable_field)?;
    Some(match stored.filter(|_| field != "id") {
        Some(stored) => {
            let params = json!({ "id": text(stored, "id"), "field": field });
            Failure::text_with("error.agent.storedProfileUnreadableId", params)
        }
        None => Failure::text_with("error.agent.storedProfileUnreadable", json!({ "field": field })),
    })
}

pub fn read_stored(values: &[Value], hidden: &[bool]) -> Outcome {
    let mut agents = Vec::new();
    let mut repairs = Vec::new();
    for (value, hidden_is_readable) in values.iter().zip(hidden) {
        let stored = value.as_object();
        if let Some(failure) = unreadable(stored) {
            return Err(failure);
        }
        let (agent, repaired) = read(stored.ok_or_else(unusable)?, *hidden_is_readable)?;
        if !repaired.is_empty() {
            repairs.push(format!("{}: {}", text(&agent, "id"), repaired.join(", ")));
        }
        agents.push(agent);
    }
    Ok(json!({ "agents": agents, "repairs": repairs }))
}

pub fn read_roster(values: &[Value], hidden: &[bool], ids: &[&str]) -> Outcome {
    let mut restored = Vec::new();
    let mut skipped = 0;
    for (value, hidden_is_readable) in values.iter().zip(hidden) {
        match value.as_object().filter(|stored| unreadable_field(stored).is_none()) {
            Some(stored) => restored.push(read(stored, *hidden_is_readable)?.0),
            None => skipped += 1,
        }
    }
    restored.retain(|agent| !ids.contains(&text(agent, "id")));
    Ok(json!({ "agents": restored, "unreadable": skipped }))
}

fn migrated(stored: &Agent) -> Agent {
    let mut agent = Agent::new();
    let kept = ["id", "name", "title", "description", "notifications"];
    let later = ["threadId", "workspacePath", "preview", "updatedAt"];
    let mut copy = |key: &str, value: Option<Value>| {
        agent.insert(key.to_string(), value.or_else(|| stored.get(key).cloned()).unwrap_or(Value::Null));
    };
    kept.iter().for_each(|key| copy(key, None));
    copy("provider", Some(json!(provider_of_model(text(stored, "model")))));
    copy("model", None);
    copy("reasoningEffort", None);
    copy("access", Some(json!("full")));
    copy("computerUse", Some(json!(true)));
    later.iter().for_each(|key| copy(key, None));
    copy("avatarSeed", Some(json!(text(stored, "id"))));
    copy("avatarHue", Some(Value::Null));
    copy("avatarUrl", Some(Value::Null));
    agent
}

fn is_first_version(stored: &Agent) -> bool {
    let known = PROFILE_FIELDS.iter().filter(|(key, required, _)| *required && !key.starts_with("avatar"));
    known.into_iter().all(|(key, _, check)| has(stored, key, *check))
        && has(stored, "avatarShape", |shape| is_text(shape, |text| LEGACY_SHAPES.contains(&text)))
        && has(stored, "avatarColor", |color| is_text(color, |text| LEGACY_COLORS.contains(&text)))
}

pub fn read_legacy(state: &Value, hidden: &[bool]) -> Outcome {
    let corrupt = || Failure::text("error.agent.stateCorrupt");
    let stored = state.get("bots").and_then(Value::as_array).ok_or_else(corrupt)?;
    if !state.get("examplesInitialized").is_some_and(Value::is_boolean) {
        return Err(corrupt());
    }
    if stored.iter().any(|agent| agent.get("role").is_some()) {
        return Err(Failure::text("error.agent.oldRoleField"));
    }
    let stored: Vec<&Agent> = stored.iter().map(|agent| agent.as_object().ok_or_else(corrupt)).collect::<Outcome<_>>()?;
    let version = state.get("version").and_then(Value::as_f64);
    let mut agents: Vec<Agent> = if version == Some(1.0) && stored.iter().all(|agent| is_first_version(agent)) {
        stored.into_iter().map(migrated).collect()
    } else if version == Some(2.0) && stored.iter().zip(hidden).all(|(agent, hidden)| is_stored(agent, *hidden)) {
        stored.into_iter().cloned().map(normalized).collect::<Outcome<_>>()?
    } else {
        return Err(corrupt());
    };
    let mut ids: Vec<&str> = agents.iter().map(|agent| text(agent, "id")).collect();
    ids.sort_unstable();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(Failure::text("error.agent.duplicateIds"));
    }
    let mut sessions = Vec::new();
    for agent in agents.iter_mut().filter(|agent| !text(agent, "threadId").is_empty()) {
        let thread_id = json!(format!("openbot-thread-{}", text(agent, "id")));
        sessions.push(json!({
            "threadId": thread_id,
            "provider": agent["provider"],
            "externalSessionId": agent["threadId"],
            "model": agent["model"],
            "effort": agent["reasoningEffort"],
        }));
        agent.insert("threadId".to_string(), thread_id);
    }
    Ok(json!({ "agents": agents, "sessions": sessions }))
}

pub fn receipt(stored: &Value, source: &str) -> Outcome {
    let field = |record: &Value, key: &str, old_key: &str| {
        record.get(key).filter(|value| !value.is_null()).or_else(|| record.get(old_key)).cloned()
    };
    let result = stored.get("result").unwrap_or(&Value::Null);
    let agent = match field(result, "agent", "bot") {
        Some(Value::Object(agent)) if is_stored(&agent, true) => normalized(agent).ok(),
        _ => None,
    };
    let same_source = field(stored, "sourceAgentId", "sourceBotId").is_some_and(|id| id == source);
    match agent.filter(|_| same_source) {
        Some(agent) => Ok(json!({ "agent": agent, "layout": result.get("layout") })),
        None => Err(Failure::message("The agent duplication receipt is invalid.")),
    }
}

#[derive(Default)]
pub struct Profile<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub title: &'a str,
    pub description: &'a str,
}

pub fn new_agent(profile: &Profile, agents: &str) -> Outcome<Agent> {
    let Profile { id, name, title, description } = profile;
    check_id(id)?;
    let agent = json!({
        "id": id,
        "name": name,
        "title": title,
        "description": description,
        "notifications": true,
        "provider": DEFAULT_PROVIDER,
        "model": PROVIDER_MODELS[0].1,
        "reasoningEffort": "low",
        "access": "full",
        "computerUse": true,
        "threadId": null,
        "workspacePath": format!("{agents}/{id}"),
        "preview": NO_PREVIEW,
        "updatedAt": null,
        "avatarSeed": id,
        "avatarHue": null,
        "avatarUrl": null,
    });
    Ok(serde_json::from_value(agent)?)
}

pub fn local_agent(id: &str, name: Option<&str>, title: Option<&str>, agents: &str) -> Outcome<Agent> {
    let name = name.map_or_else(|| title_from_id(id), str::to_string);
    let title = title.unwrap_or("Local teammate");
    new_agent(&Profile { id, name: &name, title, ..Profile::default() }, agents)
}

fn is_blank(letter: char) -> bool {
    is_js_space(letter) || letter == '\u{85}'
}

fn fitting<'a>(text: &'a str, limit: usize, message: &str) -> Outcome<&'a str> {
    let text = text.trim_matches(is_blank);
    require(utf16_len(text) <= limit, message)?;
    Ok(text)
}

fn agent_name(name: &str) -> Outcome<&str> {
    let name = fitting(name, limits::AGENT_NAME, "Agent name is too long.")?;
    require(!name.is_empty(), "Agent name is required.")?;
    Ok(name)
}

fn agent_description(description: &str) -> Outcome<&str> {
    fitting(description, limits::AGENT_DESCRIPTION, "Agent description is too long.")
}

fn nearest_hue(color: &str) -> Value {
    let channel = |start: usize| {
        let digits = color.get(start..start + 2).unwrap_or("");
        f64::from(u8::from_str_radix(digits, 16).unwrap_or(0)) / 255.0
    };
    let (red, green, blue) = (channel(1), channel(3), channel(5));
    let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
    let spread = most - least;
    if spread == 0.0 || spread / (1.0 - (most + least - 1.0).abs()) < LEAST_SATURATION {
        return Value::Null;
    }
    let sector = if most == red {
        ((green - blue) / spread + 6.0) % 6.0
    } else if most == green {
        (blue - red) / spread + 2.0
    } else {
        (red - green) / spread + 4.0
    };
    let distance = |hue: i64| {
        let apart = (sector * 60.0 - hue as f64).abs();
        apart.min(360.0 - apart)
    };
    let nearer = |best: i64, hue: i64| if distance(hue) < distance(best) { hue } else { best };
    json!(AVATAR_HUES.into_iter().reduce(nearer))
}

pub fn create(input: &Agent, agents: &str) -> Outcome<Agent> {
    let name = agent_name(text(input, "name"))?;
    let description = agent_description(text(input, "description"))?;
    require(has(input, "avatarSeed", is_avatar_seed), "Invalid avatar seed.")?;
    require(has(input, "avatarHue", is_hue_or_null), "Invalid avatar hue.")?;
    require(is_missing_or(input, "avatarColor", is_color_or_null), "Invalid avatar color.")?;
    let id = format!("agent-{}", clock::uuid());
    let mut agent = new_agent(&Profile { id: &id, name, title: "", description }, agents)?;
    agent.insert("avatarSeed".to_string(), input["avatarSeed"].clone());
    agent.insert("avatarHue".to_string(), input["avatarHue"].clone());
    set_color(&mut agent, input.get("avatarColor"), false);
    Ok(agent)
}

fn is_color_or_null(value: &Value) -> bool {
    value.is_null() || is_color(value)
}

fn set_color(agent: &mut Agent, color: Option<&Value>, hue_changed: bool) {
    if let Some(Value::String(color)) = color {
        agent.insert("avatarColor".to_string(), json!(color));
        agent.insert("avatarHue".to_string(), nearest_hue(color));
    } else if hue_changed || color.is_some() {
        agent.shift_remove("avatarColor");
    }
}

fn is_same(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left.and_then(Value::as_f64), right.and_then(Value::as_f64)) {
        (Some(left), Some(right)) => left == right,
        _ => left == right,
    }
}

struct Change<'a> {
    before: &'a Agent,
    input: &'a Agent,
    after: Agent,
}

impl Change<'_> {
    fn set(&mut self, key: &str, value: Value) {
        self.after.insert(key.to_string(), value);
    }

    fn unset(&mut self, key: &str) {
        self.after.shift_remove(key);
    }

    fn differs(&self, keys: &[&str]) -> bool {
        keys.iter().any(|key| !is_same(self.after.get(*key), self.before.get(*key)))
    }

    fn take(&mut self, key: &str, check: Check, message: &str) -> Outcome<bool> {
        let Some(value) = self.input.get(key) else {
            return Ok(false);
        };
        require(check(value), message)?;
        self.set(key, value.clone());
        Ok(true)
    }

    fn take_or_unset(&mut self, key: &str, check: Check, message: &str) -> Outcome<bool> {
        if self.input.get(key).is_some_and(Value::is_null) {
            self.unset(key);
            return Ok(true);
        }
        self.take(key, check, message)
    }

    fn profile(&mut self) -> Outcome<()> {
        if self.input.contains_key("name") {
            self.set("name", json!(agent_name(text(self.input, "name"))?));
        }
        if self.input.contains_key("title") {
            let title = fitting(text(self.input, "title"), limits::AGENT_TITLE, "Agent title is too long.")?;
            self.set("title", json!(title));
        }
        if self.input.contains_key("description") {
            self.set("description", json!(agent_description(text(self.input, "description"))?));
        }
        Ok(())
    }

    fn permissions(&mut self) -> Outcome<()> {
        self.take("notifications", |_| true, "")?;
        self.take("provider", is_provider, "Invalid agent provider.")?;
        self.take("model", is_model, "Invalid agent model.")?;
        self.take("reasoningEffort", is_effort, "Invalid reasoning effort.")?;
        self.take("access", is_access, "Invalid agent access.")?;
        for key in ["additionalFolders", "excludedFolders"] {
            self.take(key, are_folders, "Invalid agent folders.")?;
            if self.after.get(key).and_then(Value::as_array).is_some_and(Vec::is_empty) {
                self.unset(key);
            }
        }
        self.take("computerUse", Value::is_boolean, "Invalid Computer Use value.")?;
        self.take_or_unset("allowAutomation", Value::is_boolean, "Invalid automation value.")?;
        self.take_or_unset("allowNewChat", Value::is_boolean, "Invalid new chat value.")?;
        if self.take("memory", Value::is_boolean, "Invalid memory value.")? && js_truthy(self.after.get("memory")) {
            self.unset("memory");
        }
        self.take_or_unset("quickAcknowledgement", Value::is_boolean, "Invalid quick acknowledgement value.")?;
        Ok(())
    }

    fn browser(&mut self) -> Outcome<()> {
        if self.take("ownBrowserSession", Value::is_boolean, "Invalid browser session value.")? {
            self.unset("browserProfileId");
        }
        self.take_or_unset("browserProfileId", is_browser_profile, "Invalid browser profile.")?;
        if self.input.get("browserProfileId").is_some_and(Value::is_string) {
            self.set("ownBrowserSession", json!(true));
        }
        Ok(())
    }

    fn speed(&mut self) -> Outcome<()> {
        let message = "Invalid fast mode value.";
        let given = self.take("fastMode", Value::is_boolean, message)?;
        if !given && self.differs(&["provider"]) && js_truthy(self.after.get("fastMode")) {
            self.set("fastMode", json!(false));
        }
        require(is_missing_or(self.input, "ultrafast", |value| value.is_boolean()), message)?;
        require(given || !self.input.contains_key("ultrafast"), message)?;
        let ultrafast = if given { js_truthy(self.input.get("ultrafast")) } else { self.after.contains_key("ultrafast") };
        if !(ultrafast && js_truthy(self.after.get("fastMode"))) {
            self.unset("ultrafast");
        } else if given {
            self.set("ultrafast", json!(true));
        }
        Ok(())
    }

    fn models(&mut self) -> Outcome<()> {
        let given = self.take_or_unset("providerAccountId", is_account, "Invalid provider account.")?;
        if text(&self.after, "providerAccountId") == DEFAULT_ACCOUNT && given || !given && self.differs(&["provider"]) {
            self.unset("providerAccountId");
        }
        self.take_or_unset("busyMessageMode", is_busy_mode, "Invalid busy message mode.")?;
        self.take_or_unset("taskLimit", is_task_limit, "Invalid task limit.")?;
        self.take_or_unset("backupModels", are_backup_models, "Invalid backup models.")?;
        Ok(())
    }

    fn look(&mut self) -> Outcome<()> {
        self.take("avatarSeed", is_avatar_seed, "Invalid avatar seed.")?;
        self.take("avatarHue", is_hue_or_null, "Invalid avatar hue.")?;
        let color = self.input.get("avatarColor");
        require(color.is_none_or(is_color_or_null), "Invalid avatar color.")?;
        let hue_changed = self.differs(&["avatarHue"]);
        set_color(&mut self.after, color, hue_changed);
        self.take_or_unset("chatColor", is_color, "Invalid chat color.")?;
        self.take_or_unset("liveVoice", is_live_voice, "Invalid live voice.")?;
        self.take_or_unset("spokenVoice", is_speech_voice, "Invalid spoken voice.")?;
        Ok(())
    }

    fn runtime(&mut self) -> Outcome<()> {
        let account_changed = self.differs(&["provider", "providerAccountId"]);
        let model_changed = account_changed || self.differs(&["model"]);
        if !self.take_or_unset("usageLimitReturn", is_usage_limit_return, "Invalid usage limit model.")? && model_changed {
            self.unset("usageLimitReturn");
        }
        if !self.take_or_unset("pendingRuntime", is_pending_runtime, "Invalid pending runtime.")? && account_changed {
            self.unset("pendingRuntime");
        }
        if !self.take_or_unset("pinnedAccountId", is_account, "Invalid pinned account.")? && account_changed {
            let account = self.after.get("providerAccountId").and_then(Value::as_str).unwrap_or(DEFAULT_ACCOUNT);
            if text(&self.after, "pinnedAccountId") != account {
                self.unset("pinnedAccountId");
            }
        }
        Ok(())
    }

    fn model_change(&self, initiating: Option<&str>) -> Option<Value> {
        let keys = ["provider", "model", "reasoningEffort"];
        let choice = |agent: &Agent| json!({ keys[0]: agent.get(keys[0]), keys[1]: agent.get(keys[1]), keys[2]: agent.get(keys[2]) });
        initiating.filter(|_| self.differs(&keys)).map(|initiating| {
            json!({
                "initiatingAgentId": initiating,
                "targetAgentId": self.before.get("id"),
                "previous": choice(self.before),
                "next": choice(&self.after),
            })
        })
    }

    fn in_stored_order(&mut self) -> Agent {
        let kept = self.before.keys().filter_map(|key| self.after.shift_remove_entry(key));
        let mut agent: Agent = kept.collect();
        agent.append(&mut self.after);
        agent
    }
}

pub fn update(agent: &Agent, input: &Agent, initiating: Option<&str>) -> Outcome {
    let mut change = Change { before: agent, input, after: agent.clone() };
    change.profile()?;
    change.permissions()?;
    change.browser()?;
    change.speed()?;
    change.models()?;
    change.look()?;
    change.runtime()?;
    change.set("updatedAt", json!(clock::now_iso()));
    let model_change = change.model_change(initiating);
    let event = if model_change.is_some() { "agent.model-changed" } else { "agent.updated" };
    Ok(json!({ "agent": change.in_stored_order(), "event": event, "change": model_change }))
}

pub fn reviewed(agent: &Agent, draft: &Agent) -> Agent {
    let mut next = agent.clone();
    for key in ["name", "title", "description", "avatarSeed", "avatarHue"] {
        next.insert(key.to_string(), draft.get(key).cloned().unwrap_or(Value::Null));
    }
    next.insert("avatarUrl".to_string(), Value::Null);
    next.insert("updatedAt".to_string(), json!(clock::now_iso()));
    if !is_same(next.get("avatarHue"), agent.get("avatarHue")) {
        next.shift_remove("avatarColor");
    }
    next
}

pub fn with_overrides(agent: Option<Agent>, id: &str, overrides: &Value, reset: Option<&str>) -> Outcome<Agent> {
    if !are_setting_overrides(overrides) {
        return Err(Failure::text("error.provider.sessionSettingInvalid"));
    }
    let mut agent = agent.ok_or_else(|| Failure::text_with("error.agent.unknown", json!({ "id": id })))?;
    agent.insert("sessionSettingOverrides".to_string(), overrides.clone());
    if let Some(reset) = reset.filter(|reset| !reset.is_empty()) {
        let mut resets = agent.get("sessionSettingResets").and_then(Value::as_array).cloned().unwrap_or_default();
        if !resets.iter().any(|identity| identity == reset) {
            resets.push(json!(reset));
        }
        agent.insert("sessionSettingResets".to_string(), Value::Array(resets));
    }
    Ok(agent)
}

fn without_copy_mark(name: &str) -> &str {
    static MARK: OnceLock<Regex> = OnceLock::new();
    let mark = MARK.get_or_init(|| Regex::new("(?i) copy(?: [0-9]+)?$").expect("the pattern is valid"));
    let base = mark.find(name).map_or(name, |found| name[..found.start()].trim_matches(is_blank));
    if base.is_empty() { name } else { base }
}

pub fn duplicate_name(name: &str, names: &[&str]) -> Outcome<String> {
    let base = without_copy_mark(name.trim_matches(is_blank));
    let taken: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    (1..=limits::HOST_AGENTS + 1)
        .map(|number| {
            let mark = if number == 1 { " copy".to_string() } else { format!(" copy {number}") };
            let base = utf16_slice(base, 0, limits::AGENT_NAME - mark.len());
            format!("{}{mark}", base.trim_end_matches(is_blank))
        })
        .find(|name| !taken.contains(&name.to_lowercase()))
        .ok_or_else(unusable)
}

pub fn duplicate(source: &Agent, names: &[&str], agents: &str, avatar: Option<&Avatar>) -> Outcome<Agent> {
    let id = format!("agent-{}", clock::uuid());
    let name = duplicate_name(text(source, "name"), names)?;
    let (title, description) = (text(source, "title"), text(source, "description"));
    let mut copy = new_agent(&Profile { id: &id, name: &name, title, description }, agents)?;
    let copied = [
        "notifications", "provider", "model", "reasoningEffort", "sessionSettingOverrides", "access",
        "additionalFolders", "excludedFolders", "computerUse", "memory", "busyMessageMode", "taskLimit",
        "backupModels", "browserProfileId", "avatarSeed", "avatarHue", "avatarColor", "chatColor", "liveVoice",
        "spokenVoice",
    ];
    for key in copied {
        if let Some(value) = source.get(key) {
            copy.insert(key.to_string(), value.clone());
        }
        if key == "browserProfileId" && copy.contains_key(key) {
            copy.insert("ownBrowserSession".to_string(), json!(true));
        }
    }
    if let Some(avatar) = avatar {
        copy.insert("avatarUrl".to_string(), json!(avatar_url(&id, &avatar.version, &avatar.mime_type)));
    }
    Ok(copy)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnclaimedThread {
    thread_id: String,
    agent_id: String,
}

pub fn adopt_threads(threads: Vec<UnclaimedThread>, mut agents: Vec<Agent>) -> Outcome {
    let mut unclaimed = 0;
    for UnclaimedThread { thread_id, agent_id } in &threads {
        let ids: Vec<&str> = agents.iter().map(|agent| text(agent, "id")).collect();
        let owner = same_agent(&ids, agent_id).and_then(|id| ids.iter().position(|known| *known == id));
        match owner.filter(|index| text(&agents[*index], "threadId").is_empty()) {
            Some(index) => drop(agents[index].insert("threadId".to_string(), json!(thread_id))),
            None => unclaimed += 1,
        }
    }
    let adopted = threads.len() - unclaimed;
    Ok(json!({ "agents": agents, "adopted": adopted, "unclaimed": unclaimed }))
}
