use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn segments(path: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            other => out.push(other.to_string()),
        }
    }
    out
}

fn normalize_abs(path: &str) -> String {
    format!("/{}", segments(path).join("/"))
}

fn join_abs(root: &str, rest: &str) -> String {
    if rest.is_empty() {
        normalize_abs(root)
    } else {
        normalize_abs(&format!("{root}/{rest}"))
    }
}

fn relative_abs(root: &str, candidate: &str) -> String {
    let root_parts = segments(root);
    let candidate_parts = segments(candidate);
    let mut common = 0;
    while common < root_parts.len() && common < candidate_parts.len() && root_parts[common] == candidate_parts[common] {
        common += 1;
    }
    let mut parts: Vec<&str> = vec![".."; root_parts.len() - common];
    parts.extend(candidate_parts[common..].iter().map(String::as_str));
    parts.join("/")
}

fn is_within(root: &str, candidate: &str) -> bool {
    let relative = relative_abs(root, candidate);
    !relative.is_empty() && relative != ".." && !relative.starts_with("../")
}

fn trim_trailing_slashes(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        "/"
    } else {
        trimmed
    }
}

fn dirname_raw(path: &str) -> String {
    let trimmed = trim_trailing_slashes(path);
    match trimmed.rfind('/') {
        Some(0) => "/".to_string(),
        Some(index) => trimmed[..index].to_string(),
        None => ".".to_string(),
    }
}

fn basename_raw(path: &str) -> String {
    let trimmed = trim_trailing_slashes(path);
    match trimmed.rfind('/') {
        Some(index) => trimmed[index + 1..].to_string(),
        None => trimmed.to_string(),
    }
}

fn shared_path(shared_root: &str, written: &str) -> String {
    let normalized = written.replace('\\', "/");
    for prefix in ["~/OpenBot/Shared/", "OpenBot/Shared/", "Shared/"] {
        if let Some(rest) = normalized.strip_prefix(prefix) {
            return join_abs(shared_root, rest);
        }
    }
    if written.starts_with('/') {
        written.to_string()
    } else {
        join_abs(shared_root, &normalized)
    }
}

fn workspace_path(workspace_root: &str, agent_id: &str, legacy_id: &str, home_dir: &str, decoded: &str) -> String {
    let normalized = decoded.replace('\\', "/");
    let prefixes = [
        format!("~/OpenBot/Agents/{agent_id}/"),
        format!("OpenBot/Agents/{agent_id}/"),
        format!("~/OpenBot/Bots/{legacy_id}/"),
        format!("OpenBot/Bots/{legacy_id}/"),
    ];
    for prefix in &prefixes {
        if let Some(rest) = normalized.strip_prefix(prefix.as_str()) {
            return join_abs(workspace_root, rest);
        }
    }
    if let Some(rest) = normalized.strip_prefix("~/") {
        return join_abs(home_dir, rest);
    }
    if decoded.starts_with('/') {
        decoded.to_string()
    } else {
        join_abs(workspace_root, &normalized)
    }
}

fn counterpart_root(workspace_path: &str, agent_id: &str, legacy_id: &str) -> Option<String> {
    let parent = dirname_raw(workspace_path);
    let base = basename_raw(workspace_path);
    let parent_base = basename_raw(&parent);
    if base == agent_id && parent_base == "Agents" {
        return Some(join_abs(&dirname_raw(&parent), &format!("Bots/{legacy_id}")));
    }
    if base == legacy_id && parent_base == "Bots" {
        return Some(join_abs(&dirname_raw(&parent), &format!("Agents/{agent_id}")));
    }
    None
}

fn rebase_legacy(workspace_path: &str, agent_id: &str, legacy_id: &str, candidate: &str) -> Option<String> {
    let counterpart = counterpart_root(workspace_path, agent_id, legacy_id)?;
    if counterpart == workspace_path || !is_within(&counterpart, candidate) {
        return None;
    }
    Some(join_abs(workspace_path, &relative_abs(&counterpart, candidate)))
}

fn string_field<'a>(record: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    record.get(key).and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())
}

fn wp_op_counterpart_root(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let sep = record.get("sep").and_then(Value::as_str).unwrap_or("/");
    let join2 = |left: &str, right: &str| -> String {
        if left.is_empty() {
            return right.to_string();
        }
        if left.ends_with(sep) {
            format!("{}{}", left, right)
        } else {
            format!("{}{}{}", left, sep, right)
        }
    };
    let base = text_of("baseName");
    let parent_base = text_of("parentBase");
    let value = if base == text_of("agentId") && parent_base == "Agents" {
        Value::String(join2(&join2(&text_of("grandparent"), "Bots"), &text_of("legacyId")))
    } else if base == text_of("legacyId") && parent_base == "Bots" {
        Value::String(join2(&join2(&text_of("grandparent"), "Agents"), &text_of("agentId")))
    } else {
        Value::Null
    };
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let op = string_field(record, "op")?;
    let mut result = Map::new();
    match op {
        "counterpartRoot" => {
            let outcome = wp_op_counterpart_root(&request)?;
            if let Some(entry) = outcome.as_object() {
                for (key, value) in entry.iter() {
                    result.insert(key.clone(), value.clone());
                }
            }
        }
        "sharedPath" => {
            let shared_root = string_field(record, "sharedRoot")?;
            let written = string_field(record, "written")?;
            result.insert("path".to_string(), Value::String(shared_path(shared_root, written)));
        }
        "workspacePath" => {
            let decoded = string_field(record, "decoded")?;
            let path = workspace_path(
                string_field(record, "workspaceRoot")?,
                string_field(record, "agentId")?,
                string_field(record, "legacyId")?,
                string_field(record, "homeDir")?,
                decoded,
            );
            result.insert("path".to_string(), Value::String(path));
        }
        "rebaseLegacy" => {
            let path = rebase_legacy(
                string_field(record, "workspacePath")?,
                string_field(record, "agentId")?,
                string_field(record, "legacyId")?,
                string_field(record, "candidate")?,
            );
            result.insert("path".to_string(), path.map_or(Value::Null, Value::String));
        }
        "isWithin" => {
            let within = is_within(string_field(record, "root")?, string_field(record, "candidate")?);
            result.insert("within".to_string(), Value::Bool(within));
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workspace_paths_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workspace_paths_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
