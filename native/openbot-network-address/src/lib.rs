use serde_json::{Map, Value};
use std::ffi::CStr;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn is_public_ipv4(octets: [u8; 4]) -> bool {
    let a = octets[0];
    let b = octets[1];
    if a == 0 || a == 10 || a == 127 {
        return false;
    }
    if a == 100 && (64..=127).contains(&b) {
        return false;
    }
    if a == 169 && b == 254 {
        return false;
    }
    if a == 172 && (16..=31).contains(&b) {
        return false;
    }
    if a == 192 && b == 168 {
        return false;
    }
    a < 224
}

fn embedded_ipv4(high: u16) -> bool {
    is_public_ipv4([(high >> 8) as u8, (high & 0xff) as u8, 0, 0])
}

fn is_public_ipv6(segments: [u16; 8]) -> bool {
    if segments[..7].iter().all(|group| *group == 0) && segments[7] <= 1 {
        return false;
    }
    if segments[..5].iter().all(|group| *group == 0) && segments[5] == 0xffff {
        return embedded_ipv4(segments[6]);
    }
    if segments[..4].iter().all(|group| *group == 0) {
        return false;
    }
    if segments[0] == 0x64 && segments[1] == 0xff9b {
        if segments[2] == 1 {
            return false;
        }
        if !segments[2..6].iter().all(|group| *group == 0) {
            return false;
        }
        return embedded_ipv4(segments[6]);
    }
    if segments[0] == 0x2002 {
        return embedded_ipv4(segments[1]);
    }
    if segments[0] & 0xfe00 == 0xfc00 {
        return false;
    }
    if segments[0] & 0xffc0 == 0xfe80 {
        return false;
    }
    segments[0] & 0xff00 != 0xff00
}

fn is_public_address(address: &str) -> Result<bool, String> {
    if let Ok(ipv4) = address.parse::<Ipv4Addr>() {
        return Ok(is_public_ipv4(ipv4.octets()));
    }
    if let Ok(ipv6) = address.parse::<Ipv6Addr>() {
        return Ok(is_public_ipv6(ipv6.segments()));
    }
    Err("invalidRequest".to_string())
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn na_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn na_parse_int16(text: &str) -> Option<f64> {
    let trimmed = text.trim_start();
    let (sign, rest) = if let Some(stripped) = trimmed.strip_prefix('-') {
        (-1.0, stripped)
    } else if let Some(stripped) = trimmed.strip_prefix('+') {
        (1.0, stripped)
    } else {
        (1.0, trimmed)
    };
    let rest = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")).unwrap_or(rest);
    let mut value = 0.0f64;
    let mut any = false;
    for character in rest.chars() {
        let Some(digit) = character.to_digit(16) else {
            break;
        };
        value = value * 16.0 + digit as f64;
        any = true;
    }
    if any {
        Some(sign * value)
    } else {
        None
    }
}

fn na_ipv6_groups(address: &str) -> Option<Vec<f64>> {
    let mut text = address.split('%').next().unwrap_or("").to_string();
    let bytes = text.as_bytes();
    let mut tail: Option<(usize, [f64; 4])> = None;
    for start in 0..text.len() {
        if !bytes.get(start).map_or(false, |byte| byte.is_ascii_digit()) {
            continue;
        }
        let suffix = &text[start..];
        let parts: Vec<&str> = suffix.split('.').collect();
        if parts.len() == 4
            && parts.iter().all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        {
            let mut values = [0.0f64; 4];
            for (index, part) in parts.iter().enumerate() {
                let mut parsed = 0.0f64;
                for character in part.chars() {
                    parsed = parsed * 10.0 + character.to_digit(10)? as f64;
                }
                values[index] = parsed;
            }
            tail = Some((start, values));
            break;
        }
    }
    if let Some((start, [a, b, c, d])) = tail {
        let to_int32 = |value: f64| -> i32 { value.trunc() as i64 as i32 };
        let hi = (to_int32(a) << 8) | to_int32(b);
        let lo = (to_int32(c) << 8) | to_int32(d);
        text = format!("{}{:x}:{:x}", &text[..start], hi, lo);
    }
    let mut split = text.splitn(2, "::");
    let head = split.next().unwrap_or("");
    let rest = split.next();
    let left: Vec<&str> = if head.is_empty() { Vec::new() } else { head.split(':').collect() };
    let right: Vec<&str> = match rest {
        Some(value) if !value.is_empty() => value.split(':').collect(),
        _ => Vec::new(),
    };
    let missing = 8i64 - left.len() as i64 - right.len() as i64;
    if rest.is_none() {
        if missing != 0 {
            return None;
        }
    } else if missing < 1 {
        return None;
    }
    let mut groups: Vec<String> = Vec::new();
    groups.extend(left.iter().map(|text| text.to_string()));
    if rest.is_some() {
        for _ in 0..missing {
            groups.push("0".to_string());
        }
    }
    groups.extend(right.iter().map(|text| text.to_string()));
    let mut numbers: Vec<f64> = Vec::new();
    for group in &groups {
        numbers.push(na_parse_int16(group)?);
    }
    Some(numbers)
}

fn na_op_ipv6_groups(request: &Value) -> Result<Value, String> {
    let address = request.get("address").and_then(Value::as_str).unwrap_or("");
    match na_ipv6_groups(address) {
        Some(groups) => {
            let values: Vec<Value> = groups.into_iter().map(Value::from).collect();
            na_value_result(Value::Array(values))
        }
        None => na_value_result(Value::Null),
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "ipv6Groups" => na_op_ipv6_groups(&request),
        "isPublicIpv6" => {
            let address = field_str(&request, "address").ok_or_else(|| "invalidRequest".to_string())?;
            let trimmed = address.split('%').next().unwrap_or("");
            match trimmed.parse::<std::net::Ipv6Addr>() {
                Ok(parsed) => bool_result(is_public_ipv6(parsed.segments())),
                Err(_) => bool_result(false),
            }
        }
        "isPublicAddress" => {
            let address = field_str(&request, "address").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_public_address(address)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_network_address_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_network_address_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
