use crate::logic::{self, helper_document, pure};
use crate::wire::{self, Failure, strings, text};
use serde_json::{Map, Value, json};
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};

const RECORD_TYPES: [&str; 5] = ["user", "assistant", "system", "progress", "attachment"];

fn private_directory(path: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

fn write_private(path: &Path, value: &Value) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        private_directory(directory)?;
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(value.to_string().as_bytes())
}

pub fn write_scratch(
    state_directory: &Path,
    folder: &str,
    name: &str,
    value: &Value,
) -> io::Result<PathBuf> {
    let path = state_directory
        .join(folder)
        .join(format!("{name}-{}.json", wire::random_uuid()));
    write_private(&path, value)?;
    Ok(path)
}

pub fn remove(path: &Path) {
    let _ = fs::remove_file(path);
}

pub fn read_settings(path: &Path) -> Value {
    let Ok(contents) = fs::read(path) else {
        return json!({});
    };
    match serde_json::from_str(&String::from_utf8_lossy(&contents)) {
        Ok(Value::Object(settings)) => Value::Object(settings),
        Ok(_) => json!({}),
        Err(_) => {
            wire::warn(
                "OpenBot reads no values from a Claude settings file: the file is not valid JSON.",
                json!({ "path": path.to_string_lossy() }),
            );
            json!({})
        }
    }
}

pub struct HomeSetup {
    pub hooks: Value,
    pub plugins: Vec<Value>,
}

pub fn read_home_setup(directory: &Path) -> Result<HomeSetup, Failure> {
    let settings = read_settings(&directory.join("settings.json"));
    let enabled = pure("homeEnabledPlugins", json!({ "settings": settings }))?;
    let installed = if strings(Some(&enabled)).is_empty() {
        json!({})
    } else {
        read_settings(&directory.join("plugins").join("installed_plugins.json"))
    };
    let plan = pure(
        "homeSetupPlan",
        json!({ "settings": settings, "enabled": enabled, "installed": installed }),
    )?;
    Ok(HomeSetup {
        hooks: plan["hooks"].clone(),
        plugins: strings(plan.get("paths"))
            .into_iter()
            .filter(|path| Path::new(path).exists())
            .map(|path| json!({ "type": "local", "path": path }))
            .collect(),
    })
}

pub fn sign_in_settings(directory: &Path, base_url: bool) -> Result<Value, Failure> {
    let parsed = read_settings(&directory.join("settings.json"));
    sign_in_part(&parsed, base_url)
}

pub fn sign_in_part(parsed: &Value, base_url: bool) -> Result<Value, Failure> {
    let settings = helper_document("signInSettings", json!({ "parsed": parsed }))?;
    let mut replaced = strings(Some(&logic::catalog_list("claudeAlternativeApi")));
    replaced.extend(["ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY"].map(str::to_string));
    helper_document(
        "withoutGateway",
        json!({ "settings": settings, "hasBaseUrl": base_url, "replaced": replaced }),
    )
}

pub fn clear_needs_auth_marks(directory: &Path, names: &[String]) {
    if names.is_empty() {
        return;
    }
    let path = directory.join("mcp-needs-auth-cache.json");
    let Some(marks) = fs::read_to_string(&path)
        .ok()
        .and_then(|contents| serde_json::from_str::<Value>(&contents).ok())
    else {
        return;
    };
    if let Ok(plan) = pure(
        "clearNeedsAuthMarks",
        json!({ "marks": marks, "names": names }),
    ) && wire::flag(&plan, "write")
        && !plan["kept"].is_null()
    {
        let _ = fs::write(&path, plan["kept"].to_string());
    }
}

fn drop_path(state_directory: &Path, thread_id: &str) -> PathBuf {
    state_directory
        .join("claude-turn-drops")
        .join(format!("{thread_id}.json"))
}

pub fn save_turn_drop(state_directory: &Path, thread_id: &str, drop: &Value) {
    if let Err(error) = write_private(&drop_path(state_directory, thread_id), drop) {
        wire::warn(
            "OpenBot could not save the drop of a refused Claude message.",
            json!({ "error": error.to_string() }),
        );
    }
}

pub fn read_turn_drop(state_directory: &Path, thread_id: &str) -> Option<Value> {
    let contents = fs::read_to_string(drop_path(state_directory, thread_id)).ok()?;
    let saved: Value = serde_json::from_str(&contents).ok()?;
    let mut drop = Map::new();
    for name in ["resumeSessionAt", "resumeDropsTurn"] {
        drop.insert(name.to_string(), json!(text(&saved, name)?));
    }
    Some(Value::Object(drop))
}

pub fn remove_turn_drop(state_directory: &Path, thread_id: &str) {
    remove(&drop_path(state_directory, thread_id));
}

pub fn transcript_parent(transcript: &Path, uuid: &str) -> Option<String> {
    let mut reader = BufReader::new(fs::File::open(transcript).ok()?);
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line).ok()? > 0 {
        if line.last() == Some(&b'\n') {
            let shown = String::from_utf8_lossy(&line);
            if shown.contains(uuid)
                && let Ok(entry) = serde_json::from_str::<Value>(shown.trim())
                && text(&entry, "uuid") == Some(uuid)
                && text(&entry, "type").is_some_and(|kind| RECORD_TYPES.contains(&kind))
            {
                return text(&entry, "parentUuid").map(str::to_string);
            }
        }
        line.clear();
    }
    None
}

pub fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk
            .iter()
            .fold(0_u32, |group, byte| (group << 8) | u32::from(*byte))
            << (8 * (3 - chunk.len()));
        for position in 0..4 {
            if position <= chunk.len() {
                let index = (group >> (18 - 6 * position)) & 63;
                encoded.push(char::from(LETTERS[index as usize]));
            } else {
                encoded.push('=');
            }
        }
    }
    encoded
}

pub fn read_images(params: &Value) -> Result<Vec<Value>, Failure> {
    let mut images = Vec::new();
    for item in params["input"].as_array().into_iter().flatten() {
        if text(item, "type") != Some("localImage") {
            continue;
        }
        let Some(path) = text(item, "path") else {
            continue;
        };
        let extension = Path::new(path)
            .extension()
            .map(|extension| extension.to_string_lossy().to_lowercase());
        let media_type = match extension.as_deref() {
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            Some("webp") => "image/webp",
            _ => {
                return Err(Failure::localized(
                    "failed",
                    "error.workflow.modelImageType",
                    json!({}),
                ));
            }
        };
        let bytes = fs::read(path).map_err(|error| {
            Failure::plain(if error.kind() == ErrorKind::NotFound {
                format!("ENOENT: no such file or directory, open '{path}'")
            } else {
                error.to_string()
            })
        })?;
        images.push(json!({
            "type": "image",
            "source": { "type": "base64", "media_type": media_type, "data": base64(&bytes) },
        }));
    }
    Ok(images)
}
