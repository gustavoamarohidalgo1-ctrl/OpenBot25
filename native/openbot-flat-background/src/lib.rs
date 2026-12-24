use serde_json::{Map, Value};
use std::collections::VecDeque;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const CLEAR_DISTANCE: f64 = 48.0;
const SOLID_DISTANCE: f64 = 120.0;
const FLAT_EDGE_SHARE: f64 = 0.85;
const SPILL_REACH: i64 = 2;







fn distance(pixels: &[u8], offset: usize, key: &[f64; 3]) -> f64 {
    let a = f64::from(pixels.get(offset).copied().unwrap_or(0)) - key[0];
    let b = f64::from(pixels.get(offset + 1).copied().unwrap_or(0)) - key[1];
    let c = f64::from(pixels.get(offset + 2).copied().unwrap_or(0)) - key[2];
    (a * a + b * b + c * c).sqrt()
}

fn median(values: &mut [u8]) -> u8 {
    values.sort_unstable();
    values.get(values.len() / 2).copied().unwrap_or(0)
}

fn clear_flat_background(pixels: &mut [u8], width: i64, height: i64) -> bool {
    if width < 3 || height < 3 {
        return false;
    }
    let (Ok(width), Ok(height)) = (usize::try_from(width), usize::try_from(height)) else {
        return false;
    };
    let Some(count) = width.checked_mul(height) else {
        return false;
    };
    let Some(needed) = count.checked_mul(4) else {
        return false;
    };
    if pixels.len() < needed {
        return false;
    }
    let mut index = 3;
    while index < needed {
        if pixels[index] < 250 {
            return false;
        }
        index += 4;
    }
    let mut edge: Vec<usize> = Vec::new();
    for x in 0..width {
        edge.push(x);
        edge.push((height - 1) * width + x);
    }
    for y in 1..height - 1 {
        edge.push(y * width);
        edge.push(y * width + width - 1);
    }
    let channel = |offset: usize| -> u8 {
        let mut values: Vec<u8> = edge.iter().map(|pixel| pixels.get(pixel * 4 + offset).copied().unwrap_or(0)).collect();
        median(&mut values)
    };
    let key = [f64::from(channel(0)), f64::from(channel(1)), f64::from(channel(2))];
    let flat = edge.iter().filter(|pixel| distance(pixels, **pixel * 4, &key) < CLEAR_DISTANCE).count();
    if (flat as f64) < (edge.len() as f64) * FLAT_EDGE_SHARE {
        return false;
    }
    let mut reached = vec![0u8; count];
    let mut queue: VecDeque<usize> = VecDeque::new();
    let seed = |pixel: usize, pixels: &[u8], reached: &mut [u8], queue: &mut VecDeque<usize>| {
        if reached[pixel] != 0 || distance(pixels, pixel * 4, &key) >= SOLID_DISTANCE {
            return;
        }
        reached[pixel] = 1;
        queue.push_back(pixel);
    };
    for pixel in &edge {
        seed(*pixel, pixels, &mut reached, &mut queue);
    }
    for pixel in 0..count {
        if distance(pixels, pixel * 4, &key) < CLEAR_DISTANCE {
            seed(pixel, pixels, &mut reached, &mut queue);
        }
    }
    while let Some(pixel) = queue.pop_front() {
        let x = pixel % width;
        if x > 0 {
            seed(pixel - 1, pixels, &mut reached, &mut queue);
        }
        if x < width - 1 {
            seed(pixel + 1, pixels, &mut reached, &mut queue);
        }
        if pixel >= width {
            seed(pixel - width, pixels, &mut reached, &mut queue);
        }
        if pixel < count - width {
            seed(pixel + width, pixels, &mut reached, &mut queue);
        }
    }
    for (pixel, reached_pixel) in reached.iter().enumerate() {
        if *reached_pixel == 0 {
            continue;
        }
        let offset = pixel * 4;
        let alpha = ((distance(pixels, offset, &key) - CLEAR_DISTANCE) / (SOLID_DISTANCE - CLEAR_DISTANCE)).clamp(0.0, 1.0);
        for part in 0..3 {
            let colour = f64::from(pixels[offset + part]);
            let own = if alpha == 0.0 { 0.0 } else { (colour - (1.0 - alpha) * key[part]) / alpha };
            pixels[offset + part] = (own.clamp(0.0, 255.0) * alpha).round() as u8;
        }
        pixels[offset + 3] = (alpha * 255.0).round() as u8;
    }
    remove_spill(pixels, width, height, &reached, &key);
    true
}

fn remove_spill(pixels: &mut [u8], width: usize, height: usize, reached: &[u8], key: &[f64; 3]) {
    let strong: Vec<usize> = (0..3).filter(|part| key[*part] >= 128.0).collect();
    let weak: Vec<usize> = (0..3).filter(|part| key[*part] < 128.0).collect();
    if strong.is_empty() || weak.is_empty() {
        return;
    }
    for y in 0..height {
        for x in 0..width {
            let pixel = y * width + x;
            let offset = pixel * 4;
            if pixels[offset + 3] == 0 || !near_background(reached, width, height, x, y) {
                continue;
            }
            let min_strong = strong.iter().map(|part| i32::from(pixels[offset + *part])).min().unwrap_or(0);
            let max_weak = weak.iter().map(|part| i32::from(pixels[offset + *part])).max().unwrap_or(0);
            let spill = min_strong - max_weak;
            if spill <= 0 {
                continue;
            }
            for part in &strong {
                pixels[offset + *part] = (i32::from(pixels[offset + *part]) - spill) as u8;
            }
        }
    }
}

fn near_background(reached: &[u8], width: usize, height: usize, x: usize, y: usize) -> bool {
    let row_start = (y as i64 - SPILL_REACH).max(0) as usize;
    let row_end = ((y as i64 + SPILL_REACH).min(height as i64 - 1)).max(0) as usize;
    let col_start = (x as i64 - SPILL_REACH).max(0) as usize;
    let col_end = ((x as i64 + SPILL_REACH).min(width as i64 - 1)).max(0) as usize;
    for row in row_start..=row_end {
        for column in col_start..=col_end {
            if reached[row * width + column] != 0 {
                return true;
            }
        }
    }
    false
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = u32::from(chunk[0]) << 16;
        let second = u32::from(*chunk.get(1).unwrap_or(&0)) << 8;
        let third = u32::from(*chunk.get(2).unwrap_or(&0));
        let value = first | second | third;
        out.push(BASE64[(value >> 18) as usize & 63] as char);
        out.push(BASE64[(value >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { BASE64[(value >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { BASE64[value as usize & 63] as char } else { '=' });
    }
    out
}

fn base64_value(byte: u8) -> Result<u32, String> {
    match byte {
        b'A'..=b'Z' => Ok(u32::from(byte - b'A')),
        b'a'..=b'z' => Ok(u32::from(byte - b'a') + 26),
        b'0'..=b'9' => Ok(u32::from(byte - b'0') + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err("invalidRequest".to_string()),
    }
}

fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return Err("invalidRequest".to_string());
    }
    let _padding = bytes.iter().rev().take_while(|byte| **byte == b'=').count();
    if _padding > 2 {
        return Err("invalidRequest".to_string());
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        let last = chunk[3] == b'=';
        let second_last = chunk[2] == b'=';
        let a = base64_value(chunk[0])?;
        let b = base64_value(chunk[1])?;
        let c = if second_last { 0 } else { base64_value(chunk[2])? };
        let d = if last { 0 } else { base64_value(chunk[3])? };
        let value = (a << 18) | (b << 12) | (c << 6) | d;
        out.push((value >> 16) as u8);
        if !second_last {
            out.push((value >> 8) as u8);
        }
        if !last {
            out.push(value as u8);
        }
    }
    Ok(out)
}

fn fb_near(reached: &[u8], width: i64, height: i64, x: i64, y: i64, reach: i64) -> bool {
    if width <= 0 || height <= 0 {
        return false;
    }
    let row_start = (y - reach).max(0);
    let row_end = (y + reach).min(height - 1);
    let col_start = (x - reach).max(0);
    let col_end = (x + reach).min(width - 1);
    for row in row_start..=row_end {
        for column in col_start..=col_end {
            let index = (row * width + column) as usize;
            if reached.get(index).copied().unwrap_or(0) != 0 {
                return true;
            }
        }
    }
    false
}

fn fb_op_remove_spill(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let number_of = |key: &str| record.get(key).and_then(Value::as_i64).unwrap_or(0);
    let width = number_of("width").max(0);
    let height = number_of("height").max(0);
    let reach = number_of("reach");
    let mut pixels = base64_decode(&text_of("pixelsBase64"))?;
    let reached = base64_decode(&text_of("reachedBase64"))?;
    let key: Vec<i64> = record
        .get("key")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| item.as_i64().unwrap_or(0)).collect())
        .unwrap_or_default();
    let strong: Vec<usize> = (0..3).filter(|part| key.get(*part).copied().unwrap_or(0) >= 128).collect();
    let weak: Vec<usize> = (0..3).filter(|part| key.get(*part).copied().unwrap_or(0) < 128).collect();
    if !strong.is_empty() && !weak.is_empty() {
        for y in 0..height {
            for x in 0..width {
                let offset = ((y * width + x) * 4) as usize;
                if offset + 3 >= pixels.len() {
                    continue;
                }
                if pixels[offset + 3] == 0 || !fb_near(&reached, width, height, x, y, reach) {
                    continue;
                }
                let strongest = strong.iter().map(|part| pixels[offset + part] as i64).min().unwrap_or(0);
                let weakest = weak.iter().map(|part| pixels[offset + part] as i64).max().unwrap_or(0);
                let spill = strongest - weakest;
                if spill <= 0 {
                    continue;
                }
                for part in &strong {
                    pixels[offset + part] = pixels[offset + part].wrapping_sub(spill as u8);
                }
            }
        }
    }
    let mut result = Map::new();
    result.insert("pixelsBase64".to_string(), Value::String(base64_encode(&pixels)));
    Ok(Value::Object(result))
}

fn fb_op_near_background(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let number_of = |key: &str| record.get(key).and_then(Value::as_i64).unwrap_or(0);
    let reached = base64_decode(&text_of("reachedBase64"))?;
    let found = fb_near(
        &reached,
        number_of("width"),
        number_of("height"),
        number_of("x"),
        number_of("y"),
        number_of("reach"),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(found));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    if request.get("op").and_then(Value::as_str) == Some("removeSpill") {
        return fb_op_remove_spill(&request);
    }
    if request.get("op").and_then(Value::as_str) == Some("nearBackground") {
        return fb_op_near_background(&request);
    }
    if request.get("op").and_then(Value::as_str) != Some("clearFlatBackground") {
        return Err("invalidRequest".to_string());
    }
    let width = request.get("width").and_then(Value::as_i64).ok_or_else(|| "invalidRequest".to_string())?;
    let height = request.get("height").and_then(Value::as_i64).ok_or_else(|| "invalidRequest".to_string())?;
    let encoded = request.get("pixelsBase64").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let mut pixels = base64_decode(encoded)?;
    let cleared = clear_flat_background(&mut pixels, width, height);
    let mut result = Map::new();
    result.insert("cleared".to_string(), Value::Bool(cleared));
    result.insert(
        "pixelsBase64".to_string(),
        if cleared { Value::String(base64_encode(&pixels)) } else { Value::Null },
    );
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_flat_background_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_flat_background_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
