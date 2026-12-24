use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::Read;
use std::os::raw::c_char;

const HEADER_BYTES: usize = 256 * 1024;
const MAXIMUM: u32 = 100_000;

fn byte(bytes: &[u8], offset: usize) -> u8 {
    bytes.get(offset).copied().unwrap_or(0)
}

fn u16be(bytes: &[u8], offset: usize) -> u32 {
    ((byte(bytes, offset) as u32) << 8) | byte(bytes, offset + 1) as u32
}

fn u16le(bytes: &[u8], offset: usize) -> u32 {
    byte(bytes, offset) as u32 | ((byte(bytes, offset + 1) as u32) << 8)
}

fn u24le(bytes: &[u8], offset: usize) -> u32 {
    byte(bytes, offset) as u32
        | ((byte(bytes, offset + 1) as u32) << 8)
        | ((byte(bytes, offset + 2) as u32) << 16)
}

fn u32be(bytes: &[u8], offset: usize) -> u32 {
    ((byte(bytes, offset) as u32) << 24)
        | ((byte(bytes, offset + 1) as u32) << 16)
        | ((byte(bytes, offset + 2) as u32) << 8)
        | byte(bytes, offset + 3) as u32
}

fn slice_eq(bytes: &[u8], offset: usize, expected: &[u8]) -> bool {
    bytes.get(offset..offset + expected.len()) == Some(expected)
}

fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || u32be(bytes, 0) != 0x8950_4e47 || !slice_eq(bytes, 12, b"IHDR") {
        return None;
    }
    Some((u32be(bytes, 16), u32be(bytes, 20)))
}

fn gif(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 10 || !slice_eq(bytes, 0, b"GIF8") {
        return None;
    }
    Some((u16le(bytes, 6), u16le(bytes, 8)))
}

fn webp(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || !slice_eq(bytes, 0, b"RIFF") || !slice_eq(bytes, 8, b"WEBP") {
        return None;
    }
    if slice_eq(bytes, 12, b"VP8X") {
        Some((u24le(bytes, 24) + 1, u24le(bytes, 27) + 1))
    } else if slice_eq(bytes, 12, b"VP8 ") {
        Some((u16le(bytes, 26) & 0x3fff, u16le(bytes, 28) & 0x3fff))
    } else if slice_eq(bytes, 12, b"VP8L") {
        let bits = u24le(bytes, 21) | ((byte(bytes, 24) as u32) << 24);
        Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
    } else {
        None
    }
}

fn exif_orientation(bytes: &[u8], start: usize, length: usize) -> Option<u32> {
    if start + 14 > bytes.len() || !slice_eq(bytes, start, b"Exif\0\0") {
        return None;
    }
    let tiff = start + 6;
    let little = slice_eq(bytes, tiff, b"II");
    let read16 = |offset: usize| -> u32 {
        if little {
            u16le(bytes, offset)
        } else {
            u16be(bytes, offset)
        }
    };
    let read32 = |offset: usize| -> u32 {
        if little {
            u16le(bytes, offset) | (u16le(bytes, offset + 2) << 16)
        } else {
            u32be(bytes, offset)
        }
    };
    let directory = tiff.saturating_add(read32(tiff + 4) as usize);
    let end = bytes.len().min(start.saturating_add(length));
    if directory + 2 > end {
        return None;
    }
    let entries = read16(directory) as usize;
    for index in 0..entries {
        let entry = directory + 2 + index * 12;
        if entry + 12 > end {
            return None;
        }
        if read16(entry) == 0x0112 {
            let value = read16(entry + 8);
            return (1..=8).contains(&value).then_some(value);
        }
    }
    None
}

fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xff || bytes[1] != 0xd8 {
        return None;
    }
    let mut orientation: u32 = 1;
    let mut offset: usize = 2;
    while offset + 4 <= bytes.len() {
        if bytes[offset] != 0xff {
            return None;
        }
        let marker = byte(bytes, offset + 1);
        if marker == 0xff {
            offset += 1;
            continue;
        }
        if marker == 0xd8 || (0xd0..=0xd7).contains(&marker) {
            offset += 2;
            continue;
        }
        let length = u16be(bytes, offset + 2) as usize;
        if length < 2 {
            return None;
        }
        if marker == 0xe1
            && let Some(value) = exif_orientation(bytes, offset + 4, length - 2)
        {
            orientation = value;
        }
        if (0xc0..=0xcf).contains(&marker) && marker != 0xc4 && marker != 0xc8 && marker != 0xcc {
            if offset + 9 > bytes.len() {
                return None;
            }
            let height = u16be(bytes, offset + 5);
            let width = u16be(bytes, offset + 7);
            return Some(if orientation >= 5 {
                (height, width)
            } else {
                (width, height)
            });
        }
        offset += 2 + length;
    }
    None
}

fn valid(size: Option<(u32, u32)>) -> Option<(u32, u32)> {
    let (width, height) = size?;
    if width == 0 || height == 0 || width > MAXIMUM || height > MAXIMUM {
        return None;
    }
    Some((width, height))
}

fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    valid(png(bytes).or_else(|| gif(bytes)).or_else(|| webp(bytes)).or_else(|| jpeg(bytes)))
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let raw = text.as_bytes();
    if !raw.len().is_multiple_of(2) {
        return None;
    }
    let digit = |value: u8| -> Option<u8> {
        match value {
            b'0'..=b'9' => Some(value - b'0'),
            b'a'..=b'f' => Some(value - b'a' + 10),
            b'A'..=b'F' => Some(value - b'A' + 10),
            _ => None,
        }
    };
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    for pair in raw.chunks(2) {
        bytes.push((digit(pair[0])? << 4) | digit(pair[1])?);
    }
    Some(bytes)
}

fn read_header(path: &str) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let mut bytes = vec![0u8; HEADER_BYTES];
    let mut total = 0usize;
    while total < HEADER_BYTES {
        let read = file.read(&mut bytes[total..]).ok()?;
        if read == 0 {
            break;
        }
        total += read;
    }
    bytes.truncate(total);
    Some(bytes)
}

fn size_value(bytes: &[u8]) -> Value {
    match image_size(bytes) {
        Some((width, height)) => {
            let mut entry = Map::new();
            entry.insert("width".to_string(), Value::Number(width.into()));
            entry.insert("height".to_string(), Value::Number(height.into()));
            Value::Object(entry)
        }
        None => Value::Null,
    }
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    if let Some(paths) = record.get("paths").and_then(Value::as_array) {
        let mut sizes = Vec::with_capacity(paths.len());
        for entry in paths {
            let path = entry.as_str()?;
            sizes.push(match read_header(path) {
                Some(bytes) => size_value(&bytes),
                None => Value::Null,
            });
        }
        let mut result = Map::new();
        result.insert("sizes".to_string(), Value::Array(sizes));
        return Some(Value::Object(result));
    }
    let bytes = if let Some(path) = record.get("path").and_then(Value::as_str) {
        read_header(path)?
    } else {
        let hex = record.get("bytesHex").and_then(Value::as_str)?;
        decode_hex(hex)?
    };
    let mut result = Map::new();
    result.insert("size".to_string(), size_value(&bytes));
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_image_size_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_png_and_gif_headers_from_hex() {
        let mut png_bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        png_bytes.extend_from_slice(&[0, 0, 0, 13]);
        png_bytes.extend_from_slice(b"IHDR");
        png_bytes.extend_from_slice(&1920u32.to_be_bytes());
        png_bytes.extend_from_slice(&1080u32.to_be_bytes());
        let hex: String = png_bytes.iter().map(|b| format!("{b:02x}")).collect();
        let resp = dispatch(&serde_json::json!({ "bytesHex": hex })).unwrap();
        assert_eq!(resp["size"]["width"], 1920);
        assert_eq!(resp["size"]["height"], 1080);

        let mut gif_bytes = b"GIF89a".to_vec();
        gif_bytes.extend_from_slice(&640u16.to_le_bytes());
        gif_bytes.extend_from_slice(&480u16.to_le_bytes());
        assert_eq!(image_size(&gif_bytes), Some((640, 480)));
    }
}
