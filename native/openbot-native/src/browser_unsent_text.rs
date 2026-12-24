use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

const HELD_TEXT_FUNCTION: &str = r#"`(element) => {
  const role = element.getAttribute("role") ?? "";
  if (role === "searchbox" || role === "combobox" || element.closest("[role=search], search")) return false;
  const text = element.isContentEditable
    ? element.textContent
    : element.localName === "textarea" || (element.localName === "input" && /^(?:text|email|url|tel|number)$/.test(element.type))
      ? element.value
      : "";
  return typeof text === "string" && text.replace(/[\s\u200b\ufeff]/g, "") !== "";
}`"#;

const WATCH_EDITS_SCRIPT: &str = r#"`(() => {
  if (globalThis.openbotUserEdits) return;
  const edited = new Set();
  globalThis.openbotUserEdits = edited;
  addEventListener("input", (event) => {
    if (event.isTrusted) edited.add(event.composedPath()[0]);
  }, true);
  addEventListener("keydown", (event) => {
    const target = event.composedPath()[0];
    if (event.isTrusted && event.key === "Enter" && target?.localName === "input") edited.delete(target);
  }, true);
  addEventListener("submit", (event) => {
    for (const element of edited) if (event.target.contains(element)) edited.delete(element);
  }, true);
})()`"#;

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "heldTextFunction" => string_result(HELD_TEXT_FUNCTION.trim_matches('`')),
        "watchEditsScript" => string_result(WATCH_EDITS_SCRIPT.trim_matches('`')),
        "editedTextScript" => {
            let held = request.get("heldText").and_then(Value::as_str).ok_or_else(invalid)?;
            string_result(&format!(
                "(() => {{\n  const heldText = {held};\n  const edited = globalThis.openbotUserEdits;\n  if (!edited) return false;\n  for (const element of edited) {{\n    if (!element.isConnected) {{\n      edited.delete(element);\n      continue;\n    }}\n    if (heldText(element)) return true;\n  }}\n  return false;\n}})()"
            ))
        }
        "frameTextScript" => {
            let held = request.get("heldText").and_then(Value::as_str).ok_or_else(invalid)?;
            string_result(&format!(
                "(() => {{\n  const heldText = {held};\n  for (const element of document.querySelectorAll(\"input, textarea\")) {{\n    if (element.value !== element.defaultValue && heldText(element)) return true;\n  }}\n  return document.body !== null && (document.designMode === \"on\" || document.body.isContentEditable) && heldText(document.body);\n}})()"
            ))
        }
        "anyHeld" => {
            let answers = request.get("answers").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Bool(answers.iter().any(|item| item.as_bool() == Some(true))),
            );
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_browser_unsent_text_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn runs_browser_unsent_text_ops() {
        let res = run(json!({ "op": "unknown_test_op" }));
        assert!(res.is_err());
    }
}
