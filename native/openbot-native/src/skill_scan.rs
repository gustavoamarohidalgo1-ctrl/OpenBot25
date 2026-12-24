use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::fs;
use std::os::raw::c_char;
use std::path::PathBuf;

const MAX_HOME_SKILLS: usize = 200;
const MAX_SKILL_FILE_BYTES: u64 = 256 * 1024;

fn join(root: &str, parts: &[&str]) -> PathBuf {
    let mut path = PathBuf::from(root);
    for part in parts {
        path.push(part);
    }
    path
}

fn sorted_skill_names(root: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

fn has_skill_file(root: &str, name: &str) -> bool {
    fs::metadata(join(root, &[name, "SKILL.md"])).is_ok_and(|metadata| metadata.is_file())
}

fn scan_names(root: &str) -> Vec<String> {
    sorted_skill_names(root)
        .into_iter()
        .filter(|name| has_skill_file(root, name))
        .collect()
}

fn scan_user_names(root: &str) -> Vec<String> {
    scan_names(root)
        .into_iter()
        .filter(|name| !name.contains(".openbot-"))
        .filter(|name| fs::metadata(join(root, &[name, ".openbot-managed.json"])).is_err())
        .collect()
}

fn scan_list(root: &str) -> Vec<Value> {
    let mut candidates = Vec::new();
    for name in scan_names(root).into_iter().take(MAX_HOME_SKILLS) {
        let directory = join(root, &[&name]);
        let file = join(root, &[&name, "SKILL.md"]);
        let Ok(metadata) = fs::metadata(&file) else {
            continue;
        };
        if metadata.len() > MAX_SKILL_FILE_BYTES {
            continue;
        }
        let Ok(bytes) = fs::read(&file) else {
            continue;
        };
        let mut entry = Map::new();
        entry.insert("slug".to_string(), Value::String(name));
        entry.insert(
            "directory".to_string(),
            Value::String(directory.to_string_lossy().into_owned()),
        );
        entry.insert("file".to_string(), Value::String(file.to_string_lossy().into_owned()));
        entry.insert(
            "text".to_string(),
            Value::String(String::from_utf8_lossy(&bytes).into_owned()),
        );
        candidates.push(Value::Object(entry));
    }
    candidates
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let root = record.get("root")?.as_str()?;
    let mode = record.get("mode")?.as_str()?;
    let mut result = Map::new();
    match mode {
        "names" => {
            result.insert(
                "names".to_string(),
                Value::Array(scan_names(root).into_iter().map(Value::String).collect()),
            );
        }
        "userNames" => {
            result.insert(
                "names".to_string(),
                Value::Array(scan_user_names(root).into_iter().map(Value::String).collect()),
            );
        }
        "list" => {
            result.insert("candidates".to_string(), Value::Array(scan_list(root)));
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_skill_scan_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn scans_utf8_skills_and_filters_managed_entries() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("openbot-skill-scan-test-{stamp}"));
        let root_str = root.to_string_lossy().into_owned();
        fs::create_dir_all(root.join("café-skill")).unwrap();
        fs::write(root.join("café-skill").join("SKILL.md"), "# Café\nHola ñ").unwrap();
        fs::create_dir_all(root.join("managed-one")).unwrap();
        fs::write(root.join("managed-one").join("SKILL.md"), "# Managed").unwrap();
        fs::write(root.join("managed-one").join(".openbot-managed.json"), "{}").unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();
        fs::write(root.join(".hidden").join("SKILL.md"), "# Hidden").unwrap();

        let names = dispatch(&serde_json::json!({ "root": root_str, "mode": "names" })).unwrap();
        assert_eq!(names["names"], serde_json::json!(["café-skill", "managed-one"]));

        let user_names = dispatch(&serde_json::json!({ "root": root_str, "mode": "userNames" })).unwrap();
        assert_eq!(user_names["names"], serde_json::json!(["café-skill"]));

        let listed = dispatch(&serde_json::json!({ "root": root_str, "mode": "list" })).unwrap();
        let candidates = listed["candidates"].as_array().unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0]["slug"], "café-skill");
        assert_eq!(candidates[0]["text"], "# Café\nHola ñ");

        let _ = fs::remove_dir_all(&root);
    }
}
