use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn run_time_re() -> &'static fancy_regex::Regex {
    static RE: std::sync::OnceLock<fancy_regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        fancy_regex::RegexBuilder::new("(?m)^Run time: (\\S+)$")
            .case_insensitive(false)
            .build()
            .expect("valid pattern")
    })
}

fn local_time_re() -> &'static fancy_regex::Regex {
    static RE: std::sync::OnceLock<fancy_regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        fancy_regex::RegexBuilder::new("(?m)^Local time of this run: ([A-Za-z]+), (\\d{4}-\\d{2}-\\d{2}) (\\d{2}:\\d{2}) in ")
            .case_insensitive(false)
            .build()
            .expect("valid pattern")
    })
}

fn schedule_record(output: &str) -> String {
    let Some(run_time) = run_time_re().captures(output).ok().flatten() else {
        return String::new();
    };
    let Some(run_time) = run_time.get(1) else {
        return String::new();
    };
    let run_time = run_time.as_str();
    match local_time_re().captures(output) {
        Ok(Some(local)) => {
            let weekday = local.get(1).map(|found| found.as_str()).unwrap_or("");
            let local_date = local.get(2).map(|found| found.as_str()).unwrap_or("");
            let local_time = local.get(3).map(|found| found.as_str()).unwrap_or("");
            serde_json::json!({
                "runTime": run_time,
                "weekday": weekday,
                "localDate": local_date,
                "localTime": local_time,
            })
            .to_string()
        }
        _ => serde_json::json!({ "runTime": run_time }).to_string(),
    }
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "scheduleRecord" => {
            let output = field_str(&request, "output").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(schedule_record(&output))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_schedule_record_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_schedule_record_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
