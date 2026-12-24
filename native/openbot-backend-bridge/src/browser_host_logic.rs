use serde_json::{Map, Value, json};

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

fn arg_str<'a>(input: &'a Map<String, Value>, key: &str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or("")
}

fn arg_bool(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn arg_f64(input: &Map<String, Value>, key: &str) -> f64 {
    input
        .get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .unwrap_or(0.0)
}

fn is_js_space(character: char) -> bool {
    character.is_whitespace() || character == '\u{feff}'
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn js_number_text(value: f64) -> String {
    if !value.is_finite() || value == 0.0 {
        return "0".to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        return format!("{value:.0}");
    }
    serde_json::Number::from_f64(value)
        .map(|number| number.to_string())
        .unwrap_or_else(|| "0".to_string())
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn menu_address_matches(value: &str, max_length: f64) -> bool {
    let lowered = value.to_lowercase();
    !value.is_empty()
        && utf16_len(value) as f64 <= max_length
        && (lowered.starts_with("http://") || lowered.starts_with("https://"))
}

fn browser_menu_items(input: &Map<String, Value>) -> Vec<String> {
    let selection_text = arg_str(input, "selectionText");
    let is_editable = arg_bool(input, "isEditable");
    let link_url = arg_str(input, "linkURL");
    let src_url = arg_str(input, "srcURL");
    let media_type = arg_str(input, "mediaType");
    let mut items: Vec<String> = Vec::new();
    if !link_url.is_empty() {
        items.push("copy-link".to_string());
    }
    if !src_url.is_empty() && media_type == "image" {
        items.push("copy-image-address".to_string());
    }
    let has_selection = !js_trim(selection_text).is_empty();
    if has_selection || is_editable {
        if !items.is_empty() {
            items.push("separator".to_string());
        }
        if has_selection && is_editable {
            items.push("cut".to_string());
        }
        if has_selection {
            items.push("copy".to_string());
        }
        if is_editable {
            items.push("paste".to_string());
        }
        items.push("select-all".to_string());
    }
    items
}

fn tool_tabs(input: &Map<String, Value>) -> Value {
    let current_active = input.get("currentActiveTabId").and_then(Value::as_str);
    let other_chat_tabs = arg_f64(input, "otherChatTabs");
    let mut tabs: Vec<Value> = Vec::new();
    let mut include_other_note = false;
    if let Some(candidates) = input.get("candidates").and_then(Value::as_array) {
        for candidate in candidates {
            if candidate.get("canUse") != Some(&Value::Bool(true)) {
                continue;
            }
            let tab = candidate.get("tab").cloned().unwrap_or(Value::Null);
            let chat = tab.get("chat").and_then(Value::as_str).unwrap_or("");
            if chat != "this chat" && chat != "none" {
                include_other_note = true;
            }
            tabs.push(tab);
        }
    }
    let active_tab_id = current_active
        .filter(|current| {
            tabs.iter()
                .any(|tab| tab.get("id").and_then(Value::as_str) == Some(*current))
        })
        .map(|current| Value::String(current.to_string()))
        .unwrap_or_else(|| {
            tabs.last()
                .and_then(|tab| tab.get("id").and_then(Value::as_str))
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null)
        });
    let mut notes: Vec<String> = Vec::new();
    if include_other_note {
        notes.push(
            "A tab whose chat is not \"this chat\" belongs to another chat of this agent, and this chat can use it. When otherChatWorking is true, another chat used the tab in the last 2 minutes and can still work in it: do not navigate, type in, or close it. Open a new tab instead, or wait.".to_string(),
        );
    }
    if other_chat_tabs != 0.0 {
        let single = other_chat_tabs == 1.0;
        notes.push(format!(
            "{} more {} open in its other chats, and this chat cannot use {}. To give a tab to this chat, ask the user to type @ in the message box of this chat, select the tab under \"Browser tabs\", and send the message.",
            js_number_text(other_chat_tabs),
            if single {
                "tab of this agent is"
            } else {
                "tabs of this agent are"
            },
            if single { "it" } else { "them" },
        ));
    }
    let mut out = Map::new();
    out.insert("tabs".to_string(), Value::Array(tabs));
    out.insert("activeTabId".to_string(), active_tab_id);
    if other_chat_tabs != 0.0 {
        out.insert("otherChatTabs".to_string(), json!(other_chat_tabs));
    }
    if !notes.is_empty() {
        out.insert("note".to_string(), Value::String(notes.join(" ")));
    }
    Value::Object(out)
}

fn context_menu(input: &Map<String, Value>) -> Value {
    let items = browser_menu_items(input);
    let view_active = arg_bool(input, "viewActive");
    let secret = arg_bool(input, "secret");
    let link_url = arg_str(input, "linkURL");
    let src_url = arg_str(input, "srcURL");
    let max_length = arg_f64(input, "maxLength");
    let link = menu_address_matches(link_url, max_length).then(|| link_url.to_string());
    let image = menu_address_matches(src_url, max_length).then(|| src_url.to_string());
    let deliver_view = view_active && !secret;
    let mut out = Map::new();
    out.insert(
        "items".to_string(),
        Value::Array(items.iter().cloned().map(Value::String).collect()),
    );
    out.insert(
        "preventDefault".to_string(),
        Value::Bool(view_active || !items.is_empty()),
    );
    out.insert("deliverView".to_string(), Value::Bool(deliver_view));
    if deliver_view {
        let kept: Vec<Value> = items
            .iter()
            .filter(|name| {
                *name != "separator"
                    && (*name != "copy-link" || link.is_some())
                    && (*name != "copy-image-address" || image.is_some())
            })
            .map(|name| Value::String(name.clone()))
            .collect();
        let mut menu = Map::new();
        menu.insert("items".to_string(), Value::Array(kept));
        if let Some(link) = link {
            menu.insert("link".to_string(), Value::String(link));
        }
        if let Some(image) = image {
            menu.insert("image".to_string(), Value::String(image));
        }
        out.insert("viewMenu".to_string(), Value::Object(menu));
    }
    Value::Object(out)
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

fn mouse_request(kind: &str, x: f64, y: f64, with_buttons: bool) -> Value {
    let mut params = Map::new();
    params.insert("type".to_string(), Value::String(kind.to_string()));
    params.insert("x".to_string(), json_number(x));
    params.insert("y".to_string(), json_number(y));
    if kind == "mouseMoved" && with_buttons {
        params.insert("button".to_string(), Value::String("left".to_string()));
        params.insert("buttons".to_string(), Value::from(1));
    } else if kind != "mouseMoved" {
        params.insert("button".to_string(), Value::String("left".to_string()));
        params.insert("clickCount".to_string(), Value::from(1));
    }
    json!({ "m": "Input.dispatchMouseEvent", "p": Value::Object(params) })
}

fn drag_requests(input: &Map<String, Value>) -> Value {
    let x = arg_f64(input, "x");
    let y = arg_f64(input, "y");
    let requests: Vec<Value> = match arg_str(input, "k") {
        "start" => vec![
            json!({ "m": "Input.setInterceptDrags", "p": { "enabled": true } }),
            mouse_request("mouseMoved", x, y, false),
        ],
        "press" => vec![mouse_request("mousePressed", x, y, false)],
        "release" => vec![mouse_request("mouseReleased", x, y, false)],
        "cleanup" => {
            let mut items =
                vec![json!({ "m": "Input.setInterceptDrags", "p": { "enabled": false } })];
            if arg_bool(input, "released") {
                items.push(mouse_request("mouseReleased", x, y, false));
            }
            items
        }
        "move" => {
            let from_x = arg_f64(input, "fromX");
            let from_y = arg_f64(input, "fromY");
            let to_x = arg_f64(input, "toX");
            let to_y = arg_f64(input, "toY");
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
            let mut items = vec![mouse_request(
                "mouseMoved",
                activation_x,
                activation_y,
                true,
            )];
            for step in 1..=8 {
                let progress = step as f64;
                let step_x = activation_x + (to_x - activation_x) * progress / 8.0;
                let step_y = activation_y + (to_y - activation_y) * progress / 8.0;
                items.push(mouse_request("mouseMoved", step_x, step_y, true));
            }
            items
        }
        _ => Vec::new(),
    };
    Value::Array(requests)
}

fn network_diagnostic(input: &Map<String, Value>) -> Value {
    let mut diagnostic = Map::new();
    diagnostic.insert("kind".to_string(), Value::String("network".to_string()));
    diagnostic.insert(
        "level".to_string(),
        Value::String(arg_str(input, "level").to_string()),
    );
    diagnostic.insert(
        "message".to_string(),
        Value::String(arg_str(input, "message").to_string()),
    );
    if let Some(field) = input.get("urlField").and_then(Value::as_object)
        && let Some(url) = field.get("url")
    {
        diagnostic.insert("url".to_string(), url.clone());
    }
    Value::Object(diagnostic)
}

fn download_completed(input: &Map<String, Value>) -> Value {
    let path = arg_str(input, "path");
    let bytes = arg_f64(input, "bytes");
    let message = format!(
        "Download complete: saved at {} ({} bytes)",
        path,
        js_number_text(bytes)
    );
    let mut diagnostic = Map::new();
    diagnostic.insert("kind".to_string(), Value::String("load".to_string()));
    diagnostic.insert("level".to_string(), Value::String("info".to_string()));
    diagnostic.insert("message".to_string(), Value::String(message.clone()));
    if let Some(field) = input.get("urlField").and_then(Value::as_object)
        && let Some(url) = field.get("url")
    {
        diagnostic.insert("url".to_string(), url.clone());
    }
    json!([Value::Object(diagnostic), format!("{message}.")])
}

fn text_op(input: &Map<String, Value>) -> Value {
    let message = match arg_str(input, "k") {
        "idleUnload" => "Note: this tab was not used for some time, so its page was unloaded to free memory and loaded again from its address. Scripts that you injected, page variables, form input and the tab history from before are gone. Set them up again if you need them. An idle tab unloads sooner when several other tabs are open: close the tabs that you no longer need.".to_string(),
        "agentCardFill" => "Card fill is unavailable while a script from evaluate can still run in this page or in another open page of this site. First close or navigate each other tab of this site, also a popup or opener tab where you did not run evaluate. A tab of another chat or agent can also block the fill, and list_tabs does not show it: when no other tab of this site is in list_tabs, ask the user to close the other tabs of this site. Then reload this page with navigate direction=reload, not with evaluate or by opening its address again, take a fresh snapshot, and call fill_card again, or use request_takeover.".to_string(),
        "stoppedPage" => "Browser navigate timed out. The page did not answer, so OpenBot stopped the page. Open another page or close the tab.".to_string(),
        "pageClosed" => format!(
            "Browser tab {} is closed: the page in it closed its own tab (a script of the site called window.close()). The browser did not fail. Open the address again if you need the page. A site that closes its tab each time does not let an automated browser use it.",
            arg_str(input, "tabId")
        ),
        "downloadTooLarge" => "Download stopped: the file is larger than 2 GiB, the download limit of this browser. No file was saved. The user can download it in their own web browser.".to_string(),
        "downloadStalled" => "Download stopped: the site sent no data for several minutes. No file was saved. Try again. When it stops again, the user can download it in their own web browser.".to_string(),
        "downloadInterrupted" => "Download failed before the file was complete. Try again.".to_string(),
        "downloadActiveRefused" => format!(
            "Download refused: {} downloads are already in progress. No file was saved. Try again when one is done.",
            js_number_text(arg_f64(input, "maxActive"))
        ),
        "downloadStarted" => format!(
            "started. The file saves at {}. A later browser tool result says when it is complete.",
            arg_str(input, "path")
        ),
        "downloadCompletedNote" => format!(
            "Download complete: saved at {} ({} bytes).",
            arg_str(input, "path"),
            js_number_text(arg_f64(input, "bytes"))
        ),
                "takeoverUnhandled" => "Browser takeover is handled by the agent service, not the browser host.".to_string(),
        "invalidSecretRequest" => "Invalid secure authentication request.".to_string(),
        "secretTargetTimeout" => "Authentication target resolution timed out.".to_string(),
        "secretSubmitTimeout" => "Authentication submission timed out.".to_string(),
        "secretCleanupTimeout" => "Authentication field cleanup timed out.".to_string(),
        "secretReloadTimeout" => "Authentication page reload timed out.".to_string(),
        "secretFrameOtherSite" => "The field target is in a frame of another site. Use browser takeover for this form.".to_string(),
        "secretConnectedSite" => "Secure input is unavailable while a connected popup or opener tab shows the same site. Use takeover.".to_string(),
        "secretKeptNavigationStopped" => "OpenBot stopped a navigation to an address that holds the typed password. Use takeover to continue.".to_string(),
        "previewSleepingUnavailable" => "Browser preview is not saved for a sleeping tab.".to_string(),
        "previewProtected" => "Browser inspection is protected during authentication. Use takeover.".to_string(),
        "staleReferences" => "Stale browser references. Take a fresh snapshot before acting.".to_string(),
        "viewAuthenticationChanged" => "Authentication changed the browser view. Open a new view to continue.".to_string(),
        "viewStopped" => "The live browser view stopped. Open a new view to continue.".to_string(),
        "snapshotLastImage" => "The last image is of this page, and no tool action ran since. Pass image: always if the page can have changed.".to_string(),
        "cardIdMissing" => "No saved card has this id. Call list_vault_items.".to_string(),
        "cardOwnerDidNotApprove" => "The owner did not approve this card fill. Ask the user, or use request_takeover.".to_string(),
        "cardPageChangedApproval" => "The card page changed during the approval. Take a fresh snapshot.".to_string(),
        "cardNeedsHttps" => "Card fill needs an HTTPS page. Use request_takeover.".to_string(),
        "cardWaitsApproval" => "The card fill waits for the owner's approval.".to_string(),
        "environmentTimeout" => "Browser environment change timed out.".to_string(),
        "screenshotTimeout" => "Browser screenshot timed out.".to_string(),
        "uploadTargetTimeout" => "Browser upload target resolution timed out.".to_string(),
        "documentEnumerationTimeout" => "Browser document enumeration timed out.".to_string(),
        "typingFocusMoved" => "The focused element changed while OpenBot typed in it. Take a fresh snapshot and try again.".to_string(),
        "previewPageChanged" => "The browser page changed during the preview. Take a fresh snapshot.".to_string(),
        "previewEmpty" => "Browser preview is empty.".to_string(),
        "snapshotImageEmpty" => "Browser screenshot is empty: the page drew no image. This can happen while the OpenBot window is minimized or hidden. If it is, ask the person to open the OpenBot window, then try again.".to_string(),
        "proxyRestoredWarn" => "Unable to apply the proxy of a restored browser tab".to_string(),
        "sleepTabWarn" => "Unable to sleep a browser tab to free memory".to_string(),
        "lifecycleWarn" => "Unable to change the lifecycle state of a browser tab".to_string(),
        "tabCloseDrainWarn" => "A browser tab closed before an earlier operation on it finished.".to_string(),
        "clearWorkersWarn" => "Unable to clear a site's service workers".to_string(),
        "reloadProtectedWarn" => "Unable to reload a protected browser tab after a takeover".to_string(),
        "scriptStepWarn" => "A browser script step failed unexpectedly.".to_string(),
        "downloadStallWarn" => "Browser download stopped after it received no data".to_string(),
        "downloadLimitWarn" => "Browser download stopped at the size limit".to_string(),
        "popupEnvironmentWarn" => "Unable to apply popup environment".to_string(),
        "pageClosedLog" => "A page closed its own browser tab.".to_string(),
        "endingSilentPageLog" => "Ending the renderer of a browser tab whose page does not answer before it navigates".to_string(),
        "navigateNeedsTarget" => "navigate requires url or direction.".to_string(),
        "waitConditionTimeout" => "Browser wait condition timed out.".to_string(),
        "scrollbarGutterCss" => ":where(html) { scrollbar-gutter: stable; }".to_string(),
        "unknownTab" => format!("Unknown browser tab: {}", arg_str(input, "tabId")),
        "underTakeover" => format!("Browser tab is under user takeover: {}", arg_str(input, "tabId")),
        "guardSecretDocument" => format!(
            "{} is unavailable while a page that received a secret is open. Use snapshots and actions until it navigates.",
            arg_str(input, "action")
        ),
        "guardKeptPassword" => format!(
            "{} is unavailable while the page holds a password that OpenBot typed. Use snapshots until it navigates.",
            arg_str(input, "action")
        ),
        "guardFilledCard" => format!(
            "{} is unavailable while the page shows a filled card. Use snapshots until it navigates.",
            arg_str(input, "action")
        ),
        "guardSecretShown" => format!(
            "{} is unavailable while the page can show a password or code that OpenBot typed. Use snapshots until it navigates.",
            arg_str(input, "action")
        ),
        "downloadNotePrefix" => format!(
            "Browser download in tab {}: {}",
            arg_str(input, "tabId"),
            arg_str(input, "text")
        ),
        _ => return Value::Null,
    };
    Value::String(message)
}

fn network_completed(input: &Map<String, Value>) -> Value {
    let status = arg_f64(input, "statusCode");
    let method = arg_str(input, "method");
    let message = format!("{} {}", method, js_number_text(status));
    let level = if status >= 400.0 { "error" } else { "info" };
    let mut diagnostic = Map::new();
    diagnostic.insert("kind".to_string(), Value::String("network".to_string()));
    diagnostic.insert("level".to_string(), Value::String(level.to_string()));
    diagnostic.insert("message".to_string(), Value::String(message));
    if let Some(field) = input.get("urlField").and_then(Value::as_object)
        && let Some(url) = field.get("url")
    {
        diagnostic.insert("url".to_string(), url.clone());
    }
    diagnostic.insert("method".to_string(), Value::String(method.to_string()));
    diagnostic.insert("status".to_string(), json!(status));
    json!([Value::Object(diagnostic), status >= 400.0])
}

fn network_error(input: &Map<String, Value>) -> Value {
    let method = arg_str(input, "method");
    let error = arg_str(input, "error");
    let cancelled = error == "net::ERR_ABORTED" && arg_str(input, "resourceType") != "mainFrame";
    let message = format!("{} {}", method, error);
    let mut diagnostic = Map::new();
    diagnostic.insert("kind".to_string(), Value::String("network".to_string()));
    diagnostic.insert(
        "level".to_string(),
        Value::String(if cancelled { "info" } else { "error" }.to_string()),
    );
    diagnostic.insert("message".to_string(), Value::String(message));
    if let Some(field) = input.get("urlField").and_then(Value::as_object)
        && let Some(url) = field.get("url")
    {
        diagnostic.insert("url".to_string(), url.clone());
    }
    diagnostic.insert("method".to_string(), Value::String(method.to_string()));
    json!([Value::Object(diagnostic), !cancelled])
}

fn require_tool_tab(input: &Map<String, Value>) -> Value {
    let tab_found = arg_bool(input, "tabFound");
    let can_use = arg_bool(input, "canUseTab");
    let tab_id = arg_str(input, "tabId");
    let closed_usable = !tab_found && arg_bool(input, "closedUsable");
    let mut code = "ok";
    let mut message: Option<String> = None;
    if closed_usable {
        code = "throw";
        message = Some(text_string(input, "pageClosed"));
    } else if !tab_found || !can_use {
        code = "throw";
        message = Some(format!("Unknown browser tab: {tab_id}"));
    } else if arg_bool(input, "secretPresent") && !arg_bool(input, "secretSkip") {
        code = "throw";
        message = Some(
            "Browser inspection is protected during authentication. Use takeover.".to_string(),
        );
    } else if arg_bool(input, "takeover") {
        code = "throw";
        message = Some(format!("Browser tab is under user takeover: {tab_id}"));
    } else if arg_bool(input, "heldByUser") {
        code = "throwHeld";
    } else if arg_bool(input, "dialogPresent") && !arg_bool(input, "dialogTool") {
        code = "dialog";
        let dialog = input.get("dialog").and_then(Value::as_object);
        let dialog_type = dialog
            .and_then(|d| d.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let message_value = dialog.and_then(|d| d.get("message"));
        let message_text = message_value
            .map(|value| serde_json::to_string(value).unwrap_or_else(|_| "null".to_string()))
            .unwrap_or_else(|| "undefined".to_string());
        let id = dialog
            .and_then(|d| d.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let text = if arg_bool(input, "dialogOwned") {
            format!(
                "A {dialog_type} dialog is open in this tab: {message_text}. Answer it first with handle_dialog, dialogId {id}."
            )
        } else {
            format!(
                "A {dialog_type} dialog is open in this tab, and only a person can answer it: {message_text}. Ask the user to answer it, then try again."
            )
        };
        message = Some(text);
    }
    json!({ "code": code, "message": message })
}

fn text_string(input: &Map<String, Value>, key: &str) -> String {
    let mut fields = input.clone();
    fields.insert("k".to_string(), Value::String(key.to_string()));
    match text_op(&fields) {
        Value::String(text) => text,
        _ => String::new(),
    }
}

fn read_console_message_value(
    modern_level: Option<&str>,
    modern_message: Option<&str>,
    modern_source_id: Option<&str>,
    legacy_level: Option<f64>,
    legacy_message: Option<&str>,
    legacy_source_id: Option<&str>,
) -> Value {
    if matches!(
        modern_level,
        Some("info") | Some("warning") | Some("error") | Some("debug")
    ) && modern_message.is_some()
        && modern_source_id.is_some()
    {
        return json!({
            "level": modern_level.unwrap_or(""),
            "message": modern_message.unwrap_or(""),
            "sourceId": modern_source_id.unwrap_or(""),
        });
    }
    match (legacy_level, legacy_message) {
        (Some(level), Some(text)) => {
            let level_name = if level >= 3.0 {
                "error"
            } else if level == 2.0 {
                "warning"
            } else if level == 0.0 {
                "debug"
            } else {
                "info"
            };
            json!({
                "level": level_name,
                "message": text,
                "sourceId": legacy_source_id.unwrap_or(""),
            })
        }
        _ => Value::Null,
    }
}

fn read_console_message_from_args(args: &[Value]) -> Value {
    let modern = args.first().and_then(Value::as_object);
    let modern_level = modern
        .and_then(|record| record.get("level"))
        .and_then(Value::as_str);
    let modern_message = modern
        .and_then(|record| record.get("message"))
        .and_then(Value::as_str);
    let modern_source_id = modern
        .and_then(|record| record.get("sourceId"))
        .and_then(Value::as_str);
    let legacy_level = args.first().and_then(Value::as_f64);
    let legacy_message = args.get(1).and_then(Value::as_str);
    let legacy_source_id = args.get(3).and_then(Value::as_str);
    read_console_message_value(
        modern_level,
        modern_message,
        modern_source_id,
        legacy_level,
        legacy_message,
        legacy_source_id,
    )
}

fn console_event(input: &Map<String, Value>) -> Value {
    if arg_bool(input, "heldOrTakeover")
        || arg_bool(input, "secret")
        || arg_bool(input, "secretDocument")
    {
        return Value::Null;
    }
    let args = input
        .get("args")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    read_console_message_from_args(&args)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = input
        .get("op")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let name = op.strip_prefix("browserHostLogic.").ok_or_else(invalid)?;
    let value = match name {
        "toolTabs" => tool_tabs(input),
        "contextMenu" => context_menu(input),
        "consoleEvent" => console_event(input),
        "text" => text_op(input),
        "networkCompleted" => network_completed(input),
        "networkError" => network_error(input),
        "requireToolTab" => require_tool_tab(input),
        "networkDiagnostic" => network_diagnostic(input),
        "downloadCompleted" => download_completed(input),
        "dragRequests" => drag_requests(input),
        _ => return Err(invalid()),
    };
    value_result(value)
}
