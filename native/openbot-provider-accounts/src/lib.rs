use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};


fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn flag_of(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key) == Some(&Value::Bool(true))
}

fn text_of<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn pa_op_set_state(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let current = record.get("current").and_then(Value::as_object).cloned().unwrap_or_default();
    let current_state = current.get("state").and_then(Value::as_str).map(str::to_string);
    let patch = record.get("patch").and_then(Value::as_object);
    let patch_state;
    let email;
    let organization;
    let message;
    let patch_uses_api_key;
    if let Some(patch) = patch {
        patch_state = patch.get("state").and_then(Value::as_str).map(str::to_string);
        let pick = |key: &str| match patch.get(key) {
            Some(value) => value.clone(),
            None => current.get(key).cloned().unwrap_or(Value::Null),
        };
        email = pick("email");
        organization = pick("organization");
        message = pick("message");
        patch_uses_api_key = match patch.get("usesApiKey") {
            Some(Value::Bool(flag)) => Some(*flag),
            _ => None,
        };
    } else {
        let pick_text = |patch_key: &str, present_key: &str, current_key: &str| -> Value {
            if record.get(present_key) == Some(&Value::Bool(true)) {
                return record.get(patch_key).cloned().unwrap_or(Value::Null);
            }
            current.get(current_key).cloned().unwrap_or(Value::Null)
        };
        patch_state = record.get("patchState").and_then(Value::as_str).map(str::to_string);
        email = pick_text("patchEmail", "patchEmailPresent", "email");
        organization = pick_text("patchOrganization", "patchOrganizationPresent", "organization");
        message = pick_text("patchMessage", "patchMessagePresent", "message");
        patch_uses_api_key = match record.get("patchUsesApiKey") {
            Some(Value::Bool(flag)) => Some(*flag),
            _ => None,
        };
    }
    let state = match &patch_state {
        Some(text) if !text.is_empty() => text.clone(),
        _ => current_state.clone().unwrap_or_else(|| "checking".to_string()),
    };
    let uses_api_key = match patch_uses_api_key {
        Some(flag) => flag,
        None => current.get("usesApiKey") == Some(&Value::Bool(true)),
    };
    let now_ms = record.get("nowMs").and_then(Value::as_i64).unwrap_or(0);
    let checked_at = if patch_state.as_deref() == Some("connected") || patch_state.as_deref() == Some("signed-out") {
        now_ms
    } else {
        current.get("checkedAt").and_then(Value::as_i64).unwrap_or(0)
    };
    let changed = match &patch_state {
        Some(text) if !text.is_empty() => current_state.as_deref() != Some(text.as_str()),
        _ => false,
    };
    let mut out = Map::new();
    out.insert("state".to_string(), Value::String(state));
    out.insert("email".to_string(), email);
    out.insert("organization".to_string(), organization);
    out.insert("message".to_string(), message);
    out.insert("usesApiKey".to_string(), Value::Bool(uses_api_key));
    out.insert("checkedAt".to_string(), Value::from(checked_at));
    out.insert("changed".to_string(), Value::Bool(changed));
    out.insert(
        "fromState".to_string(),
        current_state.clone().map(Value::String).unwrap_or(Value::Null),
    );
    value_result(Value::Object(out))
}

fn pa_op_own_api_key_notice(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let matched = !text_of("accountType").is_empty() && text_of("accountType") == text_of("expectedType");
    value_result(Value::Bool(matched))
}

fn pa_op_set_removing(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("hasKey") == flag("removing") {
        "noop"
    } else if flag("removing") {
        "add"
    } else {
        "delete"
    };
    value_result(Value::String(code.to_string()))
}

fn pa_op_pool_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    if flag("support") && flag("pools") {
        value_result(record.get("storePool").cloned().unwrap_or(Value::Null))
    } else {
        value_result(Value::Null)
    }
}

fn pa_op_live_voice_account(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let account_id = text_of("accountId");
    let value = if !flag("supportCodex") || account_id.is_empty() {
        Value::Null
    } else if flag("isDefault") || flag("storedExists") {
        Value::String(account_id)
    } else {
        Value::Null
    };
    value_result(value)
}

fn pa_op_rows(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let default_uses_api_key = flag_of(&record, "usesApiKey");
    let removes_message = text_of(&record, "removes").unwrap_or("").to_string();
    let mut rows = Vec::new();
    let mut default_row = Map::new();
    default_row.insert("id".to_string(), Value::String("default".to_string()));
    default_row.insert("label".to_string(), record.get("label").cloned().unwrap_or(Value::Null));
    default_row.insert("email".to_string(), record.get("email").cloned().unwrap_or(Value::Null));
    default_row.insert("state".to_string(), Value::String("connected".to_string()));
    default_row.insert("message".to_string(), record.get("message").cloned().unwrap_or(Value::Null));
    if default_uses_api_key {
        default_row.insert("usesApiKey".to_string(), Value::Bool(true));
    }
    rows.push(Value::Object(default_row));
    if let Some(accounts) = record.get("accounts").and_then(Value::as_array) {
        for account in accounts {
            let item = account.as_object().cloned().unwrap_or_default();
            let key_account = flag_of(&item, "key");
            if key_account && default_uses_api_key {
                continue;
            }
            let state = item.get("state").and_then(Value::as_object);
            let mut row = Map::new();
            row.insert("id".to_string(), item.get("id").cloned().unwrap_or(Value::Null));
            row.insert("label".to_string(), item.get("label").cloned().unwrap_or(Value::Null));
            row.insert(
                "email".to_string(),
                state.and_then(|entry| entry.get("email")).cloned().unwrap_or(Value::Null),
            );
            row.insert(
                "state".to_string(),
                Value::String(
                    state
                        .and_then(|entry| entry.get("state"))
                        .and_then(Value::as_str)
                        .unwrap_or("checking")
                        .to_string(),
                ),
            );
            let message = if flag_of(&item, "removing") {
                Value::String(removes_message.clone())
            } else {
                state.and_then(|entry| entry.get("message")).cloned().unwrap_or(Value::Null)
            };
            row.insert("message".to_string(), message);
            if flag_of(&item, "usesKey") {
                row.insert("usesApiKey".to_string(), Value::Bool(true));
            }
            if let Some(models) = item.get("models")
                && !models.is_null()
            {
                row.insert("models".to_string(), models.clone());
            }
            rows.push(Value::Object(row));
        }
    }
    value_result(Value::Array(rows))
}

fn pa_op_environment(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let home_variable = text_of(&record, "homeVar").ok_or_else(|| "invalidRequest".to_string())?;
    let home = text_of(&record, "home").unwrap_or("");
    let mut out = Map::new();
    out.insert(home_variable.to_string(), Value::String(home.to_string()));
    if let Some(key) = text_of(&record, "key")
        && !key.is_empty()
    {
        out.insert("ANTHROPIC_API_KEY".to_string(), Value::String(key.to_string()));
    }
    if let (Some(own_key), Some(variable)) = (text_of(&record, "ownKey"), text_of(&record, "ownKeyVar"))
        && !own_key.is_empty()
        && !variable.is_empty()
    {
        out.insert(variable.to_string(), Value::String(own_key.to_string()));
    }
    value_result(Value::Object(out))
}

fn pa_op_code_sign_in_status(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| flag_of(&record, key);
    let host_ended = text_of(&record, "hostEnded").unwrap_or("").to_string();
    let make_result = |error: Value| -> Value {
        let mut inner = Map::new();
        inner.insert("error".to_string(), error);
        let mut outer = Map::new();
        outer.insert("result".to_string(), Value::Object(inner));
        Value::Object(outer)
    };
    let value = if flag("signIns") {
        if flag("code") {
            let mut outer = Map::new();
            outer.insert("result".to_string(), Value::Null);
            Value::Object(outer)
        } else {
            make_result(Value::String(host_ended))
        }
    } else {
        let ended = record.get("ended").filter(|value| !value.is_null()).and_then(Value::as_object);
        let ended_error = ended.and_then(|entry| entry.get("error"));
        let ended_error_value = ended_error.cloned().unwrap_or(Value::Null);
        let accepted = ended.is_some() && (ended_error.is_none() || !ended_error_value.is_null() || flag("account"));
        if accepted {
            make_result(ended_error_value)
        } else {
            make_result(Value::String(host_ended))
        }
    };
    value_result(value)
}

fn pa_op_code_start(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut start = Map::new();
    match record.get("printed").filter(|value| !value.is_null()).and_then(Value::as_object) {
        None => {
            start.insert("kind".to_string(), Value::String("connected".to_string()));
        }
        Some(printed) => {
            let flow = text_of(printed, "flow").unwrap_or("");
            if flow != "device" {
                start.insert("kind".to_string(), Value::String(flow.to_string()));
                start.insert(
                    "verificationUrl".to_string(),
                    printed.get("verificationUrl").cloned().unwrap_or(Value::Null),
                );
                start.insert("expiresAt".to_string(), record.get("expiresAt").cloned().unwrap_or(Value::Null));
            } else {
                start.insert("kind".to_string(), Value::String("code".to_string()));
                start.insert("userCode".to_string(), printed.get("userCode").cloned().unwrap_or(Value::Null));
                start.insert(
                    "verificationUrl".to_string(),
                    printed.get("verificationUrl").cloned().unwrap_or(Value::Null),
                );
                if let Some(complete) = text_of(printed, "verificationUrlComplete")
                    && !complete.is_empty()
                {
                    start.insert("verificationUrlComplete".to_string(), Value::String(complete.to_string()));
                }
                start.insert("expiresAt".to_string(), record.get("expiresAt").cloned().unwrap_or(Value::Null));
            }
        }
    }
    let mut out = Map::new();
    out.insert(
        "accountId".to_string(),
        record.get("accountId").cloned().unwrap_or(Value::Null),
    );
    out.insert("start".to_string(), Value::Object(start));
    value_result(Value::Object(out))
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(_) => true,
    }
}

fn pa_op_store_reading(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let first = record
        .get("usage")
        .and_then(Value::as_object)
        .and_then(|usage| usage.get("limits"))
        .and_then(Value::as_array)
        .and_then(|limits| limits.first())
        .and_then(Value::as_object);
    let Some(first) = first else {
        return value_result(Value::Null);
    };
    if !truthy(first.get("primary")) && !truthy(first.get("secondary")) {
        return value_result(Value::Null);
    }
    let account = record.get("account").and_then(Value::as_object);
    let mut limit = first.clone();
    limit.insert(
        "id".to_string(),
        account.and_then(|entry| entry.get("provider")).cloned().unwrap_or(Value::Null),
    );
    limit.insert(
        "accountId".to_string(),
        account.and_then(|entry| entry.get("id")).cloned().unwrap_or(Value::Null),
    );
    value_result(Value::Object(limit))
}

fn pa_op_read_login(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let home = text_of(&record, "home").ok_or_else(|| "invalidRequest".to_string())?;
    let file = text_of(&record, "file").ok_or_else(|| "invalidRequest".to_string())?;
    let text = std::fs::read(std::path::Path::new(home).join(file))
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    value_result(text.map_or(Value::Null, Value::String))
}

fn pa_op_restore_login(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let home = text_of(&record, "home").ok_or_else(|| "invalidRequest".to_string())?;
    let file = text_of(&record, "file").ok_or_else(|| "invalidRequest".to_string())?;
    let text = text_of(&record, "text").ok_or_else(|| "invalidRequest".to_string())?;
    let written = (|| -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        use std::io::Write;
        let mut target = options.open(std::path::Path::new(home).join(file))?;
        target.write_all(text.as_bytes())
    })()
    .is_ok();
    value_result(Value::Bool(written))
}

fn pa_op_usage_resets(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let provider = text_of(&record, "provider").unwrap_or("");
    let mut rows = Vec::new();
    if let Some(accounts) = record.get("accounts").and_then(Value::as_array) {
        for account in accounts {
            let Some(entry) = account.as_object() else {
                continue;
            };
            if text_of(entry, "state") != Some("connected") {
                continue;
            }
            let Some(credits) = entry.get("credits").filter(|value| value.is_number()) else {
                continue;
            };
            let mut row = Map::new();
            row.insert("provider".to_string(), Value::String(provider.to_string()));
            row.insert("accountId".to_string(), entry.get("id").cloned().unwrap_or(Value::Null));
            row.insert("available".to_string(), credits.clone());
            rows.push(Value::Object(row));
        }
    }
    value_result(Value::Array(rows))
}

fn lower_optional_text(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_lowercase)
}

fn same_login(login: &Map<String, Value>, other: Option<&Value>) -> bool {
    let other_object = other.and_then(Value::as_object);
    if lower_optional_text(other_object.and_then(|entry| entry.get("email"))) != lower_optional_text(login.get("email")) {
        return false;
    }
    let other_organization = other_object.and_then(|entry| entry.get("organization")).cloned();
    let login_organization = login.get("organization").cloned();
    other_organization == login_organization
}

fn pa_op_login_taken(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let login = request
        .get("login")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if same_login(&login, request.get("own")) {
        return value_result(Value::Bool(true));
    }
    let account_id = text_of(&record, "accountId").unwrap_or("");
    let taken = request
        .get("accounts")
        .and_then(Value::as_array)
        .map(|accounts| {
            accounts.iter().any(|account| {
                let entry = account.as_object();
                let id = entry.and_then(|object| object.get("id")).and_then(Value::as_str).unwrap_or("");
                id != account_id && same_login(&login, entry.and_then(|object| object.get("state")))
            })
        })
        .unwrap_or(false);
    value_result(Value::Bool(taken))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "setRemoving" => pa_op_set_removing(&request),
        "poolDecision" => pa_op_pool_decision(&request),
        "liveVoiceAccount" => pa_op_live_voice_account(&request),
        "ownApiKeyNotice" => pa_op_own_api_key_notice(&request),
        "setState" | "setStatePatch" => pa_op_set_state(&request),
        "rows" => pa_op_rows(&request),
        "environment" => pa_op_environment(&request),
        "codeSignInStatus" => pa_op_code_sign_in_status(&request),
        "codeStart" => pa_op_code_start(&request),
        "storeReading" => pa_op_store_reading(&request),
        "loginTaken" => pa_op_login_taken(&request),
        "readLogin" => pa_op_read_login(&request),
        "restoreLogin" => pa_op_restore_login(&request),
        "usageResets" => pa_op_usage_resets(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_accounts_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_accounts_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
