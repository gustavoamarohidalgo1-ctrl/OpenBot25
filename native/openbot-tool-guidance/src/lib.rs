use serde_json::{Value, json};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::OnceLock;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn rules() -> Result<&'static Value, String> {
    static CATALOG: OnceLock<Option<Value>> = OnceLock::new();
    CATALOG
        .get_or_init(|| serde_json::from_str(include_str!("../guidance.json")).ok())
        .as_ref()
        .ok_or_else(invalid)
}

fn strings(values: &Value) -> impl Iterator<Item = &str> {
    values
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

fn browser_guidance(
    browser: &Value,
    tool: &str,
    password_vault: bool,
    namespace: &str,
) -> Vec<String> {
    let lines = |key: &str| strings(&browser[key]).collect::<Vec<_>>().join("\n");
    let render = |text: &str| text.replace("{{namespace}}", namespace);
    let mut result = vec![lines("core")];
    if strings(&browser["signInTools"]).any(|entry| entry == tool) {
        let mut sign_in = lines("signIn");
        if password_vault {
            sign_in.push('\n');
            sign_in.push_str(browser["passwordVault"].as_str().unwrap_or_default());
        }
        result.push(render(&sign_in));
    }
    if strings(&browser["vaultTools"]).any(|entry| entry == tool) {
        result.push(render(&lines("vault")));
    }
    if tool == "fill_fields" {
        result.push(lines("fillFields"));
    }
    result
}

fn openbot_guidance(catalog: &Value, request: &Value, recipient: &str) -> Option<String> {
    if request.get("namespace")?.as_str()? != "openbot" {
        return None;
    }
    let tool = request.get("tool")?.as_str()?;
    let group = catalog["groups"]
        .as_array()?
        .iter()
        .find(|group| strings(&group["tools"]).any(|entry| entry == tool))?;
    let text = |key: &str| request[key].as_str().unwrap_or_default();
    Some(
        strings(&group["lines"])
            .map(|line| match line {
                "{{recipient}}" => recipient.to_owned(),
                "{{trigger}}" => text("triggerRule").to_owned(),
                _ if line.contains("{{levels}}") => {
                    let levels = request["sidebarLevels"].as_i64().unwrap_or_default();
                    line.replace("{{levels}}", &levels.to_string())
                }
                _ => line.replace("{{routine}}", text("routineRule")),
            })
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn run(request: Value) -> Result<Value, String> {
    if !serde_json::to_string(&request)
        .map_err(|_| invalid())?
        .is_ascii()
    {
        return Err(invalid());
    }
    let catalog = rules()?;
    let text = |key: &str| request[key].as_str().unwrap_or_default();
    let browser = |namespace: &str| {
        browser_guidance(
            &catalog["browser"],
            text("tool"),
            request["passwordVault"] == true,
            namespace,
        )
    };
    match text("op") {
        "browserGuidance" => Ok(json!({"value": browser(text("namespace"))})),
        "openbotGuidance" => Ok(
            json!({"value": openbot_guidance(catalog, &request, text("recipientRule")).unwrap_or_default()}),
        ),
        "toolGuidance" => {
            if [
                "namespace",
                "tool",
                "browserNamespace",
                "routineRule",
                "triggerRule",
            ]
            .iter()
            .any(|key| !request[*key].is_string())
                || !request["passwordVault"].is_boolean()
                || !request["sidebarLevels"].is_i64()
            {
                return Err(invalid());
            }
            let guidance = if text("namespace") == text("browserNamespace") {
                browser(text("namespace"))
            } else {
                let recipient = catalog["recipient"].as_str().ok_or_else(invalid)?;
                openbot_guidance(catalog, &request, recipient)
                    .into_iter()
                    .collect()
            };
            Ok(json!({"guidance":guidance}))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_tool_guidance_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_tool_guidance_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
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
