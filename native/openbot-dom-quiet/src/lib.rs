use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}



fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {

        "domQuiet" => {
            let watch_key = field_str(&request, "watchKey").ok_or_else(|| "invalidRequest".to_string())?;
            let mode_json = field_str(&request, "modeJson").ok_or_else(|| "invalidRequest".to_string())?;
            let max_scanned = field_number(&request, "maxScanned").ok_or_else(|| "invalidRequest".to_string())? as i64;
            let lifetime_ms = field_number(&request, "lifetimeMs").ok_or_else(|| "invalidRequest".to_string())? as i64;
            let quiet_ms = field_number(&request, "quietMs").ok_or_else(|| "invalidRequest".to_string())? as i64;
            let floor_ms = field_number(&request, "floorMs").ok_or_else(|| "invalidRequest".to_string())? as i64;
            let deadline_ms = field_number(&request, "deadlineMs").ok_or_else(|| "invalidRequest".to_string())? as i64;
            string_result(format!(
                "(() => {{\n  const key = Symbol.for({watch_key});\n  let watch = globalThis[key];\n  if (!watch) {{\n    const created = {{ last: performance.now(), observers: [], roots: new Set(), expiry: undefined }};\n    const discover = () => {{\n      const pending = [document];\n      let scanned = 0;\n      while (pending.length && scanned < {max_scanned}) {{\n        const root = pending.shift();\n        if (!root) continue;\n        if (!created.roots.has(root)) {{\n          const observer = new MutationObserver(changed);\n          observer.observe(root, {{ subtree: true, childList: true, attributes: true, characterData: true }});\n          created.roots.add(root);\n          created.observers.push(observer);\n          created.last = performance.now();\n        }}\n        const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);\n        let node;\n        while ((node = walker.nextNode()) && scanned < {max_scanned}) {{\n          scanned++;\n          if (node.shadowRoot) pending.push(node.shadowRoot);\n          if (node.localName === 'iframe' || node.localName === 'frame') {{\n            try {{ if (node.contentDocument) pending.push(node.contentDocument); }} catch {{}}\n          }}\n        }}\n      }}\n    }};\n    const changed = () => {{\n      created.last = performance.now();\n      discover();\n    }};\n    created.stop = () => {{\n      clearTimeout(created.expiry);\n      for (const observer of created.observers) observer.disconnect();\n      if (globalThis[key] === created) delete globalThis[key];\n    }};\n    discover();\n    globalThis[key] = created;\n    watch = created;\n  }}\n  clearTimeout(watch.expiry);\n  watch.expiry = setTimeout(watch.stop, {lifetime_ms});\n  if ({mode_json} === 'watch') return true;\n  if ({mode_json} === 'fresh') watch.last = performance.now();\n  const started = performance.now();\n  return new Promise(resolve => {{\n    let quietTimer;\n    let deadlineTimer;\n    const done = value => {{\n      clearTimeout(quietTimer);\n      clearTimeout(deadlineTimer);\n      watch.stop();\n      resolve(value);\n    }};\n    const check = () => {{\n      const now = performance.now();\n      const left = Math.max({quiet_ms} - (now - watch.last), {floor_ms} - (now - started));\n      if (left <= 0) done(true);\n      else quietTimer = setTimeout(check, Math.ceil(left));\n    }};\n    deadlineTimer = setTimeout(() => done(false), {deadline_ms});\n    check();\n  }});\n}})()",
                watch_key = watch_key,
                mode_json = mode_json,
                max_scanned = max_scanned,
                lifetime_ms = lifetime_ms,
                quiet_ms = quiet_ms,
                floor_ms = floor_ms,
                deadline_ms = deadline_ms,
            ))
        }

        "documentIds" => {
            let property_json = field_str(&request, "propertyJson").ok_or_else(|| "invalidRequest".to_string())?;
            let ids_json = field_str(&request, "idsJson").ok_or_else(|| "invalidRequest".to_string())?;
            let max_scanned = field_number(&request, "maxScanned").ok_or_else(|| "invalidRequest".to_string())? as i64;
            string_result(format!(
                "(() => {{\n    const key = {property_json};\n    const wanted = new Set({ids_json});\n    const pending = [document];\n    const seen = new Set();\n    const ids = [];\n    let scanned = 0;\n    while (pending.length && scanned < {max_scanned} && wanted.size > 0) {{\n      const root = pending.shift();\n      if (!root || seen.has(root)) continue;\n      seen.add(root);\n      const documentNode = root.nodeType === Node.DOCUMENT_NODE ? root : root.ownerDocument;\n      if (documentNode && typeof documentNode[key] === 'string' && wanted.has(documentNode[key])) {{\n        ids.push(documentNode[key]);\n        wanted.delete(documentNode[key]);\n      }}\n      const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);\n      let node;\n      while ((node = walker.nextNode()) && scanned < {max_scanned}) {{\n        scanned++;\n        if (node.shadowRoot) pending.push(node.shadowRoot);\n        if (node.localName === 'iframe' || node.localName === 'frame') {{\n          try {{ if (node.contentDocument) pending.push(node.contentDocument); }} catch {{}}\n        }}\n      }}\n    }}\n    return {{ ids, complete: wanted.size === 0 || scanned < {max_scanned} }};\n  }})()",
                property_json = property_json,
                ids_json = ids_json,
                max_scanned = max_scanned,
            ))
        }
        "documentIdFunction" => {
            let property_json = field_str(&request, "propertyJson").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(format!("function() {{\n    const documentNode = this.nodeType === Node.DOCUMENT_NODE ? this : this.ownerDocument;\n    if (!documentNode) return null;\n    const key = {property_json};\n    if (typeof documentNode[key] !== 'string') {{\n      const values = crypto.getRandomValues(new Uint32Array(4));\n      const value = Array.from(values, number => number.toString(16).padStart(8, '0')).join('');\n      Object.defineProperty(documentNode, key, {{ value }});\n    }}\n    return documentNode[key];\n  }}", property_json = property_json))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_dom_quiet_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_dom_quiet_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
