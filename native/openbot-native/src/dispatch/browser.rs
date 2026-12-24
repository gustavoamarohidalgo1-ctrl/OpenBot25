use crate::js_text::{take_utf16, utf16_len};
use ring::digest::{SHA256, digest};
use serde_json::{Value, value::RawValue};
use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;
use std::sync::OnceLock;

pub(crate) struct Script {
    prefix: String,
    segments: Vec<(usize, String)>,
    arguments: usize,
}

impl Script {
    pub(crate) fn parse(spec: &Value) -> Option<Self> {
        let lines: Vec<String> = serde_json::from_value(spec.get("lines")?.clone()).ok()?;
        let arguments = spec.get("arguments")?.as_object()?.len();
        let source = lines.join("\n");
        let mut pieces = source.split("@{");
        let prefix = pieces.next()?.to_owned();
        let mut segments = Vec::new();
        for piece in pieces {
            let (slot, text) = piece.split_once('}')?;
            let index = slot.parse::<usize>().ok()?;
            if index >= arguments {
                return None;
            }
            segments.push((index, text.to_owned()));
        }
        Some(Self {
            prefix,
            segments,
            arguments,
        })
    }

    pub(crate) fn render(&self, values: &[String]) -> Option<CString> {
        if self.arguments != values.len() {
            return None;
        }
        let mut result = self.prefix.clone();
        for (index, text) in &self.segments {
            result.push_str(values.get(*index)?);
            result.push_str(text);
        }
        CString::new(result).ok()
    }
}

struct Scripts {
    checksum: String,
    entries: HashMap<String, Script>,
}

fn scripts() -> Option<&'static Scripts> {
    static SCRIPTS: OnceLock<Option<Scripts>> = OnceLock::new();
    SCRIPTS
        .get_or_init(|| {
            let source: Value = serde_json::from_str(include_str!("../../browser.json")).ok()?;
            let hash = digest(&SHA256, &serde_json::to_vec(&source).ok()?);
            let checksum = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
            let mut entries = HashMap::new();
            for (name, spec) in source.as_object()? {
                entries.insert(name.clone(), Script::parse(spec)?);
            }
            Some(Scripts { checksum, entries })
        })
        .as_ref()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_browser_script_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let input = unsafe { CStr::from_ptr(input) }.to_bytes();
        let (checksum, name, values): (String, String, Vec<String>) =
            serde_json::from_slice(input).ok()?;
        let scripts = scripts()?;
        if scripts.checksum != checksum {
            return None;
        }
        scripts.entries.get(&name)?.render(&values)
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

fn frame_contexts(tree: &Value, limit: usize) -> Vec<String> {
    let mut frames = Vec::new();
    let mut pending = VecDeque::from([(tree, None)]);
    while let Some((current, parent)) = pending.pop_front() {
        if frames.len() == limit {
            break;
        }
        let frame = current.get("frame");
        let field = |key: &str| {
            frame
                .and_then(|value| value.get(key))
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        let origin = field("securityOrigin");
        let id = field("id");
        if !id.is_empty() && parent.is_some_and(|value| value != origin) {
            frames.push(id.to_owned());
        }
        if let Some(children) = current.get("childFrames").and_then(Value::as_array) {
            pending.extend(children.iter().map(|child| (child, Some(origin))));
        }
    }
    frames
}

fn collection_ids(descriptors: &[Value], limit: usize) -> Vec<&str> {
    let mut ids = descriptors
        .iter()
        .filter_map(|entry| {
            let name = entry.get("name")?.as_str()?;
            if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            let id = entry.get("value")?.get("objectId")?.as_str()?;
            let position = name.parse::<f64>().ok()?;
            (!id.is_empty()).then_some((position, id))
        })
        .collect::<Vec<_>>();
    ids.sort_by(|(left, _), (right, _)| left.total_cmp(right));
    ids.into_iter().take(limit).map(|(_, id)| id).collect()
}

fn reference_rows(source: &str, count: usize) -> Option<Vec<u8>> {
    let (references, lines): (Vec<String>, Vec<String>) = serde_json::from_str(source).ok()?;
    if references.len() != count || lines.len() != count {
        return None;
    }
    let rows = references
        .iter()
        .zip(&lines)
        .map(|(reference, line)| {
            let key = reference
                .split_once(':')
                .map_or(reference.as_str(), |(_, suffix)| suffix);
            let body = line.strip_prefix(reference.as_str())?.strip_prefix(' ')?;
            Some((key, reference, body))
        })
        .collect::<Option<Vec<_>>>()?;
    serde_json::to_vec(&rows).ok()
}

fn snapshot_plan(source: &str, limit: usize) -> Option<[usize; 4]> {
    let fields: HashMap<&str, &RawValue> = serde_json::from_str(source).ok()?;
    let mut bytes = source.len();
    let mut truncated = serde_json::from_str::<bool>(fields.get("truncated")?.get()).ok()?;
    let raw = fields.get("text")?.get();
    let text = serde_json::from_str::<String>(raw).ok()?;
    let mut units = text.encode_utf16().count();
    if bytes > limit && units > 0 {
        let prefix = take_utf16(&text, units.saturating_sub(bytes - limit));
        units = utf16_len(prefix);
        bytes = bytes - raw.len() + serde_json::to_string(prefix).ok()?.len();
        bytes -= usize::from(!truncated);
        truncated = true;
    }
    let mut plan = [units, 0, 0, 0];
    for (index, name) in ["elements", "diagnostics", "actions"].iter().enumerate() {
        let entries: Vec<&RawValue> = serde_json::from_str(fields.get(name)?.get()).ok()?;
        let mut kept = entries.len();
        while bytes > limit && kept > 0 {
            let entry = if index == 0 {
                bytes -= usize::from(!truncated);
                truncated = true;
                entries[kept - 1]
            } else {
                entries[entries.len() - kept]
            };
            bytes = bytes.checked_sub(entry.get().len() + usize::from(kept > 1))?;
            kept -= 1;
        }
        plan[index + 1] = if index == 0 {
            kept
        } else {
            entries.len() - kept
        };
    }
    (bytes <= limit).then_some(plan)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_browser_snapshot_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let input = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let (operation, payload) = input.split_once('\n')?;
        let (limit, source) = payload.split_once('\n')?;
        let limit = limit.parse::<usize>().ok()?;
        let result = match operation {
            "bound" => serde_json::to_vec(&snapshot_plan(source, limit)?),
            "contexts" => {
                serde_json::to_vec(&frame_contexts(&serde_json::from_str(source).ok()?, limit))
            }
            "collection" => {
                let entries = serde_json::from_str::<Vec<Value>>(source).ok()?;
                serde_json::to_vec(&collection_ids(&entries, limit))
            }
            "references" => return CString::new(reference_rows(source, limit)?).ok(),
            _ => return None,
        };
        CString::new(result.ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}
