use ring::digest::{SHA256, digest};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;
use std::sync::OnceLock;

struct Description {
    name: String,
    prefix: String,
    fields: Vec<(String, String)>,
}

impl Description {
    fn parse(name: &str, text: &str, fragments: &Map<String, Value>) -> Option<Self> {
        let mut template = text.to_owned();
        for (key, part) in fragments {
            template = template.replace(&format!("@{{{key}}}"), part.as_str()?);
        }
        let mut pieces = template.split("@{");
        let prefix = pieces.next()?.to_owned();
        let mut fields = Vec::new();
        for piece in pieces {
            let (key, suffix) = piece.split_once('}')?;
            fields.push((key.to_owned(), suffix.to_owned()));
        }
        Some(Self {
            name: name.to_owned(),
            prefix,
            fields,
        })
    }

    fn render(&self, values: &HashMap<String, String>) -> Option<String> {
        let mut text = self.prefix.clone();
        for (key, suffix) in &self.fields {
            text.push_str(values.get(key)?);
            text.push_str(suffix);
        }
        Some(text)
    }
}

struct Catalog {
    checksum: String,
    groups: HashMap<String, Vec<Description>>,
    compact: CString,
}

fn compact_commands(commands: &Map<String, Value>) -> Option<CString> {
    let mut tools = Vec::with_capacity(commands.len());
    for (name, command) in commands {
        let required = command.get("required")?.as_object()?;
        let mut properties = required.clone();
        if let Some(extra) = command.get("optional") {
            for (key, schema) in extra.as_object()? {
                if properties.insert(key.clone(), schema.clone()).is_some() {
                    return None;
                }
            }
        }
        tools.push(json!({
            "type": "function",
            "name": name,
            "description": command.get("description")?.as_str()?,
            "inputSchema": {
                "type": "object",
                "properties": properties,
                "required": required.keys().collect::<Vec<_>>(),
            },
        }));
    }
    CString::new(serde_json::to_vec(&tools).ok()?).ok()
}

impl Catalog {
    fn load() -> Option<Self> {
        let source: Value = serde_json::from_str(include_str!("../../tools.json")).ok()?;
        let hash = digest(&SHA256, &serde_json::to_vec(&source).ok()?);
        let checksum = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let fragments = source.get("fragments")?.as_object()?;
        let mut groups = HashMap::new();
        let tools = source.get("groups")?.as_object()?;
        let fields = source.get("fields")?.as_object()?;
        for (group, entries) in tools.iter().chain(fields) {
            let mut descriptions = Vec::new();
            for (name, template) in entries.as_object()? {
                descriptions.push(Description::parse(name, template.as_str()?, fragments)?);
            }
            if groups.insert(group.clone(), descriptions).is_some() {
                return None;
            }
        }
        let compact = compact_commands(source.get("compact")?.as_object()?)?;
        Some(Self {
            checksum,
            groups,
            compact,
        })
    }

    fn assemble(&self, input: &[u8]) -> Option<CString> {
        let (checksum, group, values): (String, String, HashMap<String, String>) =
            serde_json::from_slice(input).ok()?;
        if checksum != self.checksum {
            return None;
        }
        if group == "compact" && values.is_empty() {
            return Some(self.compact.clone());
        }
        let mut result = Map::new();
        for tool in self.groups.get(&group)? {
            result.insert(tool.name.clone(), Value::String(tool.render(&values)?));
        }
        CString::new(serde_json::to_vec(&result).ok()?).ok()
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_tool_catalog_v1(input: *const c_char) -> *mut c_char {
    static CATALOG: OnceLock<Option<Catalog>> = OnceLock::new();
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let catalog = CATALOG.get_or_init(Catalog::load).as_ref()?;
        catalog.assemble(unsafe { CStr::from_ptr(input) }.to_bytes())
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}
