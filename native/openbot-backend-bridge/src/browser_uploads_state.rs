use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct UploadRoot {
    path: String,
    bytes: u64,
    files: Vec<String>,
    sizes: Vec<u64>,
    key: Option<String>,
    holders: u64,
}

struct UploadReservation {
    bytes: u64,
    input_id: String,
    document_id: String,
    invalidated: bool,
    root: Option<String>,
    reused: Option<u64>,
}

struct BrowserUploadsState {
    next_root_id: u64,
    next_reservation_id: u64,
    roots: HashMap<u64, UploadRoot>,
    tab_roots: HashMap<String, HashMap<String, Vec<u64>>>,
    tab_reservations: HashMap<String, HashMap<u64, UploadReservation>>,
    reusable_by_key: HashMap<String, u64>,
}

impl BrowserUploadsState {
    fn new() -> Self {
        Self {
            next_root_id: 1,
            next_reservation_id: 1,
            roots: HashMap::new(),
            tab_roots: HashMap::new(),
            tab_reservations: HashMap::new(),
            reusable_by_key: HashMap::new(),
        }
    }

    fn count_bytes(&self, tabs: &HashSet<String>, extra_bytes: u64, extra_reused: Option<u64>) -> u64 {
        let mut seen_roots: HashSet<u64> = HashSet::new();
        let mut pending_bytes: u64 = 0;
        for tab_id in tabs {
            if let Some(inputs) = self.tab_roots.get(tab_id) {
                for root_ids in inputs.values() {
                    for root_id in root_ids {
                        seen_roots.insert(*root_id);
                    }
                }
            }
            if let Some(reservations) = self.tab_reservations.get(tab_id) {
                for res in reservations.values() {
                    if let Some(root_id) = res.reused {
                        seen_roots.insert(root_id);
                    } else {
                        pending_bytes = pending_bytes.saturating_add(res.bytes);
                    }
                }
            }
        }
        if let Some(root_id) = extra_reused {
            seen_roots.insert(root_id);
        } else {
            pending_bytes = pending_bytes.saturating_add(extra_bytes);
        }
        let mut total = pending_bytes;
        for root_id in seen_roots {
            if let Some(root) = self.roots.get(&root_id) {
                total = total.saturating_add(root.bytes);
            }
        }
        total
    }

    fn release_root(&mut self, root_id: u64) -> Option<String> {
        let remove = match self.roots.get_mut(&root_id) {
            Some(root) => {
                root.holders = root.holders.saturating_sub(1);
                root.holders == 0
            }
            None => return None,
        };
        if !remove {
            return None;
        }
        let root = self.roots.remove(&root_id)?;
        if let Some(key) = &root.key
            && self.reusable_by_key.get(key) == Some(&root_id)
        {
            self.reusable_by_key.remove(key);
        }
        Some(root.path)
    }

    fn remove_reservation(&mut self, tab_id: &str, id: u64) {
        let empty = match self.tab_reservations.get_mut(tab_id) {
            Some(map) => {
                map.remove(&id);
                map.is_empty()
            }
            None => false,
        };
        if empty {
            self.tab_reservations.remove(tab_id);
        }
    }

    fn discard_tab(&mut self, tab_id: &str, out: &mut Vec<String>) {
        if let Some(inputs) = self.tab_roots.remove(tab_id) {
            for root_ids in inputs.into_values() {
                for root_id in root_ids {
                    if let Some(path) = self.release_root(root_id) {
                        out.push(path);
                    }
                }
            }
        }
        if let Some(reservations) = self.tab_reservations.remove(tab_id) {
            for mut res in reservations.into_values() {
                res.invalidated = true;
                if let Some(path) = res.root {
                    out.push(path);
                }
            }
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, BrowserUploadsState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, BrowserUploadsState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn opt_str(input: &Map<String, Value>, key: &str) -> Option<String> {
    input.get(key).and_then(Value::as_str).map(str::to_string)
}

fn u64_field(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

fn opt_u64(input: &Map<String, Value>, key: &str) -> Option<u64> {
    input.get(key).and_then(Value::as_u64)
}

fn string_vec(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

fn u64_vec(input: &Map<String, Value>, key: &str) -> Result<Vec<u64>, String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .map(|item| item.as_u64().ok_or_else(invalid))
        .collect()
}

fn upload_key(input: &Map<String, Value>) -> Result<Value, String> {
    let settled_ms = input
        .get("settledMs")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let stats = input
        .get("stats")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if stats.is_empty() {
        return Ok(Value::Null);
    }
    let mut parts = Vec::with_capacity(stats.len());
    for entry in stats {
        let obj = entry.as_object().ok_or_else(invalid)?;
        if obj.get("inoZero").and_then(Value::as_bool) == Some(true) {
            return Ok(Value::Null);
        }
        let age_ms = obj.get("ageMs").and_then(Value::as_f64).unwrap_or(0.0);
        if age_ms < settled_ms {
            return Ok(Value::Null);
        }
        parts.push(json!([
            text_field(obj, "base")?,
            text_field(obj, "dev")?,
            text_field(obj, "ino")?,
            text_field(obj, "size")?,
            text_field(obj, "mtimeNs")?,
            text_field(obj, "ctimeNs")?
        ]));
    }
    let encoded = serde_json::to_string(&Value::Array(parts)).map_err(|_| invalid())?;
    Ok(Value::String(encoded))
}

fn reserve(state: &mut BrowserUploadsState, input: &Map<String, Value>) -> Result<Value, String> {
    let tab_id = text_field(input, "tabId")?.to_string();
    let bytes = u64_field(input, "bytes")?;
    let input_id = text_field(input, "inputId")?.to_string();
    let document_id = text_field(input, "documentId")?.to_string();
    let reused = opt_u64(input, "reusedRootId");
    let max_inputs = u64_field(input, "maxInputsPerTab")?;
    let max_tab_bytes = u64_field(input, "maxBytesPerTab")?;
    let max_total_bytes = u64_field(input, "maxBytesTotal")?;

    let existing_roots = state.tab_roots.get(&tab_id);
    let existing_res = state.tab_reservations.get(&tab_id);
    if existing_res.is_some_and(|map| map.values().any(|entry| entry.input_id == input_id)) {
        return Ok(json!({ "ok": false, "code": "sameInput" }));
    }
    let roots_size = existing_roots.map_or(0u64, |map| map.len() as u64);
    let reserved_new_inputs = existing_res.map_or(0u64, |map| {
        map.values()
            .filter(|entry| !existing_roots.is_some_and(|roots| roots.contains_key(&entry.input_id)))
            .count() as u64
    });
    let additional = if existing_roots.is_some_and(|roots| roots.contains_key(&input_id)) {
        0
    } else {
        1
    };
    if roots_size + reserved_new_inputs + additional > max_inputs {
        return Ok(json!({ "ok": false, "code": "tooManyInputs" }));
    }
    let mut tab_only = HashSet::new();
    tab_only.insert(tab_id.clone());
    if state.count_bytes(&tab_only, bytes, reused) > max_tab_bytes {
        return Ok(json!({ "ok": false, "code": "tooManyTabBytes" }));
    }
    let mut all_tabs: HashSet<String> = state
        .tab_roots
        .keys()
        .chain(state.tab_reservations.keys())
        .cloned()
        .collect();
    all_tabs.insert(tab_id.clone());
    if state.count_bytes(&all_tabs, bytes, reused) > max_total_bytes {
        return Ok(json!({ "ok": false, "code": "tooManyTotalBytes" }));
    }
    let id = state.next_reservation_id;
    state.next_reservation_id += 1;
    state.tab_reservations.entry(tab_id).or_default().insert(
        id,
        UploadReservation {
            bytes,
            input_id,
            document_id,
            invalidated: false,
            root: None,
            reused,
        },
    );
    Ok(json!({ "ok": true, "id": id }))
}

fn assign_upload(state: &mut BrowserUploadsState, input: &Map<String, Value>) -> Result<Value, String> {
    let tab_id = text_field(input, "tabId")?.to_string();
    let res_id = u64_field(input, "reservationId")?;
    let input_id = text_field(input, "inputId")?.to_string();
    let is_stopping = input.get("isStopping").and_then(Value::as_bool) == Some(true);
    let reused_root_id = opt_u64(input, "reusedRootId");
    let valid_res = state
        .tab_reservations
        .get(&tab_id)
        .and_then(|map| map.get(&res_id))
        .is_some_and(|res| !res.invalidated);
    if is_stopping || !valid_res {
        return Ok(json!({ "ok": false }));
    }
    let root_id = match reused_root_id {
        Some(existing_id) => {
            if !state.roots.contains_key(&existing_id) {
                return Ok(json!({ "ok": false }));
            }
            existing_id
        }
        None => {
            let Some(path) = opt_str(input, "path") else {
                return Ok(json!({ "ok": false }));
            };
            let bytes = u64_field(input, "bytes")?;
            let files = string_vec(input, "files")?;
            let sizes = u64_vec(input, "sizes")?;
            let key = opt_str(input, "key");
            let new_id = state.next_root_id;
            state.next_root_id += 1;
            state.roots.insert(
                new_id,
                UploadRoot {
                    path,
                    bytes,
                    files,
                    sizes,
                    key: key.clone(),
                    holders: 0,
                },
            );
            if let Some(cache_key) = key {
                state.reusable_by_key.entry(cache_key).or_insert(new_id);
            }
            new_id
        }
    };
    let list = state
        .tab_roots
        .entry(tab_id.clone())
        .or_default()
        .entry(input_id)
        .or_default();
    if !list.contains(&root_id) {
        list.push(root_id);
        if let Some(root) = state.roots.get_mut(&root_id) {
            root.holders += 1;
        }
    }
    state.remove_reservation(&tab_id, res_id);
    Ok(json!({ "ok": true, "rootId": root_id }))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = request.as_object().ok_or_else(invalid)?;
    let op = text_field(input, "op")?;
    match op {
        "browserUploadsState.create" => {
            let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
            instances()?.insert(instance, BrowserUploadsState::new());
            return value_result(json!({ "instance": instance }));
        }
        "browserUploadsState.drop" => {
            let instance = u64_field(input, "instance")?;
            instances()?.remove(&instance);
            return value_result(Value::Null);
        }
        "browserUploadsState.uploadKey" => {
            return value_result(upload_key(input)?);
        }
        _ => {}
    }
    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "browserUploadsState.reserve" => reserve(state, input)?,
        "browserUploadsState.setReservationRoot" => {
            let tab_id = text_field(input, "tabId")?;
            let id = u64_field(input, "id")?;
            let root = opt_str(input, "root");
            let invalidated = match state.tab_reservations.get_mut(tab_id).and_then(|map| map.get_mut(&id)) {
                Some(res) => {
                    res.root = root;
                    res.invalidated
                }
                None => true,
            };
            Value::Bool(invalidated)
        }
        "browserUploadsState.invalidateReservation" => {
            let tab_id = text_field(input, "tabId")?;
            let id = u64_field(input, "id")?;
            if let Some(res) = state.tab_reservations.get_mut(tab_id).and_then(|map| map.get_mut(&id)) {
                res.invalidated = true;
            }
            Value::Null
        }
        "browserUploadsState.isReservationValid" => {
            let tab_id = text_field(input, "tabId")?;
            let id = u64_field(input, "id")?;
            let valid = state
                .tab_reservations
                .get(tab_id)
                .and_then(|map| map.get(&id))
                .is_some_and(|res| !res.invalidated);
            Value::Bool(valid)
        }
        "browserUploadsState.releaseReservation" => {
            let tab_id = text_field(input, "tabId")?;
            let id = u64_field(input, "id")?;
            state.remove_reservation(tab_id, id);
            Value::Null
        }
        "browserUploadsState.holdReusable" => {
            let key = text_field(input, "key")?;
            match state.reusable_by_key.get(key).copied() {
                Some(root_id) => match state.roots.get_mut(&root_id) {
                    Some(root) => {
                        root.holders += 1;
                        json!({
                            "rootId": root_id,
                            "files": root.files,
                            "sizes": root.sizes
                        })
                    }
                    None => Value::Null,
                },
                None => Value::Null,
            }
        }
        "browserUploadsState.evictAndReleaseRoot" => {
            let key = text_field(input, "key")?;
            let root_id = u64_field(input, "rootId")?;
            if state.reusable_by_key.get(key) == Some(&root_id) {
                state.reusable_by_key.remove(key);
            }
            state
                .release_root(root_id)
                .map_or(Value::Null, Value::String)
        }
        "browserUploadsState.releaseRoot" => {
            let root_id = u64_field(input, "rootId")?;
            state
                .release_root(root_id)
                .map_or(Value::Null, Value::String)
        }
        "browserUploadsState.assignUpload" => assign_upload(state, input)?,
        "browserUploadsState.retainTabs" => {
            let active: HashSet<String> = string_vec(input, "activeTabIds")?.into_iter().collect();
            let all_tabs: Vec<String> = state
                .tab_roots
                .keys()
                .chain(state.tab_reservations.keys())
                .cloned()
                .collect::<HashSet<_>>()
                .into_iter()
                .collect();
            let mut remove_paths = Vec::new();
            for tab_id in all_tabs {
                if !active.contains(&tab_id) {
                    state.discard_tab(&tab_id, &mut remove_paths);
                }
            }
            Value::Array(remove_paths.into_iter().map(Value::String).collect())
        }
        "browserUploadsState.retainDocuments" => {
            let tab_id = text_field(input, "tabId")?;
            let active: HashSet<String> =
                string_vec(input, "activeDocumentIds")?.into_iter().collect();
            let mut remove_paths = Vec::new();
            let empty = if let Some(map) = state.tab_reservations.get_mut(tab_id) {
                let stale: Vec<u64> = map
                    .iter()
                    .filter(|(_, res)| !active.contains(&res.document_id))
                    .map(|(id, _)| *id)
                    .collect();
                for id in stale {
                    if let Some(mut res) = map.remove(&id) {
                        res.invalidated = true;
                        if let Some(root) = res.root {
                            remove_paths.push(root);
                        }
                    }
                }
                map.is_empty()
            } else {
                false
            };
            if empty {
                state.tab_reservations.remove(tab_id);
            }
            Value::Array(remove_paths.into_iter().map(Value::String).collect())
        }
        "browserUploadsState.dispose" => {
            let mut seen = HashSet::new();
            let mut remove_paths = Vec::new();
            for root in state.roots.values() {
                if seen.insert(root.path.clone()) {
                    remove_paths.push(root.path.clone());
                }
            }
            for map in state.tab_reservations.values_mut() {
                for res in map.values_mut() {
                    res.invalidated = true;
                    if let Some(path) = &res.root
                        && seen.insert(path.clone())
                    {
                        remove_paths.push(path.clone());
                    }
                }
            }
            state.tab_roots.clear();
            state.tab_reservations.clear();
            state.reusable_by_key.clear();
            state.roots.clear();
            Value::Array(remove_paths.into_iter().map(Value::String).collect())
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
