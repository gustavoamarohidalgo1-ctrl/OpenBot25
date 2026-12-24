use ring::digest::{SHA256, digest};
use serde_json::{Map, Value};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;
use std::sync::OnceLock;

struct Catalog {
    checksum: String,
    data: Value,
}

type Fields = Map<String, Value>;

fn render(template: &str, values: &Fields) -> Option<String> {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, after)) = rest.split_once("@{") {
        let (name, tail) = after.split_once('}')?;
        output.push_str(before);
        output.push_str(values.get(name)?.as_str()?);
        rest = tail;
    }
    output.push_str(rest);
    Some(output)
}

fn append_lines(lines: &[Value], values: &Fields, output: &mut Vec<String>) -> Option<()> {
    for line in lines {
        if let Some(text) = line.as_str() {
            if let Some(key) = text.strip_prefix("@{").and_then(|s| s.strip_suffix('}'))
                && let Some(items) = values.get(key).and_then(Value::as_array)
            {
                for item in items {
                    output.push(item.as_str()?.to_owned());
                }
            } else {
                output.push(render(text, values)?);
            }
        } else {
            let condition = values.get(line.get("when")?.as_str()?)?.as_bool()?;
            let selected = line.get(if condition { "yes" } else { "no" })?;
            append_lines(selected.as_array()?, values, output)?;
        }
    }
    Some(())
}

impl Catalog {
    fn load() -> Option<Self> {
        let data: Value = serde_json::from_str(include_str!("../agent.json")).ok()?;
        let hash = digest(&SHA256, &serde_json::to_vec(&data).ok()?);
        let checksum = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        Some(Self { checksum, data })
    }

    fn run(&self, input: &[u8]) -> Option<CString> {
        let (checksum, mode, name, fields): (String, String, String, Fields) =
            serde_json::from_slice(input).ok()?;
        if checksum != self.checksum {
            return None;
        }
        let mut output = Vec::new();
        match mode.as_str() {
            "toolHandling" => {
                let policies = self.data.get("toolHandling")?.as_object()?;
                for (policy, values) in policies {
                    if (policy == "correctable" && name.starts_with("channel_"))
                        || values
                            .as_array()?
                            .iter()
                            .any(|item| item.as_str() == Some(&name))
                    {
                        output.push(policy.clone());
                    }
                }
            }
            "generation" => {
                let settings = self.data.get("generation")?;
                if !matches!(name.as_str(), "text" | "media" | "webSearch") {
                    return None;
                }
                for key in settings.get("features")?.as_array()? {
                    let key = key.as_str()?;
                    if name != "media" || key != "image_generation" {
                        output.push(key.to_owned());
                    }
                }
                if name == "webSearch" {
                    for key in settings.get("searchSettings")?.as_array()? {
                        output.push(key.as_str()?.to_owned());
                    }
                } else {
                    output.extend(["web_search".to_owned(), "standalone_web_search".to_owned()]);
                }
            }
            "instructions" => {
                let instructions = self
                    .data
                    .get("generation")?
                    .get("instructions")?
                    .get(name)?;
                output.push(instructions.get("base")?.as_str()?.to_owned());
                output.push(instructions.get("developer")?.as_str()?.to_owned());
            }
            "tools" => {
                let group = self.data.get("tools")?.get(name)?.as_object()?;
                let values = self.data.get("fragments")?.as_object()?;
                for template in group.values() {
                    output.push(render(template.as_str()?, values)?);
                }
            }
            "refusal" if name == "session" => {
                let provider = fields.get("provider")?.as_str()?;
                let repeated = fields.get("imageLimitRepeated")?.as_bool()?;
                for (signal, code) in self.data.get("refusal")?.as_object()? {
                    if signal == "opencodeUnreadable" && provider != "opencode" {
                        continue;
                    }
                    if fields.get(signal)?.as_bool()? {
                        let code = if signal == "imageCount" && repeated {
                            "imageCountRepeated"
                        } else {
                            code.as_str()?
                        };
                        output.push(code.to_owned());
                        break;
                    }
                }
            }
            "select" => {
                let choices = self.data.get("selectors")?.get(name)?.as_object()?;
                let value = fields.get("value")?.as_str()?;
                for (label, candidates) in choices {
                    if candidates
                        .as_array()?
                        .iter()
                        .any(|item| item.as_str() == Some(value))
                    {
                        output.push(label.clone());
                        break;
                    }
                }
            }
            "prompt" | "response" => {
                let group = if mode == "prompt" {
                    "prompts"
                } else {
                    "responses"
                };
                let template = self.data.get(group)?.get(name)?;
                let schema = template.get("fields")?.as_object()?;
                if fields.len() != schema.len() {
                    return None;
                }
                for (key, kind) in schema {
                    let value = fields.get(key)?;
                    match kind.as_str()? {
                        "text" if value.is_string() => (),
                        "lines" if value.is_array() => (),
                        "flag" if value.is_boolean() => (),
                        _ => return None,
                    }
                }
                if mode == "prompt" {
                    append_lines(template.get("lines")?.as_array()?, &fields, &mut output)?;
                } else {
                    let mut response = Fields::new();
                    for (key, text) in template.get("values")?.as_object()? {
                        response
                            .insert(key.clone(), Value::String(render(text.as_str()?, &fields)?));
                    }
                    output.push(serde_json::to_string(&response).ok()?);
                }
            }
            _ => return None,
        }
        CString::new(serde_json::to_vec(&output).ok()?).ok()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_agent_catalog_v1(input: *const c_char) -> *mut c_char {
    static CATALOG: OnceLock<Option<Catalog>> = OnceLock::new();
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let catalog = CATALOG.get_or_init(Catalog::load).as_ref()?;
        catalog.run(unsafe { CStr::from_ptr(input) }.to_bytes())
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}
