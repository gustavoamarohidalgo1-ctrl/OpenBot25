use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, FlowState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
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

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn arg_str<'a>(input: &'a Map<String, Value>, key: &str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or("")
}

fn arg_bool(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn arg_f64(input: &Map<String, Value>, key: &str) -> f64 {
    number_of(input.get(key))
}

fn number_of(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(number)) => number
            .as_f64()
            .filter(|candidate| candidate.is_finite())
            .unwrap_or(0.0),
        _ => 0.0,
    }
}

fn number_of_value(value: &Value) -> f64 {
    number_of(Some(value))
}

fn string_of(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or("").to_string()
}

fn record_of(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn js_number_text(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        return format!("{value:.0}");
    }
    serde_json::Number::from_f64(value)
        .map(|number| number.to_string())
        .unwrap_or_else(|| "0".to_string())
}

fn json_number(value: f64) -> Value {
    if !value.is_finite() {
        return Value::Null;
    }
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
        return Value::from(value as i64);
    }
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}

fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn arg_num_text(input: &Map<String, Value>, key: &str) -> String {
    js_number_text(arg_f64(input, key))
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn js_truthy_value(value: &Value) -> bool {
    js_truthy(Some(value))
}

fn stringify(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

fn json_text(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string())
}

fn slice_utf16(text: &str, count: usize) -> String {
    crate::js_text::utf16_slice(text, 0, count)
}

fn js_trim(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut start = 0usize;
    let mut end = bytes.len();
    while start < end && matches!(bytes[start], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        start += 1;
    }
    while end > start && matches!(bytes[end - 1], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        end -= 1;
    }
    &text[start..end]
}

fn parse_js_number(text: &str) -> f64 {
    let trimmed = js_trim(text);
    if trimmed.is_empty() {
        return 0.0;
    }
    if trimmed == "Infinity" || trimmed == "+Infinity" {
        return f64::INFINITY;
    }
    if trimmed == "-Infinity" {
        return f64::NEG_INFINITY;
    }
    if let Some(rest) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        return u64::from_str_radix(rest, 16)
            .map(|value| value as f64)
            .unwrap_or(f64::NAN);
    }
    if let Some(rest) = trimmed.strip_prefix("0b").or_else(|| trimmed.strip_prefix("0B")) {
        return u64::from_str_radix(rest, 2)
            .map(|value| value as f64)
            .unwrap_or(f64::NAN);
    }
    if let Some(rest) = trimmed.strip_prefix("0o").or_else(|| trimmed.strip_prefix("0O")) {
        return u64::from_str_radix(rest, 8)
            .map(|value| value as f64)
            .unwrap_or(f64::NAN);
    }
    trimmed.parse::<f64>().unwrap_or(f64::NAN)
}

fn url_origin_text(url: &str) -> Option<String> {
    let trimmed = js_trim(url);
    let colon = trimmed.find(':')?;
    let scheme = trimmed[..colon].to_ascii_lowercase();
    if scheme.is_empty()
        || !scheme
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic())
        || !scheme
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
    {
        return None;
    }
    if scheme == "blob" {
        let inner = &trimmed[colon + 1..];
        return Some(url_origin_text(inner).unwrap_or_else(|| "null".to_string()));
    }
    let special = matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp");
    if !special {
        return Some("null".to_string());
    }
    let after = &trimmed[colon + 1..];
    let slash = after.len() - after.trim_start_matches('/').len();
    let tail = &after[slash..];
    let end = tail
        .find(|ch| matches!(ch, '/' | '?' | '#'))
        .unwrap_or(tail.len());
    let authority = &tail[..end];
    if authority.is_empty() {
        return None;
    }
    let host_port = match authority.rfind('@') {
        Some(index) => &authority[index + 1..],
        None => authority,
    };
    if host_port.is_empty() {
        return None;
    }
    let (host, port_text) = if host_port.starts_with('[') {
        let close = host_port.find(']')?;
        let host = host_port[..=close].to_ascii_lowercase();
        let rest = &host_port[close + 1..];
        let port = if let Some(value) = rest.strip_prefix(':') {
            Some(value)
        } else if rest.is_empty() {
            None
        } else {
            return None;
        };
        (host, port)
    } else if let Some(index) = host_port.rfind(':') {
        (
            host_port[..index].to_ascii_lowercase(),
            Some(&host_port[index + 1..]),
        )
    } else {
        (host_port.to_ascii_lowercase(), None)
    };
    if host.is_empty() {
        return None;
    }
    let default_port = match scheme.as_str() {
        "http" | "ws" => Some(80u32),
        "https" | "wss" => Some(443u32),
        "ftp" => Some(21u32),
        _ => None,
    };
    let mut port_suffix = String::new();
    if let Some(port_text) = port_text {
        if !port_text.is_empty() {
            let parsed: u32 = port_text.parse().ok()?;
            if Some(parsed) != default_port {
                port_suffix = format!(":{parsed}");
            }
        }
    }
    Some(format!("{scheme}://{host}{port_suffix}"))
}

#[derive(Clone)]
struct TargetEntry {
    record: Value,
    element_body: String,
    unchanged_since: Option<f64>,
}

#[derive(Clone)]
struct TargetSession {
    session_id: String,
    url: String,
}

#[derive(Default)]
struct FlowState {
    targets: IndexMap<String, TargetEntry>,
    last_snapshot_revision: Option<f64>,
    reference_floor: f64,
    had_snapshot: bool,
    target_sessions: IndexMap<String, TargetSession>,
    upload_documents: IndexMap<String, bool>,
    viewports: Vec<(u64, Value)>,
    next_viewport_token: u64,
    pointer: Option<(Value, Option<String>)>,
    view_button: Option<String>,
    view_press: Option<Value>,
}

impl FlowState {
    fn new() -> Self {
        Self {
            targets: IndexMap::new(),
            last_snapshot_revision: None,
            reference_floor: 0.0,
            had_snapshot: false,
            target_sessions: IndexMap::new(),
            upload_documents: IndexMap::new(),
            viewports: Vec::new(),
            next_viewport_token: 1,
            pointer: None,
            view_button: None,
            view_press: None,
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let name = op.strip_prefix("browserCdpFlow.").ok_or_else(invalid)?;
    if name == "create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, FlowState::new());
        return value_result(json!({ "instance": instance }));
    }
    if name == "drop" {
        let instance = input
            .get("instance")
            .and_then(Value::as_u64)
            .ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    if let Some(value) = run_stateless(name, input)? {
        return value_result(value);
    }
    let instance = input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match name {
        "clearReferences" => {
            state.targets.clear();
            state.last_snapshot_revision = None;
            state.had_snapshot = false;
            Value::Null
        }
        "clearSubframeReferences" => {
            state.targets.retain(|_, entry| {
                !entry
                    .record
                    .as_object()
                    .is_some_and(|record| record.contains_key("targetId"))
            });
            Value::Null
        }
        "referenceFloor" => {
            if state.had_snapshot {
                json_number(state.reference_floor)
            } else {
                Value::Null
            }
        }
        "lastRevision" => state
            .last_snapshot_revision
            .map_or(Value::Null, json_number),
        "isCurrentReference" => {
            let reference = text_field(input, "ref")?;
            Value::Bool(reference_target_entry(state, reference).is_some())
        }
        "inReferenceChain" => {
            let revision = arg_f64(input, "revision");
            Value::Bool(in_reference_chain(state, revision))
        }
        "referenceTarget" => {
            let reference = text_field(input, "ref")?;
            reference_target_entry(state, reference)
                .map(|entry| entry.record.clone())
                .unwrap_or(Value::Null)
        }
        "referenceTargetPlan" => reference_target_plan(&*state, input)?,
        "fillReferenceTarget" => {
            let reference = text_field(input, "ref")?;
            match reference_target_entry(state, reference) {
                Some(entry) => {
                    let target_id = entry
                        .record
                        .as_object()
                        .and_then(|record| record.get("targetId"));
                    if js_truthy(target_id) {
                        Value::Null
                    } else {
                        entry.record.clone()
                    }
                }
                None => Value::Null,
            }
        }
        "referenceRefs" => Value::Array(
            state
                .targets
                .keys()
                .cloned()
                .map(Value::String)
                .collect(),
        ),
        "snapshotCommit" => snapshot_commit(&mut *state, input)?,
        "targetSessionAttach" => {
            let target_id = text_field(input, "targetId")?.to_string();
            let session_id = text_field(input, "sessionId")?.to_string();
            let url = arg_str(input, "url").to_string();
            state
                .target_sessions
                .insert(target_id, TargetSession { session_id, url });
            Value::Null
        }
        "targetSessionForget" => {
            let session_id = text_field(input, "sessionId")?.to_string();
            state
                .target_sessions
                .retain(|_, session| session.session_id != session_id);
            Value::Null
        }
        "targetSessionLookup" => {
            let frame_id = text_field(input, "frameId")?;
            match state.target_sessions.get(frame_id) {
                Some(session) => json!({
                    "sessionId": session.session_id.clone(),
                    "url": session.url.clone(),
                }),
                None => Value::Null,
            }
        }
        "targetSessionsKeys" => Value::Array(
            state
                .target_sessions
                .keys()
                .cloned()
                .map(Value::String)
                .collect(),
        ),
        "targetSessionsValues" => Value::Array(
            state
                .target_sessions
                .values()
                .map(|session| Value::String(session.session_id.clone()))
                .collect(),
        ),
        "targetSessionsClear" => {
            state.target_sessions.clear();
            Value::Null
        }
        "focusChainOwners" => focus_chain_owners(&*state, input)?,
        "snapshotTargets" => snapshot_targets(&*state, input)?,
        "uploadDocumentAdd" => {
            let document_id = text_field(input, "documentId")?.to_string();
            state.upload_documents.insert(document_id, true);
            Value::Null
        }
        "uploadDocuments" => Value::Array(
            state
                .upload_documents
                .keys()
                .cloned()
                .map(Value::String)
                .collect(),
        ),
        "uploadDocumentCount" => Value::from(state.upload_documents.len()),
        "hasUploadDocuments" => Value::Bool(!state.upload_documents.is_empty()),
        "uploadIdentityFinish" => upload_identity_finish(&mut *state, input)?,
        "uploadClear" => {
            state.upload_documents.clear();
            Value::Null
        }
        "viewViewportAdd" => {
            let viewport = input.get("viewport").cloned().ok_or_else(invalid)?;
            if !viewport.is_object() {
                return Err(invalid());
            }
            let token = state.next_viewport_token;
            state.next_viewport_token = state.next_viewport_token.saturating_add(1);
            state.viewports.push((token, viewport));
            Value::from(token)
        }
        "viewViewportRelease" => {
            let token = input
                .get("token")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)?;
            if let Some(index) = state.viewports.iter().position(|entry| entry.0 == token) {
                state.viewports.remove(index);
                Value::Bool(true)
            } else {
                Value::Bool(false)
            }
        }
        "lastViewport" => state
            .viewports
            .last()
            .map_or(Value::Null, |entry| entry.1.clone()),
        "pointerSet" => {
            let point = input.get("point").cloned().ok_or_else(invalid)?;
            let session_id = input.get("sessionId").and_then(Value::as_str).map(str::to_string);
            state.pointer = Some((point, session_id));
            Value::Null
        }
        "pointerIn" => {
            let session_id = input.get("sessionId").and_then(Value::as_str).map(str::to_string);
            match &state.pointer {
                Some((point, stored_session))
                    if stored_session.as_deref() == session_id.as_deref() =>
                {
                    point.clone()
                }
                _ => Value::Null,
            }
        }
        "viewportMouseUpdate" => {
            let action = text_field(input, "action")?;
            let x = arg_f64(input, "x");
            let y = arg_f64(input, "y");
            let button = arg_str(input, "button").to_string();
            let held = state
                .view_button
                .as_ref()
                .map_or(Value::Null, |value| Value::String(value.clone()));
            let point = json!({ "x": json_number(x), "y": json_number(y) });
            state.pointer = Some((point.clone(), None));
            if action == "down" {
                state.view_button = Some(button);
                state.view_press = Some(point);
            } else if action == "up" {
                state.view_button = None;
            }
            json!({ "held": held })
        }
        "viewPressGet" => state.view_press.clone().unwrap_or(Value::Null),
        "viewPressClear" => {
            state.view_press = None;
            Value::Null
        }
        "releaseViewButton" => {
            state.view_button = None;
            Value::Null
        }
        "appliedEnvironment" => {
            let environment = input.get("environment").cloned().unwrap_or(Value::Null);
            applied_environment_with_state(&*state, &environment)
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}

fn run_stateless(name: &str, input: &Map<String, Value>) -> Result<Option<Value>, String> {
    let value = match name {
        "message" => Value::String(message_text(input)?),
        "fingerprintPlan" => fingerprint_plan(),
        "script" => Value::String(script_text(input)?),
        "domQuietScript" => Value::String(dom_quiet_script_text(input)?),
        "documentIdFunction" => Value::String(document_id_function_text()),
        "documentIdsExpression" => Value::String(document_ids_expression_text(input)?),
        "frameWaitPlan" => frame_wait_plan(input),
        "urlOrigin" => url_origin_op(input),
        "readViewport" => read_viewport_op(input),
        "snapshotSettlePlan" => snapshot_settle_plan(input),
        "evaluateResult" => evaluate_result_op(input)?,
        "callNodeResult" => call_node_result_op(input)?,
        "secretLabels" => secret_labels_op(input),
        "secretFieldDecision" => secret_field_decision_op(input),
        "secretDistinct" => secret_distinct_op(input),
        "secretKind" => secret_kind_op(input),
        "secretKeptPlan" => secret_kept_plan_op(input),
        "secretScanOk" => Value::Bool(secret_scan_ok_op(input)),
        "cardSecureCheck" => card_secure_check_op(input),
        "cardFillCheck" => card_fill_check_op(input),
        "fillDocumentNodeId" => fill_document_node_id_op(input),
        "fillDocumentSame" => Value::Bool(fill_document_same_op(input)),
        "fillStateValue" => fill_state_value_op(input),
        "fillFingerprintEmpty" => Value::Bool(fill_fingerprint_empty_op(input)),
        "fillVerifyCheck" => Value::Bool(fill_verify_check_op(input)),
        "targetAccess" => target_access_op(input),
        "pointTarget" => point_target_op(input),
        "referenceChanged" => reference_changed_op(input),
        "semanticSelectionPlan" => semantic_selection_plan_op(input),
        "describedMatch" => described_match_op(input),
        "targetFingerprintInputs" => target_fingerprint_inputs_op(input),
        "targetFingerprintFinish" => target_fingerprint_finish_op(input),
        "resolveObjectId" => Value::String(resolve_object_id_op(input)),
        "callResultObjectId" => Value::String(call_result_object_id_op(input)),
        "nodeBackendNodeId" => json_number(node_backend_node_id_op(input)),
        "screenshotViewportMeasurement" => screenshot_viewport_measurement_op(input),
        "screenshotClipSize" => screenshot_clip_size_op(input),
        "imageNeedsResize" => Value::Bool(image_needs_resize_op(input)),
        "screencastFrame" => screencast_frame_op(input),
        "screencastStartParams" => screencast_start_params_op(input),
        "waitConditionTarget" => wait_condition_target_op(input),
        "dragPlan" => drag_plan_op(input),
        "selectStateValue" => select_state_value_op(input),
        "checkedPlan" => checked_plan_op(input),
        "chooserWaitMs" => json_number(chooser_wait_ms_op(input)),
        "chooserOpenedPlan" => chooser_opened_plan_op(input),
        "uploadIdentityResult" => upload_identity_result_op(input),
        "alertEligible" => alert_eligible_op(input),
        "dialogOpenPlan" => dialog_open_plan_op(input),
        "dialogOwnedBy" => Value::Bool(dialog_owned_by_op(input)),
        "ownerMatches" => Value::Bool(owner_matches_op(input)),
        "highlightParams" => highlight_params_op(input),
        "requestQuietFloor" => json_number(request_quiet_floor_op(input)),
        "domQuietResultsOk" => Value::Bool(dom_quiet_results_ok_op(input)),
        "settleQuietCatch" => settle_quiet_catch_op(input),
        "navigationError" => Value::String(navigation_error_op(input)),
        "leasePlan" => lease_plan_op(input),
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn message_text(input: &Map<String, Value>) -> Result<String, String> {
    let key = text_field(input, "key")?;
    let text = |name: &str| arg_str(input, name).to_string();
    let number = |name: &str| arg_num_text(input, name);
    let value = match key {
        "targetPrefix" => format!("{}: {}", text("label"), text("reason")),
        "authFieldInvalid" => format!(
            "{} is not an enabled, editable password, text, tel, or number input of this page. Target the input itself, not its label or container.",
            text("label")
        ),
        "authFieldNotOnPage" => format!(
            "{} is not on this page. Take a fresh snapshot and target the page's submit button.",
            text("label")
        ),
        "authOtherFrame" => format!(
            "{} is in another frame than the first field target. Target one form.",
            text("label")
        ),
        "authFieldsDistinct" => "Authentication fields must be distinct.".to_string(),
        "authFieldNotAvailable" => format!(
            "{} is no longer available. Take a fresh snapshot.",
            text("label")
        ),
        "authHiddenEnter" => "The password field is hidden, so Enter cannot be pressed in it. Use submission=click with the page's sign-in button as submitTarget.".to_string(),
        "authPageChanged" => "Authentication page changed.".to_string(),
        "authTargetChanged" => "Authentication target changed.".to_string(),
        "authFieldNotKept" => "Authentication field did not keep the value.".to_string(),
        "authSecureFailure" => {
            let reason = text("reason");
            if reason.is_empty() {
                "Secure authentication could not be completed. Take over to check the page.".to_string()
            } else {
                format!(
                    "Secure authentication could not be completed. {reason} Take over to check the page."
                )
            }
        }
        "cardUnavailable" => format!("The {} target {}", text("field"), text("reason")),
        "cardEachFieldOwn" => "Each card field needs its own target.".to_string(),
        "cardUnavailableHere" => format!(
            "The {} target is unavailable here. Take a fresh snapshot, or use request_takeover.",
            text("field")
        ),
        "cardNotHttps" => format!(
            "The {} target is not in an HTTPS page. Use request_takeover.",
            text("field")
        ),
        "cardNotEnabled" => format!(
            "The {} target is not an enabled field that takes this value.",
            text("field")
        ),
        "cardSendsGet" => format!(
            "The {} target is in a form that sends its fields in the page address. Use request_takeover.",
            text("field")
        ),
        "cardNoSaved" => format!(
            "The {} target has no saved value on this card. Leave it to the user with request_takeover.",
            text("field")
        ),
        "cardUnavailableFresh" => format!(
            "The {} target is unavailable. Take a fresh snapshot.",
            text("field")
        ),
        "cardPageChangedSnapshot" => "The card page changed. Take a fresh snapshot.".to_string(),
        "cardPageChanged" => "The card page changed.".to_string(),
        "cardFillStopped" => {
            let fields = text("fields");
            let cleaned = text("cleaned");
            let joined = if fields.is_empty() { "none".to_string() } else { fields };
            format!(
                "Card fill stopped. Filled fields: {joined}. Read the page before you continue. {cleaned}"
            )
            .trim()
            .to_string()
        }
        "tabClosed" => "Browser tab was closed.".to_string(),
        "typingRequiresElement" => "Typing requires an element target.".to_string(),
        "pressRequiresElement" => "Press requires an element target, not coordinates.".to_string(),
        "checkedInvalidState" => "Target returned an invalid checked state.".to_string(),
        "checkedRadioCannotClear" => "A selected radio button cannot be cleared directly. Select another radio option instead.".to_string(),
        "checkedDidNotReach" => "Target did not reach the requested checked state.".to_string(),
        "dragCrossFrame" => "Cross-frame drag is not supported.".to_string(),
        "uploadCount" => "Upload requires between 1 and 10 files.".to_string(),
        "uploadPathBytes" => "Upload path arguments exceed 64 KB.".to_string(),
        "uploadFileMissing" => format!(
            "Upload file does not exist or is not a regular file: {}",
            text("path")
        ),
        "chooserInterceptFailed" => "Unable to intercept the file chooser.".to_string(),
        "chooserNotOpened" => "The target was clicked but did not open a file chooser. Take a fresh snapshot.".to_string(),
        "chooserNoFileInput" => "The file chooser has no file input.".to_string(),
        "chooserSingleOnly" => "The file chooser accepts only one file.".to_string(),
        "uploadDocumentIdentify" => "Unable to identify the upload document.".to_string(),
        "uploadDocumentsInvalid" => "Browser documents returned invalid identities.".to_string(),
        "navigationFailed" => format!("Navigation failed: {}", text("errorText")),
        "waitCardName" => "A wait cannot name a filled card value.".to_string(),
        "waitSecretDocument" => "A wait cannot check page text or the address while the page can show a password or code that OpenBot typed. Use snapshots until it navigates.".to_string(),
        "domNotQuiet" => "DOM did not become quiet.".to_string(),
        "waitTimedOut" => "Browser wait condition timed out.".to_string(),
        "evaluationFailed" => format!("Browser evaluation failed: {}", text("description")),
        "evaluationNotSerializable" => "Browser evaluation result is not JSON-serializable.".to_string(),
        "evaluationTooLarge" => format!(
            "Browser evaluation result exceeds {} KB ({} bytes). {}",
            js_number_text(js_round(arg_f64(input, "maxBytes") / 1024.0)),
            number("bytes"),
            text("suffix")
        ),
        "requiresElementTarget" => "This operation requires an element target, not coordinates.".to_string(),
        "targetCardName" => "A target cannot name a filled card value.".to_string(),
        "targetSecretShown" => "While the page can show a password or code that OpenBot typed, use a ref from a fresh snapshot as the target until it navigates.".to_string(),
        "pointOutsideViewport" => format!(
            "Point target is outside the current viewport ({}x{}).",
            number("width"),
            number("height")
        ),
        "staleReference" => "Stale browser reference. Take a fresh snapshot before acting.".to_string(),
        "referenceUnavailable" => "Element reference is no longer available. Take a fresh snapshot.".to_string(),
        "referenceNotVisible" => "Element reference is no longer visible.".to_string(),
        "referenceChanged" => "Stale browser reference. The target changed after the snapshot.".to_string(),
        "cssAmbiguous" => format!(
            "CSS selector is ambiguous (at least {} matches): {}",
            number("count"),
            text("selector")
        ),
        "cssNoMatch" => format!("No element matches CSS selector: {}", text("selector")),
        "cssResolveFailed" => format!("Unable to resolve CSS selector: {}", text("selector")),
        "semanticNavigated" => "Page navigated during semantic target collection. Take a fresh snapshot.".to_string(),
        "noElementMatches" => format!("No element matches {}.", text("described")),
        "targetAmbiguous" => format!(
            "Target is ambiguous (at least {} matches): {}",
            number("count"),
            text("described")
        ),
        "nthMissing" => {
            let matches = arg_f64(input, "matches");
            let plural = if matches == 1.0 { "" } else { "s" };
            format!(
                "{} has no match at that index: it matches {} element{}, and nth counts from 0.",
                text("described"),
                js_number_text(matches),
                plural
            )
        }
        "elementNoBounds" => "Element has no visible clickable bounds.".to_string(),
        "elementNoPoint" => "Element has no visible clickable point.".to_string(),
        "targetCovered" => format!(
            "Target is covered by {} (backendNodeId {}). Dismiss the covering layer or choose a visible point.",
            text("name"),
            number("blockerId")
        ),
        "elementInFrameClip" => "This element is in a frame that the image cannot clip. Call screenshot without a target.".to_string(),
        "elementDetached" => "Element is no longer attached to the document.".to_string(),
        "selectDetached" => "Select element is no longer attached to the document.".to_string(),
        "optionUnavailable" => "Requested select option is no longer available.".to_string(),
        "optionDetached" => "Requested select option is no longer attached to the document.".to_string(),
        "pageStopped" => "The page of this browser tab stopped. Load it again with navigate.".to_string(),
        "cdpInvalidResult" => format!("CDP {} returned an invalid result.", text("method")),
        "typingTimedOut" => format!(
            "Browser typing timed out after {} of {} characters reached the page. The page kept them. Read the page before sending the rest, or the repeated part is entered twice.",
            number("sent"),
            number("total")
        ),
        "dialogClosed" => "This dialog is closed. A person answered it, or the page closed it. Read the tab again.".to_string(),
        "dialogForPerson" => "Only a person can answer this dialog in the tab. Ask the user to answer it.".to_string(),
        _ => return Err(invalid()),
    };
    Ok(value)
}

fn fingerprint_plan() -> Value {
    let fields = "[this.localName, this.type, this.id, this.name, this.getAttribute('autocomplete'), this.getAttribute('aria-label'), this.form?.action, this.form?.method, [...(this.form?.elements ?? [])].some((element) => element.hasAttribute('formmethod') && element.getAttribute('formmethod').trim().toLowerCase() !== 'post')]";
    let function = format!("function() {{ return JSON.stringify({fields}); }}");
    json!({ "fields": fields, "function": function })
}

fn script_text(input: &Map<String, Value>) -> Result<String, String> {
    let name = text_field(input, "name")?;
    let value = match name {
        "authFieldValid" => "function(input) { return this.isConnected && this.ownerDocument === document && (location.protocol === 'https:' || location.protocol === 'http:') && (!input || (this.localName === 'input' && !this.disabled && !this.readOnly && ['password','text','tel','number'].includes(this.type))) ? location.origin : false; }".to_string(),
        "authTargetValid" => "function(origin, input) { return this.isConnected && this.ownerDocument === document && location.origin === origin && (!input || (!this.disabled && !this.readOnly)); }".to_string(),
        "authFocusSelect" => {
            let count_typed_keys = arg_str(input, "countTypedKeys");
            format!("function(origin, keyed) {{\n                if (!this.isConnected || this.ownerDocument !== document || location.origin !== origin || this.disabled || this.readOnly) throw new Error('Authentication target changed.');\n                this.select();\n                if (keyed) {{{count_typed_keys}}}\n              }}")
        }
        "authKeptValue" => "function(text) { return this.value === text; }".to_string(),
        "authResetValue" => "function() { this.value = ''; }".to_string(),
        "authClearValue" => "function(keep) { const kept = keep && this.type === 'password'; if (!kept) this.value = ''; this.defaultValue = ''; return kept || this.value === ''; }".to_string(),
        "selectState" => "function() { return { connected: this.isConnected, selectedIndex: this.selectedIndex }; }".to_string(),
        "selectSelected" => "function() { return Array.from(this.options, (option, index) => option.selected ? index : -1).filter(index => index >= 0); }".to_string(),
        "blur" => "function() { this.blur(); }".to_string(),
        "scrollBy" => "function(x, y) { this.scrollBy({ left: x, top: y, behavior: 'instant' }); }".to_string(),
        "isChecked" => "function() { return Boolean(this.checked); }".to_string(),
        "isFileInput" => "function() { return this.localName === 'input' && this.type === 'file'; }".to_string(),
        "clearFileInput" => "function() { this.files = new DataTransfer().files; }".to_string(),
        "optionsIndex" => "function(index) { return this.options[index]; }".to_string(),
        "ownerDocument" => "function() { return this.ownerDocument === document; }".to_string(),
        "documentReady" => "document.readyState !== 'loading'".to_string(),
        "innerViewport" => "({ width: innerWidth, height: innerHeight, scale: devicePixelRatio })".to_string(),
        _ => return Err(invalid()),
    };
    Ok(value)
}

fn dom_quiet_script_text(input: &Map<String, Value>) -> Result<String, String> {
    let mode = text_field(input, "mode")?;
    let deadline_ms = arg_f64(input, "deadlineMs") as i64;
    let floor_ms = arg_f64(input, "floorMs") as i64;
    let mode_json = json_text(mode);
    let watch_key = json_text("openbot.domQuietWatch");
    let max_scanned = 10_000i64;
    let lifetime_ms = 30_000i64;
    let quiet_ms = 150i64;
    Ok(format!(
        "(() => {{\n  const key = Symbol.for({watch_key});\n  let watch = globalThis[key];\n  if (!watch) {{\n    const created = {{ last: performance.now(), observers: [], roots: new Set(), expiry: undefined }};\n    const discover = () => {{\n      const pending = [document];\n      let scanned = 0;\n      while (pending.length && scanned < {max_scanned}) {{\n        const root = pending.shift();\n        if (!root) continue;\n        if (!created.roots.has(root)) {{\n          const observer = new MutationObserver(changed);\n          observer.observe(root, {{ subtree: true, childList: true, attributes: true, characterData: true }});\n          created.roots.add(root);\n          created.observers.push(observer);\n          created.last = performance.now();\n        }}\n        const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);\n        let node;\n        while ((node = walker.nextNode()) && scanned < {max_scanned}) {{\n          scanned++;\n          if (node.shadowRoot) pending.push(node.shadowRoot);\n          if (node.localName === 'iframe' || node.localName === 'frame') {{\n            try {{ if (node.contentDocument) pending.push(node.contentDocument); }} catch {{}}\n          }}\n        }}\n      }}\n    }};\n    const changed = () => {{\n      created.last = performance.now();\n      discover();\n    }};\n    created.stop = () => {{\n      clearTimeout(created.expiry);\n      for (const observer of created.observers) observer.disconnect();\n      if (globalThis[key] === created) delete globalThis[key];\n    }};\n    discover();\n    globalThis[key] = created;\n    watch = created;\n  }}\n  clearTimeout(watch.expiry);\n  watch.expiry = setTimeout(watch.stop, {lifetime_ms});\n  if ({mode_json} === 'watch') return true;\n  if ({mode_json} === 'fresh') watch.last = performance.now();\n  const started = performance.now();\n  return new Promise(resolve => {{\n    let quietTimer;\n    let deadlineTimer;\n    const done = value => {{\n      clearTimeout(quietTimer);\n      clearTimeout(deadlineTimer);\n      watch.stop();\n      resolve(value);\n    }};\n    const check = () => {{\n      const now = performance.now();\n      const left = Math.max({quiet_ms} - (now - watch.last), {floor_ms} - (now - started));\n      if (left <= 0) done(true);\n      else quietTimer = setTimeout(check, Math.ceil(left));\n    }};\n    deadlineTimer = setTimeout(() => done(false), {deadline_ms});\n    check();\n  }});\n}})()"
    ))
}

fn document_id_function_text() -> String {
    "function() {\n    const documentNode = this.nodeType === Node.DOCUMENT_NODE ? this : this.ownerDocument;\n    if (!documentNode) return null;\n    const key = \"__openbot_browser_document_id__\";\n    if (typeof documentNode[key] !== 'string') {\n      const values = crypto.getRandomValues(new Uint32Array(4));\n      const value = Array.from(values, number => number.toString(16).padStart(8, '0')).join('');\n      Object.defineProperty(documentNode, key, { value });\n    }\n    return documentNode[key];\n  }".to_string()
}

fn document_ids_expression_text(input: &Map<String, Value>) -> Result<String, String> {
    let ids = input
        .get("ids")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let ids_json = serde_json::to_string(ids).map_err(|_| invalid())?;
    let property_json = json_text("__openbot_browser_document_id__");
    let max_scanned = 10_000i64;
    Ok(format!(
        "(() => {{\n    const key = {property_json};\n    const wanted = new Set({ids_json});\n    const pending = [document];\n    const seen = new Set();\n    const ids = [];\n    let scanned = 0;\n    while (pending.length && scanned < {max_scanned} && wanted.size > 0) {{\n      const root = pending.shift();\n      if (!root || seen.has(root)) continue;\n      seen.add(root);\n      const documentNode = root.nodeType === Node.DOCUMENT_NODE ? root : root.ownerDocument;\n      if (documentNode && typeof documentNode[key] === 'string' && wanted.has(documentNode[key])) {{\n        ids.push(documentNode[key]);\n        wanted.delete(documentNode[key]);\n      }}\n      const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);\n      let node;\n      while ((node = walker.nextNode()) && scanned < {max_scanned}) {{\n        scanned++;\n        if (node.shadowRoot) pending.push(node.shadowRoot);\n        if (node.localName === 'iframe' || node.localName === 'frame') {{\n          try {{ if (node.contentDocument) pending.push(node.contentDocument); }} catch {{}}\n        }}\n      }}\n    }}\n    return {{ ids, complete: wanted.size === 0 || scanned < {max_scanned} }};\n  }})()"
    ))
}

fn frame_wait_plan(input: &Map<String, Value>) -> Value {
    let now = arg_f64(input, "now");
    let deadline = match input.get("deadline") {
        Some(Value::Number(number)) => number.as_f64().filter(|value| value.is_finite()),
        _ => None,
    };
    let settle_reserve = arg_f64(input, "settleReserveMs");
    let wait_ms = match deadline {
        Some(deadline) => 1_500.0_f64.min(deadline - now - settle_reserve),
        None => 1_500.0,
    };
    let drop_frame = "new Promise((resolve) => requestAnimationFrame(() => setTimeout(resolve, 0)))";
    let expression = if arg_bool(input, "newPage") {
        format!(
            "performance.now() - (performance.getEntriesByType(\"navigation\")[0]?.responseStart ?? 0) < 1500 && {drop_frame}"
        )
    } else {
        drop_frame.to_string()
    };
    json!({ "ms": json_number(wait_ms), "expression": expression })
}

fn url_origin_op(input: &Map<String, Value>) -> Value {
    let url = arg_str(input, "url");
    match url_origin_text(url) {
        Some(origin) => json!({ "ok": true, "origin": origin }),
        None => json!({ "ok": false }),
    }
}

fn read_viewport_op(input: &Map<String, Value>) -> Value {
    let metrics = input.get("metrics").unwrap_or(&Value::Null);
    let environment = record_of(input.get("environment"));
    let browser_viewport = environment
        .and_then(|env| env.get("viewport"))
        .and_then(Value::as_object);
    let raw_width = number_of(metrics.get("cssLayoutViewport").and_then(|value| value.get("clientWidth")));
    let raw_height = number_of(metrics.get("cssLayoutViewport").and_then(|value| value.get("clientHeight")));
    let fallback_width = number_of(browser_viewport.and_then(|viewport| viewport.get("width")));
    let fallback_height = number_of(browser_viewport.and_then(|viewport| viewport.get("height")));
    let chosen_width = if raw_width != 0.0 { raw_width } else { fallback_width };
    let chosen_height = if raw_height != 0.0 { raw_height } else { fallback_height };
    let width = (chosen_width + 0.5).floor();
    let height = (chosen_height + 0.5).floor();
    let mut out = browser_viewport.cloned().unwrap_or_default();
    out.insert("width".to_string(), json_number(width));
    out.insert("height".to_string(), json_number(height));
    Value::Object(out)
}

fn exception_description(value: &Value) -> String {
    let from_exception = value
        .get("exception")
        .and_then(|exception| exception.get("description"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let text = if from_exception.is_empty() {
        value
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    } else {
        from_exception
    };
    if text.is_empty() {
        "Unknown page error".to_string()
    } else {
        text
    }
}

fn evaluation_too_large_text(max_bytes: f64, bytes: usize, suffix: &str) -> String {
    format!(
        "Browser evaluation result exceeds {} KB ({} bytes). {}",
        js_number_text(js_round(max_bytes / 1024.0)),
        bytes,
        suffix
    )
}

fn evaluate_result_op(input: &Map<String, Value>) -> Result<Value, String> {
    let result = record_of(input.get("result")).ok_or_else(invalid)?;
    if let Some(exception) = result.get("exceptionDetails").and_then(Value::as_object) {
        let description = exception_description(&Value::Object(exception.clone()));
        return Ok(json!({ "ok": false, "error": format!("Browser evaluation failed: {description}") }));
    }
    let remote = result.get("result").and_then(Value::as_object);
    if arg_bool(input, "undefinedAsNull")
        && remote
            .and_then(|object| object.get("type"))
            .and_then(Value::as_str)
            == Some("undefined")
    {
        return Ok(json!({ "ok": true, "value": null }));
    }
    let Some(remote) = remote else {
        return Ok(json!({ "ok": false, "error": "Browser evaluation result is not JSON-serializable." }));
    };
    if !remote.contains_key("value") || remote.contains_key("unserializableValue") {
        return Ok(json!({ "ok": false, "error": "Browser evaluation result is not JSON-serializable." }));
    }
    let value = remote.get("value").cloned().unwrap_or(Value::Null);
    let Ok(serialized) = serde_json::to_string(&value) else {
        return Ok(json!({ "ok": false, "error": "Browser evaluation result is not JSON-serializable." }));
    };
    let bytes = serialized.len();
    let max_bytes = arg_f64(input, "maxBytes");
    if (bytes as f64) > max_bytes {
        let suffix = arg_str(input, "browserValueTooLarge");
        return Ok(json!({
            "ok": false,
            "error": evaluation_too_large_text(max_bytes, bytes, suffix),
        }));
    }
    Ok(json!({ "ok": true, "value": value }))
}

fn call_node_result_op(input: &Map<String, Value>) -> Result<Value, String> {
    let result = record_of(input.get("result")).ok_or_else(invalid)?;
    if let Some(exception) = result.get("exceptionDetails").and_then(Value::as_object) {
        let error = exception_description(&Value::Object(exception.clone()));
        return Ok(json!({ "ok": false, "error": error }));
    }
    let remote = result.get("result").and_then(Value::as_object);
    match remote {
        Some(object) if object.contains_key("value") => {
            Ok(json!({ "ok": true, "hasValue": true, "value": object.get("value").cloned().unwrap_or(Value::Null) }))
        }
        _ => Ok(json!({ "ok": true, "hasValue": false })),
    }
}

fn role_tags(role: &str) -> &'static [&'static str] {
    match role {
        "button" => &["button"],
        "link" => &["a"],
        "textbox" => &["input", "textarea"],
        "searchbox" | "combobox" | "checkbox" | "radio" | "slider" | "spinbutton" => &["input"],
        "option" => &["option"],
        "img" => &["img"],
        _ => &[],
    }
}

fn number_text_opt(value: Option<&Value>) -> String {
    match value {
        Some(value) => stringify(value),
        None => "undefined".to_string(),
    }
}

fn element_body(element: &Value) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let role = element
        .get("role")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !role.is_empty() {
        tokens.push(role.to_string());
    }
    match element.get("name") {
        Some(value) => tokens.push(stringify(value)),
        None => tokens.push("null".to_string()),
    }
    let tag = element.get("tag").and_then(Value::as_str).unwrap_or("");
    if role.is_empty() || !role_tags(role).contains(&tag) {
        tokens.push(format!("<{tag}>"));
    }
    if let Some(value) = element.get("value") {
        if !value.is_null() {
            tokens.push(format!("value={}", stringify(value)));
        }
    }
    let description = element
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !description.is_empty() {
        tokens.push(format!(
            "description={}",
            stringify(&Value::String(description.to_string()))
        ));
    }
    if let Some(states) = element.get("states").and_then(Value::as_array) {
        for state in states {
            if let Some(state) = state.as_str() {
                tokens.push(state.to_string());
            }
        }
    }
    if let Some(bounds) = element.get("bounds") {
        if !bounds.is_null() {
            tokens.push(format!(
                "bounds={},{},{},{}",
                number_text_opt(bounds.get("x")),
                number_text_opt(bounds.get("y")),
                number_text_opt(bounds.get("width")),
                number_text_opt(bounds.get("height"))
            ));
        }
    }
    if let Some(frame) = element.get("frame") {
        if !frame.is_null() {
            tokens.push(format!("frame={}", string_of(frame.get("id"))));
            tokens.push(format!(
                "frameUrl={}",
                stringify(&Value::String(string_of(frame.get("url"))))
            ));
        }
    }
    tokens.join(" ")
}

fn in_reference_chain(state: &FlowState, revision: f64) -> bool {
    state
        .last_snapshot_revision
        .is_some_and(|last| revision >= state.reference_floor && revision <= last)
}

fn reference_target_entry<'a>(
    state: &'a FlowState,
    reference: &str,
) -> Option<&'a TargetEntry> {
    let separator = reference.find(':')?;
    let revision = parse_js_number(&reference[..separator]);
    let last = state.last_snapshot_revision?;
    if !(revision >= state.reference_floor && revision <= last) {
        return None;
    }
    let suffix = &reference[separator..];
    let key = format!("{}{}", js_number_text(last), suffix);
    let entry = state.targets.get(&key)?;
    let since = entry.unchanged_since.unwrap_or(last);
    if revision < since {
        return None;
    }
    Some(entry)
}

fn reference_target_plan(
    state: &FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let revision = arg_f64(input, "revision");
    if !in_reference_chain(state, revision) {
        return Ok(json!({
            "ok": false,
            "error": "Stale browser reference. Take a fresh snapshot before acting.",
        }));
    }
    let reference = text_field(input, "ref")?;
    let Some(entry) = reference_target_entry(state, reference) else {
        return Ok(json!({
            "ok": false,
            "error": "Element reference is no longer available. Take a fresh snapshot.",
        }));
    };
    let record = &entry.record;
    let target_id = record
        .as_object()
        .and_then(|object| object.get("targetId"));
    let session_id = if js_truthy(target_id) {
        let Some(target_id) = target_id.and_then(Value::as_str) else {
            return Ok(json!({
                "ok": false,
                "error": "Element reference is no longer available. Take a fresh snapshot.",
            }));
        };
        match state.target_sessions.get(target_id) {
            Some(session) => Some(session.session_id.clone()),
            None => {
                return Ok(json!({
                    "ok": false,
                    "error": "Element reference is no longer available. Take a fresh snapshot.",
                }))
            }
        }
    } else {
        None
    };
    Ok(json!({
        "ok": true,
        "record": record.clone(),
        "sessionId": session_id,
    }))
}

fn snapshot_commit(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let targets = input
        .get("targets")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let revision = arg_f64(input, "revision");
    let previous_revision = state.last_snapshot_revision;
    let mut new_targets: IndexMap<String, TargetEntry> = IndexMap::new();
    for pair in targets {
        let entries = pair.as_array().ok_or_else(invalid)?;
        if entries.len() < 2 {
            return Err(invalid());
        }
        let reference = entries[0].as_str().ok_or_else(invalid)?.to_string();
        let record = entries[1].clone();
        if !record.is_object() {
            return Err(invalid());
        }
        let current_body = element_body(
            record
                .get("element")
                .unwrap_or(&Value::Null),
        );
        let unchanged_since = if let Some(previous_revision) = previous_revision {
            let suffix = match reference.find(':') {
                Some(index) => reference[index..].to_string(),
                None => reference
                    .chars()
                    .last()
                    .map(|character| character.to_string())
                    .unwrap_or_default(),
            };
            let key = format!("{}{}", js_number_text(previous_revision), suffix);
            match state.targets.get(&key) {
                Some(previous) if previous.element_body == current_body => previous
                    .unchanged_since
                    .unwrap_or(previous_revision),
                _ => revision,
            }
        } else {
            revision
        };
        let mut next_record = record.as_object().cloned().ok_or_else(invalid)?;
        next_record.insert(
            "unchangedSince".to_string(),
            json_number(unchanged_since),
        );
        new_targets.insert(
            reference,
            TargetEntry {
                record: Value::Object(next_record),
                element_body: current_body,
                unchanged_since: Some(unchanged_since),
            },
        );
    }
    let first = !state.had_snapshot;
    state.targets = new_targets;
    state.last_snapshot_revision = Some(revision);
    if first {
        state.reference_floor = revision;
    }
    state.had_snapshot = true;
    Ok(Value::Null)
}

fn focus_chain_owners(state: &FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let frame_id = text_field(input, "frameId")?;
    let root_frame_id = optional_text(input, "rootFrameId");
    let current_session = input
        .get("currentSessionId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let root = root_frame_id.as_deref() == Some(frame_id);
    let mut owners: Vec<Value> = Vec::new();
    if root {
        let mut candidates: Vec<Option<String>> = Vec::new();
        candidates.push(None);
        for session in state.target_sessions.values() {
            candidates.push(Some(session.session_id.clone()));
        }
        for candidate in candidates {
            if candidate == current_session {
                continue;
            }
            owners.push(match candidate {
                Some(session) => Value::String(session),
                None => Value::Null,
            });
        }
    } else {
        owners.push(match current_session {
            Some(session) => Value::String(session),
            None => Value::Null,
        });
    }
    Ok(json!({ "owners": owners }))
}

fn optional_text(input: &Map<String, Value>, key: &str) -> Option<String> {
    input
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn snapshot_targets(state: &FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let limit = match input.get("limit") {
        Some(Value::Number(number)) => number.as_f64().filter(|value| value.is_finite()),
        Some(Value::Null) | None => None,
        _ => return Err(invalid()),
    };
    let max_entries = match limit {
        Some(limit) => {
            let floored = limit.floor();
            if floored <= 1.0 {
                0usize
            } else {
                (floored - 1.0).min(usize::MAX as f64) as usize
            }
        }
        None => usize::MAX,
    };
    let mut out: Vec<Value> = Vec::new();
    out.push(json!({}));
    for (target_id, session) in state.target_sessions.iter().take(max_entries) {
        out.push(json!({
            "sessionId": session.session_id.clone(),
            "url": session.url.clone(),
            "targetId": target_id.clone(),
        }));
    }
    Ok(Value::Array(out))
}

fn upload_identity_finish(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let values = input
        .get("values")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .filter_map(|value| value.as_str().map(str::to_string))
        .collect::<Vec<String>>();
    let complete = arg_bool(input, "complete");
    if !complete {
        return Ok(Value::Array(
            state
                .upload_documents
                .keys()
                .cloned()
                .map(Value::String)
                .collect(),
        ));
    }
    let wanted: Vec<&str> = values.iter().map(String::as_str).collect();
    state
        .upload_documents
        .retain(|document_id, _| wanted.contains(&document_id.as_str()));
    Ok(Value::Array(
        values.into_iter().map(Value::String).collect(),
    ))
}

fn applied_environment_with_state(state: &FlowState, environment: &Value) -> Value {
    let viewport = state.viewports.last().map(|entry| &entry.1);
    if viewport.is_none()
        || environment
            .get("viewport")
            .and_then(|value| value.get("mode"))
            .and_then(Value::as_str)
            == Some("custom")
    {
        return environment.clone();
    }
    let Some(viewport) = viewport else {
        return environment.clone();
    };
    let color = environment
        .get("colorScheme")
        .and_then(Value::as_str)
        .unwrap_or("system");
    let reduced = environment
        .get("reducedMotion")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let width = viewport.get("width").cloned().unwrap_or(Value::from(0));
    let height = viewport.get("height").cloned().unwrap_or(Value::from(0));
    json!({
        "colorScheme": color,
        "reducedMotion": reduced,
        "viewport": {
            "mode": "custom",
            "width": width,
            "height": height,
            "deviceScaleFactor": 0,
            "preset": null,
        },
    })
}

fn node_attributes(node: &Map<String, Value>) -> HashMap<String, String> {
    let mut attributes: HashMap<String, String> = HashMap::new();
    if let Some(Value::Array(raw)) = node.get("attributes") {
        let strings: Vec<&str> = raw.iter().filter_map(Value::as_str).collect();
        let mut index = 0usize;
        while index + 1 < strings.len() {
            attributes.insert(strings[index].to_lowercase(), strings[index + 1].to_string());
            index += 2;
        }
    }
    attributes
}

fn node_tag(node: &Map<String, Value>) -> String {
    let local = node.get("localName").and_then(Value::as_str).unwrap_or("");
    let chosen = if !local.is_empty() {
        local
    } else {
        node.get("nodeName").and_then(Value::as_str).unwrap_or("")
    };
    chosen.to_lowercase()
}

fn fallback_role_node(node: &Map<String, Value>) -> String {
    let tag = node_tag(node);
    let attributes = node_attributes(node);
    let role_token = attributes
        .get("role")
        .map(|role| {
            role.trim()
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_lowercase()
        })
        .unwrap_or_default();
    if !role_token.is_empty() && role_token != "none" && role_token != "presentation" {
        return role_token;
    }
    if tag == "button" || tag == "summary" {
        return "button".to_string();
    }
    if tag == "a" {
        return "link".to_string();
    }
    if tag == "select" {
        return if attributes.contains_key("multiple") {
            "listbox".to_string()
        } else {
            "combobox".to_string()
        };
    }
    if tag == "textarea" || attributes.contains_key("contenteditable") {
        return "textbox".to_string();
    }
    if tag != "input" {
        return String::new();
    }
    match attributes.get("type").map(|text| text.as_str()) {
        Some("checkbox") => "checkbox".to_string(),
        Some("radio") => "radio".to_string(),
        Some("range") => "slider".to_string(),
        Some("number") => "spinbutton".to_string(),
        Some("button" | "submit" | "reset" | "image") => "button".to_string(),
        _ => "textbox".to_string(),
    }
}

fn ax_value_text(value: Option<&Value>) -> String {
    let inner = value
        .and_then(Value::as_object)
        .and_then(|record| record.get("value"));
    match inner {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => js_number_text(number_of_value(&Value::Number(number.clone()))),
        _ => String::new(),
    }
}

fn control_identity_fallback(
    node: &Map<String, Value>,
    ax: Option<&Map<String, Value>>,
    visible_text: &str,
) -> Map<String, Value> {
    let attributes = node_attributes(node);
    let fallback = fallback_role_node(node);
    let ax_usable = ax.is_some_and(|entry| entry.get("ignored") != Some(&Value::Bool(true)));
    let (role, name) = if ax_usable {
        let ax = ax.unwrap();
        let ax_role = ax_value_text(ax.get("role")).to_lowercase();
        let role = if ax_role.is_empty() {
            fallback.clone()
        } else {
            ax_role
        };
        let name = slice_utf16(&ax_value_text(ax.get("name")), 500);
        (role, name)
    } else {
        let local_is_input = node.get("localName").and_then(Value::as_str) == Some("input");
        let value = if local_is_input && fallback == "button" {
            let primary = attributes.get("value").cloned().unwrap_or_default();
            if !primary.is_empty() {
                primary
            } else {
                attributes.get("alt").cloned().unwrap_or_default()
            }
        } else {
            String::new()
        };
        let mut chosen = String::new();
        for candidate in [
            attributes
                .get("aria-label")
                .cloned()
                .unwrap_or_default(),
            visible_text.to_string(),
            value,
            attributes
                .get("placeholder")
                .cloned()
                .unwrap_or_default(),
            attributes.get("title").cloned().unwrap_or_default(),
        ] {
            if !candidate.is_empty() {
                chosen = candidate;
                break;
            }
        }
        (fallback, slice_utf16(&chosen, 500))
    };
    let mut out = Map::new();
    out.insert("role".to_string(), Value::String(role));
    out.insert("name".to_string(), Value::String(name));
    out
}

fn target_fingerprint_inputs_op(input: &Map<String, Value>) -> Value {
    let description = input.get("description").unwrap_or(&Value::Null);
    let node = record_of(description.get("node")).cloned().unwrap_or_default();
    let backend_node_id = arg_f64(input, "backendNodeId");
    let ax_nodes: Vec<&Map<String, Value>> = input
        .get("partialAxTree")
        .and_then(|tree| tree.get("nodes"))
        .and_then(Value::as_array)
        .map(|nodes| nodes.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default();
    let ax = ax_nodes
        .iter()
        .find(|candidate| {
            number_of(candidate.get("backendDOMNodeId")) == backend_node_id
        })
        .or_else(|| ax_nodes.first())
        .copied();
    let state = record_of(input.get("pageState"));
    let visible_text = state
        .and_then(|record| record.get("visibleText"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    json!({
        "node": Value::Object(node),
        "ax": ax.map_or(Value::Null, |record| Value::Object(record.clone())),
        "visibleText": visible_text,
        "visible": state.is_some(),
    })
}

fn target_fingerprint_finish_op(input: &Map<String, Value>) -> Value {
    let node = record_of(input.get("node")).cloned().unwrap_or_default();
    let ax = record_of(input.get("ax")).cloned();
    let visible_text = arg_str(input, "visibleText").to_string();
    let visible = arg_bool(input, "visible");
    let native_identity = input
        .get("nativeIdentity")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(Value::as_object)
        .cloned();
    let mut identity = if let Some(identity) = native_identity {
        identity
    } else if arg_bool(input, "drawnOnly") {
        control_identity_fallback(&node, ax.as_ref(), &visible_text)
    } else {
        let role = if let Some(ax_record) = ax.as_ref() {
            let role = ax_value_text(ax_record.get("role")).to_lowercase();
            if role.is_empty() {
                fallback_role_node(&node)
            } else {
                role
            }
        } else {
            fallback_role_node(&node)
        };
        let name = if let Some(ax_record) = ax.as_ref() {
            slice_utf16(&ax_value_text(ax_record.get("name")), 500)
        } else {
            String::new()
        };
        let mut out = Map::new();
        out.insert("role".to_string(), Value::String(role));
        out.insert("name".to_string(), Value::String(name));
        out
    };
    identity.insert(
        "tag".to_string(),
        Value::String(node_tag(&node)),
    );
    identity.insert("visibleText".to_string(), Value::String(visible_text));
    identity.insert("visible".to_string(), Value::Bool(visible));
    Value::Object(identity)
}

fn described_match_op(input: &Map<String, Value>) -> Value {
    let description = input.get("result").unwrap_or(&Value::Null);
    let node = record_of(description.get("node"));
    let backend_node_id = number_of(node.and_then(|record| record.get("backendNodeId")));
    if backend_node_id == 0.0 {
        return Value::Null;
    }
    let node_record = node.cloned().unwrap_or_default();
    let role = fallback_role_node(&node_record);
    let name = arg_str(input, "name").to_string();
    let location = record_of(input.get("location"));
    let mut out = Map::new();
    out.insert("backendNodeId".to_string(), json_number(backend_node_id));
    if let Some(session_id) = location
        .and_then(|record| record.get("sessionId"))
        .and_then(Value::as_str)
    {
        out.insert("sessionId".to_string(), Value::String(session_id.to_string()));
    }
    if let Some(target_id) = location
        .and_then(|record| record.get("targetId"))
        .and_then(Value::as_str)
    {
        out.insert("targetId".to_string(), Value::String(target_id.to_string()));
    }
    out.insert("role".to_string(), Value::String(role));
    out.insert("name".to_string(), Value::String(name));
    Value::Object(out)
}

fn resolve_object_id_op(input: &Map<String, Value>) -> String {
    let response = input.get("response");
    string_of(
        response
            .and_then(|value| value.get("object"))
            .and_then(|object| object.get("objectId")),
    )
}

fn call_result_object_id_op(input: &Map<String, Value>) -> String {
    let response = input.get("response");
    string_of(
        response
            .and_then(|value| value.get("result"))
            .and_then(|result| result.get("objectId")),
    )
}

fn node_backend_node_id_op(input: &Map<String, Value>) -> f64 {
    let response = input.get("response");
    number_of(
        response
            .and_then(|value| value.get("node"))
            .and_then(|node| node.get("backendNodeId")),
    )
}

fn screenshot_viewport_measurement_op(input: &Map<String, Value>) -> Value {
    let result = input.get("result").unwrap_or(&Value::Null);
    let viewport = result
        .get("result")
        .and_then(|entry| entry.get("value"))
        .and_then(Value::as_object);
    let width = number_of(viewport.and_then(|record| record.get("width")));
    let height = number_of(viewport.and_then(|record| record.get("height")));
    let scale = number_of(viewport.and_then(|record| record.get("scale")));
    json!({
        "width": json_number(width),
        "height": json_number(height),
        "scale": json_number(scale),
    })
}

fn screenshot_clip_size_op(input: &Map<String, Value>) -> Value {
    let clip = record_of(input.get("clip"));
    let width = number_of(clip.and_then(|record| record.get("width")));
    let height = number_of(clip.and_then(|record| record.get("height")));
    let zoom = arg_f64(input, "zoom");
    json!({
        "width": json_number(js_round(width / zoom)),
        "height": json_number(js_round(height / zoom)),
    })
}

fn image_needs_resize_op(input: &Map<String, Value>) -> bool {
    if !arg_bool(input, "cssPixels") {
        return false;
    }
    let Some(css) = record_of(input.get("cssSize")) else {
        return false;
    };
    let css_width = number_of(css.get("width"));
    let css_height = number_of(css.get("height"));
    if css_width < 1.0 || css_height < 1.0 {
        return false;
    }
    let width = arg_f64(input, "width");
    let height = arg_f64(input, "height");
    if width <= css_width && height <= css_height {
        return false;
    }
    true
}

fn screencast_frame_op(input: &Map<String, Value>) -> Value {
    let params = record_of(input.get("params"));
    let metadata = params
        .and_then(|record| record.get("metadata"))
        .and_then(Value::as_object);
    let data = params
        .and_then(|record| record.get("data"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let frame_session_id = number_of(params.and_then(|record| record.get("sessionId")));
    let width = 1.0_f64.max(js_round(number_of(
        metadata.and_then(|record| record.get("deviceWidth")),
    )));
    let height = 1.0_f64.max(js_round(number_of(
        metadata.and_then(|record| record.get("deviceHeight")),
    )));
    json!({
        "frameSessionId": json_number(frame_session_id),
        "data": data,
        "width": json_number(width),
        "height": json_number(height),
    })
}

fn screencast_start_params_op(input: &Map<String, Value>) -> Value {
    let options = input.get("options").and_then(Value::as_object);
    let read = |key: &str| {
        options
            .and_then(|record| record.get(key))
            .cloned()
            .unwrap_or(Value::from(0))
    };
    json!({
        "format": "jpeg",
        "quality": read("quality"),
        "maxWidth": read("maxWidth"),
        "maxHeight": read("maxHeight"),
        "everyNthFrame": 1,
    })
}

fn wait_condition_target_op(input: &Map<String, Value>) -> Value {
    let Some(target) = input.get("target").and_then(Value::as_object) else {
        return input.get("target").cloned().unwrap_or(Value::Null);
    };
    let kind = target.get("kind").and_then(Value::as_str).unwrap_or("");
    if !matches!(kind, "css" | "role" | "text") {
        return Value::Object(target.clone());
    }
    let mut out = target.clone();
    let needs_default = match out.get("nth") {
        None | Some(Value::Null) => true,
        _ => false,
    };
    if needs_default {
        out.insert("nth".to_string(), Value::from(0));
    }
    Value::Object(out)
}

fn drag_plan_op(input: &Map<String, Value>) -> Value {
    let from = record_of(input.get("from"));
    let to = record_of(input.get("to"));
    let from_x = number_of(from.and_then(|record| record.get("x")));
    let from_y = number_of(from.and_then(|record| record.get("y")));
    let to_x = number_of(to.and_then(|record| record.get("x")));
    let to_y = number_of(to.and_then(|record| record.get("y")));
    let sign = |value: f64| -> f64 {
        if value > 0.0 {
            1.0
        } else if value < 0.0 {
            -1.0
        } else {
            0.0
        }
    };
    let activation_x = from_x + sign(to_x - from_x) * 4.0;
    let activation_y = from_y + sign(to_y - from_y) * 4.0;
    let mut steps: Vec<Value> = Vec::new();
    for step in 1..=8 {
        let progress = step as f64;
        let x = activation_x + (to_x - activation_x) * progress / 8.0;
        let y = activation_y + (to_y - activation_y) * progress / 8.0;
        steps.push(json!({ "x": json_number(x), "y": json_number(y) }));
    }
    json!({
        "activation": { "x": json_number(activation_x), "y": json_number(activation_y) },
        "steps": steps,
    })
}

fn select_state_value_op(input: &Map<String, Value>) -> Value {
    let state = record_of(input.get("state"));
    let connected = state
        .and_then(|record| record.get("connected"))
        == Some(&Value::Bool(true));
    let selected_index = state
        .and_then(|record| record.get("selectedIndex"))
        .filter(|value| value.is_number())
        .cloned();
    json!({
        "connected": connected,
        "selectedIndex": selected_index.unwrap_or(Value::Null),
    })
}

fn checked_plan_op(input: &Map<String, Value>) -> Value {
    let state = record_of(input.get("state"));
    let checked = state
        .and_then(|record| record.get("checked"))
        .and_then(Value::as_bool);
    let radio = state
        .and_then(|record| record.get("radio"))
        .and_then(Value::as_bool);
    let (Some(checked), Some(radio)) = (checked, radio) else {
        return json!({ "ok": false, "error": "Target returned an invalid checked state." });
    };
    let target = arg_bool(input, "checked");
    if radio && checked && !target {
        return json!({
            "ok": false,
            "error": "A selected radio button cannot be cleared directly. Select another radio option instead.",
        });
    }
    json!({ "ok": true, "shouldClick": checked != target })
}

fn chooser_wait_ms_op(input: &Map<String, Value>) -> f64 {
    let now = arg_f64(input, "now");
    match input.get("deadline") {
        Some(Value::Number(number)) => {
            let deadline = number.as_f64().unwrap_or(now);
            5_000.0_f64.min((deadline - now).max(0.0))
        }
        _ => 5_000.0,
    }
}

fn chooser_opened_plan_op(input: &Map<String, Value>) -> Value {
    let Some(opened) = record_of(input.get("opened")) else {
        return json!({
            "ok": false,
            "error": "The target was clicked but did not open a file chooser. Take a fresh snapshot.",
        });
    };
    let backend_node_id = number_of(opened.get("backendNodeId"));
    if backend_node_id == 0.0 {
        return json!({
            "ok": false,
            "error": "The file chooser has no file input.",
        });
    }
    if opened.get("mode").and_then(Value::as_str) == Some("selectSingle")
        && arg_f64(input, "pathsLength") > 1.0
    {
        return json!({
            "ok": false,
            "error": "The file chooser accepts only one file.",
        });
    }
    json!({ "ok": true, "backendNodeId": json_number(backend_node_id) })
}

fn upload_identity_result_op(input: &Map<String, Value>) -> Value {
    let Some(result) = record_of(input.get("result")) else {
        return json!({
            "ok": false,
            "error": "Browser documents returned invalid identities.",
        });
    };
    if let Some(exception) = result.get("exceptionDetails").and_then(Value::as_object) {
        return json!({
            "ok": false,
            "error": exception_description(&Value::Object(exception.clone())),
        });
    }
    let payload = result
        .get("result")
        .and_then(|entry| entry.get("value"))
        .and_then(Value::as_object);
    let values = payload.and_then(|record| record.get("ids"));
    let complete = payload.and_then(|record| record.get("complete"));
    let (Some(Value::Array(values)), Some(Value::Bool(complete))) = (values, complete) else {
        return json!({
            "ok": false,
            "error": "Browser documents returned invalid identities.",
        });
    };
    let strings: Vec<Value> = values
        .iter()
        .filter_map(|value| value.as_str().map(|text| Value::String(text.to_string())))
        .collect();
    json!({
        "ok": true,
        "complete": complete,
        "values": strings,
    })
}

fn alert_eligible_op(input: &Map<String, Value>) -> Value {
    if !arg_bool(input, "hasAccepts")
        || arg_bool(input, "dialogsReleased")
        || arg_f64(input, "watchCount") > 0.0
        || arg_bool(input, "dialogAgent")
    {
        return json!({ "eligible": false });
    }
    let now = arg_f64(input, "now");
    let age = match input.get("personInputAt") {
        Some(Value::Number(number)) => number.as_f64().map_or(f64::INFINITY, |at| now - at),
        _ => f64::INFINITY,
    };
    if age < 5_000.0 {
        return json!({ "eligible": false });
    }
    if !arg_bool(input, "replyIsFunction") {
        return json!({ "eligible": false });
    }
    let Some(info) = record_of(input.get("info")) else {
        return json!({ "eligible": false });
    };
    if info.get("dialogType").and_then(Value::as_str) != Some("alert") {
        return json!({ "eligible": false });
    }
    let message = info
        .get("messageText")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    json!({ "eligible": true, "messageText": message })
}

fn dialog_open_plan_op(input: &Map<String, Value>) -> Value {
    let params = record_of(input.get("params"));
    let dialog_type = params
        .and_then(|record| record.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if dialog_type != "alert" && dialog_type != "confirm" {
        return json!({ "action": "ignore" });
    }
    if arg_bool(input, "dialogsReleased") {
        return json!({ "action": "pending" });
    }
    let agent = arg_bool(input, "hasWatch")
        && arg_bool(input, "ownsDebugger")
        && arg_f64(input, "cancelListenerCount") > 0.0;
    json!({
        "action": "open",
        "type": dialog_type,
        "agent": agent,
    })
}

fn dialog_owned_by_op(input: &Map<String, Value>) -> bool {
    let Some(dialog) = record_of(input.get("dialog")) else {
        return false;
    };
    if dialog.get("agent") != Some(&Value::Bool(true)) {
        return false;
    }
    let Some(owner) = dialog.get("owner").and_then(Value::as_object) else {
        return false;
    };
    let requested = record_of(input.get("owner"));
    let left_thread = owner.get("threadId").and_then(Value::as_str);
    let left_turn = owner.get("turnId").and_then(Value::as_str);
    let right_thread = requested
        .and_then(|record| record.get("threadId"))
        .and_then(Value::as_str);
    let right_turn = requested
        .and_then(|record| record.get("turnId"))
        .and_then(Value::as_str);
    left_thread == right_thread && left_turn == right_turn
}

fn owner_matches_op(input: &Map<String, Value>) -> bool {
    let Some(owner) = record_of(input.get("owner")) else {
        return false;
    };
    let thread_id = input.get("threadId").and_then(Value::as_str);
    let turn_id = input.get("turnId").and_then(Value::as_str);
    let owner_thread = owner.get("threadId").and_then(Value::as_str);
    let owner_turn = owner.get("turnId").and_then(Value::as_str);
    let thread_ok = match thread_id {
        Some(thread) => owner_thread == Some(thread),
        None => true,
    };
    let turn_ok = match turn_id {
        Some(turn) => owner_turn == Some(turn),
        None => true,
    };
    thread_ok && turn_ok
}

fn highlight_params_op(input: &Map<String, Value>) -> Value {
    let backend_node_id = arg_f64(input, "backendNodeId");
    json!({
        "backendNodeId": json_number(backend_node_id),
        "highlightConfig": {
            "showInfo": false,
            "contentColor": { "r": 59, "g": 130, "b": 246, "a": 0.12 },
            "borderColor": { "r": 59, "g": 130, "b": 246, "a": 0.95 },
        },
    })
}

fn request_quiet_floor_op(input: &Map<String, Value>) -> f64 {
    let now = arg_f64(input, "now");
    let changed_at = arg_f64(input, "changedAt");
    150.0 - (now - changed_at)
}

fn dom_quiet_results_ok_op(input: &Map<String, Value>) -> bool {
    let Some(results) = input.get("results").and_then(Value::as_array) else {
        return false;
    };
    for result in results {
        let value = result
            .get("result")
            .and_then(Value::as_object)
            .and_then(|record| record.get("value"));
        if value != Some(&Value::Bool(true)) {
            return false;
        }
    }
    true
}

fn settle_quiet_catch_op(input: &Map<String, Value>) -> Value {
    if input.get("message").and_then(Value::as_str) == Some("DOM did not become quiet.") {
        return json!({ "handled": true, "value": true });
    }
    if arg_bool(input, "navigationChanged") || !arg_bool(input, "documentReady") {
        return json!({ "handled": true, "value": false });
    }
    json!({ "handled": false })
}

fn navigation_error_op(input: &Map<String, Value>) -> String {
    string_of(
        input
            .get("result")
            .and_then(|result| result.get("errorText")),
    )
}

fn lease_plan_op(input: &Map<String, Value>) -> Value {
    let enable_page = arg_bool(input, "dialogsWatching")
        && arg_bool(input, "ownsDebugger")
        && !arg_bool(input, "pageEnabled");
    let auto_attach = if arg_bool(input, "attachFrames") {
        json!({
            "autoAttach": true,
            "waitForDebuggerOnStart": false,
            "flatten": true,
            "filter": [{ "type": "iframe", "exclude": false }],
        })
    } else {
        Value::Null
    };
    let geolocation = match record_of(input.get("location")) {
        Some(location) if !arg_bool(input, "locationApplied") => {
            let accuracy = match location.get("accuracyMeters") {
                Some(Value::Number(number)) => Value::Number(number.clone()),
                _ => json_number(arg_f64(input, "defaultAccuracy")),
            };
            json!({
                "latitude": location.get("latitude").cloned().unwrap_or(Value::Null),
                "longitude": location.get("longitude").cloned().unwrap_or(Value::Null),
                "accuracy": accuracy,
            })
        }
        _ => Value::Null,
    };
    json!({
        "enablePage": enable_page,
        "autoAttach": auto_attach,
        "geolocation": geolocation,
    })
}

fn secret_labels_op(input: &Map<String, Value>) -> Value {
    let length = arg_f64(input, "targetsLength").max(0.0) as usize;
    let mut labels: Vec<Value> = Vec::new();
    for index in 0..length {
        let label = if length == 1 {
            "The field target".to_string()
        } else {
            format!("Field target {}", index + 1)
        };
        labels.push(Value::String(label));
    }
    if arg_bool(input, "hasSubmit") {
        labels.push(Value::String("submitTarget".to_string()));
    }
    Value::Array(labels)
}

fn secret_field_decision_op(input: &Map<String, Value>) -> Value {
    let label = arg_str(input, "label");
    let is_input = arg_bool(input, "input");
    let has_context = arg_bool(input, "hasContext");
    let valid = input.get("valid").and_then(Value::as_str);
    let Some(valid) = valid.filter(|_| has_context) else {
        let error = if is_input {
            format!(
                "{label} is not an enabled, editable password, text, tel, or number input of this page. Target the input itself, not its label or container."
            )
        } else {
            format!(
                "{label} is not on this page. Take a fresh snapshot and target the page's submit button."
            )
        };
        return json!({ "ok": false, "error": error });
    };
    if let Some(first) = record_of(input.get("first")) {
        let first_session = first.get("sessionId").and_then(Value::as_str);
        let first_context = number_of(first.get("contextId"));
        let node_session = input.get("nodeSessionId").and_then(Value::as_str);
        let node_context = match input.get("nodeContextId") {
            Some(Value::Number(number)) => number.as_f64(),
            _ => None,
        };
        let same_session = first_session == node_session;
        let same_context = node_context.is_some_and(|value| value == first_context);
        let same_origin = arg_str(input, "fieldOrigin") == valid;
        if !same_session || !same_context || !same_origin {
            return json!({
                "ok": false,
                "error": format!(
                    "{label} is in another frame than the first field target. Target one form."
                ),
            });
        }
    }
    json!({ "ok": true, "origin": valid })
}

fn secret_distinct_op(input: &Map<String, Value>) -> Value {
    let ids = input
        .get("ids")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| number_of(Some(item)).to_bits())
                .collect::<Vec<u64>>()
        })
        .unwrap_or_default();
    let mut seen: Vec<u64> = Vec::new();
    for id in &ids {
        if seen.contains(id) {
            return Value::String("Authentication fields must be distinct.".to_string());
        }
        seen.push(*id);
    }
    Value::Null
}

fn secret_kind_op(input: &Map<String, Value>) -> Value {
    let record = record_of(input.get("kind"));
    let flag = |key: &str| {
        record.and_then(|entry| entry.get(key)) == Some(&Value::Bool(true))
    };
    let served_by_worker = record
        .and_then(|entry| entry.get("network"))
        != Some(&Value::Bool(true));
    json!({
        "password": flag("password"),
        "oneTimeCode": flag("oneTimeCode"),
        "hiddenPassword": flag("hiddenPassword"),
        "typedPassword": flag("typedPassword"),
        "servedByWorker": served_by_worker,
    })
}

fn secret_kept_plan_op(input: &Map<String, Value>) -> Value {
    let keep_password = arg_bool(input, "keepPassword");
    let has_companion = arg_bool(input, "hasCompanion");
    let typed = input
        .get("typedPasswords")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let kinds = input
        .get("kinds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut flags: Vec<Value> = Vec::new();
    let mut count = 0i64;
    for index in 0..typed.len() {
        let typed_password = typed.get(index) == Some(&Value::Bool(true));
        let one_time = kinds
            .get(index)
            .and_then(Value::as_object)
            .and_then(|kind| kind.get("oneTimeCode"))
            == Some(&Value::Bool(true));
        let kept = keep_password && typed_password && !one_time;
        if kept {
            count += 1;
        }
        flags.push(Value::Bool(kept));
    }
    let companion_kept = keep_password && has_companion;
    if companion_kept {
        count += 1;
    }
    json!({
        "inputFlags": flags,
        "companion": companion_kept,
        "keptCount": count,
    })
}

fn secret_scan_ok_op(input: &Map<String, Value>) -> bool {
    let Some(scan) = record_of(input.get("scan")) else {
        return false;
    };
    if scan.get("exceptionDetails").is_some_and(Value::is_object) {
        return false;
    }
    let value = scan
        .get("result")
        .and_then(Value::as_object)
        .and_then(|result| result.get("value"));
    value == Some(&Value::Bool(false))
}

fn card_secure_check_op(input: &Map<String, Value>) -> Value {
    let field = arg_str(input, "field");
    let description = record_of(input.get("description"));
    let connected = description
        .and_then(|record| record.get("connected"))
        .is_some_and(js_truthy_value);
    if !connected {
        return json!({
            "ok": false,
            "error": format!(
                "The {field} target is unavailable here. Take a fresh snapshot, or use request_takeover."
            ),
        });
    }
    let secure = description
        .and_then(|record| record.get("secure"))
        .is_some_and(js_truthy_value);
    if !secure {
        return json!({
            "ok": false,
            "error": format!("The {field} target is not in an HTTPS page. Use request_takeover."),
        });
    }
    json!({ "ok": true })
}

fn card_fill_check_op(input: &Map<String, Value>) -> Value {
    let field = arg_str(input, "field");
    let description = record_of(input.get("description"));
    let disabled = description
        .and_then(|record| record.get("disabled"))
        .is_some_and(js_truthy_value);
    let accepts = arg_bool(input, "accepts");
    if disabled || !accepts {
        return json!({
            "ok": false,
            "error": format!(
                "The {field} target is not an enabled field that takes this value."
            ),
        });
    }
    let sends_get = description
        .and_then(|record| record.get("sendsGet"))
        .is_some_and(js_truthy_value);
    if sends_get && (field == "number" || field == "securityCode") {
        return json!({
            "ok": false,
            "error": format!(
                "The {field} target is in a form that sends its fields in the page address. Use request_takeover."
            ),
        });
    }
    json!({ "ok": true })
}

fn fill_document_node_id_op(input: &Map<String, Value>) -> Value {
    let document = input.get("document");
    let node_id = number_of(
        document
            .and_then(|value| value.get("root"))
            .and_then(|root| root.get("backendNodeId")),
    );
    json_number(node_id)
}

fn fill_document_same_op(input: &Map<String, Value>) -> bool {
    let document = input.get("document");
    let node_id = number_of(
        document
            .and_then(|value| value.get("root"))
            .and_then(|root| root.get("backendNodeId")),
    );
    let expected = arg_f64(input, "expected");
    node_id == expected
}

fn fill_state_value_op(input: &Map<String, Value>) -> Value {
    let Some(result) = record_of(input.get("result")) else {
        return json!({ "ok": false });
    };
    if result.get("exceptionDetails").is_some_and(js_truthy_value) {
        return json!({ "ok": false });
    }
    let value = result
        .get("result")
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("value"));
    match value {
        Some(Value::String(text)) => json!({ "ok": true, "value": text }),
        _ => json!({ "ok": false }),
    }
}

fn fill_fingerprint_empty_op(input: &Map<String, Value>) -> bool {
    let fingerprint = arg_str(input, "fingerprint");
    let Ok(parsed) = serde_json::from_str::<Value>(fingerprint) else {
        return false;
    };
    parsed
        .as_array()
        .and_then(|items| items.get(1))
        .and_then(Value::as_str)
        == Some("")
}

fn fill_verify_check_op(input: &Map<String, Value>) -> bool {
    let Some(current) = record_of(input.get("current")) else {
        return false;
    };
    if !current.get("visible").is_some_and(js_truthy_value) {
        return false;
    }
    let record = record_of(input.get("record"));
    let element = record.and_then(|entry| entry.get("element")).and_then(Value::as_object);
    let element_field = |key: &str| element.and_then(|entry| entry.get(key));
    current.get("role") == element_field("role")
        && current.get("name") == element_field("name")
        && current.get("tag") == element_field("tag")
        && current.get("visibleText")
            == record.and_then(|entry| entry.get("visibleText"))
}

fn target_access_op(input: &Map<String, Value>) -> Value {
    if arg_bool(input, "cardNames") {
        return Value::String("A target cannot name a filled card value.".to_string());
    }
    let target = record_of(input.get("target"));
    let kind = target.and_then(|entry| entry.get("kind")).and_then(Value::as_str);
    let secret_visible = arg_bool(input, "documentSecretShown")
        && match kind {
            Some("text") | Some("css") => true,
            Some("role") => target.is_some_and(|entry| entry.contains_key("name")),
            _ => false,
        };
    if secret_visible {
        return Value::String(
            "While the page can show a password or code that OpenBot typed, use a ref from a fresh snapshot as the target until it navigates."
                .to_string(),
        );
    }
    Value::Null
}

fn point_target_op(input: &Map<String, Value>) -> Value {
    let target = record_of(input.get("target"));
    let x = number_of(target.and_then(|entry| entry.get("x")));
    let y = number_of(target.and_then(|entry| entry.get("y")));
    let metrics = input.get("metrics");
    let viewport = metrics
        .and_then(|value| value.get("cssLayoutViewport"))
        .and_then(Value::as_object);
    let width = number_of(viewport.and_then(|entry| entry.get("clientWidth")));
    let height = number_of(viewport.and_then(|entry| entry.get("clientHeight")));
    if x < 0.0 || y < 0.0 || x >= width || y >= height {
        return json!({
            "ok": false,
            "error": format!(
                "Point target is outside the current viewport ({}x{}).",
                js_number_text(width),
                js_number_text(height)
            ),
        });
    }
    let x_value = target.and_then(|entry| entry.get("x")).cloned().unwrap_or(json_number(x));
    let y_value = target.and_then(|entry| entry.get("y")).cloned().unwrap_or(json_number(y));
    json!({ "ok": true, "x": x_value, "y": y_value })
}

fn reference_changed_op(input: &Map<String, Value>) -> Value {
    let current = record_of(input.get("current"));
    let record = record_of(input.get("record"));
    let element = record.and_then(|entry| entry.get("element")).and_then(Value::as_object);
    let element_field = |key: &str| element.and_then(|entry| entry.get(key));
    let visible = current
        .and_then(|entry| entry.get("visible"))
        .is_some_and(js_truthy_value);
    if current.is_none() || !visible {
        return Value::String("Element reference is no longer visible.".to_string());
    }
    let current = current.unwrap();
    let changed = current.get("role") != element_field("role")
        || current.get("name") != element_field("name")
        || current.get("tag") != element_field("tag")
        || current.get("visibleText") != record.and_then(|entry| entry.get("visibleText"));
    if changed {
        Value::String(
            "Stale browser reference. The target changed after the snapshot.".to_string(),
        )
    } else {
        Value::Null
    }
}

fn semantic_selection_plan_op(input: &Map<String, Value>) -> Value {
    let candidates = input
        .get("candidates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let described = arg_str(input, "described");
    let nth_present = arg_bool(input, "nthPresent");
    if nth_present {
        let nth = arg_f64(input, "nth");
        let chosen = if nth.is_finite() && nth.fract() == 0.0 && nth >= 0.0 {
            let index = nth as usize;
            candidates.get(index)
        } else {
            None
        };
        let Some(chosen) = chosen else {
            if candidates.is_empty() {
                return json!({
                    "action": "error",
                    "error": format!("No element matches {described}."),
                });
            }
            let matches = candidates.len();
            let plural = if matches == 1 { "" } else { "s" };
            return json!({
                "action": "error",
                "error": format!(
                    "{described} has no match at that index: it matches {matches} element{plural}, and nth counts from 0."
                ),
            });
        };
        return found_semantic_plan(chosen);
    }
    let Some(found) = candidates.first() else {
        return json!({
            "action": "error",
            "error": format!("No element matches {described}."),
        });
    };
    if candidates.len() > 1 {
        let summary = format!(
            "Target is ambiguous (at least {} matches): {described}",
            candidates.len()
        );
        if !arg_bool(input, "describeAmbiguity") {
            return json!({ "action": "error", "error": summary });
        }
        return json!({
            "action": "ambiguous",
            "summary": summary,
            "refHint": !arg_bool(input, "plainTextMatched"),
        });
    }
    found_semantic_plan(found)
}

fn found_semantic_plan(candidate: &Value) -> Value {
    let object = candidate.as_object();
    let backend = object
        .and_then(|entry| entry.get("backendNodeId"))
        .cloned()
        .unwrap_or(Value::from(0));
    let mut result = Map::new();
    result.insert("backendNodeId".to_string(), backend);
    if let Some(session_id) = object
        .and_then(|entry| entry.get("sessionId"))
        .filter(|value| !value.is_null())
    {
        result.insert("sessionId".to_string(), session_id.clone());
    }
    result.insert("x".to_string(), Value::from(0));
    result.insert("y".to_string(), Value::from(0));
    json!({ "action": "found", "result": Value::Object(result) })
}

fn snapshot_settle_plan(input: &Map<String, Value>) -> Value {
    let settle = record_of(input.get("settle"));
    let settle_timed_out_document = arg_f64(input, "settleTimedOutDocument");
    let document_generation = arg_f64(input, "documentGeneration");
    let empty_waited_document = arg_f64(input, "emptyWaitedDocument");
    let elements_length = arg_f64(input, "elementsLength");
    let fallback = arg_bool(input, "fallback");
    let now = arg_f64(input, "now");
    let deadline = arg_f64(input, "deadline");
    let busy_flag = settle
        .and_then(|record| record.get("busy"))
        == Some(&Value::Bool(true));
    let busy_wait = busy_flag && settle_timed_out_document != document_generation;
    let empty_wait = match settle {
        Some(record) => {
            let busy = record
                .get("busy")
                .is_some_and(js_truthy_value);
            let empty_ms = number_of(record.get("emptyWaitMs"));
            let document_matches = record
                .get("document")
                .is_some_and(|value| number_of_value(value) == empty_waited_document);
            !busy
                && (elements_length == 0.0 || fallback)
                && empty_ms > 0.0
                && !document_matches
        }
        None => false,
    };
    let empty_ms = settle
        .map(|record| number_of(record.get("emptyWaitMs")))
        .unwrap_or(0.0);
    let first = if busy_wait {
        arg_f64(input, "busyWaitMs")
    } else {
        empty_ms
    };
    let second = deadline - now - arg_f64(input, "reserveMs");
    let budget = if first < second { first } else { second };
    let challenge_present = arg_bool(input, "challengePresent");
    let navigation_generation = arg_f64(input, "navigationGeneration");
    let current_generation = arg_f64(input, "currentNavigationGeneration");
    let should_run = !challenge_present
        && (busy_wait || empty_wait)
        && budget > 0.0
        && navigation_generation == current_generation;
    let empty_document = settle.and_then(|record| record.get("document")).cloned();
    json!({
        "busyWait": busy_wait,
        "emptyWait": empty_wait,
        "settleBudget": json_number(budget),
        "run": should_run,
        "emptyDocument": empty_document.unwrap_or(Value::Null),
    })
}

