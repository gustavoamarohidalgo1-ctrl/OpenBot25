use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn contains_any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| text.contains(needle))
}

fn open_bot_branch(open_bot: Option<&str>, completed: bool) -> Option<&'static str> {
    let name = open_bot?;
    let active = if completed { "resultProgress" } else { "" };
    match name {
        "search_memories" | "list_memories" => {
            if completed {
                Some("none")
            } else {
                Some("memoriesSearching")
            }
        }
        "history_search" | "history_read" => {
            if completed {
                Some("none")
            } else {
                Some("chatsSearching")
            }
        }
        "remember" | "forget_memory" | "set_memory_inclusion" => {
            if completed {
                Some(active)
            } else {
                Some("memoriesUpdating")
            }
        }
        "dashboard" => {
            if completed {
                Some(active)
            } else {
                Some("dashboardUpdating")
            }
        }
        "set_backdrop" => {
            if completed {
                Some(active)
            } else {
                Some("backdropSetting")
            }
        }
        "read_local_skill" => {
            if completed {
                Some(active)
            } else {
                Some("skillReading")
            }
        }
        "send_feedback" => {
            if completed {
                Some(active)
            } else {
                Some("feedbackSending")
            }
        }
        "withdraw_feedback" => {
            if completed {
                Some(active)
            } else {
                Some("feedbackWithdrawing")
            }
        }
        _ => None,
    }
}

struct ProgressFields<'a> {
    is_tool: bool,
    completed: bool,
    status: Option<&'a str>,
    descriptor: &'a str,
    server_computer: bool,
    computer_name: &'a str,
    open_bot: Option<&'a str>,
    skill: Option<&'a str>,
    browser: Option<&'a str>,
    description: Option<&'a str>,
    label: Option<&'a str>,
    is_shell: bool,
}

fn progress_kind(fields: &ProgressFields) -> Value {
    let is_tool = fields.is_tool;
    let completed = fields.completed;
    let status = fields.status;
    let descriptor = fields.descriptor;
    let server_computer = fields.server_computer;
    let computer_name = fields.computer_name;
    let open_bot = fields.open_bot;
    let skill = fields.skill;
    let browser = fields.browser;
    let description = fields.description;
    let label = fields.label;
    let is_shell = fields.is_shell;
    let mut out = Map::new();
    let finish = |out: &mut Map<String, Value>, code: &str, skill_value: Option<&str>| {
        out.insert("code".to_string(), Value::String(code.to_string()));
        out.insert(
            "skill".to_string(),
            match skill_value {
                Some(text) => Value::String(text.to_string()),
                None => Value::Null,
            },
        );
        Value::Object(out.clone())
    };
    if !is_tool {
        return finish(&mut out, "none", None);
    }
    if completed && status == Some("failed") {
        return finish(&mut out, "failed", None);
    }
    if server_computer || descriptor.contains(computer_name) {
        let code = if completed {
            "computerDeciding"
        } else {
            "computerActing"
        };
        return finish(&mut out, code, None);
    }
    if let Some(code) = open_bot_branch(open_bot, completed) {
        return finish(&mut out, code, None);
    }
    if let Some(skill_name) = skill {
        if completed {
            return finish(&mut out, "resultProgress", None);
        }
        return finish(&mut out, "skillUsing", Some(skill_name));
    }
    if descriptor.contains("capture_screen") {
        let code = if completed {
            "screenCaptureReviewing"
        } else {
            "screenCaptureProgress"
        };
        return finish(&mut out, code, None);
    }
    if browser.is_some() {
        let code = if completed {
            "browserReviewing"
        } else {
            "browserProgress"
        };
        return finish(&mut out, code, None);
    }
    if let Some(text) = description
        && !text.is_empty()
    {
        return finish(&mut out, "description", None);
    }
    if let Some(text) = label
        && !text.is_empty()
    {
        return finish(&mut out, "label", None);
    }
    if contains_any(
        descriptor,
        &["search", "browser", "fetch", "navigate", "open_url", "web"],
    ) {
        let code = if completed {
            "sourcesReviewing"
        } else {
            "sourcesSearching"
        };
        return finish(&mut out, code, None);
    }
    if contains_any(
        descriptor,
        &["read", "find", "list", "get", "inspect", "snapshot"],
    ) {
        let code = if completed {
            "informationReviewing"
        } else {
            "informationGathering"
        };
        return finish(&mut out, code, None);
    }
    if contains_any(descriptor, &["test", "check", "lint", "build", "verify"]) {
        let code = if completed {
            "workReviewing"
        } else {
            "workChecking"
        };
        return finish(&mut out, code, None);
    }
    if contains_any(
        descriptor,
        &["write", "edit", "patch", "create", "update", "delete", "move", "filechange"],
    ) {
        let code = if completed {
            "changesReviewing"
        } else {
            "changesMaking"
        };
        return finish(&mut out, code, None);
    }
    if contains_any(descriptor, &["agent", "delegate", "message", "send"]) {
        let code = if completed {
            "agentResponseReviewing"
        } else {
            "agentCoordinating"
        };
        return finish(&mut out, code, None);
    }
    if !completed && is_shell {
        return finish(&mut out, "commandRunningUnnamed", None);
    }
    let code = if completed {
        "resultProgress"
    } else {
        "toolStepWorking"
    };
    finish(&mut out, code, None)
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "toolProgressKind" => {
            let text_field = |key: &str| request.get(key).and_then(Value::as_str);
            let flag = |key: &str| request.get(key).and_then(Value::as_bool).unwrap_or(false);
            let fields = ProgressFields {
                is_tool: flag("isToolItem"),
                completed: flag("completed"),
                status: text_field("status"),
                descriptor: text_field("descriptor").unwrap_or(""),
                server_computer: flag("serverComputerUse"),
                computer_name: text_field("computerUseName").unwrap_or(""),
                open_bot: text_field("openBot"),
                skill: text_field("skill"),
                browser: text_field("browser"),
                description: text_field("description"),
                label: text_field("label"),
                is_shell: flag("isShell"),
            };
            value_result(progress_kind(&fields))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_tool_progress_kind_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_tool_progress_kind_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
