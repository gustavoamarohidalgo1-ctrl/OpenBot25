use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

const DETACHED_QUESTION_RESTART_HOLD_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
const VAULT_LOGIN_ADD_FIELDS: &str = r#"A new login needs website and password. When you do not have the password, call request_vault_item kind=login."#;
const CODE_FIELDS_TEXT: &str = r#"A code field has autocomplete="one-time-code", or is a text, tel, or number input with a word such as otp, totp, authentication code, or verification code in its id, name, aria-label, placeholder, title, or label, or a field named "code" or "passcode" whose form, or the nearest part of the page around it, shows text that names an authenticator app and no email or SMS. Its name and label have no backup, recovery, mail, phone, SMS, name, label, promo, coupon, voucher, discount, gift, invite, referral, zip, postal, country, card, CVC, CVV, or CSC word."#;
const VAULT_TWO_STEP_KEY_INVALID: &str = r#"twoStepKey is not an authenticator setup key. Give the base32 key (at least 16 characters) or the otpauth://totp/ link that the site shows with its QR code."#;
const VAULT_CARD_ADD_REFUSED: &str = r#"You cannot add a card: its number comes only from the user. Call request_vault_item kind=card. In a Slack, Discord or Telegram chat, ask the user to add it in Server settings > Vault."#;

static INSTANCES: LazyLock<Mutex<HashMap<u64, FlowState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, FlowState>>, String> {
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

fn array<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)
}

fn text<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn opt_text(input: &Map<String, Value>, key: &str) -> Option<String> {
    input
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn flag(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}


fn opt_number(input: &Map<String, Value>, key: &str) -> Option<f64> {
    input.get(key).and_then(Value::as_f64)
}

fn number(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    input.get(key).and_then(Value::as_f64).ok_or_else(invalid)
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(_) => true,
    }
}

fn js_falsy(value: Option<&Value>) -> bool {
    !js_truthy(value)
}

fn id_key(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(format!("s:{text}")),
        Value::Number(number) => Some(format!("n:{number}")),
        _ => None,
    }
}

fn input_id_key(input: &Map<String, Value>, key: &str) -> Result<String, String> {
    id_key(input.get(key).ok_or_else(invalid)?).ok_or_else(invalid)
}

fn owner_card_key_is_of_turn(key: &str, thread_id: &str, turn_id: &str) -> bool {
    serde_json::from_str::<Vec<Value>>(key).is_ok_and(|parts| {
        parts.get(1).and_then(Value::as_str) == Some(thread_id)
            && parts.get(2).and_then(Value::as_str) == Some(turn_id)
    })
}

fn held_takeover_key(tab_id: &str, thread_id: &str) -> String {
    serde_json::to_string(&json!([tab_id, thread_id])).unwrap_or_default()
}

fn rounded_credits(total: f64) -> f64 {
    (total * 1000.0 + 0.5).floor() / 1000.0
}

fn number_value(value: f64) -> Value {
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}



fn key_values(input: &Map<String, Value>, key: &str) -> Vec<String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn positional(input: &Map<String, Value>, keys: &[&str]) -> Result<Map<String, Value>, String> {
    if let Some(Value::Array(items)) = input.get("v") {
        let mut out = Map::new();
        for (key, value) in keys.iter().zip(items.iter()) {
            if !value.is_null() {
                out.insert((*key).to_string(), value.clone());
            }
        }
        return Ok(out);
    }
    Ok(input.clone())
}

fn row_str(row: &[Value], index: usize) -> String {
    row.get(index).and_then(Value::as_str).unwrap_or("").to_string()
}

fn row_opt_str(row: &[Value], index: usize) -> Option<String> {
    row.get(index).and_then(Value::as_str).map(str::to_string)
}

fn row_bool(row: &[Value], index: usize) -> bool {
    row.get(index).and_then(Value::as_bool).unwrap_or(false)
}

fn row_num(row: &[Value], index: usize) -> Option<f64> {
    row.get(index).and_then(Value::as_f64)
}

fn row_id(row: &[Value], index: usize) -> Result<Value, String> {
    row.get(index).cloned().ok_or_else(invalid)
}

fn parse_holder_call(value: &Value) -> Option<OwnerCallRecord> {
    let row = value.as_array()?;
    let provider_request_id = row.get(1)?.clone();
    let provider_request_key = id_key(&provider_request_id)?;
    Some(OwnerCallRecord {
        waiting: row.first().and_then(Value::as_bool).unwrap_or(false),
        provider_request_key,
    })
}

fn parse_credits_hold(value: &Value) -> Option<CreditsHoldRecord> {
    if value.is_null() {
        return None;
    }
    Some(CreditsHoldRecord { call: value.clone() })
}

fn action_keys(action: &str) -> Option<&'static [&'static str]> {
    let keys: &'static [&'static str] = match action {
        "setHeldTakeover" => &["tabId", "threadId", "turnId", "result"],
        "takeHeldTakeover" => &["tabId", "threadId", "turnId"],
        "setHeldOwnerAnswer" => &["key", "answer"],
        "takeHeldOwnerAnswer" | "deleteHeldOwnerAnswer" => &["key"],
        "takeHandedOverCall" => &["requestId"],
        "addHandedOverCall" => &["requestId"],
        "hasAttentionFor" | "waitsFor" => &["agentId"],
        "waitsForPerson" => &["agentId", "turnId"],
        "hasAttentionForTurn" => &["threadId", "turnId"],
        "browserTakeoverBlocks" => &["agentId", "threadId", "tabId"],
        "hasDetachedQuestionHoldingRestart" => &["nowMs"],
        "asksUserInTurn" | "releaseForUserMessage" => &["agentId", "publicThreadId", "turnId"],
        "closeDetachedForUserMessage" | "expireDetached" => &["agentId", "publicThreadId"],
        "clearPrompts" | "clearBrowserTakeovers" | "clearApprovals" => &["clientPresent"],
        "clearForTurn" => &["threadId", "turnId", "completed"],
        "detachPromptsOf" => &["provider"],
        "creditsHoldRecheckTargets" => &[],
        "creditsHoldGroup" => &["agentId", "threadId", "turnId"],
        "creditsHoldSummary" => &[
            "agentId", "threadId", "turnId", "balance", "walletAllowed", "canEnable",
        ],
        "creditsHoldOutcome" => &["agentId", "threadId", "turnId", "balance"],
        "approvalRespond" => &["requestId", "decision", "choiceModel", "responderPresent", "responderOwner", "responderPhone"],
        "creditsHoldStart" => &["requestId", "agentId", "action", "automatic", "responder", "responderPresent", "canAdminister", "owner"],
        "autoApprove" => &["workspaceSandboxed", "policyAllows"],
        "surfaceBrowserTakeover" => &[
            "tabId",
            "rawThreadId",
            "publicThreadId",
            "turnId",
            "tool",
            "subagent",
            "messagingRequest",
            "tabHttpSignIn",
            "reason",
        ],
        "takeoverWaitSchedule" => &["releaseAt", "nowMs", "answerBeforeMs"],
        "takeoverResolvePlan" => &["requestId", "decision", "signInArrived"],
        "takeoverRespondPlan" => &["requestId", "decision", "fromMember"],
        "takeoverSecretStart" => &["requestId", "agentId"],
        "clearTakeoverStateForMissingTabs" => &["tabIds"],
        "surfaceDynamicPrompt" => &[
            "hasThreadId",
            "hasTurnId",
            "hasAgentId",
            "hasPublicThreadId",
            "problem",
            "messagingThread",
            "messagingRequestTurn",
            "requestId",
            "agentId",
            "publicThreadId",
            "turnId",
            "questions",
            "subagent",
        ],
        "surfacePrompt" => &[
            "hasThreadId",
            "hasTurnId",
            "hasAgentId",
            "questionsValid",
            "messagingThread",
            "messagingRequestTurn",
            "requestId",
            "agentId",
            "publicThreadId",
            "turnId",
            "questions",
        ],
        "surfaceUiBlock" => &[
            "hasThreadId",
            "hasTurnId",
            "hasAgentId",
            "hasPublicThreadId",
            "hasUiBlock",
            "validQuestions",
            "messagingThread",
            "messagingRequestTurn",
            "autoPresent",
            "blockVault",
            "blockApiKey",
            "blockLocation",
            "anySecret",
            "detachPresent",
            "answerBeforePresent",
            "requestId",
            "agentId",
            "publicThreadId",
            "turnId",
            "questions",
            "subagent",
        ],
        "surfaceMcpElicitation" => &[
            "hasOwner",
            "hasQuestions",
            "consentWithoutAsking",
            "messagingThread",
            "messagingRequestTurn",
            "requestId",
            "agentId",
            "publicThreadId",
            "turnId",
            "questions",
        ],
        "detachDelay" => &["userAnswerLimitMs", "detachAfterMs", "answerBeforeMs"],
        "limitQuestionPlan" => &["anySecret", "hasDetach"],
        "cancelRequestPlan" => &[
            "requestId",
            "providerStoppedWaiting",
            "detachOk",
            "promptForClient",
            "promptDetached",
        ],
        "toolAnswer" => &["decision", "responder", "choice"],
        "ownerCardCall" => &["approval", "params", "answerBeforePresent", "dynamic"],
        "enteredVaultItem" => &["kind", "values"],
        "vaultChange" => &["args", "twoStepKeyInvalid", "urlOrigin", "urlHttp", "urlHostname"],
        "fillVaultBegin" => &[
            "tabId",
            "origin",
            "loginId",
            "agentScriptedOrigin",
            "withCode",
            "vaultFillable",
            "kind",
            "note",
        ],
        "fillLoginChoice" => &["candidates", "loginId", "username", "kind"],
        "fillVaultChoose" => &[
            "chosen",
            "otherAccount",
            "several",
            "unknown",
            "loginId",
            "otherLogins",
            "hasSecret",
            "kind",
            "listUnread",
            "withCode",
            "hasCode",
        ],
        _ => return None,
    };
    Some(keys)
}

fn valid_media_spec_text(text: &str) -> bool {
    !text.is_empty() && text.len() <= 16 && text.chars().all(|c| c.is_ascii_alphanumeric() || c == ':' || c == '.')
}

fn valid_media_model(text: &str) -> bool {
    let bytes = text.as_bytes();
    let Some(first) = bytes.first() else { return false; };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return false;
    }
    text.len() <= 80 && bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'.' || *b == b'-')
}

fn nullable_media_spec(value: Option<&Value>) -> Result<Option<Value>, String> {
    match value {
        None | Some(Value::Null) => Ok(Some(Value::Null)),
        Some(Value::String(text)) if valid_media_spec_text(text) => Ok(Some(Value::String(text.clone()))),
        _ => Err(invalid()),
    }
}

fn parse_media_choice(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let model = record.get("model")?.as_str()?;
    if !valid_media_model(model) {
        return None;
    }
    let audio = record.get("audio")?.as_bool()?;
    let aspect = nullable_media_spec(record.get("aspect")).ok()??;
    let resolution = nullable_media_spec(record.get("resolution")).ok()??;
    let duration = match record.get("duration") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::Number(number)) => {
            let value = number.as_f64()?;
            if value.fract() != 0.0 || !(1.0..=600.0).contains(&value) {
                return None;
            }
            Value::from(value as i64)
        }
        _ => return None,
    };
    Some(json!({
        "model": model,
        "aspect": aspect,
        "resolution": resolution,
        "duration": duration,
        "audio": audio
    }))
}

fn entered_expiry(text: &str) -> (Value, Value) {
    let trimmed = text.trim();
    let parse_part = |part: &str, min_len: usize, max_len: usize| -> Option<i64> {
        let part = part.trim();
        if !(min_len..=max_len).contains(&part.len()) || !part.chars().all(|ch| ch.is_ascii_digit()) {
            return None;
        }
        part.parse::<i64>().ok()
    };
    let Some((month_text, year_text)) = trimmed.split_once('/') else {
        return (Value::String("NaN".to_string()), Value::String("NaN".to_string()));
    };
    if year_text.contains('/') {
        return (Value::String("NaN".to_string()), Value::String("NaN".to_string()));
    }
    let (Some(month), Some(year_raw)) = (parse_part(month_text, 1, 2), parse_part(year_text, 2, 4)) else {
        return (Value::String("NaN".to_string()), Value::String("NaN".to_string()));
    };
    let year_trim = year_text.trim().len();
    if year_trim != 2 && year_trim != 4 {
        return (Value::String("NaN".to_string()), Value::String("NaN".to_string()));
    }
    let year = if year_raw < 100 && year_trim == 2 { 2000 + year_raw } else { year_raw };
    (Value::from(month), Value::from(year))
}

fn approval_reply(method: &str, permissions: &Value, accept: bool, rejection: &str) -> Value {
    if method == "item/permissions/requestApproval" {
        if accept {
            json!({"permissions": permissions, "scope": "turn"})
        } else {
            json!({"permissions": {}, "scope": "turn"})
        }
    } else if method == "applyPatchApproval" || method == "execCommandApproval" {
        if accept {
            json!({"decision": "approved"})
        } else {
            json!({"decision": {"denied": {"rejection": rejection}}})
        }
    } else if accept {
        json!({"decision": "accept"})
    } else {
        json!({"decision": "decline"})
    }
}

#[derive(Clone)]
struct PromptRecord {
    key_value: Value,
    key: String,
    agent_id: String,
    thread_id: String,
    turn_id: String,
    response_kind: String,
    params_thread_id: Option<String>,
    params_turn_id: Option<String>,
    saving: bool,
    detached: bool,
    detached_at: Option<f64>,
    subagent: bool,
    auto_answer: bool,
    has_detach: bool,
    provider: String,
    client_match: bool,
}

impl PromptRecord {
    fn parse(value: &Value) -> Result<Self, String> {
        let record = object(value)?;
        let key_value = record.get("key").cloned().ok_or_else(invalid)?;
        let key = id_key(&key_value).ok_or_else(invalid)?;
        Ok(Self {
            key_value,
            key,
            agent_id: text(record, "agentId")?.to_string(),
            thread_id: text(record, "threadId")?.to_string(),
            turn_id: text(record, "turnId")?.to_string(),
            response_kind: text(record, "responseKind")?.to_string(),
            params_thread_id: opt_text(record, "paramsThreadId"),
            params_turn_id: opt_text(record, "paramsTurnId"),
            saving: flag(record, "saving")?,
            detached: flag(record, "detached")?,
            detached_at: opt_number(record, "detachedAt"),
            subagent: flag(record, "subagent")?,
            auto_answer: flag(record, "autoAnswer")?,
            has_detach: flag(record, "hasDetach")?,
            provider: opt_text(record, "provider").unwrap_or_default(),
            client_match: flag(record, "clientMatch")?,
        })
    }

    fn outlives_turn(&self) -> bool {
        self.detached || self.subagent
    }

    fn closes_for_user_message(&self, agent_id: &str, public_thread_id: &str, turn_id: &str) -> bool {
        self.agent_id == agent_id
            && self.thread_id == public_thread_id
            && self.turn_id == turn_id
            && !self.saving
            && !self.detached
            && self.response_kind != "mcp-elicitation"
    }
}

#[derive(Clone)]
struct OwnerCallRecord {
    waiting: bool,
    provider_request_key: String,
}

impl OwnerCallRecord {
    fn parse(value: &Value) -> Option<Self> {
        let record = value.as_object()?;
        let provider_request_id = record.get("providerRequestId")?.clone();
        let provider_request_key = id_key(&provider_request_id)?;
        Some(Self {
            waiting: record.get("waiting").and_then(Value::as_bool).unwrap_or(false),
            provider_request_key,
        })
    }
}

#[derive(Clone)]
struct CreditsHoldRecord {
    call: Value,
}

impl CreditsHoldRecord {
    fn parse(value: &Value) -> Option<Self> {
        let record = value.as_object()?;
        let call = record.get("call")?.clone();
        Some(Self { call })
    }
}

#[derive(Clone)]
struct ApprovalRecord {
    key_value: Value,
    key: String,
    id: Value,
    agent_id: String,
    thread_id: String,
    turn_id: String,
    method: String,
    permissions: Value,
    params_thread_id: Option<String>,
    params_conversation_id: Option<String>,
    params_turn_id: Option<String>,
    owner_only: bool,
    needs_phone: bool,
    has_media: bool,
    media_models: HashSet<String>,
    has_credits_hold: bool,
    credits_hold: Option<CreditsHoldRecord>,
    owner_call: Option<OwnerCallRecord>,
    client_match: bool,
}

impl ApprovalRecord {
    fn parse(value: &Value) -> Result<Self, String> {
        let record = object(value)?;
        let key_value = record.get("key").cloned().ok_or_else(invalid)?;
        let key = id_key(&key_value).ok_or_else(invalid)?;
        let id = record.get("id").cloned().unwrap_or_else(|| key_value.clone());
        let media_models = record
            .get("mediaModels")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect::<HashSet<_>>()
            })
            .unwrap_or_default();
        Ok(Self {
            key_value,
            key,
            id,
            agent_id: text(record, "agentId")?.to_string(),
            thread_id: text(record, "threadId")?.to_string(),
            turn_id: text(record, "turnId")?.to_string(),
            method: text(record, "method")?.to_string(),
            permissions: record
                .get("permissions")
                .cloned()
                .unwrap_or_else(|| json!({})),
            params_thread_id: opt_text(record, "paramsThreadId"),
            params_conversation_id: opt_text(record, "paramsConversationId"),
            params_turn_id: opt_text(record, "paramsTurnId"),
            owner_only: flag(record, "ownerOnly")?,
            needs_phone: flag(record, "needsPhone")?,
            has_media: flag(record, "hasMedia")?,
            media_models,
            has_credits_hold: flag(record, "hasCreditsHold")?,
            credits_hold: record.get("creditsHold").and_then(CreditsHoldRecord::parse),
            owner_call: record.get("ownerCall").and_then(OwnerCallRecord::parse),
            client_match: flag(record, "clientMatch")?,
        })
    }

    fn params_thread_value(&self) -> Option<&str> {
        self.params_thread_id
            .as_deref()
            .or(self.params_conversation_id.as_deref())
    }

}

#[derive(Clone)]
struct TakeoverRecord {
    key_value: Value,
    key: String,
    id: Value,
    provider_request_key: String,
    client_match: bool,
    agent_id: String,
    thread_id: String,
    turn_id: String,
    tab_id: String,
    params_thread_id: String,
    params_turn_id: String,
    params_tool: String,
    request_reason: Option<String>,
    submitting: bool,
    person_completed: bool,
    member_completed: bool,
    person_cancelled: bool,
    vault_not_saved: bool,
    detached: bool,
    released: Option<Value>,
    subagent: bool,
    has_secret: bool,
}

impl TakeoverRecord {
    fn parse(value: &Value) -> Result<Self, String> {
        let record = object(value)?;
        let key_value = record.get("key").cloned().ok_or_else(invalid)?;
        let key = id_key(&key_value).ok_or_else(invalid)?;
        let id = record.get("id").cloned().unwrap_or_else(|| key_value.clone());
        let provider_request_id = record.get("providerRequestId").cloned().ok_or_else(invalid)?;
        let provider_request_key = id_key(&provider_request_id).ok_or_else(invalid)?;
        let released = match record.get("released") {
            Some(Value::Null) | None => None,
            Some(value) => Some(value.clone()),
        };
        Ok(Self {
            key_value,
            key,
            id,
            provider_request_key,
            client_match: flag(record, "clientMatch")?,
            agent_id: text(record, "agentId")?.to_string(),
            thread_id: text(record, "threadId")?.to_string(),
            turn_id: text(record, "turnId")?.to_string(),
            tab_id: text(record, "tabId")?.to_string(),
            params_thread_id: text(record, "paramsThreadId")?.to_string(),
            params_turn_id: text(record, "paramsTurnId")?.to_string(),
            params_tool: text(record, "paramsTool")?.to_string(),
            request_reason: opt_text(record, "requestReason"),
            submitting: flag(record, "submitting")?,
            person_completed: flag(record, "personCompleted")?,
            member_completed: flag(record, "memberCompleted")?,
            person_cancelled: flag(record, "personCancelled")?,
            vault_not_saved: flag(record, "vaultNotSaved")?,
            detached: flag(record, "detached")?,
            released,
            subagent: flag(record, "subagent")?,
            has_secret: flag(record, "hasSecret")?,
        })
    }

}

#[derive(Clone)]
struct HeldTakeover {
    tab_id: String,
    thread_id: String,
    turn_id: String,
    result: Value,
}

#[derive(Clone)]
struct HeldOwnerAnswer {
    answer: Value,
}

struct FlowState {
    prompts: IndexMap<String, PromptRecord>,
    approvals: IndexMap<String, ApprovalRecord>,
    takeovers: IndexMap<String, TakeoverRecord>,
    held_takeovers: IndexMap<String, HeldTakeover>,
    held_owner_answers: IndexMap<String, HeldOwnerAnswer>,
    handed_over_calls: IndexMap<String, bool>,
    script_skipped_logins: IndexMap<String, String>,
}

impl FlowState {
    fn new() -> Self {
        Self {
            prompts: IndexMap::new(),
            approvals: IndexMap::new(),
            takeovers: IndexMap::new(),
            held_takeovers: IndexMap::new(),
            held_owner_answers: IndexMap::new(),
            handed_over_calls: IndexMap::new(),
            script_skipped_logins: IndexMap::new(),
        }
    }

    fn sync_arrays(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let payload = input.get("v").and_then(Value::as_array).ok_or_else(invalid)?;
        let prompt_rows = payload.first().and_then(Value::as_array).ok_or_else(invalid)?;
        let approval_rows = payload.get(1).and_then(Value::as_array).ok_or_else(invalid)?;
        let takeover_rows = payload.get(2).and_then(Value::as_array).ok_or_else(invalid)?;
        let mut prompts = IndexMap::new();
        for item in prompt_rows {
            let row = item.as_array().ok_or_else(invalid)?;
            let key_value = row_id(row, 0)?;
            let key = id_key(&key_value).ok_or_else(invalid)?;
            let record = PromptRecord {
                key_value: key_value.clone(),
                key: key.clone(),
                agent_id: row_str(row, 1),
                thread_id: row_str(row, 2),
                turn_id: row_str(row, 3),
                response_kind: row_str(row, 4),
                params_thread_id: row_opt_str(row, 5),
                params_turn_id: row_opt_str(row, 6),
                saving: row_bool(row, 7),
                detached: row_bool(row, 8),
                detached_at: row_num(row, 9),
                subagent: row_bool(row, 10),
                auto_answer: row_bool(row, 11),
                has_detach: row_bool(row, 12),
                provider: row_str(row, 13),
                client_match: row_bool(row, 14),
            };
            prompts.insert(key, record);
        }
        let mut approvals = IndexMap::new();
        for item in approval_rows {
            let row = item.as_array().ok_or_else(invalid)?;
            let key_value = row_id(row, 0)?;
            let key = id_key(&key_value).ok_or_else(invalid)?;
            let media_models = row
                .get(12)
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect::<HashSet<_>>()
                })
                .unwrap_or_default();
            let record = ApprovalRecord {
                key_value: key_value.clone(),
                key: key.clone(),
                id: key_value,
                agent_id: row_str(row, 1),
                thread_id: row_str(row, 2),
                turn_id: row_str(row, 3),
                method: row_str(row, 4),
                permissions: row.get(5).cloned().unwrap_or_else(|| json!({})),
                params_thread_id: row_opt_str(row, 6),
                params_conversation_id: row_opt_str(row, 7),
                params_turn_id: row_opt_str(row, 8),
                owner_only: row_bool(row, 9),
                needs_phone: row_bool(row, 10),
                has_media: row_bool(row, 11),
                media_models,
                has_credits_hold: row_bool(row, 13),
                credits_hold: row.get(14).and_then(parse_credits_hold),
                owner_call: row.get(15).and_then(parse_holder_call),
                client_match: row_bool(row, 16),
            };
            approvals.insert(key, record);
        }
        let mut takeovers = IndexMap::new();
        for item in takeover_rows {
            let row = item.as_array().ok_or_else(invalid)?;
            let key_value = row_id(row, 0)?;
            let key = id_key(&key_value).ok_or_else(invalid)?;
            let provider_request_id = row_id(row, 1)?;
            let provider_request_key = id_key(&provider_request_id).ok_or_else(invalid)?;
            let released = match row.get(16) {
                Some(Value::Null) | None => None,
                Some(value) => Some(value.clone()),
            };
            let record = TakeoverRecord {
                key_value: key_value.clone(),
                key: key.clone(),
                id: key_value,
                provider_request_key,
                client_match: row_bool(row, 19),
                agent_id: row_str(row, 2),
                thread_id: row_str(row, 3),
                turn_id: row_str(row, 4),
                tab_id: row_str(row, 5),
                params_thread_id: row_str(row, 7),
                params_turn_id: row_str(row, 8),
                params_tool: row_str(row, 9),
                request_reason: row_opt_str(row, 6),
                submitting: row_bool(row, 10),
                person_completed: row_bool(row, 11),
                member_completed: row_bool(row, 12),
                person_cancelled: row_bool(row, 13),
                vault_not_saved: row_bool(row, 14),
                detached: row_bool(row, 15),
                released,
                subagent: row_bool(row, 17),
                has_secret: row_bool(row, 18),
            };
            takeovers.insert(key, record);
        }
        self.prompts = prompts;
        self.approvals = approvals;
        self.takeovers = takeovers;
        Ok(Value::Null)
    }

    fn sync(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let mut prompts = IndexMap::new();
        for value in array(input, "prompts")? {
            let record = PromptRecord::parse(value)?;
            prompts.insert(record.key.clone(), record);
        }
        let mut approvals = IndexMap::new();
        for value in array(input, "approvals")? {
            let record = ApprovalRecord::parse(value)?;
            approvals.insert(record.key.clone(), record);
        }
        let mut takeovers = IndexMap::new();
        for value in array(input, "takeovers")? {
            let record = TakeoverRecord::parse(value)?;
            takeovers.insert(record.key.clone(), record);
        }
        self.prompts = prompts;
        self.approvals = approvals;
        self.takeovers = takeovers;
        Ok(Value::Null)
    }

    fn approval(&self, key: &str) -> Option<&ApprovalRecord> {
        self.approvals.get(key)
    }


    fn takeover(&self, key: &str) -> Option<&TakeoverRecord> {
        self.takeovers.get(key)
    }




    fn answer_via(&self, responder: Option<&Value>) -> &'static str {
        if responder.is_some_and(|value| !value.is_null()) {
            "remote"
        } else {
            "local"
        }
    }

    fn credits_hold_group(&self, agent_id: &str, thread_id: &str, turn_id: &str) -> Vec<&ApprovalRecord> {
        self.approvals
            .values()
            .filter(|approval| {
                approval.credits_hold.is_some()
                    && approval.agent_id == agent_id
                    && approval.thread_id == thread_id
                    && approval.turn_id == turn_id
            })
            .collect()
    }

    fn credits_hold_summary(
        &self,
        agent_id: &str,
        thread_id: &str,
        turn_id: &str,
        balance: Option<f64>,
        wallet_allowed: bool,
        can_enable: bool,
    ) -> Value {
        let group = self.credits_hold_group(agent_id, thread_id, turn_id);
        let mut images = 0_i64;
        let mut videos = 0_i64;
        let mut total = 0.0_f64;
        for approval in group {
            if let Some(hold) = approval.credits_hold.as_ref() {
                match hold.call.get("kind").and_then(Value::as_str) {
                    Some("image") => images += 1,
                    Some("video") => videos += 1,
                    _ => {}
                }
                total += hold.call.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
            }
        }
        let cost = rounded_credits(total);
        let mut out = Map::new();
        out.insert(
            "reason".to_string(),
            Value::String(if wallet_allowed { "balance" } else { "agentsOff" }.to_string()),
        );
        out.insert("images".to_string(), Value::from(images));
        out.insert("videos".to_string(), Value::from(videos));
        out.insert("cost".to_string(), number_value(cost));
        out.insert(
            "balance".to_string(),
            balance.map_or(Value::Null, number_value),
        );
        out.insert("canEnable".to_string(), Value::Bool(can_enable));
        Value::Object(out)
    }

    fn approval_respond(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = input_id_key(input, "requestId")?;
        let decision = text(input, "decision")?;
        if let Some(record) = self.approval(&key)
            && record.has_credits_hold
        {
            return Ok(json!({"kind": "creditsHold", "agentId": record.agent_id}));
        }
        let Some(record) = self.approval(&key) else {
            return Ok(json!({
                "kind": "error",
                "errorType": "inactive",
                "key": "error.backend.approvalInactive"
            }));
        };
        if let Some(choice_model) = opt_text(input, "choiceModel") {
            let valid = record.has_media && record.media_models.contains(&choice_model);
            if !valid {
                return Ok(json!({
                    "kind": "error",
                    "errorType": "inactive",
                    "key": "error.backend.approvalInactive"
                }));
            }
        }
        let responder_present = flag(input, "responderPresent")?;
        let responder_owner = flag(input, "responderOwner")?;
        let responder_phone = flag(input, "responderPhone")?;
        if record.owner_only && responder_present && !responder_owner {
            return Ok(json!({
                "kind": "error",
                "errorType": "forbidden",
                "key": "error.backend.approvalOwnerOnly"
            }));
        }
        if record.needs_phone && decision == "accept" && !responder_phone {
            return Ok(json!({
                "kind": "error",
                "errorType": "forbidden",
                "key": "error.backend.feedbackNeedsPhone"
            }));
        }
        if responder_phone && !record.needs_phone {
            return Ok(json!({
                "kind": "error",
                "errorType": "inactive",
                "key": "error.backend.approvalInactive"
            }));
        }
        let accept = decision == "accept";
        let reply = approval_reply(
            &record.method,
            &record.permissions,
            accept,
            "The user declined this action.",
        );
        Ok(json!({
            "kind": "ready",
            "accept": accept,
            "reply": reply
        }))
    }

    fn credits_hold_start(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = input_id_key(input, "requestId")?;
        let agent_id = text(input, "agentId")?;
        let action = text(input, "action")?;
        let automatic = flag(input, "automatic")?;
        let responder_value = input.get("responder").cloned().unwrap_or(Value::Null);
        let responder = (!responder_value.is_null()).then_some(&responder_value);
        let responder_present = flag(input, "responderPresent")?;
        let can_administer = input.get("canAdminister").and_then(Value::as_bool);
        let owner = flag(input, "owner")?;
        let responds_admin = !responder_present || can_administer.unwrap_or(owner);
        let Some(record) = self.approval(&key) else {
            return Ok(json!({
                "kind": "error",
                "errorType": "inactive",
                "key": "error.backend.approvalInactive"
            }));
        };
        if record.credits_hold.is_none() || record.agent_id != agent_id {
            return Ok(json!({
                "kind": "error",
                "errorType": "inactive",
                "key": "error.backend.approvalInactive"
            }));
        }
        if action == "enable" && !responds_admin {
            return Ok(json!({
                "kind": "error",
                "errorType": "forbidden",
                "key": "error.backend.creditsHoldAdminOnly"
            }));
        }
        let can_enable = responds_admin;
        let via = if automatic {
            "automatic"
        } else {
            self.answer_via(responder)
        };
        let mut skip = Map::new();
        skip.insert("action".to_string(), Value::String(action.to_string()));
        skip.insert("via".to_string(), Value::String(via.to_string()));
        if responder.is_some() {
            skip.insert("responder".to_string(), responder_value.clone());
        }
        let mut carry = Map::new();
        carry.insert("action".to_string(), Value::String("continue".to_string()));
        carry.insert("via".to_string(), Value::String(via.to_string()));
        if action == "enable" {
            carry.insert("enabled".to_string(), Value::Bool(true));
        }
        if responder.is_some() {
            carry.insert("responder".to_string(), responder_value.clone());
        }
        Ok(json!({
            "kind": "ok",
            "canEnable": can_enable,
            "via": via,
            "skipAnswer": Value::Object(skip),
            "continueAnswer": Value::Object(carry)
        }))
    }

    fn has_attention_for(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text(input, "agentId")?;
        let found = self
            .prompts
            .values()
            .any(|prompt| prompt.agent_id == agent_id)
            || self
                .approvals
                .values()
                .any(|approval| approval.agent_id == agent_id)
            || self
                .takeovers
                .values()
                .any(|takeover| takeover.agent_id == agent_id);
        Ok(Value::Bool(found))
    }

    fn waits_for(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text(input, "agentId")?;
        let mut kinds = Vec::new();
        if self
            .approvals
            .values()
            .any(|approval| approval.agent_id == agent_id)
        {
            kinds.push(Value::String("approval".to_string()));
        }
        if self
            .prompts
            .values()
            .any(|prompt| prompt.agent_id == agent_id && !prompt.detached)
        {
            kinds.push(Value::String("answer".to_string()));
        }
        if self
            .takeovers
            .values()
            .any(|takeover| takeover.agent_id == agent_id)
        {
            kinds.push(Value::String("browser".to_string()));
        }
        Ok(Value::Array(kinds))
    }

    fn waits_for_person(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text(input, "agentId")?;
        let turn_id = text(input, "turnId")?;
        let prompt_wait = self.prompts.values().any(|prompt| {
            prompt.agent_id == agent_id
                && prompt.turn_id == turn_id
                && !prompt.detached
                && !prompt.auto_answer
                && !prompt.subagent
        });
        let approval_wait = self
            .approvals
            .values()
            .any(|approval| approval.agent_id == agent_id && approval.turn_id == turn_id);
        let takeover_wait = self.takeovers.values().any(|takeover| {
            takeover.agent_id == agent_id
                && takeover.turn_id == turn_id
                && !takeover.detached
                && takeover.released.is_none()
                && !takeover.subagent
        });
        Ok(Value::Bool(prompt_wait || approval_wait || takeover_wait))
    }

    fn has_attention_for_turn(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text(input, "threadId")?;
        let turn_id = text(input, "turnId")?;
        let prompt_match = self.prompts.values().any(|prompt| {
            !prompt.detached
                && prompt.params_thread_id.as_deref() == Some(thread_id)
                && prompt.params_turn_id.as_deref() == Some(turn_id)
        });
        let approval_match = self.approvals.values().any(|approval| {
            approval.params_thread_value() == Some(thread_id)
                && (approval.params_turn_id.is_none()
                    || approval.params_turn_id.as_deref() == Some(turn_id))
        });
        let takeover_match = self.takeovers.values().any(|takeover| {
            takeover.released.is_none()
                && takeover.params_thread_id == thread_id
                && takeover.params_turn_id == turn_id
        });
        Ok(Value::Bool(prompt_match || approval_match || takeover_match))
    }

    fn browser_takeover_blocks(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text(input, "agentId")?;
        let thread_id = text(input, "threadId")?;
        let tab_id = opt_text(input, "tabId");
        let blocked = self.takeovers.values().any(|takeover| {
            takeover.agent_id == agent_id
                && (tab_id.as_deref().is_some_and(|id| takeover.tab_id == id)
                    || takeover.thread_id == thread_id)
        });
        Ok(Value::Bool(blocked))
    }

    fn has_detached_question_holding_restart(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let now = number(input, "nowMs")?;
        let holding = self.prompts.values().any(|prompt| {
            prompt.detached
                && !prompt.saving
                && prompt
                    .detached_at
                    .is_some_and(|detached_at| now - detached_at < DETACHED_QUESTION_RESTART_HOLD_MS)
        });
        Ok(Value::Bool(holding))
    }

    fn asks_user_in_turn(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text(input, "agentId")?;
        let thread_id = text(input, "publicThreadId")?;
        let turn_id = text(input, "turnId")?;
        let found = self
            .prompts
            .values()
            .any(|prompt| prompt.closes_for_user_message(agent_id, thread_id, turn_id));
        Ok(Value::Bool(found))
    }

    fn release_for_user_message(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text(input, "agentId")?;
        let thread_id = text(input, "publicThreadId")?;
        let turn_id = text(input, "turnId")?;
        let ids = self
            .prompts
            .values()
            .filter(|prompt| prompt.closes_for_user_message(agent_id, thread_id, turn_id))
            .map(|prompt| prompt.key_value.clone())
            .collect();
        Ok(Value::Array(ids))
    }

    fn close_detached_for_user_message(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text(input, "agentId")?;
        let thread_id = text(input, "publicThreadId")?;
        let prompts = self
            .prompts
            .values()
            .filter(|prompt| {
                prompt.detached
                    && !prompt.saving
                    && prompt.agent_id == agent_id
                    && prompt.thread_id == thread_id
                    && prompt.response_kind != "mcp-elicitation"
            })
            .map(|prompt| prompt.key_value.clone())
            .collect::<Vec<_>>();
        let takeovers = self
            .takeovers
            .values()
            .filter(|takeover| {
                takeover.released.is_some()
                    && !takeover.submitting
                    && takeover.agent_id == agent_id
                    && takeover.thread_id == thread_id
            })
            .map(|takeover| takeover.key_value.clone())
            .collect::<Vec<_>>();
        Ok(json!({"prompts": prompts, "takeovers": takeovers}))
    }

    fn expire_detached(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = opt_text(input, "agentId");
        let thread_id = opt_text(input, "publicThreadId");
        let prompts = self
            .prompts
            .values()
            .filter(|prompt| {
                prompt.outlives_turn()
                    && agent_id.as_deref().is_none_or(|id| prompt.agent_id == id)
                    && thread_id
                        .as_deref()
                        .is_none_or(|id| prompt.thread_id == id)
            })
            .map(|prompt| prompt.key_value.clone())
            .collect::<Vec<_>>();
        let takeovers = self
            .takeovers
            .values()
            .filter(|takeover| {
                (takeover.subagent || takeover.released.is_some())
                    && agent_id.as_deref().is_none_or(|id| takeover.agent_id == id)
                    && thread_id
                        .as_deref()
                        .is_none_or(|id| takeover.thread_id == id)
            })
            .map(|takeover| takeover.key_value.clone())
            .collect::<Vec<_>>();
        Ok(json!({"prompts": prompts, "takeovers": takeovers}))
    }

    fn clear_prompts(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let client_present = flag(input, "clientPresent")?;
        let ids = self
            .prompts
            .values()
            .filter(|prompt| {
                !client_present || (prompt.client_match && !prompt.detached)
            })
            .map(|prompt| prompt.key_value.clone())
            .collect();
        Ok(Value::Array(ids))
    }

    fn clear_browser_takeovers(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let client_present = flag(input, "clientPresent")?;
        let ids = self
            .takeovers
            .values()
            .filter(|takeover| {
                !client_present || (takeover.client_match && takeover.released.is_none())
            })
            .map(|takeover| takeover.key_value.clone())
            .collect();
        Ok(Value::Array(ids))
    }

    fn clear_approvals(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let client_present = flag(input, "clientPresent")?;
        let ids = self
            .approvals
            .values()
            .filter(|approval| !client_present || approval.client_match)
            .map(|approval| approval.key_value.clone())
            .collect();
        Ok(Value::Array(ids))
    }

    fn clear_for_turn(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text(input, "threadId")?.to_string();
        let turn_id = text(input, "turnId")?.to_string();
        let completed = flag(input, "completed")?;
        let expire_prompts = self
            .prompts
            .values()
            .filter(|prompt| {
                let thread_match = prompt.params_thread_id.as_deref() == Some(thread_id.as_str());
                let turn_match = prompt.params_turn_id.as_deref() == Some(turn_id.as_str());
                thread_match && turn_match && !(completed && prompt.outlives_turn())
            })
            .map(|prompt| prompt.key_value.clone())
            .collect::<Vec<_>>();
        let cancel_approvals = self
            .approvals
            .values()
            .filter(|approval| {
                let thread_match =
                    approval.params_thread_value() == Some(thread_id.as_str());
                let turn_ok = approval
                    .params_turn_id
                    .as_deref()
                    .is_none_or(|turn| turn == turn_id);
                thread_match && turn_ok
            })
            .map(|approval| approval.key_value.clone())
            .collect::<Vec<_>>();
        let resolve_takeovers = self
            .takeovers
            .values()
            .filter(|takeover| {
                let thread_match = takeover.params_thread_id == thread_id;
                let turn_match = takeover.params_turn_id == turn_id;
                let skip_by_completed = completed
                    && (takeover.released.is_some()
                        || (takeover.subagent && !takeover.detached));
                thread_match && turn_match && !skip_by_completed
            })
            .map(|takeover| takeover.key_value.clone())
            .collect::<Vec<_>>();
        self.held_takeovers.retain(|_, held| {
            !(held.thread_id == thread_id && held.turn_id == turn_id)
        });
        self.held_owner_answers
            .retain(|key, _| !owner_card_key_is_of_turn(key, &thread_id, &turn_id));
        Ok(json!({
            "expirePrompts": expire_prompts,
            "cancelApprovals": cancel_approvals,
            "resolveTakeovers": resolve_takeovers
        }))
    }

    fn detach_prompts_of(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let provider = text(input, "provider")?;
        let ids = self
            .prompts
            .values()
            .filter(|prompt| {
                prompt.provider == provider && prompt.has_detach && !prompt.saving
            })
            .map(|prompt| prompt.key_value.clone())
            .collect();
        Ok(Value::Array(ids))
    }

    fn credits_hold_recheck_targets(&self) -> Value {
        let mut seen = HashSet::new();
        let mut targets = Vec::new();
        for approval in self.approvals.values() {
            if approval.credits_hold.is_none() {
                continue;
            }
            let key = format!(
                "{}\u{0}{}\u{0}{}",
                approval.agent_id, approval.thread_id, approval.turn_id
            );
            if !seen.insert(key) {
                continue;
            }
            targets.push(json!({
                "requestId": approval.id,
                "agentId": approval.agent_id
            }));
        }
        Value::Array(targets)
    }

    fn credits_hold_group_op(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text(input, "agentId")?;
        let thread_id = text(input, "threadId")?;
        let turn_id = text(input, "turnId")?;
        let ids = self
            .credits_hold_group(agent_id, thread_id, turn_id)
            .into_iter()
            .map(|approval| approval.key_value.clone())
            .collect();
        Ok(Value::Array(ids))
    }

    fn credits_hold_summary_op(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text(input, "agentId")?;
        let thread_id = text(input, "threadId")?;
        let turn_id = text(input, "turnId")?;
        let balance = opt_number(input, "balance");
        let wallet_allowed = flag(input, "walletAllowed")?;
        let can_enable = flag(input, "canEnable")?;
        Ok(self.credits_hold_summary(
            agent_id,
            thread_id,
            turn_id,
            balance,
            wallet_allowed,
            can_enable,
        ))
    }

    fn credits_hold_outcome(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let agent_id = text(input, "agentId")?;
        let thread_id = text(input, "threadId")?;
        let turn_id = text(input, "turnId")?;
        let balance = opt_number(input, "balance");
        let group = self.credits_hold_group(agent_id, thread_id, turn_id);
        let ids = group
            .iter()
            .map(|approval| approval.key_value.clone())
            .collect::<Vec<_>>();
        let mut total = 0.0_f64;
        for approval in group {
            if let Some(hold) = approval.credits_hold.as_ref() {
                total += hold.call.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
            }
        }
        let cost = rounded_credits(total);
        let short = balance.is_some_and(|balance| balance < cost);
        Ok(json!({
            "short": short,
            "ids": ids,
            "cost": cost
        }))
    }

    fn surface_browser_takeover(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let tab_id = text(input, "tabId")?;
        let raw_thread_id = text(input, "rawThreadId")?;
        let public_thread_id = text(input, "publicThreadId")?;
        let turn_id = text(input, "turnId")?;
        let tool = text(input, "tool")?;
        let subagent = flag(input, "subagent")?;
        let messaging_request = flag(input, "messagingRequest")?;
        let tab_http_sign_in = flag(input, "tabHttpSignIn")?;
        let reason = opt_text(input, "reason");
        let held_key = held_takeover_key(tab_id, raw_thread_id);
        if let Some(held) = self.held_takeovers.shift_remove(&held_key)
            && held.turn_id == turn_id
        {
            return Ok(json!({"kind": "held", "result": held.result}));
        }
        if let Some(record) = self
            .takeovers
            .values()
            .find(|takeover| takeover.tab_id == tab_id)
            .cloned()
        {
            let waiting_key = record.key_value.clone();
            if record.released.is_some()
                && record.thread_id == public_thread_id
                && record.params_tool == tool
            {
                if record.params_turn_id == turn_id {
                    return Ok(json!({"kind": "releasedSameTurn"}));
                }
                return Ok(json!({
                    "kind": "releasedResume",
                    "waitingKey": waiting_key,
                    "subagent": subagent
                }));
            }
            if !record.detached
                || record.params_thread_id != raw_thread_id
                || record.params_turn_id != turn_id
                || record.params_tool != tool
            {
                return Ok(json!({
                    "kind": "error",
                    "code": "takeoverAlreadyWaiting"
                }));
            }
            return Ok(json!({
                "kind": "detachedResume",
                "waitingKey": waiting_key
            }));
        }
        if tool == "request_takeover" && messaging_request {
            return Ok(json!({
                "kind": "error",
                "code": "messagingRequest"
            }));
        }
        let include_reason = tool == "request_takeover"
            && reason.as_deref() == Some("sign-in-blocked")
            && !tab_http_sign_in;
        Ok(json!({
            "kind": "create",
            "randomRequestId": tool == "submit_secret",
            "includeReason": include_reason
        }))
    }

    fn takeover_wait_schedule(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let release_at = number(input, "releaseAt")?;
        let now = number(input, "nowMs")?;
        let detach_ms = opt_number(input, "answerBeforeMs");
        let release_ms = (release_at - now).max(0.0);
        Ok(json!({
            "detachMs": detach_ms.map_or(Value::Null, number_value),
            "releaseMs": release_ms
        }))
    }

    fn takeover_resolve_plan(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = input_id_key(input, "requestId")?;
        let decision = text(input, "decision")?;
        let sign_in_arrived = input.get("signInArrived").cloned().unwrap_or(Value::Null);
        let Some(record) = self.takeover(&key) else {
            return Ok(json!({"kind": "missing"}));
        };
        let end_takeover = !self
            .takeovers
            .values()
            .any(|other| other.key != record.key && other.tab_id == record.tab_id);
        let condition = decision == "complete"
            && record.member_completed
            && record.request_reason.as_deref() == Some("sign-in-blocked");
        let sign_in_missing = condition && sign_in_arrived == Value::Bool(false);
        let sign_in_unchecked = condition && !sign_in_missing;
        let late = if record.released.is_some()
            && (decision == "complete" || record.person_cancelled)
        {
            if decision == "complete" {
                Some("completed")
            } else {
                Some("cancelled")
            }
        } else {
            None
        };
        let event = json!({
            "type": "browser-takeover-resolved",
            "requestId": record.id,
            "agentId": record.agent_id
        });
        Ok(json!({
            "kind": "ok",
            "endTakeover": end_takeover,
            "personCompleted": record.person_completed,
            "signInMissing": sign_in_missing,
            "signInUnchecked": sign_in_unchecked,
            "late": late.map_or(Value::Null, |value| Value::String(value.to_string())),
            "vaultNotSavedNote": record.vault_not_saved,
            "event": event
        }))
    }

    fn takeover_respond_plan(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = input_id_key(input, "requestId")?;
        let decision = text(input, "decision")?;
        let from_member = flag(input, "fromMember")?;
        let Some(record) = self.takeover(&key) else {
            return Ok(json!({
                "kind": "error",
                "key": "error.backend.takeoverInactive"
            }));
        };
        if record.submitting {
            return Ok(json!({
                "kind": "error",
                "key": "error.backend.authSubmitting"
            }));
        }
        Ok(json!({
            "kind": "ok",
            "complete": decision == "complete",
            "markMember": from_member
        }))
    }

    fn takeover_secret_start(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let key = input_id_key(input, "requestId")?;
        let agent_id = text(input, "agentId")?;
        let Some(record) = self.takeover(&key) else {
            return Ok(json!({
                "kind": "error",
                "errorType": "inactive",
                "key": "error.backend.authRequestInactive"
            }));
        };
        if !record.has_secret || record.agent_id != agent_id {
            return Ok(json!({
                "kind": "error",
                "errorType": "inactive",
                "key": "error.backend.authRequestInactive"
            }));
        }
        if record.submitting {
            return Ok(json!({
                "kind": "error",
                "errorType": "error",
                "key": "error.backend.authSubmitting"
            }));
        }
        Ok(json!({"kind": "ok"}))
    }

    fn clear_takeover_state_for_missing_tabs(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let tabs = key_values(input, "tabIds").into_iter().collect::<HashSet<_>>();
        let takeovers = self
            .takeovers
            .values()
            .filter(|takeover| !tabs.contains(&takeover.tab_id))
            .map(|takeover| takeover.key_value.clone())
            .collect::<Vec<_>>();
        self.held_takeovers
            .retain(|_, held| tabs.contains(&held.tab_id));
        self.script_skipped_logins
            .retain(|tab_id, _| tabs.contains(tab_id));
        Ok(json!({"resolveTakeovers": takeovers}))
    }

    fn auto_approve(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let workspace_sandboxed = flag(input, "workspaceSandboxed")?;
        let policy_allows = flag(input, "policyAllows")?;
        Ok(Value::Bool(!workspace_sandboxed && policy_allows))
    }

    fn surface_dynamic_prompt(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let has_thread_id = flag(input, "hasThreadId")?;
        let has_turn_id = flag(input, "hasTurnId")?;
        let has_agent_id = flag(input, "hasAgentId")?;
        let has_public_thread_id = flag(input, "hasPublicThreadId")?;
        let problem = opt_text(input, "problem");
        let messaging_thread = flag(input, "messagingThread")?;
        let messaging_request_turn = flag(input, "messagingRequestTurn")?;
        let (code, problem) = if let Some(problem) = problem {
            ("invalidProblem", Some(problem))
        } else if !has_thread_id || !has_turn_id || !has_agent_id || !has_public_thread_id {
            ("invalidPlain", None)
        } else if messaging_thread {
            ("messagingThread", None)
        } else if messaging_request_turn {
            ("messagingRequestTurn", None)
        } else {
            ("proceed", None)
        };
        let event = if code == "proceed" {
            let subagent = flag(input, "subagent")?;
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("prompt".to_string()));
            out.insert("requestId".to_string(), input.get("requestId").cloned().unwrap_or(Value::Null));
            out.insert("agentId".to_string(), input.get("agentId").cloned().unwrap_or(Value::Null));
            out.insert("threadId".to_string(), input.get("publicThreadId").cloned().unwrap_or(Value::Null));
            out.insert("turnId".to_string(), input.get("turnId").cloned().unwrap_or(Value::Null));
            if subagent {
                out.insert("detached".to_string(), Value::Bool(true));
            }
            out.insert("questions".to_string(), input.get("questions").cloned().unwrap_or_else(|| Value::Array(Vec::new())));
            Some(Value::Object(out))
        } else {
            None
        };
        Ok(json!({
            "code": code,
            "problem": problem.map_or(Value::Null, Value::String),
            "event": event.unwrap_or(Value::Null)
        }))
    }

    fn surface_prompt(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let has_thread_id = flag(input, "hasThreadId")?;
        let has_turn_id = flag(input, "hasTurnId")?;
        let has_agent_id = flag(input, "hasAgentId")?;
        let questions_valid = flag(input, "questionsValid")?;
        let messaging_thread = flag(input, "messagingThread")?;
        let messaging_request_turn = flag(input, "messagingRequestTurn")?;
        let proceed = has_thread_id
            && has_turn_id
            && has_agent_id
            && questions_valid
            && !messaging_thread
            && !messaging_request_turn;
        let decision = if proceed { "proceed" } else { "empty" };
        let event = if proceed {
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("prompt".to_string()));
            out.insert("requestId".to_string(), input.get("requestId").cloned().unwrap_or(Value::Null));
            out.insert("agentId".to_string(), input.get("agentId").cloned().unwrap_or(Value::Null));
            out.insert("threadId".to_string(), input.get("publicThreadId").cloned().unwrap_or(Value::Null));
            out.insert("turnId".to_string(), input.get("turnId").cloned().unwrap_or(Value::Null));
            out.insert("questions".to_string(), input.get("questions").cloned().unwrap_or_else(|| Value::Array(Vec::new())));
            Some(Value::Object(out))
        } else {
            None
        };
        Ok(json!({
            "decision": decision,
            "event": event.unwrap_or(Value::Null)
        }))
    }

    fn surface_ui_block(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let has_thread_id = flag(input, "hasThreadId")?;
        let has_turn_id = flag(input, "hasTurnId")?;
        let has_agent_id = flag(input, "hasAgentId")?;
        let has_public_thread_id = flag(input, "hasPublicThreadId")?;
        let has_ui_block = flag(input, "hasUiBlock")?;
        let valid_questions = flag(input, "validQuestions")?;
        if !has_thread_id
            || !has_turn_id
            || !has_agent_id
            || !has_public_thread_id
            || !has_ui_block
            || !valid_questions
        {
            return Ok(json!({"kind": "refusal", "code": "invalidBlock"}));
        }
        let auto = flag(input, "autoPresent")?;
        let messaging_thread = flag(input, "messagingThread")?;
        let messaging_request_turn = flag(input, "messagingRequestTurn")?;
        if messaging_thread || (!auto && messaging_request_turn) {
            let code = if messaging_thread {
                "messagingThread"
            } else {
                "messagingRequestTurn"
            };
            return Ok(json!({"kind": "refusal", "code": code}));
        }
        let block_vault = flag(input, "blockVault")?;
        let block_api_key = flag(input, "blockApiKey")?;
        let block_location = flag(input, "blockLocation")?;
        let any_secret = flag(input, "anySecret")?;
        let detach_present = flag(input, "detachPresent")?;
        let answer_before_present = flag(input, "answerBeforePresent")?;
        let plain_block = !block_vault
            && !block_api_key
            && !block_location
            && !auto
            && !any_secret;
        let provider_stops_call = detach_present || answer_before_present;
        let schedule_detach = block_vault || (plain_block && provider_stops_call);
        let subagent = flag(input, "subagent")?;
        let mut event = Map::new();
        event.insert("type".to_string(), Value::String("prompt".to_string()));
        event.insert("requestId".to_string(), input.get("requestId").cloned().unwrap_or(Value::Null));
        event.insert("agentId".to_string(), input.get("agentId").cloned().unwrap_or(Value::Null));
        event.insert("threadId".to_string(), input.get("publicThreadId").cloned().unwrap_or(Value::Null));
        event.insert("turnId".to_string(), input.get("turnId").cloned().unwrap_or(Value::Null));
        if subagent {
            event.insert("detached".to_string(), Value::Bool(true));
        }
        event.insert("questions".to_string(), input.get("questions").cloned().unwrap_or_else(|| Value::Array(Vec::new())));
        Ok(json!({
            "kind": "proceed",
            "scheduleDetach": schedule_detach,
            "event": Value::Object(event)
        }))
    }

    fn surface_mcp_elicitation(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let has_owner = flag(input, "hasOwner")?;
        let has_questions = flag(input, "hasQuestions")?;
        let consent_without_asking = flag(input, "consentWithoutAsking")?;
        let messaging_thread = flag(input, "messagingThread")?;
        let messaging_request_turn = flag(input, "messagingRequestTurn")?;
        let code = if !has_owner || !has_questions {
            "decline"
        } else if consent_without_asking {
            "consent"
        } else if messaging_thread || messaging_request_turn {
            "messaging"
        } else {
            "proceed"
        };
        let event = if code == "proceed" {
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("prompt".to_string()));
            out.insert("requestId".to_string(), input.get("requestId").cloned().unwrap_or(Value::Null));
            out.insert("agentId".to_string(), input.get("agentId").cloned().unwrap_or(Value::Null));
            out.insert("threadId".to_string(), input.get("publicThreadId").cloned().unwrap_or(Value::Null));
            out.insert("turnId".to_string(), input.get("turnId").cloned().unwrap_or(Value::Null));
            out.insert("questions".to_string(), input.get("questions").cloned().unwrap_or_else(|| Value::Array(Vec::new())));
            Some(Value::Object(out))
        } else {
            None
        };
        Ok(json!({
            "code": code,
            "event": event.unwrap_or(Value::Null)
        }))
    }

    fn detach_delay(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let limit = number(input, "userAnswerLimitMs")?;
        let mut deadlines = Vec::new();
        if let Some(value) = opt_number(input, "detachAfterMs") {
            deadlines.push(value);
        }
        if let Some(value) = opt_number(input, "answerBeforeMs") {
            deadlines.push(value);
        }
        let delay = deadlines
            .into_iter()
            .fold(limit, |current, value| current.min(value));
        Ok(number_value(delay))
    }

    fn limit_question_plan(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let any_secret = flag(input, "anySecret")?;
        let has_detach = flag(input, "hasDetach")?;
        let schedule_detach = !any_secret;
        let expire = !has_detach;
        Ok(json!({
            "scheduleDetach": schedule_detach,
            "expire": expire
        }))
    }

    fn cancel_request_plan(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let provider_stopped_waiting = flag(input, "providerStoppedWaiting")?;
        let detach_ok = flag(input, "detachOk")?;
        let prompt_for_client = flag(input, "promptForClient")?;
        let prompt_detached = flag(input, "promptDetached")?;
        let prompt_action = if !(prompt_for_client && !prompt_detached) {
            "none"
        } else if provider_stopped_waiting && detach_ok {
            "detachOnly"
        } else {
            "expire"
        };
        let rejection_request_key = input_id_key(input, "requestId")?;
        let approval_id = self
            .approvals
            .values()
            .find(|approval| {
                if !approval.client_match {
                    return false;
                }
                match approval.owner_call.as_ref() {
                    Some(call) => !call.waiting && call.provider_request_key == rejection_request_key,
                    None => approval.key == rejection_request_key,
                }
            })
            .map(|approval| approval.key_value.clone());
        let takeover_actions = self
            .takeovers
            .values()
            .map(|takeover| {
                let matches = takeover.client_match
                    && takeover.provider_request_key == rejection_request_key;
                let action = if matches && !takeover.detached && takeover.released.is_none() {
                    if provider_stopped_waiting {
                        "release"
                    } else {
                        "resolveCancel"
                    }
                } else {
                    "none"
                };
                Value::String(action.to_string())
            })
            .collect::<Vec<_>>();
        let approval_present = approval_id.is_some();
        let changed = prompt_action != "none" || approval_present;
        Ok(json!({
            "promptAction": prompt_action,
            "approvalPresent": approval_present,
            "approvalId": approval_id.unwrap_or(Value::Null),
            "takeoverActions": takeover_actions,
            "changed": changed
        }))
    }

    fn fill_vault_skip(&self, reason: &str, input: &Map<String, Value>) -> Result<Value, String> {
        let login_id = opt_text(input, "loginId");
        let login = opt_text(input, "login");
        let note: String;
        let mut card: Option<&str> = None;
        let mut logged_login: Option<&str> = None;
        match reason {
            "agent-scripted-origin" => {
                note = opt_text(input, "note").unwrap_or_default();
                if flag(input, "savedLoginSkipped")? {
                    logged_login = login_id.as_deref();
                    card = Some("agent-script");
                }
            }
            "field-kind" => {
                note = if flag(input, "withCode")? {
                    format!(
                        "the field target is not a password input, or the code targets are not code fields. {CODE_FIELDS_TEXT}"
                    )
                } else if opt_text(input, "kind").as_deref() == Some("password") {
                    "the field target is not a password input.".to_string()
                } else {
                    format!("the field targets are not code fields. {CODE_FIELDS_TEXT}")
                };
                logged_login = login_id.as_deref();
                card = Some("field-kind");
            }
            "other-username" => {
                note = "the only saved login for this site has another username than this sign-in, so the user types the password. When the sign-in is for that saved account, call list_logins and use its loginId.".to_string();
            }
            "no-login" => {
                note = "no saved login matches this site, or several match and the call has no loginId from list_logins.".to_string();
                if flag(input, "several")? {
                    card = Some("login-choice");
                }
            }
            "unknown-login" => {
                let login_id_value = login.as_deref().unwrap_or("");
                note = format!(
                    "no saved login for this site has the id {login_id_value}. Call list_logins and give the id of a login exactly as list_logins shows it, with its prefix, for example openbot:."
                );
                logged_login = login.as_deref();
                if flag(input, "otherLogins")? {
                    card = Some("login-choice");
                }
            }
            "no-secret" => {
                let login_id_value = login.as_deref().unwrap_or("");
                let what = if opt_text(input, "kind").as_deref() == Some("password") {
                    "password"
                } else {
                    "authenticator key"
                };
                note = format!("saved login {login_id_value} has no {what} for this site.");
                logged_login = login.as_deref();
                if !flag(input, "listUnread")? {
                    card = Some("no-secret");
                }
            }
            "no-code" => {
                let login_id_value = login.as_deref().unwrap_or("");
                note = format!("saved login {login_id_value} has no authenticator key for this site.");
                logged_login = login.as_deref();
            }
            "vault-unreadable" => {
                note = "the password manager could not be read.".to_string();
                card = Some("vault-unreadable");
            }
            _ => return Err(invalid()),
        }
        Ok(json!({
            "skipped": format!("OpenBot did not fill a saved login: {note}"),
            "card": card.map_or(Value::Null, |value| Value::String(value.to_string())),
            "loginId": logged_login.map_or(Value::Null, |value| Value::String(value.to_string()))
        }))
    }

    fn fill_vault_begin(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let tab_id = text(input, "tabId")?.to_string();
        let origin = text(input, "origin")?.to_string();
        let login_id = opt_text(input, "loginId");
        let agent_scripted_origin = flag(input, "agentScriptedOrigin")?;
        let with_code = flag(input, "withCode")?;
        let vault_fillable = flag(input, "vaultFillable")?;
        let kind = text(input, "kind")?.to_string();
        if agent_scripted_origin {
            if let Some(login_id) = login_id.as_ref().filter(|id| !id.is_empty()) {
                self.script_skipped_logins
                    .insert(tab_id.clone(), origin.clone());
            }
            let saved_login_skipped = self
                .script_skipped_logins
                .get(&tab_id)
                .is_some_and(|saved| saved == &origin);
            let note = opt_text(input, "note").unwrap_or_default();
            let planned = self.fill_vault_skip(
                "agent-scripted-origin",
                &json!({
                    "loginId": login_id,
                    "savedLoginSkipped": saved_login_skipped,
                    "note": note
                })
                .as_object()
                .cloned()
                .unwrap_or_default(),
            )?;
            return Ok(json!({
                "action": "skip",
                "reason": "agent-scripted-origin",
                "planned": planned
            }));
        }
        self.script_skipped_logins.shift_remove(&tab_id);
        if !vault_fillable {
            let planned = self.fill_vault_skip(
                "field-kind",
                &json!({
                    "loginId": login_id,
                    "kind": kind,
                    "withCode": with_code
                })
                .as_object()
                .cloned()
                .unwrap_or_default(),
            )?;
            return Ok(json!({
                "action": "skip",
                "reason": "field-kind",
                "planned": planned
            }));
        }
        Ok(json!({"action": "query"}))
    }

    fn fill_login_choice(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let kind = opt_text(input, "kind").unwrap_or_default();
        let login_id = opt_text(input, "loginId").filter(|text| !text.is_empty());
        let candidates = input
            .get("candidates")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|item| {
                        kind == "password"
                            || item.get("hasOneTimePassword") == Some(&Value::Bool(true))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let only = (candidates.len() == 1).then(|| candidates[0]);
        let normalize = |text: &str| text.trim().to_lowercase();
        let wanted = opt_text(input, "username")
            .map(|text| normalize(&text))
            .unwrap_or_default();
        let saved = only
            .and_then(|candidate| candidate.get("username").and_then(Value::as_str))
            .map(normalize)
            .unwrap_or_default();
        if only.is_some() && !wanted.is_empty() && !saved.is_empty() && saved != wanted {
            return Ok(json!({
                "chosen": Value::Null,
                "several": false,
                "otherAccount": true
            }));
        }
        let chosen = match login_id {
            Some(id) => Some(id),
            None => only
                .and_then(|candidate| candidate.get("id").and_then(Value::as_str))
                .map(str::to_string),
        }
        .filter(|text| !text.is_empty());
        match chosen {
            Some(id) => Ok(json!({
                "chosen": id,
                "several": false,
                "otherAccount": false
            })),
            None => Ok(json!({
                "chosen": Value::Null,
                "several": candidates.len() > 1,
                "otherAccount": false
            })),
        }
    }

    fn fill_vault_choose(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let chosen = flag(input, "chosen")?;
        let other_account = flag(input, "otherAccount")?;
        let several = flag(input, "several")?;
        let unknown = flag(input, "unknown")?;
        let login_id = opt_text(input, "loginId");
        let other_logins = flag(input, "otherLogins")?;
        let has_secret = flag(input, "hasSecret")?;
        let kind = opt_text(input, "kind").unwrap_or_default();
        let list_unread = flag(input, "listUnread")?;
        let with_code = flag(input, "withCode")?;
        let has_code = flag(input, "hasCode")?;
        let skip_reason = if !chosen && other_account {
            Some(("other-username", json!({})))
        } else if !chosen {
            Some(("no-login", json!({"several": several})))
        } else if unknown {
            Some((
                "unknown-login",
                json!({"login": login_id, "otherLogins": other_logins}),
            ))
        } else if !has_secret {
            Some((
                "no-secret",
                json!({"login": login_id, "kind": kind, "listUnread": list_unread}),
            ))
        } else if with_code && !has_code {
            Some(("no-code", json!({"login": login_id})))
        } else {
            None
        };
        if let Some((reason, fields)) = skip_reason {
            let mut fields = fields;
            let reason = reason.to_string();
            let planned = self.fill_vault_skip(
                &reason,
                fields.as_object_mut().ok_or_else(invalid)?,
            )?;
            return Ok(json!({
                "action": "skip",
                "reason": reason,
                "planned": planned
            }));
        }
        Ok(json!({"action": "submit"}))
    }

    fn tool_answer(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let decision = text(input, "decision")?.to_string();
        let responder = input.get("responder").filter(|value| !value.is_null());
        let via = if responder.is_some() { "remote" } else { "local" };
        let mut answer = Map::new();
        answer.insert("decision".to_string(), Value::String(decision.clone()));
        answer.insert("via".to_string(), Value::String(via.to_string()));
        if let Some(phone) = responder.and_then(|value| value.get("phone")).filter(|value| js_truthy(Some(value))) {
            answer.insert("phone".to_string(), phone.clone());
        }
        if decision == "accept"
            && let Some(choice) = input.get("choice")
            && !choice.is_null()
            && let Some(parsed) = parse_media_choice(choice)
        {
            answer.insert("choice".to_string(), parsed);
        }
        Ok(Value::Object(answer))
    }

    fn owner_card_call(&self, input: &Map<String, Value>) -> Result<Value, String> {
        if !flag(input, "answerBeforePresent")? || !flag(input, "dynamic")? {
            return Ok(Value::Null);
        }
        let approval = input.get("approval").and_then(Value::as_object);
        let params = input.get("params").and_then(Value::as_object);
        let field = |key: &str| params.and_then(|record| record.get(key)).and_then(Value::as_str).unwrap_or("").to_string();
        let approval_field = |key: &str| approval.and_then(|record| record.get(key)).cloned().unwrap_or(Value::Null);
        let thread_id = field("threadId");
        let turn_id = field("turnId");
        let tool = field("tool");
        let agent_id = approval.and_then(|record| record.get("agentId")).and_then(Value::as_str).unwrap_or("").to_string();
        let arguments = params.and_then(|record| record.get("arguments")).cloned().unwrap_or(Value::Null);
        let command = approval_field("command");
        let reason = approval_field("reason");
        let scope = json!([agent_id, thread_id, turn_id, tool]);
        let card = json!([command, reason]);
        let key = json!([agent_id, thread_id, turn_id, tool, arguments, card]);
        Ok(json!({
            "key": serde_json::to_string(&key).unwrap_or_default(),
            "scope": serde_json::to_string(&scope).unwrap_or_default(),
            "threadId": thread_id,
            "turnId": turn_id
        }))
    }

    fn entered_vault_item(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let kind = opt_text(input, "kind").unwrap_or_default();
        let empty = Map::new();
        let values = input.get("values").and_then(Value::as_object).unwrap_or(&empty);
        let trimmed = |key: &str| match values.get(key) {
            Some(Value::String(text)) => text.trim().to_string(),
            _ => String::new(),
        };
        match kind.as_str() {
            "login" => {
                if trimmed("website").is_empty() && js_falsy(values.get("password")) {
                    return Ok(Value::Null);
                }
                let password = match values.get("password") {
                    Some(Value::String(password)) => password.clone(),
                    _ => String::new(),
                };
                Ok(json!({
                    "kind": kind,
                    "id": Value::Null,
                    "website": trimmed("website"),
                    "username": trimmed("username"),
                    "notes": "",
                    "password": password
                }))
            }
            "card" => {
                if trimmed("number").is_empty() {
                    return Ok(Value::Null);
                }
                let (exp_month, exp_year) = entered_expiry(&trimmed("expiry"));
                let security = trimmed("securityCode");
                Ok(json!({
                    "kind": kind,
                    "id": Value::Null,
                    "label": trimmed("label"),
                    "nameOnCard": trimmed("nameOnCard"),
                    "expMonth": exp_month,
                    "expYear": exp_year,
                    "billingContactId": Value::Null,
                    "number": trimmed("number"),
                    "securityCode": if security.is_empty() { Value::Null } else { Value::String(security) }
                }))
            }
            "contact" => {
                let mut fields = Map::new();
                for key in ["label","fullName","address","address2","city","region","postalCode","country","phone","email"] {
                    fields.insert(key.to_string(), Value::String(trimmed(key)));
                }
                let any = fields.values().any(|value| value.as_str().is_some_and(|text| !text.is_empty()));
                if !any {
                    return Ok(Value::Null);
                }
                let mut item = Map::new();
                item.insert("kind".to_string(), Value::String(kind));
                item.insert("id".to_string(), Value::Null);
                for (key, value) in fields {
                    item.insert(key, value);
                }
                Ok(Value::Object(item))
            }
            _ => Ok(Value::Null),
        }
    }

    fn vault_change(&self, input: &Map<String, Value>) -> Result<Value, String> {
        let empty = Map::new();
        let args = input.get("args").and_then(Value::as_object).unwrap_or(&empty);
        let kind = args.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
        let allowed: Vec<&str> = match kind.as_str() {
            "login" => vec!["website","username","password","twoStepKey"],
            "card" => vec!["label","nameOnCard","expMonth","expYear","billingContactId"],
            "contact" => vec!["label","fullName","address","address2","city","region","postalCode","country","phone","email"],
            _ => Vec::new(),
        };
        for (key, value) in args.iter() {
            if value.is_null() || key == "kind" || key == "id" {
                continue;
            }
            if !allowed.contains(&key.as_str()) {
                return Ok(json!({"error": format!("{key} is not a field of a {kind}. Its fields are: {}.", allowed.join(", "))}));
            }
        }
        let has_id = args.get("id").is_some_and(|value| !value.is_null());
        let text_field = |key: &str| match args.get(key) {
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        };
        if kind == "login" {
            let two_step = args.get("twoStepKey").filter(|value| js_truthy(Some(value)));
            if two_step.is_some() && flag(input, "twoStepKeyInvalid")? {
                return Ok(json!({"error": VAULT_TWO_STEP_KEY_INVALID}));
            }
            if has_id {
                if args.get("website").is_some_and(|value| !value.is_null()) {
                    return Ok(json!({"error": "A saved login keeps its website. Omit website, or omit id to add a login."}));
                }
                return Ok(json!({
                    "kind": "login",
                    "id": args.get("id").cloned().unwrap_or(Value::Null),
                    "username": args.get("username").cloned().unwrap_or(Value::Null),
                    "password": args.get("password").cloned().unwrap_or(Value::Null),
                    "twoStepKey": args.get("twoStepKey").cloned().unwrap_or(Value::Null)
                }));
            }
            if text_field("website").trim().is_empty() || text_field("password").trim().is_empty() {
                return Ok(json!({"error": VAULT_LOGIN_ADD_FIELDS}));
            }
            let url_origin = opt_text(input, "urlOrigin");
            let url_hostname = opt_text(input, "urlHostname");
            if !flag(input, "urlHttp")? || url_origin.is_none() || url_hostname.as_deref().is_none_or(|text| text.is_empty()) {
                return Ok(json!({"error": "website must be an HTTP or HTTPS website, such as example.com or http://192.168.1.1."}));
            }
            let login = json!({
                "origin": url_origin.unwrap_or_default(),
                "username": args.get("username").and_then(Value::as_str).unwrap_or(""),
                "password": text_field("password")
            });
            let two_step_value = match args.get("twoStepKey") {
                Some(value) if js_truthy(Some(value)) => Some(value.clone()),
                _ => None
            };
            let mut saved = json!({"kind": "newLogin", "login": login});
            if let (Some(record), Some(value)) = (saved.as_object_mut(), two_step_value) {
                record.insert("twoStepKey".to_string(), value);
            }
            return Ok(saved);
        }
        if kind == "card" {
            if has_id {
                return Ok(json!({
                    "kind": "card",
                    "id": args.get("id").cloned().unwrap_or(Value::Null),
                    "label": args.get("label").cloned().unwrap_or(Value::Null),
                    "nameOnCard": args.get("nameOnCard").cloned().unwrap_or(Value::Null),
                    "expMonth": args.get("expMonth").cloned().unwrap_or(Value::Null),
                    "expYear": args.get("expYear").cloned().unwrap_or(Value::Null),
                    "billingContactId": args.get("billingContactId").cloned().unwrap_or(Value::Null)
                }));
            }
            return Ok(json!({"error": VAULT_CARD_ADD_REFUSED}));
        }
        let field_names = ["label","fullName","address","address2","city","region","postalCode","country","phone","email"];
        let mut fields = Map::new();
        for key in field_names {
            fields.insert(key.to_string(), args.get(key).cloned().unwrap_or(Value::Null));
        }
        let any_filled = field_names.iter().any(|key| args.get(*key).and_then(Value::as_str).is_some_and(|text| !text.trim().is_empty()));
        if !has_id && !any_filled {
            return Ok(json!({"error": "Give at least one contact field."}));
        }
        Ok(json!({"kind": "contact", "id": args.get("id").cloned().unwrap_or(Value::Null), "fields": fields}))
    }

    fn dispatch(&mut self, action: &str, input: &Map<String, Value>) -> Result<Value, String> {
        if action == "syncv" {
            return self.sync_arrays(input);
        }
        let normalized = match action_keys(action) {
            Some(keys) => Some(positional(input, keys)?),
            None => None,
        };
        let input = normalized.as_ref().unwrap_or(input);
        match action {
            "sync" => self.sync(input),
            "setHeldTakeover" => {
                let tab_id = text(input, "tabId")?.to_string();
                let thread_id = text(input, "threadId")?.to_string();
                let turn_id = text(input, "turnId")?.to_string();
                let result = input.get("result").cloned().ok_or_else(invalid)?;
                self.held_takeovers.insert(
                    held_takeover_key(&tab_id, &thread_id),
                    HeldTakeover {
                        tab_id,
                        thread_id,
                        turn_id,
                        result,
                    },
                );
                Ok(Value::Null)
            }
            "takeHeldTakeover" => {
                let tab_id = text(input, "tabId")?;
                let thread_id = text(input, "threadId")?;
                let turn_id = text(input, "turnId")?;
                let key = held_takeover_key(tab_id, thread_id);
                match self.held_takeovers.shift_remove(&key) {
                    Some(held) if held.turn_id == turn_id => Ok(held.result),
                    _ => Ok(Value::Null),
                }
            }
            "setHeldOwnerAnswer" => {
                let key = text(input, "key")?.to_string();
                let answer = input.get("answer").cloned().ok_or_else(invalid)?;
                self.held_owner_answers.insert(key, HeldOwnerAnswer { answer });
                Ok(Value::Null)
            }
            "takeHeldOwnerAnswer" => {
                let key = text(input, "key")?;
                Ok(self
                    .held_owner_answers
                    .shift_remove(key)
                    .map_or(Value::Null, |held| held.answer))
            }
            "deleteHeldOwnerAnswer" => {
                let key = text(input, "key")?;
                self.held_owner_answers.shift_remove(key);
                Ok(Value::Null)
            }
            "addHandedOverCall" => {
                let key = input_id_key(input, "requestId")?;
                self.handed_over_calls.insert(key, true);
                Ok(Value::Null)
            }
            "takeHandedOverCall" => {
                let key = input_id_key(input, "requestId")?;
                Ok(Value::Bool(
                    self.handed_over_calls.shift_remove(&key).is_some(),
                ))
            }
            "hasAttentionFor" => self.has_attention_for(input),
            "waitsFor" => self.waits_for(input),
            "waitsForPerson" => self.waits_for_person(input),
            "hasAttentionForTurn" => self.has_attention_for_turn(input),
            "browserTakeoverBlocks" => self.browser_takeover_blocks(input),
            "hasDetachedQuestionHoldingRestart" => self.has_detached_question_holding_restart(input),
            "asksUserInTurn" => self.asks_user_in_turn(input),
            "releaseForUserMessage" => self.release_for_user_message(input),
            "closeDetachedForUserMessage" => self.close_detached_for_user_message(input),
            "expireDetached" => self.expire_detached(input),
            "clearPrompts" => self.clear_prompts(input),
            "clearBrowserTakeovers" => self.clear_browser_takeovers(input),
            "clearApprovals" => self.clear_approvals(input),
            "clearForTurn" => self.clear_for_turn(input),
            "detachPromptsOf" => self.detach_prompts_of(input),
            "creditsHoldRecheckTargets" => Ok(self.credits_hold_recheck_targets()),
            "creditsHoldGroup" => self.credits_hold_group_op(input),
            "creditsHoldSummary" => self.credits_hold_summary_op(input),
            "creditsHoldOutcome" => self.credits_hold_outcome(input),
            "approvalRespond" => self.approval_respond(input),
            "creditsHoldStart" => self.credits_hold_start(input),
            "autoApprove" => self.auto_approve(input),
            "surfaceBrowserTakeover" => self.surface_browser_takeover(input),
            "takeoverWaitSchedule" => self.takeover_wait_schedule(input),
            "takeoverResolvePlan" => self.takeover_resolve_plan(input),
            "takeoverRespondPlan" => self.takeover_respond_plan(input),
            "takeoverSecretStart" => self.takeover_secret_start(input),
            "clearTakeoverStateForMissingTabs" => self.clear_takeover_state_for_missing_tabs(input),
            "surfaceDynamicPrompt" => self.surface_dynamic_prompt(input),
            "surfacePrompt" => self.surface_prompt(input),
            "surfaceUiBlock" => self.surface_ui_block(input),
            "surfaceMcpElicitation" => self.surface_mcp_elicitation(input),
            "detachDelay" => self.detach_delay(input),
            "limitQuestionPlan" => self.limit_question_plan(input),
            "cancelRequestPlan" => self.cancel_request_plan(input),
            "toolAnswer" => self.tool_answer(input),
            "ownerCardCall" => self.owner_card_call(input),
            "enteredVaultItem" => self.entered_vault_item(input),
            "vaultChange" => self.vault_change(input),
            "fillVaultBegin" => self.fill_vault_begin(input),
            "fillLoginChoice" => self.fill_login_choice(input),
            "fillVaultChoose" => self.fill_vault_choose(input),
            _ => Err(invalid()),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text(input, "op")?;
    let action = op.strip_prefix("attentionFlow.").ok_or_else(invalid)?;
    if action == "create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, FlowState::new());
        return value_result(json!({"instance": instance}));
    }
    if action == "drop" {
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
    let value = state.dispatch(action, input)?;
    value_result(value)
}
