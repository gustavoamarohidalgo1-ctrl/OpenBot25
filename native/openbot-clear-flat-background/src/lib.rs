use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn distance(pixels: &[i64], offset: usize, key: &[f64]) -> f64 {
    let channel = |index: usize| -> f64 {
        let pixel = pixels.get(offset + index).copied().unwrap_or(0) as f64;
        let key_value = key.get(index).copied().unwrap_or(0.0);
        pixel - key_value
    };
    let a = channel(0);
    let b = channel(1);
    let c = channel(2);
    (a * a + b * b + c * c).sqrt()
}

fn median(values: &mut [i64]) -> f64 {
    values.sort();
    values.get(values.len() / 2).copied().unwrap_or(0) as f64
}

fn clear_flat(pixels_in: &[i64], width: i64, height: i64) -> Result<Value, String> {
    let mut pixels = pixels_in.to_vec();
    let clear_distance = 48.0f64;
    let solid_distance = 120.0f64;
    let flat_share = 0.85f64;
    let spill_reach = 2i64;
    let count = (width * height).max(0) as usize;
    if width < 3 || height < 3 || pixels.len() < count * 4 {
        let mut out = Map::new();
        out.insert("cleared".to_string(), Value::Bool(false));
        out.insert(
            "pixels".to_string(),
            Value::Array(pixels.into_iter().map(Value::from).collect::<Vec<Value>>()),
        );
        return Ok(Value::Object(out));
    }
    let width_usize = width as usize;
    let height_usize = height as usize;
    let mut alpha_ok = true;
    let mut index = 3usize;
    while index < count * 4 {
        if pixels[index] < 250 {
            alpha_ok = false;
            break;
        }
        index += 4;
    }
    if !alpha_ok {
        let mut out = Map::new();
        out.insert("cleared".to_string(), Value::Bool(false));
        out.insert(
            "pixels".to_string(),
            Value::Array(pixels.into_iter().map(Value::from).collect::<Vec<Value>>()),
        );
        return Ok(Value::Object(out));
    }
    let mut edge: Vec<usize> = Vec::new();
    for x in 0..width_usize {
        edge.push(x);
        edge.push((height_usize - 1) * width_usize + x);
    }
    for y in 1..height_usize - 1 {
        edge.push(y * width_usize);
        edge.push(y * width_usize + width_usize - 1);
    }
    let channel = |offset: usize, pixels: &[i64]| -> f64 {
        let mut values: Vec<i64> = edge
            .iter()
            .map(|pixel| pixels.get(pixel * 4 + offset).copied().unwrap_or(0))
            .collect();
        median(&mut values)
    };
    let key: Vec<f64> = vec![
        channel(0, &pixels),
        channel(1, &pixels),
        channel(2, &pixels),
    ];
    let flat_count = edge
        .iter()
        .filter(|pixel| distance(&pixels, **pixel * 4, &key) < clear_distance)
        .count();
    if (flat_count as f64) < edge.len() as f64 * flat_share {
        let mut out = Map::new();
        out.insert("cleared".to_string(), Value::Bool(false));
        out.insert(
            "pixels".to_string(),
            Value::Array(pixels.into_iter().map(Value::from).collect::<Vec<Value>>()),
        );
        return Ok(Value::Object(out));
    }
    let mut reached = vec![false; count];
    let mut queue: Vec<usize> = Vec::new();
    let seed = |pixel: usize, pixels: &[i64], reached: &mut Vec<bool>, queue: &mut Vec<usize>| {
        if reached[pixel] || distance(pixels, pixel * 4, &key) >= solid_distance {
            return;
        }
        reached[pixel] = true;
        queue.push(pixel);
    };
    for pixel in &edge {
        seed(*pixel, &pixels, &mut reached, &mut queue);
    }
    for pixel in 0..count {
        if distance(&pixels, pixel * 4, &key) < clear_distance {
            seed(pixel, &pixels, &mut reached, &mut queue);
        }
    }
    let mut head = 0usize;
    while head < queue.len() {
        let pixel = queue[head];
        head += 1;
        let x = pixel % width_usize;
        if x > 0 {
            seed(pixel - 1, &pixels, &mut reached, &mut queue);
        }
        if x < width_usize - 1 {
            seed(pixel + 1, &pixels, &mut reached, &mut queue);
        }
        if pixel >= width_usize {
            seed(pixel - width_usize, &pixels, &mut reached, &mut queue);
        }
        if pixel < count - width_usize {
            seed(pixel + width_usize, &pixels, &mut reached, &mut queue);
        }
    }
    for (pixel, is_reached) in reached.iter().enumerate() {
        if !*is_reached {
            continue;
        }
        let offset = pixel * 4;
        let dist = distance(&pixels, offset, &key);
        let alpha = ((dist - clear_distance) / (solid_distance - clear_distance)).clamp(0.0, 1.0);
        for part in 0..3 {
            let colour = pixels[offset + part] as f64;
            let own = if alpha == 0.0 {
                0.0
            } else {
                (colour - (1.0 - alpha) * key[part]) / alpha
            };
            let clamped = own.clamp(0.0, 255.0);
            pixels[offset + part] = (clamped * alpha).round() as i64;
        }
        pixels[offset + 3] = (alpha * 255.0).round() as i64;
    }
    let strong: Vec<usize> = (0..3).filter(|part| key[*part] >= 128.0).collect();
    let weak: Vec<usize> = (0..3).filter(|part| key[*part] < 128.0).collect();
    if !strong.is_empty() && !weak.is_empty() {
        for y in 0..height_usize {
            for x in 0..width_usize {
                let offset = (y * width_usize + x) * 4;
                if pixels[offset + 3] == 0 {
                    continue;
                }
                let mut near = false;
                let row_start = (y as i64 - spill_reach).max(0) as usize;
                let row_end = (y as i64 + spill_reach).min(height - 1) as usize;
                let col_start = (x as i64 - spill_reach).max(0) as usize;
                let col_end = (x as i64 + spill_reach).min(width - 1) as usize;
                for row in row_start..=row_end {
                    for column in col_start..=col_end {
                        if reached[row * width_usize + column] {
                            near = true;
                        }
                    }
                }
                if !near {
                    continue;
                }
                let strong_min = strong
                    .iter()
                    .map(|part| pixels[offset + *part])
                    .min()
                    .unwrap_or(0);
                let weak_max = weak
                    .iter()
                    .map(|part| pixels[offset + *part])
                    .max()
                    .unwrap_or(0);
                let spill = strong_min - weak_max;
                if spill <= 0 {
                    continue;
                }
                for part in &strong {
                    pixels[offset + *part] -= spill;
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert("cleared".to_string(), Value::Bool(true));
    out.insert(
        "pixels".to_string(),
        Value::Array(pixels.into_iter().map(Value::from).collect::<Vec<Value>>()),
    );
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "clearFlatBackgroundAll" => {
            let pixels_value = request
                .get("pixels")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut pixels: Vec<i64> = Vec::new();
            for item in pixels_value {
                let Some(number) = item.as_i64() else {
                    return Err("invalidRequest".to_string());
                };
                pixels.push(number);
            }
            let width = request
                .get("width")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let height = request
                .get("height")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(clear_flat(&pixels, width, height)?)
        }
        "medianAll" => {
            let values_value = request
                .get("values")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut values: Vec<i64> = Vec::new();
            for item in values_value {
                let Some(number) = item.as_i64() else {
                    return Err("invalidRequest".to_string());
                };
                values.push(number);
            }
            value_result(Value::from(median(&mut values) as i64))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_clear_flat_background_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_clear_flat_background_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
