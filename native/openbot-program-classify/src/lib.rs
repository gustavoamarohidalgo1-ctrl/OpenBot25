use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn is_process(program: &str) -> bool {
    matches!(
        program,
        "ps" | "top" | "htop" | "lsof" | "pgrep" | "vm_stat" | "iostat" | "uptime" | "pmset"
    )
}

fn is_search(program: &str) -> bool {
    matches!(program, "rg" | "grep" | "ag" | "ack" | "git-grep")
}

fn is_list(program: &str) -> bool {
    matches!(program, "ls" | "find" | "fd" | "tree" | "mdfind" | "locate")
}

fn is_read(program: &str) -> bool {
    matches!(
        program,
        "cat" | "head" | "tail" | "less" | "more" | "bat" | "sed" | "awk" | "jq" | "wc" | "file"
            | "stat"
    )
}

fn classify(program: &str, args: &[String]) -> Value {
    let mut out = Map::new();
    let first_path = args.iter().find(|arg| !arg.starts_with('-'));
    let (kind, chosen): (&str, Option<String>) = if program == "du" {
        ("folderSizes", None)
    } else if program == "df" {
        ("diskSpace", None)
    } else if is_process(program) {
        ("processes", None)
    } else if is_search(program) {
        ("searching", None)
    } else if is_list(program) {
        match first_path {
            Some(path) if program != "find" => ("listing", Some(path.clone())),
            _ => ("looking", None),
        }
    } else if is_read(program) {
        let found = args
            .iter()
            .rev()
            .find(|arg| !arg.starts_with('-') && arg.chars().any(|character| character == '.' || character == '/'));
        match found {
            Some(path) => ("readingFile", Some(path.clone())),
            None => ("reading", None),
        }
    } else if program == "git" {
        match first_path {
            Some(sub)
                if matches!(
                    sub.as_str(),
                    "status" | "log" | "diff" | "show" | "blame" | "branch"
                ) =>
            {
                ("gitChecking", Some(sub.clone()))
            }
            _ => ("other", None),
        }
    } else if program == "curl" || program == "wget" {
        ("fetch", None)
    } else {
        ("other", None)
    };
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    out.insert(
        "chosen".to_string(),
        match chosen {
            Some(text) => Value::String(text),
            None => Value::Null,
        },
    );
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "programClassify" => {
            let program = request
                .get("program")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let args_value = request
                .get("args")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut args: Vec<String> = Vec::new();
            for item in args_value {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                args.push(text.to_string());
            }
            value_result(classify(program, &args))
        }
        "isProcessProgram" => {
            let program = request
                .get("program")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_process(program))
        }
        "isSearchProgram" => {
            let program = request
                .get("program")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_search(program))
        }
        "isListProgram" => {
            let program = request
                .get("program")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_list(program))
        }
        "isReadProgram" => {
            let program = request
                .get("program")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_read(program))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_program_classify_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_program_classify_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
