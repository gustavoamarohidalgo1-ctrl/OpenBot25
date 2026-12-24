use ring::digest::{SHA256, digest};
use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;
use std::sync::OnceLock;

struct Messages {
    checksum: String,
    catalog: Value,
}

impl Messages {
    fn load() -> Option<Self> {
        let catalog: Value = serde_json::from_str(include_str!("../messages.json")).ok()?;
        let hash = digest(&SHA256, &serde_json::to_vec(&catalog).ok()?);
        let checksum = hash
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Some(Self { checksum, catalog })
    }

    fn description(&self, platform: &str) -> Option<String> {
        let words = self.catalog["words"].get(platform)?;
        let profile = self.catalog["profiles"].get(platform)?;
        let mut lines = Vec::new();
        for line in self.catalog["description"].as_array()? {
            let value = match line.as_str()? {
                "@{intro}" => profile["intro"].as_str()?.to_owned(),
                "@{source}" => profile["source"].as_str()?.to_owned(),
                "@{format}" => profile["format"].as_str()?.to_owned(),
                text => text
                    .replace("@{name}", words["name"].as_str()?)
                    .replace("@{context}", profile["context"].as_str()?),
            };
            lines.push(value);
        }
        Some(lines.join("\n"))
    }

    fn memories(&self, platform: &str, limit: usize) -> Option<String> {
        let mut lines = Vec::new();
        for line in self.catalog["profiles"].get(platform)?["memories"].as_array()? {
            let units: Vec<_> = line.as_str()?.encode_utf16().take(limit).collect();
            lines.push(String::from_utf16(&units).ok()?);
        }
        serde_json::to_string(&lines).ok()
    }

    fn guidance(&self, platform: &str, direct: bool, quiet: &str) -> Option<String> {
        let workspace = self.catalog["words"].get(platform)?["workspace"].as_str()?;
        let guidance = &self.catalog["guidance"];
        let mut lines = guidance["always"].as_array()?.iter().collect::<Vec<_>>();
        if let Some(mention) = self.catalog["mentions"].get(platform) {
            lines.push(mention);
        }
        if !direct {
            lines.push(&guidance["group"]);
            if platform == "slack" {
                lines.push(&guidance["slackThread"]);
            }
        }
        if platform == "whatsapp" {
            lines.push(&guidance["whatsapp"]);
        }
        let output = lines
            .into_iter()
            .map(|line| {
                Some(
                    line.as_str()?
                        .replace("@{workspace}", workspace)
                        .replace("@{quiet}", quiet),
                )
            })
            .collect::<Option<Vec<_>>>()?;
        serde_json::to_string(&output).ok()
    }

    fn attachment(&self, extension: &str, image_limit: u64, file_limit: u64) -> Option<String> {
        let types = &self.catalog["filesByType"];
        let mut kind = "document";
        let mut mime = "application/octet-stream";
        for (category, group) in [
            ("image", "images"),
            ("video", "videos"),
            ("audio", "audios"),
            ("document", "documents"),
        ] {
            if let Some(value) = types[group].get(extension) {
                kind = category;
                mime = value.as_str()?;
                break;
            }
        }
        let limit = if kind == "image" {
            image_limit
        } else {
            file_limit
        };
        Some(json!({"kind":kind,"mimeType":mime,"limit":limit}).to_string())
    }

    fn request_layout(&self, method: &str) -> Option<String> {
        let route = self.catalog["requests"]
            .get(method)
            .or_else(|| self.catalog["translations"].get(method))?;
        let mut fields = serde_json::Map::new();
        let mut append = |names: &Value, kind: &str| -> Option<()> {
            for name in names.as_array()? {
                let key = name.as_str()?.to_owned();
                if fields.insert(key, Value::from(kind)).is_some() {
                    return None;
                }
            }
            Some(())
        };
        if let Some(base) = route.get("base") {
            append(self.catalog["requestFields"].get(base.as_str()?)?, "input")?;
        }
        if let Some(extra) = route.get("fields") {
            append(extra, "input")?;
        }
        if let Some(constants) = route.get("constants") {
            append(constants, "constant")?;
        }
        for (rule, kind) in [("nulls", "nullable"), ("copy", "copy")] {
            if let Some(names) = route.get(rule) {
                for name in names.as_array()? {
                    let field = fields.get_mut(name.as_str()?)?;
                    if field.as_str()? != "input" {
                        return None;
                    }
                    *field = Value::from(kind);
                }
            }
        }
        if let Some(rows) = route.get("rows") {
            for (name, source) in rows.as_object()? {
                let field = fields.get_mut(name)?;
                if field.as_str()? != "input" {
                    return None;
                }
                let columns = self.catalog["rowFields"].get(source.as_str()?)?;
                let mut keys = std::collections::HashSet::new();
                for column in columns.as_array()? {
                    if !keys.insert(column.as_str()?) {
                        return None;
                    }
                }
                if keys.is_empty() {
                    return None;
                }
                *field = columns.clone();
            }
        }
        let operation = match route.get("method") {
            Some(alias) => alias.as_str()?,
            None => method.rsplit('.').next()?,
        };
        let api = route["api"].as_str().unwrap_or_default();
        let phase = route["phase"].as_str().unwrap_or_default();
        let mut plan = json!({"api": api, "method": operation, "phase": phase, "fields": fields});
        if let Some(input) = route.get("input") {
            if !matches!(input.as_str()?, "record" | "deferred") {
                return None;
            }
            plan["input"] = input.clone();
        }
        Some(plan.to_string())
    }

    fn render(&self, input: &[u8]) -> Option<CString> {
        let (checksum, method, args): (String, String, Value) =
            serde_json::from_slice(input).ok()?;
        if checksum != self.checksum {
            return None;
        }
        let output = match method.as_str() {
            "requestLayout" => self.request_layout(args["method"].as_str()?)?,
            "description" => self.description(args["platform"].as_str()?)?,
            "memories" => self.memories(
                args["platform"].as_str()?,
                args["limit"].as_u64()?.try_into().ok()?,
            )?,
            "guidance" => self.guidance(
                args["platform"].as_str()?,
                args["direct"].as_bool()?,
                args["quiet"].as_str()?,
            )?,
            "attachment" => self.attachment(
                args["extension"].as_str()?,
                args["imageBytes"].as_u64()?,
                args["fileBytes"].as_u64()?,
            )?,
            _ => return None,
        };
        CString::new(output).ok()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_messaging_catalog_v1(input: *const c_char) -> *mut c_char {
    static MESSAGES: OnceLock<Option<Messages>> = OnceLock::new();
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let messages = MESSAGES.get_or_init(Messages::load).as_ref()?;
        messages.render(unsafe { CStr::from_ptr(input) }.to_bytes())
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}
