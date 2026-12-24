use crate::dispatch::browser::Script;
use ring::digest::{SHA256, digest};
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;
use std::sync::OnceLock;

struct Catalog {
    checksum: String,
    scripts: HashMap<String, Script>,
    lists: HashMap<String, Vec<String>>,
    acp: HashMap<String, Value>,
    states: HashMap<String, CString>,
    features: HashMap<String, HashMap<String, Vec<String>>>,
    failure_causes: HashMap<String, serde_json::Map<String, Value>>,
}

impl Catalog {
    fn load() -> Option<Self> {
        let source: Value = serde_json::from_str(include_str!("../providers.json")).ok()?;
        let bytes = serde_json::to_vec(&source).ok()?;
        let hash = digest(&SHA256, &bytes);
        let checksum = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let mut states = HashMap::new();
        for (name, fields) in source.get("states")?.as_object()? {
            let mut initial = serde_json::Map::new();
            for (key, kind) in fields.as_object()? {
                let rule = kind.as_object()?;
                if rule.len() != 1 {
                    return None;
                }
                let value = match rule.keys().next()?.as_str() {
                    "none" => Value::Null,
                    "zero" => Value::from(0),
                    "empty" => Value::from(""),
                    "enabled" => Value::Bool(true),
                    "disabled" => Value::Bool(false),
                    "list" => Value::Array(Vec::new()),
                    "set" | "map" => kind.clone(),
                    _ => return None,
                };
                initial.insert(key.clone(), value);
            }
            states.insert(
                name.clone(),
                CString::new(serde_json::to_vec(&initial).ok()?).ok()?,
            );
        }
        let mut scripts = HashMap::new();
        for (name, spec) in source.get("scripts")?.as_object()? {
            scripts.insert(name.clone(), Script::parse(spec)?);
        }
        let lists = serde_json::from_value(source.get("lists")?.clone()).ok()?;
        let acp = serde_json::from_value(source.get("acp")?.clone()).ok()?;
        let mut features = HashMap::new();
        for family in ["acpFeatures", "modelFeatures"] {
            let mut by_provider: HashMap<String, Vec<String>> = HashMap::new();
            for (flag, members) in source.get(family)?.as_object()? {
                for member in members.as_array()? {
                    let name = member.as_str()?;
                    if family == "acpFeatures" {
                        source.get("acpPresets")?.get(name)?;
                    }
                    by_provider
                        .entry(name.to_owned())
                        .or_default()
                        .push(flag.clone());
                }
            }
            features.insert(family.to_owned(), by_provider);
        }
        let mut failure_causes = HashMap::new();
        for (provider, causes) in source.get("failureCauses")?.as_object()? {
            let mut by_name = serde_json::Map::new();
            for (cause, names) in causes.as_object()? {
                for name in names.as_array()? {
                    by_name.insert(name.as_str()?.to_owned(), Value::String(cause.clone()));
                }
            }
            failure_causes.insert(provider.clone(), by_name);
        }
        Some(Self {
            checksum,
            scripts,
            lists,
            acp,
            states,
            features,
            failure_causes,
        })
    }

    fn acp_launch(&self, values: &[String]) -> Option<CString> {
        let [provider, role] = values else {
            return None;
        };
        let spec = self.acp.get(provider)?;
        let mut options = serde_json::Map::new();
        options.insert("argv".to_owned(), spec.get("argv")?.clone());
        match role.as_str() {
            "agent" => {}
            "profile" => {
                options.insert("profileGeneration".to_owned(), Value::Bool(true));
            }
            _ => return None,
        }
        if spec.get("encodeWholeModel") == Some(&Value::Bool(true)) {
            options.insert("encodesModelIds".to_owned(), Value::from("whole"));
        } else if spec.get("encodeAfterProvider") == Some(&Value::Bool(true)) {
            options.insert("encodesModelIds".to_owned(), Value::from("afterProvider"));
        }
        if spec.get("noModelsWhenSignedOut") == Some(&Value::Bool(true)) {
            options.insert("noModelsWhenSignedOut".to_owned(), Value::Bool(true));
        }
        CString::new(serde_json::to_vec(&options).ok()?).ok()
    }

    fn assemble(&self, input: &[u8]) -> Option<CString> {
        let (checksum, name, values): (String, String, Vec<String>) =
            serde_json::from_slice(input).ok()?;
        if self.checksum != checksum {
            return None;
        }
        if name == "initialState" {
            let [key] = values.as_slice() else {
                return None;
            };
            return self.states.get(key).cloned();
        }
        if name == "acpLaunch" {
            return self.acp_launch(&values);
        }
        if name == "failureCauses" {
            let [provider] = values.as_slice() else {
                return None;
            };
            return CString::new(serde_json::to_vec(self.failure_causes.get(provider)?).ok()?).ok();
        }
        if let Some(family) = self.features.get(&name) {
            let [provider] = values.as_slice() else {
                return None;
            };
            let flags = family.get(provider).map(Vec::as_slice).unwrap_or_default();
            return CString::new(serde_json::to_vec(&flags).ok()?).ok();
        }
        if name == "list" {
            let mut combined: Vec<&String> = Vec::new();
            for group in values {
                combined.extend(self.lists.get(&group)?);
            }
            return CString::new(serde_json::to_vec(&combined).ok()?).ok();
        }
        self.scripts.get(&name)?.render(&values)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_provider_catalog_v1(input: *const c_char) -> *mut c_char {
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

type Model = (String, String, Vec<String>);

fn effort(name: &str) -> &str {
    if name == "off" { "none" } else { name }
}

fn pi_models(input: &[u8]) -> Option<CString> {
    let (preferred, rows): (Option<String>, Vec<Model>) = serde_json::from_slice(input).ok()?;
    let preferred = preferred.as_deref().map(effort);
    let models = rows
        .iter()
        .map(|(id, name, levels)| {
            let levels: Vec<_> = levels.iter().map(|value| effort(value)).collect();
            let chosen = preferred
                .filter(|value| !value.is_empty() && levels.contains(value))
                .or_else(|| levels.first().copied());
            let mut row = serde_json::Map::new();
            row.insert("model".to_owned(), Value::from(id.as_str()));
            row.insert("displayName".to_owned(), Value::from(name.as_str()));
            if let Some(default) = chosen {
                row.insert("defaultReasoningEffort".to_owned(), Value::from(default));
            }
            let supported = levels
                .iter()
                .map(|level| serde_json::json!({"reasoningEffort": level}))
                .collect();
            row.insert(
                "supportedReasoningEfforts".to_owned(),
                Value::Array(supported),
            );
            row.insert(
                "reasoningEffortConfigurable".to_owned(),
                Value::from(!levels.is_empty()),
            );
            Value::Object(row)
        })
        .collect::<Vec<_>>();
    CString::new(serde_json::to_vec(&models).ok()?).ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_pi_models_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| pi_models(unsafe { CStr::from_ptr(input) }.to_bytes()))
        .ok()
        .flatten()
        .map_or(ptr::null_mut(), CString::into_raw)
}
