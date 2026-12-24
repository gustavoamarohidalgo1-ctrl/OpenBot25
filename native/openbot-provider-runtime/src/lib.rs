use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn number_result(value: f64) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), serde_json::json!(value));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn provider_mcp_server_name(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

fn grok_mcp_server_name(name: &str) -> String {
    let mut joined = String::new();
    let mut previous_underscore = false;
    for ch in name.chars() {
        if ch == '_' {
            if !previous_underscore {
                joined.push('_');
            }
            previous_underscore = true;
        } else {
            joined.push(ch);
            previous_underscore = false;
        }
    }
    let trimmed = joined.trim_end_matches('_');
    if trimmed.is_empty() {
        "server".to_string()
    } else if trimmed.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_') {
        trimmed.to_string()
    } else {
        format!("_{trimmed}")
    }
}

fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn bounded_message_match(message: &str, text: &str, before_url: bool, after_dot: bool) -> bool {
    if text.is_empty() {
        return false;
    }
    let mut from = 0usize;
    while from <= message.len() {
        let Some(relative) = message[from..].find(text) else {
            break;
        };
        let start = from + relative;
        let end = start + text.len();
        let before_ok = if before_url {
            let prefix = &message[..start];
            prefix.ends_with("//") || prefix.ends_with('@')
        } else {
            message[..start]
                .chars()
                .next_back()
                .is_none_or(|ch| !(is_word_char(ch) || ch == '-'))
        };
        let after_ok = message[end..].chars().next().is_none_or(|ch| {
            if after_dot {
                !(is_word_char(ch) || ch == '-' || ch == '.')
            } else {
                !(is_word_char(ch) || ch == '-')
            }
        });
        if before_ok && after_ok {
            return true;
        }
        let advance = text.chars().next().map(char::len_utf8).unwrap_or(1);
        from = start + advance;
    }
    false
}

fn mcp_config_name(row: &Value) -> &str {
    field_str(row, "name").unwrap_or("")
}

fn is_built_in_mcp_id(id: &str) -> bool {
    id == "openbot-computer-use" || id == "openbot-github"
}

fn http_url_target(url: &str) -> (String, String) {
    let Some(scheme) = url.find("://") else {
        return (String::new(), String::new());
    };
    let rest = &url[scheme + 3..];
    let end = rest
        .find(|ch: char| ch == '/' || ch == '?' || ch == '#')
        .unwrap_or(rest.len());
    let authority = &rest[..end];
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    if host_port.is_empty() {
        return (String::new(), String::new());
    }
    let host = host_port.to_ascii_lowercase();
    let path = if end < rest.len() && rest.as_bytes()[end] == b'/' {
        let tail = &rest[end..];
        let path_end = tail
            .find(|ch: char| ch == '?' || ch == '#')
            .unwrap_or(tail.len());
        tail[..path_end].to_string()
    } else {
        "/".to_string()
    };
    (host, path)
}

fn pr_op_mcp_startup_report(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let key = record.get("key").and_then(Value::as_str);
    let key_present = key.is_some_and(|text| !text.is_empty());
    let proceed = flag("statusFailed") && key_present;
    let provider = record.get("provider").and_then(Value::as_str).unwrap_or("");
    let rows = record.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut index: Option<usize> = None;
    if let Some(key_text) = key {
        for (position, row) in rows.iter().enumerate() {
            if key_text == format!("openbot_{}", provider_mcp_server_name(mcp_config_name(row))) {
                index = Some(position);
                break;
            }
        }
        if index.is_none() {
            for (position, row) in rows.iter().enumerate() {
                if key_text == provider_mcp_server_name(mcp_config_name(row)) {
                    index = Some(position);
                    break;
                }
            }
        }
        if index.is_none() {
            for (position, row) in rows.iter().enumerate() {
                if key_text == mcp_config_name(row) {
                    index = Some(position);
                    break;
                }
            }
        }
    }
    let config = index.and_then(|position| rows.get(position));
    let config_id = config.and_then(|row| field_str(row, "id")).unwrap_or("");
    let config_name = config.map(mcp_config_name);
    let built_in = is_built_in_mcp_id(config_id);
    let server = match config {
        Some(_) if !built_in => config_name.map(str::to_string),
        _ => None,
    };
    let github_key = if provider == "codex" {
        Some(format!("openbot_{}", provider_mcp_server_name(config_name.unwrap_or(""))))
    } else {
        config_name.map(str::to_string)
    };
    let github_key_matches = key.is_some() && github_key.as_deref() == key;
    let report_github = proceed && config_id == "openbot-github" && github_key_matches;
    let report_computer = proceed && config_id == "openbot-computer-use";
    let mut out = Map::new();
    out.insert("proceed".to_string(), Value::Bool(proceed));
    out.insert("reportGitHub".to_string(), Value::Bool(report_github));
    out.insert("reportComputer".to_string(), Value::Bool(report_computer));
    out.insert(
        "index".to_string(),
        index
            .map(|position| Value::from(position as u64))
            .unwrap_or(Value::Null),
    );
    out.insert("builtIn".to_string(), Value::Bool(built_in));
    out.insert(
        "server".to_string(),
        server.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(out))
}

fn pr_op_configured_mcp_server(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let message = record.get("message").and_then(Value::as_str).unwrap_or("");
    let configs = record
        .get("configs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut by_host: Vec<(usize, String)> = Vec::new();
    for (index, config) in configs.iter().enumerate() {
        let parsed = if config.get("host").is_none() || config.get("path").is_none() {
            if config.get("transport").and_then(Value::as_str) == Some("http") {
                http_url_target(config.get("url").and_then(Value::as_str).unwrap_or(""))
            } else {
                (String::new(), String::new())
            }
        } else {
            (String::new(), String::new())
        };
        let host = config
            .get("host")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or(parsed.0);
        if !host.is_empty() && bounded_message_match(message, &host, true, true) {
            let path = config
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or(parsed.1);
            by_host.push((index, path));
        }
    }
    by_host.sort_by(|left, right| {
        right
            .1
            .encode_utf16()
            .count()
            .cmp(&left.1.encode_utf16().count())
    });
    let by_url = by_host
        .iter()
        .find(|(_, path)| path != "/" && message.contains(path.as_str()))
        .or_else(|| by_host.first());
    let found = if let Some((index, _)) = by_url {
        let config = &configs[*index];
        Some((
            field_str(config, "name").unwrap_or("").to_string(),
            field_str(config, "id").is_some_and(is_built_in_mcp_id),
        ))
    } else {
        let named = |name: &str| -> bool {
            let given = provider_mcp_server_name(name);
            (!name.is_empty() && bounded_message_match(message, name, false, false))
                || (given.chars().any(|ch| ch.is_ascii_alphanumeric())
                    && (bounded_message_match(message, &given, false, false)
                        || bounded_message_match(message, &grok_mcp_server_name(&given), false, false)))
        };
        let config_match = configs
            .iter()
            .find(|config| named(field_str(config, "name").unwrap_or("")));
        if let Some(config) = config_match {
            Some((
                field_str(config, "name").unwrap_or("").to_string(),
                field_str(config, "id").is_some_and(is_built_in_mcp_id),
            ))
        } else {
            record
                .get("handedOff")
                .and_then(Value::as_array)
                .and_then(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .find(|name| named(name))
                        .map(|name| (name.to_string(), false))
                })
        }
    };
    let mut result = Map::new();
    result.insert(
        "found".to_string(),
        match found {
            Some((name, built_in)) => {
                let mut entry = Map::new();
                entry.insert("name".to_string(), Value::String(name));
                entry.insert("builtIn".to_string(), Value::Bool(built_in));
                Value::Object(entry)
            }
            None => Value::Null,
        },
    );
    Ok(Value::Object(result))
}

fn pr_op_account_changed(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let previous = record.get("previous").and_then(Value::as_object).cloned().unwrap_or_default();
    let next = record.get("next").and_then(Value::as_object).cloned().unwrap_or_default();
    let differs = ["type", "email", "organization", "planType"]
        .iter()
        .any(|key| previous.get(*key) != next.get(*key));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(differs));
    Ok(Value::Object(result))
}

fn pr_op_sign_in_missing(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let matched = record.get("hasSignIn") == Some(&Value::Bool(true));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(matched));
    Ok(Value::Object(result))
}

fn pr_op_pool_members(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_list = |key: &str| -> Vec<String> {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
            .unwrap_or_default()
    };
    let flag_list = |key: &str| -> Vec<bool> {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().map(|item| item == &Value::Bool(true)).collect())
            .unwrap_or_default()
    };
    let left_out = text_list("leftOut");
    let removing = flag_list("removingFlags");
    let members = record.get("members").and_then(Value::as_array).cloned().unwrap_or_default();
    let named = members.iter().any(|member| {
        member.get("namesModels") == Some(&Value::Bool(true))
            && member.get("windowsPresent") == Some(&Value::Bool(true))
    });
    let mut out: Vec<Value> = Vec::new();
    for (index, member) in members.iter().enumerate() {
        let account_id = member.get("accountId").and_then(Value::as_str).unwrap_or("");
        if left_out.iter().any(|known| known == account_id) {
            continue;
        }
        if removing.get(index).copied().unwrap_or(false) {
            continue;
        }
        let names_models = member.get("namesModels") == Some(&Value::Bool(true));
        let windows_present = member.get("windowsPresent") == Some(&Value::Bool(true));
        if named && names_models && !windows_present {
            continue;
        }
        let mut entry = Map::new();
        entry.insert("accountId".to_string(), Value::String(account_id.to_string()));
        let reading = if windows_present {
            let mut pair = Map::new();
            pair.insert("primary".to_string(), member.get("primary").cloned().unwrap_or(Value::Null));
            pair.insert("secondary".to_string(), member.get("secondary").cloned().unwrap_or(Value::Null));
            Value::Object(pair)
        } else {
            Value::Null
        };
        entry.insert("reading".to_string(), reading);
        out.push(Value::Object(entry));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn pr_op_status_row(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("");
    let provider_id = text("providerId");
    let mut out = Map::new();
    if flag("off") {
        out.insert("off".to_string(), Value::Bool(true));
        out.insert("unverified".to_string(), Value::Bool(false));
        out.insert("cliIncomplete".to_string(), Value::Bool(false));
        out.insert("includeOtherCliVersion".to_string(), Value::Bool(false));
        out.insert("includeLastError".to_string(), Value::Bool(false));
        out.insert("apiKeyInUse".to_string(), Value::Bool(false));
    } else {
        let unverified = provider_id == "muse"
            && text("providerState") == "available"
            && text("accountType") == "muse-unverified";
        let cli_incomplete = flag("sourceIsSystem") && flag("resolvedIncomplete");
        let include_other = flag("passedOverPresent")
            && flag("sourcePresent")
            && text("passedOverSource") != text("sourceForCompare");
        let api_key_in_use = (provider_id == "antigravity" && flag("antigravityKey"))
            || (provider_id == "codex" && flag("codexApiKey"))
            || (provider_id == "muse" && flag("museKey"));
        out.insert("off".to_string(), Value::Bool(false));
        out.insert("unverified".to_string(), Value::Bool(unverified));
        out.insert("cliIncomplete".to_string(), Value::Bool(cli_incomplete));
        out.insert("includeOtherCliVersion".to_string(), Value::Bool(include_other));
        out.insert("includeLastError".to_string(), Value::Bool(flag("lastErrorPresent")));
        out.insert("apiKeyInUse".to_string(), Value::Bool(api_key_in_use));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_fallback_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("");
    let blocked = text("cliSource") != "managed"
        || text("installedSource") != "system"
        || flag("installedIncomplete")
        || flag("fallbackHas");
    let code = if blocked {
        "returnFalse"
    } else if flag("providerIsOpencode") && !flag("sameMajor") {
        "opencodeWarnFalse"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_pushed_usage_merge(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut out = Map::new();
    if !flag("clientMatches") || flag("codexRouteFalse") || !flag("pushedFound") {
        out.insert("code".to_string(), Value::String("skip".to_string()));
        out.insert("limit".to_string(), Value::Null);
    } else {
        let mut limit = record
            .get("keptLimit")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let provider = record
            .get("provider")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        limit.insert("id".to_string(), Value::String(provider));
        let primary = match record.get("pushedPrimary") {
            Some(value) if !value.is_null() => value.clone(),
            _ => record.get("keptPrimary").cloned().unwrap_or(Value::Null),
        };
        limit.insert("primary".to_string(), primary);
        let secondary = match record.get("pushedSecondary") {
            Some(value) if !value.is_null() => value.clone(),
            _ => record.get("keptSecondary").cloned().unwrap_or(Value::Null),
        };
        limit.insert("secondary".to_string(), secondary);
        if flag("pushedCreditsPresent") {
            limit.insert(
                "creditsAvailable".to_string(),
                record.get("pushedCredits").cloned().unwrap_or(Value::Null),
            );
        }
        out.insert("code".to_string(), Value::String("proceed".to_string()));
        out.insert("limit".to_string(), Value::Object(limit));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_sign_in_message(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(|value| value.to_string())
    };
    let message = match text("customText") {
        Some(custom) => custom,
        None => {
            let provider = text("provider").unwrap_or_default();
            let key = match provider.as_str() {
                "pi" => "piText",
                "muse" => "museText",
                "inception" => "inceptionText",
                "deepseek" => "deepseekText",
                "openrouter" => "openrouterText",
                "hermes" => "hermesText",
                _ => "descriptorText",
            };
            text(key).unwrap_or_default()
        }
    };
    let mut out = Map::new();
    out.insert("message".to_string(), Value::String(message));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_side_client_guards(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("providerIsAcp") && flag("removingCustomRuntime") {
        "removeBusy"
    } else if !flag("cliPresent") || !flag("clientsHas") {
        "connectFirst"
    } else if flag("accountPresent") && !flag("accountsSupported") {
        "unsupported"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_side_client_dispatch(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("hasFactory") {
        "factory"
    } else if flag("purposeMedia") && flag("driverHasMedia") {
        "media"
    } else if flag("driverHasProfile") {
        "profile"
    } else {
        "client"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_mcp_startup_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let proceed = flag("statusFailed") && flag("keyPresent");
    let report_github = proceed && flag("configIsGitHub") && flag("githubKeyMatches");
    let report_computer = proceed && flag("configIsComputerUse");
    let mut out = Map::new();
    out.insert("proceed".to_string(), Value::Bool(proceed));
    out.insert("reportGitHub".to_string(), Value::Bool(report_github));
    out.insert(
        "reportComputer".to_string(),
        Value::Bool(report_computer),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_set_status_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let mut available_indices: Vec<Value> = Vec::new();
    let mut delete_indices: Vec<Value> = Vec::new();
    let mut unready = false;
    if record.get("hasProvidersPatch") == Some(&Value::Bool(true))
        && let Some(rows) = record.get("rows").and_then(Value::as_array)
    {
        for (index, row) in rows.iter().enumerate() {
            let state = row.get("state").and_then(Value::as_str).unwrap_or("");
            if state == "not-installed" {
                delete_indices.push(Value::from(index));
            }
            let current_state = row.get("currentState").and_then(Value::as_str);
            if state == "available" && current_state != Some("available") {
                available_indices.push(Value::from(index));
            }
            if current_state == Some("available")
                && flag_of(row, "currentOffNotTrue")
                && (state != "available" || flag_of(row, "rowOff"))
            {
                unready = true;
            }
        }
    }
    let mut out = Map::new();
    out.insert(
        "availableIndices".to_string(),
        Value::Array(available_indices),
    );
    out.insert(
        "deleteIndices".to_string(),
        Value::Array(delete_indices),
    );
    out.insert("unready".to_string(), Value::Bool(unready));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_own_process_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("confined") && !flag("accountPresent") {
        "none"
    } else if flag("confined") && flag("accountPresent") {
        "confinedAccount"
    } else if flag("confined") {
        "confinedOnly"
    } else {
        "accountOnly"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_released_usage_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let codex_type = record
        .get("codexType")
        .and_then(Value::as_str)
        .unwrap_or("");
    let model_provider_type = record
        .get("modelProviderAccountType")
        .and_then(Value::as_str)
        .unwrap_or("");
    let use_cli = flag("released")
        && !flag("hasClient")
        && !flag("usageUnreported")
        && flag("reportsUsage")
        && codex_type != "apiKey"
        && codex_type != model_provider_type
        && flag("accountsPresent")
        && !flag("isKeyAccount")
        && !flag("usageLeavesSession");
    let mut out = Map::new();
    out.insert("useCli".to_string(), Value::Bool(use_cli));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_unchanged_wake_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(|value| value.to_string())
    };
    let guards_pass = flag("savedFound")
        && !flag("savedIncomplete")
        && flag("bundledMatches")
        && flag("installedChosenMatches")
        && flag("preferInstalledMatches")
        && flag("cliSame");
    let file_version = text("fileVersion");
    let saved_version = text("savedFileVersion");
    let use_saved = guards_pass
        && file_version.is_some()
        && file_version == saved_version
        && file_version.as_deref() != Some("missing")
        && file_version.as_deref() != Some("unreadable");
    let mut out = Map::new();
    out.insert("useSaved".to_string(), Value::Bool(use_saved));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pair_map(record: &Map<String, Value>, field: &str) -> HashMap<String, Value> {
    let mut map = HashMap::new();
    if let Some(items) = record.get(field).and_then(Value::as_array) {
        for item in items {
            let Some(pair) = item.as_array() else {
                continue;
            };
            let Some(key) = pair.first().and_then(Value::as_str) else {
                continue;
            };
            if let Some(value) = pair.get(1) {
                map.insert(key.to_string(), value.clone());
            }
        }
    }
    map
}

fn pair_list(record: &Map<String, Value>, field: &str) -> Vec<(String, Value)> {
    let mut list = Vec::new();
    if let Some(items) = record.get(field).and_then(Value::as_array) {
        for item in items {
            let Some(pair) = item.as_array() else {
                continue;
            };
            let Some(key) = pair.first().and_then(Value::as_str) else {
                continue;
            };
            if let Some(value) = pair.get(1) {
                list.push((key.to_string(), value.clone()));
            }
        }
    }
    list
}

fn string_list(record: &Map<String, Value>, field: &str) -> Vec<String> {
    record
        .get(field)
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

fn pr_op_status_rows(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let rows = record
        .get("rows")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let off = string_list(&record, "off");
    let restarting = string_list(&record, "restarting");
    let antigravity_key = record.get("antigravityKey") == Some(&Value::Bool(true));
    let muse_key = record.get("museKey") == Some(&Value::Bool(true));
    let muse_message = record.get("museUnverifiedMessage").and_then(Value::as_str).unwrap_or("");
    let extras = record
        .get("extras")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let cli = pair_map(&record, "cli");
    let cli_sources = pair_map(&record, "cliSources");
    let passed_over = pair_map(&record, "passedOver");
    let last_errors = pair_map(&record, "lastErrors");
    let accounts = pair_map(&record, "accounts");
    let model_sources = pair_map(&record, "modelSources");
    let mut out_rows: Vec<Value> = Vec::new();
    for row in &rows {
        let id = field_str(row, "id").unwrap_or("");
        if off.iter().any(|known| known == id) {
            let mut off_row = Map::new();
            off_row.insert("id".to_string(), Value::String(id.to_string()));
            off_row.insert("state".to_string(), Value::String("not-started".to_string()));
            off_row.insert("version".to_string(), Value::Null);
            off_row.insert("message".to_string(), Value::Null);
            off_row.insert("off".to_string(), Value::Bool(true));
            out_rows.push(Value::Object(off_row));
            continue;
        }
        let resolved = cli.get(id).or_else(|| cli_sources.get(id));
        let source = resolved
            .and_then(|value| field_str(value, "source"))
            .or_else(|| {
                cli_sources
                    .get(id)
                    .and_then(|value| field_str(value, "source"))
            });
        let state = field_str(row, "state").unwrap_or("");
        let account_type = accounts
            .get(id)
            .and_then(|account| field_str(account, "type"));
        let codex_type = accounts
            .get("codex")
            .and_then(|account| field_str(account, "type"));
        let source_present = source.is_some();
        let source_is_system = source == Some("system");
        let resolved_incomplete = resolved
            .and_then(|value| value.get("incomplete"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let passed = passed_over.get(id);
        let passed_present = passed.is_some();
        let passed_source = passed.and_then(|value| field_str(value, "source"));
        let last_error = last_errors.get(id);
        let last_error_present = last_error.is_some();
        let model_source = model_sources.get(id);
        let model_source_present = model_source.is_some();
        let unverified =
            id == "muse" && state == "available" && account_type == Some("muse-unverified");
        let cli_incomplete = source_is_system && resolved_incomplete;
        let include_other =
            passed_present && source_present && passed_source != source;
        let api_key_in_use = (id == "antigravity" && antigravity_key)
            || (id == "codex" && codex_type == Some("apiKey"))
            || (id == "muse" && muse_key);
        let mut map = row.as_object().cloned().unwrap_or_default();
        if unverified {
            map.insert(
                "state".to_string(),
                Value::String("sign-in-required".to_string()),
            );
            map.insert(
                "message".to_string(),
                Value::String(muse_message.to_string()),
            );
        }
        if let Some(text) = source
            && !text.is_empty()
        {
            map.insert("cliSource".to_string(), Value::String(text.to_string()));
        }
        if cli_incomplete {
            map.insert("cliIncomplete".to_string(), Value::Bool(true));
        }
        if include_other && let Some(value) = passed.and_then(|p| p.get("version")) {
            map.insert("otherCliVersion".to_string(), value.clone());
        }
        if last_error_present
            && let Some(error) = last_error
        {
            if let Some(value) = error.get("message") {
                map.insert("lastError".to_string(), value.clone());
            }
            if let Some(value) = error.get("at") {
                map.insert("lastErrorAt".to_string(), value.clone());
            }
        }
        if api_key_in_use {
            map.insert("apiKeyInUse".to_string(), Value::Bool(true));
        }
        if model_source_present
            && let Some(text) = model_source.and_then(Value::as_str)
            && !text.is_empty()
        {
            map.insert("modelSource".to_string(), Value::String(text.to_string()));
        }
        if let Some(extra) = extras.get(id) {
            if let Some(value) = extra.get("accounts")
                && !value.is_null()
            {
                map.insert("accounts".to_string(), value.clone());
            }
            if let Some(value) = extra.get("pool")
                && !value.is_null()
            {
                map.insert("accountPool".to_string(), value.clone());
            }
            if let Some(value) = extra.get("liveVoiceAccount")
                && !value.is_null()
            {
                map.insert("liveVoiceAccount".to_string(), value.clone());
            }
            if let Some(value) = extra.get("endpointsPending")
                && !value.is_null()
            {
                map.insert("endpointsPending".to_string(), value.clone());
            }
        }
        if restarting.iter().any(|known| known == id) {
            map.insert("restartPending".to_string(), Value::Bool(true));
        }
        out_rows.push(Value::Object(map));
    }
    let mut out = Map::new();
    out.insert("value".to_string(), Value::Array(out_rows));
    Ok(Value::Object(out))
}

fn pr_op_status_patch_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let current = record
        .get("current")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let has_patch = record.get("hasProvidersPatch") == Some(&Value::Bool(true));
    let rows = record
        .get("rows")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut changed: Vec<Value> = Vec::new();
    let mut delete_ids: Vec<Value> = Vec::new();
    let mut resumed: Vec<Value> = Vec::new();
    let mut unready = false;
    if has_patch {
        for row in &rows {
            let id = field_str(row, "id").unwrap_or("");
            let state = field_str(row, "state").unwrap_or("");
            let row_off = row.get("off") == Some(&Value::Bool(true));
            let before = current
                .iter()
                .find(|candidate| field_str(candidate, "id") == Some(id));
            let current_state = before.and_then(|candidate| field_str(candidate, "state"));
            let current_off_not_true = before
                .is_some_and(|candidate| candidate.get("off") != Some(&Value::Bool(true)));
            if state == "not-installed" {
                delete_ids.push(Value::String(id.to_string()));
            }
            if state == "available" && current_state != Some("available") {
                resumed.push(Value::String(id.to_string()));
            }
            if current_state == Some("available")
                && current_off_not_true
                && (state != "available" || row_off)
            {
                unready = true;
            }
            let before_state = before.and_then(|candidate| field_str(candidate, "state"));
            let before_connection = before.and_then(|candidate| {
                candidate.get("connectionState").and_then(Value::as_str)
            });
            let next_connection = row.get("connectionState").and_then(Value::as_str);
            let unchanged = before.is_some_and(|_| {
                before_state == Some(state) && before_connection == next_connection
            });
            if !unchanged {
                let mut entry = Map::new();
                entry.insert(
                    "provider".to_string(),
                    Value::String(id.to_string()),
                );
                entry.insert(
                    "from".to_string(),
                    before_state
                        .map(|text| Value::String(text.to_string()))
                        .unwrap_or(Value::Null),
                );
                entry.insert("to".to_string(), Value::String(state.to_string()));
                entry.insert(
                    "connectionState".to_string(),
                    row.get("connectionState").cloned().unwrap_or(Value::Null),
                );
                entry.insert(
                    "version".to_string(),
                    row.get("version").cloned().unwrap_or(Value::Null),
                );
                entry.insert(
                    "message".to_string(),
                    row.get("message").cloned().unwrap_or(Value::Null),
                );
                changed.push(Value::Object(entry));
            }
        }
    }
    let mut out = Map::new();
    out.insert("changed".to_string(), Value::Array(changed));
    out.insert("deleteIds".to_string(), Value::Array(delete_ids));
    out.insert("resumed".to_string(), Value::Array(resumed));
    out.insert("unready".to_string(), Value::Bool(unready));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pushed_usage_window(value: Option<&Value>) -> Value {
    let Some(used) = value
        .and_then(Value::as_object)
        .and_then(|record| record.get("usedPercent"))
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite())
    else {
        return Value::Null;
    };
    let record = value.and_then(Value::as_object);
    let mut window = Map::new();
    window.insert(
        "usedPercent".to_string(),
        Value::Number(
            serde_json::Number::from_f64(used.clamp(0.0, 100.0))
                .unwrap_or_else(|| 0.into()),
        ),
    );
    let duration = record
        .and_then(|record| record.get("windowDurationMins"))
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite());
    window.insert(
        "windowDurationMins".to_string(),
        duration
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .unwrap_or(Value::Null),
    );
    let resets = record
        .and_then(|record| record.get("resetsAt"))
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite());
    window.insert(
        "resetsAt".to_string(),
        resets
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .unwrap_or(Value::Null),
    );
    Value::Object(window)
}

fn pushed_usage_limit(provider: &str, decoded: &Value) -> Option<Value> {
    let record = decoded.as_object()?;
    if let Some(limit_id) = record.get("limitId").and_then(Value::as_str)
        && limit_id != provider
    {
        return None;
    }
    let primary = pushed_usage_window(record.get("primary"));
    let secondary = pushed_usage_window(record.get("secondary"));
    if primary.is_null() && secondary.is_null() {
        return None;
    }
    let mut limit = Map::new();
    let id = record
        .get("limitId")
        .and_then(Value::as_str)
        .unwrap_or("codex");
    limit.insert("id".to_string(), Value::String(id.to_string()));
    limit.insert("primary".to_string(), primary);
    limit.insert("secondary".to_string(), secondary);
    if let Some(credits) = record.get("credits").and_then(Value::as_object) {
        let available = credits.get("available") == Some(&Value::Bool(true));
        limit.insert("creditsAvailable".to_string(), Value::Bool(available));
    }
    Some(Value::Object(limit))
}

fn read_failed_limit(provider: &str) -> Value {
    let mut limit = Map::new();
    limit.insert("id".to_string(), Value::String(provider.to_string()));
    limit.insert("primary".to_string(), Value::Null);
    limit.insert("secondary".to_string(), Value::Null);
    limit.insert("readFailed".to_string(), Value::Bool(true));
    Value::Object(limit)
}

fn pr_op_pushed_usage_apply(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let provider = record.get("provider").and_then(Value::as_str).unwrap_or("");
    let decoded = record.get("rateLimits").cloned().unwrap_or(Value::Null);
    let pushed = if !flag("clientMatches") || flag("codexRouteFalse") || decoded.is_null() {
        None
    } else {
        pushed_usage_limit(provider, &decoded)
    };
    let mut out = Map::new();
    if let Some(pushed) = pushed {
        let mut limit = record
            .get("keptLimit")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let kept_primary = limit.get("primary").cloned().unwrap_or(Value::Null);
        let kept_secondary = limit.get("secondary").cloned().unwrap_or(Value::Null);
        limit.insert("id".to_string(), Value::String(provider.to_string()));
        let pushed_object = pushed.as_object().cloned().unwrap_or_default();
        let primary = pushed_object
            .get("primary")
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(kept_primary);
        limit.insert("primary".to_string(), primary);
        let secondary = pushed_object
            .get("secondary")
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(kept_secondary);
        limit.insert("secondary".to_string(), secondary);
        if let Some(credits) = pushed_object.get("creditsAvailable")
            && !credits.is_null()
        {
            limit.insert("creditsAvailable".to_string(), credits.clone());
        }
        let unreported = string_list(&record, "usageUnreported");
        let clients = string_list(&record, "clients");
        let released = string_list(&record, "released");
        let last_usage = pair_list(&record, "lastUsage");
        let failed = string_list(&record, "usageReadFailed");
        let shown = |item: &str| {
            !unreported.iter().any(|known| known == item)
                && (clients.iter().any(|known| known == item)
                    || released.iter().any(|known| known == item))
        };
        let mut limits: Vec<Value> = Vec::new();
        for (item, value) in &last_usage {
            if shown(item) {
                limits.push(value.clone());
            }
        }
        for item in &failed {
            if !last_usage.iter().any(|(key, _)| key == item) && shown(item) {
                limits.push(read_failed_limit(item));
            }
        }
        out.insert("code".to_string(), Value::String("proceed".to_string()));
        out.insert("limit".to_string(), Value::Object(limit));
        out.insert("limits".to_string(), Value::Array(limits));
    } else {
        out.insert("code".to_string(), Value::String("skip".to_string()));
        out.insert("limit".to_string(), Value::Null);
        out.insert("limits".to_string(), Value::Null);
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn model_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.'))
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn usage_group_for_model<'a>(groups: &'a [Value], model: &str) -> Option<&'a Value> {
    let id: HashSet<String> = model_words(model).into_iter().collect();
    let mut best: Option<(&Value, usize)> = None;
    for group in groups {
        let Some(models) = group.get("models").and_then(Value::as_array) else {
            continue;
        };
        for listed in models.iter().filter_map(Value::as_str) {
            let words = model_words(listed);
            let best_length = best.map(|(_, length)| length).unwrap_or(0);
            if words.len() > best_length && words.iter().all(|word| id.contains(word)) {
                best = Some((group, words.len()));
            }
        }
    }
    best.map(|(group, _)| group)
}

fn pr_op_pool_members_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let model = record.get("model").and_then(Value::as_str).unwrap_or("");
    let members = record
        .get("members")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let left_out = string_list(&record, "leftOut");
    let mut mapped: Vec<Value> = Vec::new();
    let mut removing_flags: Vec<bool> = Vec::new();
    for member in &members {
        let account_id = field_str(member, "accountId").unwrap_or("");
        let limit = member
            .get("limit")
            .filter(|value| !value.is_null() && !matches!(value, Value::Bool(false)));
        let names_models = limit
            .and_then(|value| value.get("groups"))
            .and_then(Value::as_array)
            .is_some_and(|groups| {
                groups.iter().any(|group| {
                    group
                        .get("models")
                        .and_then(Value::as_array)
                        .is_some_and(|models| !models.is_empty())
                })
            });
        let windows = match limit {
            None => None,
            Some(value) if !model.is_empty() && names_models => {
                let groups = value
                    .get("groups")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                usage_group_for_model(groups, model)
            }
            Some(value) => Some(value),
        };
        let (windows_present, primary, secondary) = match windows {
            Some(window) => (
                true,
                window
                    .get("primary")
                    .filter(|value| !value.is_null())
                    .cloned()
                    .unwrap_or(Value::Null),
                window
                    .get("secondary")
                    .filter(|value| !value.is_null())
                    .cloned()
                    .unwrap_or(Value::Null),
            ),
            None => (false, Value::Null, Value::Null),
        };
        let mut entry = Map::new();
        entry.insert(
            "accountId".to_string(),
            Value::String(account_id.to_string()),
        );
        entry.insert(
            "windowsPresent".to_string(),
            Value::Bool(windows_present),
        );
        entry.insert("namesModels".to_string(), Value::Bool(names_models));
        entry.insert("primary".to_string(), primary);
        entry.insert("secondary".to_string(), secondary);
        mapped.push(Value::Object(entry));
        removing_flags.push(member.get("removing") == Some(&Value::Bool(true)));
    }
    let named = mapped.iter().any(|member| {
        member.get("namesModels") == Some(&Value::Bool(true))
            && member.get("windowsPresent") == Some(&Value::Bool(true))
    });
    let mut out: Vec<Value> = Vec::new();
    for (index, member) in mapped.iter().enumerate() {
        let account_id = member
            .get("accountId")
            .and_then(Value::as_str)
            .unwrap_or("");
        if left_out.iter().any(|known| known == account_id) {
            continue;
        }
        if removing_flags.get(index).copied().unwrap_or(false) {
            continue;
        }
        let names_models = member.get("namesModels") == Some(&Value::Bool(true));
        let windows_present =
            member.get("windowsPresent") == Some(&Value::Bool(true));
        if named && names_models && !windows_present {
            continue;
        }
        let mut entry = Map::new();
        entry.insert(
            "accountId".to_string(),
            Value::String(account_id.to_string()),
        );
        let reading = if windows_present {
            let mut pair = Map::new();
            pair.insert(
                "primary".to_string(),
                member.get("primary").cloned().unwrap_or(Value::Null),
            );
            pair.insert(
                "secondary".to_string(),
                member.get("secondary").cloned().unwrap_or(Value::Null),
            );
            Value::Object(pair)
        } else {
            Value::Null
        };
        entry.insert("reading".to_string(), reading);
        out.push(Value::Object(entry));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn pr_op_side_client_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("providerIsAcp") && flag("removingCustomRuntime") {
        "removeBusy"
    } else if !flag("cliPresent") || !flag("clientsHas") {
        "connectFirst"
    } else if flag("accountPresent") && !flag("accountsSupported") {
        "unsupported"
    } else if flag("hasFactory") {
        "factory"
    } else if flag("purposeMedia") && flag("driverHasMedia") {
        "media"
    } else if flag("driverHasProfile") {
        "profile"
    } else {
        "client"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_unchanged_wake_cli_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let saved = record.get("saved").filter(|value| !value.is_null());
    let choice = record.get("choice");
    let saved_found = saved.is_some();
    let saved_incomplete = saved
        .and_then(|value| value.get("cli"))
        .and_then(|cli| cli.get("incomplete"))
        == Some(&Value::Bool(true));
    let bundled_matches = saved.is_some_and(|value| {
        value.get("bundledExecutable")
            == choice.and_then(|item| item.get("bundledExecutable"))
    });
    let installed_matches = saved.is_some_and(|value| {
        value.get("installedChosen")
            == choice.and_then(|item| item.get("installedChosen"))
    });
    let prefer_matches = saved.is_some_and(|value| {
        value.get("preferInstalled")
            == choice.and_then(|item| item.get("preferInstalled"))
    });
    let cli_same = record.get("cliSame") == Some(&Value::Bool(true));
    let guards_pass = saved_found
        && !saved_incomplete
        && bundled_matches
        && installed_matches
        && prefer_matches
        && cli_same;
    let file_version = record.get("fileVersion").and_then(Value::as_str);
    let saved_version = saved
        .and_then(|value| value.get("fileVersion"))
        .and_then(Value::as_str);
    let use_saved = guards_pass
        && file_version.is_some()
        && file_version == saved_version
        && file_version != Some("missing")
        && file_version != Some("unreadable");
    let mut out = Map::new();
    out.insert("useSaved".to_string(), Value::Bool(use_saved));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn pr_op_connection_failure_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("");
    let raw = text("rawMessage");
    let readable = flag("sourceKeyMatch")
        || flag("isSignIn")
        || raw.starts_with("ChatGPT connection")
        || raw.starts_with("OpenBot");
    let message = if readable {
        text("redactedMessage").to_string()
    } else {
        text("fallbackMessage").to_string()
    };
    let kind = if flag("hasActiveClient") {
        "available"
    } else if flag("isCodexCli") || flag("cliFailed") {
        "failureStatus"
    } else {
        "signInRequired"
    };
    let cli_version = record.get("cliVersion").and_then(Value::as_str);
    let version_text = record.get("version").and_then(Value::as_str);
    let version = if kind == "available" {
        cli_version.or(version_text)
    } else if kind == "signInRequired" {
        version_text
    } else {
        None
    };
    let version_value = version
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null);
    let email = if kind == "available" {
        record.get("email").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let has_provider = flag("hasProvider");
    let mut out = Map::new();
    out.insert(
        "recordError".to_string(),
        Value::Bool(flag("isTimeout") || !readable),
    );
    out.insert("message".to_string(), Value::String(message.clone()));
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    out.insert("version".to_string(), version_value);
    out.insert("email".to_string(), email);
    out.insert(
        "phase".to_string(),
        Value::String(if has_provider { "ready" } else { "blocked" }.to_string()),
    );
    out.insert(
        "chat".to_string(),
        Value::String(if has_provider { "ready" } else { "unavailable" }.to_string()),
    );
    out.insert(
        "statusMessage".to_string(),
        if has_provider {
            Value::Null
        } else {
            Value::String(message)
        },
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "statusRows" => pr_op_status_rows(&request),
        "statusPatchPlan" => pr_op_status_patch_plan(&request),
        "pushedUsageApply" => pr_op_pushed_usage_apply(&request),
        "poolMembersPlan" => pr_op_pool_members_plan(&request),
        "sideClientPlan" => pr_op_side_client_plan(&request),
        "unchangedWakeCliPlan" => pr_op_unchanged_wake_cli_plan(&request),
        "connectionFailurePlan" => pr_op_connection_failure_plan(&request),
        "signInMessage" => pr_op_sign_in_message(&request),
        "mcpStartupReport" => pr_op_mcp_startup_report(&request),
        "configuredMcpServer" => pr_op_configured_mcp_server(&request),
        "unchangedWakeDecision" => pr_op_unchanged_wake_decision(&request),
        "releasedUsageDecision" => pr_op_released_usage_decision(&request),
        "ownProcessDecision" => pr_op_own_process_decision(&request),
        "setStatusPlan" => pr_op_set_status_plan(&request),
        "mcpStartupDecision" => pr_op_mcp_startup_decision(&request),
        "sideClientDispatch" => pr_op_side_client_dispatch(&request),
        "sideClientGuards" => pr_op_side_client_guards(&request),
        "pushedUsageMerge" => pr_op_pushed_usage_merge(&request),
        "fallbackDecision" => pr_op_fallback_decision(&request),
        "statusRow" => pr_op_status_row(&request),
        "poolMembers" => pr_op_pool_members(&request),
        "signInForMissingCodexWorkspace" => pr_op_sign_in_missing(&request),
        "accountChanged" => pr_op_account_changed(&request),
        "idleReleaseMs" => {
            if field_bool(&request, "hasIdleRelease") {
                number_result(request.get("afterMs").and_then(Value::as_f64).ok_or_else(invalid)?)
            } else if field_bool(&request, "isSlowWake") {
                number_result(request.get("slowMs").and_then(Value::as_f64).ok_or_else(invalid)?)
            } else {
                number_result(request.get("normalMs").and_then(Value::as_f64).ok_or_else(invalid)?)
            }
        }
        "releasedUsageKey" => {
            let provider = field_str(&request, "provider").ok_or_else(invalid)?;
            let model = field_str(&request, "model").ok_or_else(invalid)?;
            string_result(&format!("{provider}\u{0}{model}"))
        }
        "versionsJoin" => {
            let versions = request.get("versions").and_then(Value::as_array).ok_or_else(invalid)?;
            let parts: Vec<&str> = versions
                .iter()
                .map(|item| item.as_str().ok_or_else(invalid))
                .collect::<Result<Vec<_>, String>>()?;
            string_result(&parts.join("|"))
        }
        "missingEntryCode" => {
            let code = field_str(&request, "code");
            bool_result(matches!(code, Some("ENOENT") | Some("ENOTDIR")))
        }
        "fromAnotherDevice" => {
            let at_host = field_bool(&request, "atHost");
            let provider = field_str(&request, "provider").unwrap_or("");
            let is_win32 = field_bool(&request, "isWin32");
            bool_result(!(at_host && provider == "antigravity" && is_win32))
        }
        "sameMajorVersion" => {
            let copy_valid = field_bool(&request, "copyValid");
            let installed_valid = field_bool(&request, "installedValid");
            let copy_major = field_str(&request, "copyMajor").unwrap_or("");
            let installed_major = field_str(&request, "installedMajor").unwrap_or("");
            bool_result(copy_valid && installed_valid && copy_major == installed_major)
        }
        "userMustFixStart" => {
            let reason = field_str(&request, "reason");
            let known = request.get("knownReasons").and_then(Value::as_array).ok_or_else(invalid)?;
            bool_result(reason.is_some_and(|value| known.iter().any(|item| item.as_str() == Some(value))))
        }
        "usageLimitUsable" => {
            let limit_id_matches = field_bool(&request, "limitIdMatches");
            let has_window = field_bool(&request, "hasWindow");
            bool_result(limit_id_matches && has_window)
        }
        "readFailedLimit" => {
            let provider = field_str(&request, "provider").ok_or_else(invalid)?;
            let mut limit = Map::new();
            limit.insert("id".to_string(), Value::String(provider.to_string()));
            limit.insert("primary".to_string(), Value::Null);
            limit.insert("secondary".to_string(), Value::Null);
            limit.insert("readFailed".to_string(), Value::Bool(true));
            let mut result = Map::new();
            result.insert("limit".to_string(), Value::Object(limit));
            Ok(Value::Object(result))
        }
        "profileBusy" => {
            let size = request.get("size").and_then(Value::as_u64).ok_or_else(invalid)?;
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)?;
            bool_result(size >= limit)
        }
        "profileHasSpare" => {
            let size = request.get("size").and_then(Value::as_u64).ok_or_else(invalid)?;
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)?;
            bool_result(limit > 0 && size < limit - 1)
        }
        "providerInUse" => {
            let provider = field_str(&request, "provider").unwrap_or("");
            let providers = request
                .get("providers")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            bool_result(providers.iter().any(|item| item.as_str() == Some(provider)))
        }
        "stateChangeRows" => {
            let previous = request
                .get("previous")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let next = request.get("next").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut indices: Vec<Value> = Vec::new();
            for (index, row) in next.iter().enumerate() {
                let id = row.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
                let before = previous
                    .iter()
                    .find(|candidate| candidate.get("id").and_then(Value::as_str) == Some(id));
                let unchanged = before.is_some_and(|candidate| {
                    candidate.get("state").and_then(Value::as_str) == row.get("state").and_then(Value::as_str)
                        && candidate.get("connectionState").and_then(Value::as_str)
                            == row.get("connectionState").and_then(Value::as_str)
                });
                if !unchanged {
                    indices.push(Value::from(index as u64));
                }
            }
            let mut result = Map::new();
            result.insert("indices".to_string(), Value::Array(indices));
            Ok(Value::Object(result))
        }
        "usageReadRefused" => {
            let is_request_error = field_bool(&request, "isRequestError32000");
            let class = field_str(&request, "errorClass").unwrap_or("");
            bool_result(is_request_error || class == "auth" || class == "permission")
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_runtime_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_runtime_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
