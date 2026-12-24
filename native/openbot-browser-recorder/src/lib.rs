use serde_json::{Map, Number, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn js_round(value: f64) -> Result<f64, String> {
    if !value.is_finite() {
        return Err("invalidRequest".to_string());
    }
    Ok((value + 0.5).floor())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "startScriptBuild" => {
            let stop_bytes = request
                .get("stopBytes")
                .and_then(Value::as_u64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max_ms = request
                .get("maxRecordingMs")
                .and_then(Value::as_u64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let source_id = request
                .get("sourceId")
                .and_then(Value::as_str)
                .unwrap_or("");
            let has_frame = request.get("hasFrameSize").and_then(Value::as_bool) == Some(true);
            let number_value = |key: &str| -> Value {
                match request.get(key).and_then(Value::as_f64) {
                    Some(v) if v.is_finite() && v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0 => {
                        if v >= 0.0 {
                            Value::Number((v as u64).into())
                        } else {
                            Value::Number((v as i64).into())
                        }
                    }
                    Some(v) => serde_json::Number::from_f64(v).map(Value::Number).unwrap_or(Value::Null),
                    None => Value::Null,
                }
            };
            let tab_video_json = if has_frame {
                let width = number_value("width");
                let height = number_value("height");
                let mut mandatory = Map::new();
                mandatory.insert("chromeMediaSource".to_string(), Value::String("tab".to_string()));
                mandatory.insert("chromeMediaSourceId".to_string(), Value::String(source_id.to_string()));
                mandatory.insert("minWidth".to_string(), width.clone());
                mandatory.insert("maxWidth".to_string(), width);
                mandatory.insert("minHeight".to_string(), height.clone());
                mandatory.insert("maxHeight".to_string(), height);
                let mut tab = Map::new();
                tab.insert("mandatory".to_string(), Value::Object(mandatory));
                Value::Object(tab).to_string()
            } else {
                "null".to_string()
            };
            let display_video_json = if has_frame {
                let width = number_value("width");
                let height = number_value("height");
                let mut display = Map::new();
                display.insert("width".to_string(), serde_json::json!({"ideal": width, "max": width}));
                display.insert("height".to_string(), serde_json::json!({"ideal": height, "max": height}));
                Value::Object(display).to_string()
            } else {
                "true".to_string()
            };
            let script = format!(r#"(async () => {{
    let stage = 'initialization';
    try {{
    const STOP_BYTES = {stop_bytes};
    const MAX_MS = {max_ms};
    const tabVideo = {tab_video_json};
    let stream;
    if (tabVideo) {{
      stage = 'getUserMedia';
      try {{
        stream = await navigator.mediaDevices.getUserMedia({{ audio: false, video: tabVideo }});
      }} catch {{}}
    }}
    if (!stream) {{
      stage = 'getDisplayMedia';
      stream = await navigator.mediaDevices.getDisplayMedia({{ video: {display_video_json}, audio: false }});
    }}
    const mimeType = MediaRecorder.isTypeSupported('video/webm;codecs=vp9')
      ? 'video/webm;codecs=vp9'
      : MediaRecorder.isTypeSupported('video/webm;codecs=vp8')
        ? 'video/webm;codecs=vp8'
        : 'video/webm';
    stage = 'MediaRecorder';
    const recorder = new MediaRecorder(stream, {{ mimeType, videoBitsPerSecond: 2500000 }});
    const state = {{
      bytes: 0, startedAt: performance.now(), reason: null, stopped: null, pending: Promise.resolve(), error: null,
      stop(reason) {{
        if (this.reason === null) this.reason = reason;
        if (recorder.state !== 'inactive') recorder.stop();
      }},
    }};
    state.stopped = new Promise(resolve => recorder.addEventListener('stop', async () => {{
      await state.pending;
      stream.getTracks().forEach(track => track.stop());
      const reason = state.error ? 'error' : (state.reason || 'requested');
      const result = {{ durationMs: Math.round(performance.now() - state.startedAt), reason, error: state.error }};
      document.title = 'openbot-recorder:stopped:' + reason;
      resolve(result);
    }}, {{ once: true }}));
    recorder.addEventListener('dataavailable', event => {{
      if (!event.data || event.data.size === 0) return;
      state.bytes += event.data.size;
      state.pending = state.pending.then(async () => {{
        const response = await fetch('/chunk', {{ method: 'POST', body: event.data }});
        if (!response.ok) throw new Error(await response.text() || 'Unable to save recording chunk.');
      }}).catch(error => {{
        state.error = String(error?.message || error);
        state.stop('error');
      }});
      if (state.bytes >= STOP_BYTES) state.stop('size-limit');
    }});
    globalThis.__openbotRecorder = state;
    stage = 'start'; recorder.start(1000);
    setTimeout(() => state.stop('duration-limit'), MAX_MS);
    return true;
    }} catch (error) {{
      return {{ __openbotRecorderError: true, name: String(error?.name || 'Error'), message: stage + ': ' + String(error?.message || error) }};
    }}
  }})()"#);
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(script));
            Ok(Value::Object(out))
        }
        "startScript" => {
            let stop_bytes = request
                .get("stopBytes")
                .and_then(Value::as_u64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max_ms = request
                .get("maxRecordingMs")
                .and_then(Value::as_u64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let tab_video_json = request
                .get("tabVideoJson")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let display_video_json = request
                .get("displayVideoJson")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let script = format!(
                r#"(async () => {{
    let stage = 'initialization';
    try {{
    const STOP_BYTES = {stop_bytes};
    const MAX_MS = {max_ms};
    const tabVideo = {tab_video_json};
    let stream;
    if (tabVideo) {{
      stage = 'getUserMedia';
      try {{
        stream = await navigator.mediaDevices.getUserMedia({{ audio: false, video: tabVideo }});
      }} catch {{}}
    }}
    if (!stream) {{
      stage = 'getDisplayMedia';
      stream = await navigator.mediaDevices.getDisplayMedia({{ video: {display_video_json}, audio: false }});
    }}
    const mimeType = MediaRecorder.isTypeSupported('video/webm;codecs=vp9')
      ? 'video/webm;codecs=vp9'
      : MediaRecorder.isTypeSupported('video/webm;codecs=vp8')
        ? 'video/webm;codecs=vp8'
        : 'video/webm';
    stage = 'MediaRecorder';
    const recorder = new MediaRecorder(stream, {{ mimeType, videoBitsPerSecond: 2500000 }});
    const state = {{
      bytes: 0, startedAt: performance.now(), reason: null, stopped: null, pending: Promise.resolve(), error: null,
      stop(reason) {{
        if (this.reason === null) this.reason = reason;
        if (recorder.state !== 'inactive') recorder.stop();
      }},
    }};
    state.stopped = new Promise(resolve => recorder.addEventListener('stop', async () => {{
      await state.pending;
      stream.getTracks().forEach(track => track.stop());
      const reason = state.error ? 'error' : (state.reason || 'requested');
      const result = {{ durationMs: Math.round(performance.now() - state.startedAt), reason, error: state.error }};
      document.title = 'openbot-recorder:stopped:' + reason;
      resolve(result);
    }}, {{ once: true }}));
    recorder.addEventListener('dataavailable', event => {{
      if (!event.data || event.data.size === 0) return;
      state.bytes += event.data.size;
      state.pending = state.pending.then(async () => {{
        const response = await fetch('/chunk', {{ method: 'POST', body: event.data }});
        if (!response.ok) throw new Error(await response.text() || 'Unable to save recording chunk.');
      }}).catch(error => {{
        state.error = String(error?.message || error);
        state.stop('error');
      }});
      if (state.bytes >= STOP_BYTES) state.stop('size-limit');
    }});
    globalThis.__openbotRecorder = state;
    stage = 'start'; recorder.start(1000);
    setTimeout(() => state.stop('duration-limit'), MAX_MS);
    return true;
    }} catch (error) {{
      return {{ __openbotRecorderError: true, name: String(error?.name || 'Error'), message: stage + ': ' + String(error?.message || error) }};
    }}
  }})()"#
            );
            let mut out = Map::new();
            out.insert("script".to_string(), Value::String(script));
            Ok(Value::Object(out))
        }
        "stopScript" => {
            let reason_json = request
                .get("reasonJson")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let script = format!(
                "(async () => {{\n    const state = globalThis.__openbotRecorder;\n    if (!state) throw new Error('Recorder is not initialized.');\n    state.stop({reason_json});\n    return state.stopped;\n  }})()"
            );
            let mut out = Map::new();
            out.insert("script".to_string(), Value::String(script));
            Ok(Value::Object(out))
        }
        "parseStoppedReason" => {
            let value = request.get("value").and_then(Value::as_str).unwrap_or("");
            let reason = if matches!(value, "duration-limit" | "size-limit" | "tab-closed" | "error") {
                value
            } else {
                "requested"
            };
            let mut result = Map::new();
            result.insert("reason".to_string(), Value::String(reason.to_string()));
            Ok(Value::Object(result))
        }
        "frameSize" => {
            let mode = field_str(&request, "mode").ok_or_else(|| "invalidRequest".to_string())?;
            let width = field_number(&request, "width").ok_or_else(|| "invalidRequest".to_string())?;
            let height = field_number(&request, "height").ok_or_else(|| "invalidRequest".to_string())?;
            let scale = field_number(&request, "deviceScaleFactor").ok_or_else(|| "invalidRequest".to_string())?;
            let value: Value = if mode != "custom" {
                Value::Null
            } else {
                let rounded_width = js_round(width * scale)?;
                let rounded_height = js_round(height * scale)?;
                let width_number =
                    Number::from_f64(rounded_width).ok_or_else(|| "invalidRequest".to_string())?;
                let height_number =
                    Number::from_f64(rounded_height).ok_or_else(|| "invalidRequest".to_string())?;
                let mut size = Map::new();
                size.insert("width".to_string(), Value::Number(width_number));
                size.insert("height".to_string(), Value::Number(height_number));
                Value::Object(size)
            };
            let mut result = Map::new();
            result.insert("value".to_string(), value);
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_recorder_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_recorder_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
