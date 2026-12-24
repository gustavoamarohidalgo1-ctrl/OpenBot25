use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};






fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn bc_op_consent_script(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let selectors_json = text_of("selectorsJson");
    let reject_label_json = text_of("rejectLabelJson");
    let cookie_text_json = text_of("cookieTextJson");
    let consent_name_json = text_of("consentNameJson");
    let watch_ms = record.get("watchMs").and_then(Value::as_i64).unwrap_or(0).to_string();
    let parts: Vec<String> = vec![
        "(() => {\n".to_string(),
        "  if (globalThis.__openbotConsent) return;\n".to_string(),
        "  globalThis.__openbotConsent = true;\n".to_string(),
        "  const selectors = ".to_string(),
        selectors_json,
        ";\n".to_string(),
        "  const rejectLabel = new RegExp(".to_string(),
        reject_label_json,
        ", \"u\");\n".to_string(),
        "  const cookieText = new RegExp(".to_string(),
        cookie_text_json,
        ", \"iu\");\n".to_string(),
        "  const consentName = new RegExp(".to_string(),
        consent_name_json,
        ", \"iu\");\n".to_string(),
        "  const candidates = \"button, [role=button], input[type=button], input[type=submit], a\";\n".to_string(),
        "  let done = false;\n".to_string(),
        "  let timer = 0;\n".to_string(),
        "  const watched = new WeakSet();\n".to_string(),
        "\n".to_string(),
        "  const roots = () => {\n".to_string(),
        "    const found = [document];\n".to_string(),
        "    for (let index = 0; index < found.length && index < 50; index++) {\n".to_string(),
        "      for (const element of found[index].querySelectorAll(\"*\")) if (element.shadowRoot) found.push(element.shadowRoot);\n".to_string(),
        "    }\n".to_string(),
        "    return found;\n".to_string(),
        "  };\n".to_string(),
        "  const visible = (element) => {\n".to_string(),
        "    if (element.getClientRects().length === 0 || element.disabled) return false;\n".to_string(),
        "    const style = getComputedStyle(element);\n".to_string(),
        "    return style.visibility !== \"hidden\" && style.display !== \"none\";\n".to_string(),
        "  };\n".to_string(),
        "  const label = (element) =>\n".to_string(),
        "    (element.getAttribute(\"aria-label\") || element.innerText || element.value || \"\")\n".to_string(),
        "      .toLowerCase()\n".to_string(),
        "      .replace(/[^\\p{L}\\p{N}]+/gu, \" \")\n".to_string(),
        "      .trim();\n".to_string(),
        "  const safeLink = (element) => {\n".to_string(),
        "    if (element.tagName !== \"A\") return true;\n".to_string(),
        "    const href = element.getAttribute(\"href\");\n".to_string(),
        "    return !href || href.startsWith(\"#\") || href.startsWith(\"javascript:\");\n".to_string(),
        "  };\n".to_string(),
        "  const deepText = (node, depth) => {\n".to_string(),
        "    let content = node.nodeType === Node.ELEMENT_NODE ? node.innerText || \"\" : \"\";\n".to_string(),
        "    if (node.nodeType !== Node.ELEMENT_NODE)\n".to_string(),
        "      for (const child of node.children) if (child.tagName !== \"STYLE\" && child.tagName !== \"SCRIPT\") content += \" \" + (child.innerText || \"\");\n".to_string(),
        "    if (depth >= 5) return content;\n".to_string(),
        "    if (node.shadowRoot) content += \" \" + deepText(node.shadowRoot, depth + 1);\n".to_string(),
        "    for (const element of node.querySelectorAll(\"*\")) {\n".to_string(),
        "      if (content.length >= 5000) break;\n".to_string(),
        "      if (element.shadowRoot) content += \" \" + deepText(element.shadowRoot, depth + 1);\n".to_string(),
        "    }\n".to_string(),
        "    return content;\n".to_string(),
        "  };\n".to_string(),
        "  const inBanner = (element) => {\n".to_string(),
        "    let text = false;\n".to_string(),
        "    let container = false;\n".to_string(),
        "    let node = element;\n".to_string(),
        "    for (let depth = 0; node && node !== document.body && node !== document.documentElement && depth < 15; depth++) {\n".to_string(),
        "      if (node.nodeType === Node.ELEMENT_NODE) {\n".to_string(),
        "        const content = text ? \"\" : deepText(node, 0);\n".to_string(),
        "        if (!text && content.length < 5000 && cookieText.test(content)) text = true;\n".to_string(),
        "        const role = node.getAttribute(\"role\");\n".to_string(),
        "        const position = getComputedStyle(node).position;\n".to_string(),
        "        if (\n".to_string(),
        "          node.tagName === \"DIALOG\" ||\n".to_string(),
        "          role === \"dialog\" ||\n".to_string(),
        "          role === \"alertdialog\" ||\n".to_string(),
        "          node.getAttribute(\"aria-modal\") === \"true\" ||\n".to_string(),
        "          position === \"fixed\" ||\n".to_string(),
        "          position === \"sticky\" ||\n".to_string(),
        "          consentName.test(node.id) ||\n".to_string(),
        "          consentName.test(node.getAttribute(\"class\") || \"\")\n".to_string(),
        "        )\n".to_string(),
        "          container = true;\n".to_string(),
        "        if (text && container) return true;\n".to_string(),
        "      }\n".to_string(),
        "      node = node.parentElement || node.getRootNode().host;\n".to_string(),
        "    }\n".to_string(),
        "    return false;\n".to_string(),
        "  };\n".to_string(),
        "  const find = (all) => {\n".to_string(),
        "    for (const root of all) {\n".to_string(),
        "      for (const selector of selectors) {\n".to_string(),
        "        const element = root.querySelector(selector);\n".to_string(),
        "        if (element && visible(element)) return element;\n".to_string(),
        "      }\n".to_string(),
        "    }\n".to_string(),
        "    for (const root of all) {\n".to_string(),
        "      for (const element of root.querySelectorAll(candidates)) {\n".to_string(),
        "        const text = label(element);\n".to_string(),
        "        if (text.length > 0 && text.length <= 60 && rejectLabel.test(text) && safeLink(element) && visible(element) && inBanner(element))\n".to_string(),
        "          return element;\n".to_string(),
        "      }\n".to_string(),
        "    }\n".to_string(),
        "    return null;\n".to_string(),
        "  };\n".to_string(),
        "  const observer = new MutationObserver(() => {\n".to_string(),
        "    if (!done && !timer) timer = setTimeout(scan, 250);\n".to_string(),
        "  });\n".to_string(),
        "  const options = {\n".to_string(),
        "    childList: true,\n".to_string(),
        "    subtree: true,\n".to_string(),
        "    attributes: true,\n".to_string(),
        "    attributeFilter: [\"class\", \"style\", \"hidden\", \"aria-hidden\", \"open\"],\n".to_string(),
        "  };\n".to_string(),
        "  const watch = (all) => {\n".to_string(),
        "    for (const root of all) {\n".to_string(),
        "      if (watched.has(root)) continue;\n".to_string(),
        "      watched.add(root);\n".to_string(),
        "      observer.observe(root === document ? document.documentElement : root, options);\n".to_string(),
        "    }\n".to_string(),
        "  };\n".to_string(),
        "  const stop = () => {\n".to_string(),
        "    done = true;\n".to_string(),
        "    globalThis.__openbotConsent = \"stopped\";\n".to_string(),
        "    clearTimeout(timer);\n".to_string(),
        "    observer.disconnect();\n".to_string(),
        "  };\n".to_string(),
        "  globalThis.__openbotConsentStop = stop;\n".to_string(),
        "  function scan() {\n".to_string(),
        "    timer = 0;\n".to_string(),
        "    if (done) return;\n".to_string(),
        "    const all = roots();\n".to_string(),
        "    watch(all);\n".to_string(),
        "    const target = find(all);\n".to_string(),
        "    if (!target) return;\n".to_string(),
        "    stop();\n".to_string(),
        "    target.click();\n".to_string(),
        "  }\n".to_string(),
        "  setTimeout(stop, ".to_string(),
        watch_ms,
        ");\n".to_string(),
        "  scan();\n".to_string(),
        "})();".to_string(),
    ];
    value_result(Value::String(parts.concat()))
}

fn bc_op_refuse_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let url = record.get("url").and_then(Value::as_str).unwrap_or("");
    let execute = url.starts_with("https://") || url.starts_with("http://");
    value_result(Value::Bool(execute))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "refuseCookieDecision" => bc_op_refuse_decision(&request),
        "consentScript" => bc_op_consent_script(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_consent_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_consent_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
