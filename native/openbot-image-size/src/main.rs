use serde::Deserialize;
use serde_json::{Map, Value};
use std::fs::File;
use std::io::{self, BufRead, Read, Write};

const HEADER_BYTES: usize = 256 * 1024;
const MAXIMUM: u32 = 100_000;

#[derive(Deserialize)]
struct Request {
    path: Option<String>,
    paths: Option<Vec<String>>,
    #[serde(rename = "bytesHex")]
    bytes_hex: Option<String>,
}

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

fn ascii_at(bytes: &[u8], offset: usize, length: usize) -> Vec<u8> {
    bytes
        .get(offset..offset + length)
        .map(|slice| slice.to_vec())
        .unwrap_or_default()
}

fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || u32be(bytes, 0) != 0x8950_4e47 || ascii_at(bytes, 12, 4) != b"IHDR" {
        return None;
    }
    Some((u32be(bytes, 16), u32be(bytes, 20)))
}

fn gif(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 10 || ascii_at(bytes, 0, 4) != b"GIF8" {
        return None;
    }
    Some((u16le(bytes, 6), u16le(bytes, 8)))
}

fn webp(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || ascii_at(bytes, 0, 4) != b"RIFF" || ascii_at(bytes, 8, 4) != b"WEBP" {
        return None;
    }
    let chunk = ascii_at(bytes, 12, 4);
    if chunk == b"VP8X" {
        Some((u24le(bytes, 24) + 1, u24le(bytes, 27) + 1))
    } else if chunk == b"VP8 " {
        Some((u16le(bytes, 26) & 0x3fff, u16le(bytes, 28) & 0x3fff))
    } else if chunk == b"VP8L" {
        let bits = u24le(bytes, 21) | ((byte(bytes, 24) as u32) << 24);
        Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
    } else {
        None
    }
}

fn exif_orientation(bytes: &[u8], start: usize, length: usize) -> Option<u32> {
    if start + 14 > bytes.len() || ascii_at(bytes, start, 6) != b"Exif\0\0" {
        return None;
    }
    let tiff = start + 6;
    let little = ascii_at(bytes, tiff, 2) == b"II";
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
            return if (1..=8).contains(&value) {
                Some(value)
            } else {
                None
            };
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
        if marker == 0xe1 && let Some(value) = exif_orientation(bytes, offset + 4, length - 2) {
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

fn decode_hex(text: &str) -> Result<Vec<u8>, String> {
    let raw = text.as_bytes();
    if !raw.len().is_multiple_of(2) {
        return Err("The image header has an odd hex length.".to_string());
    }
    let digit = |value: u8| -> Result<u8, String> {
        match value {
            b'0'..=b'9' => Ok(value - b'0'),
            b'a'..=b'f' => Ok(value - b'a' + 10),
            b'A'..=b'F' => Ok(value - b'A' + 10),
            _ => Err("The image header hex has an invalid digit.".to_string()),
        }
    };
    let mut bytes = Vec::with_capacity(raw.len() / 2);
    for pair in raw.chunks(2) {
        bytes.push((digit(pair[0])? << 4) | digit(pair[1])?);
    }
    Ok(bytes)
}

fn read_header(path: &str) -> Result<Vec<u8>, String> {
    let mut file = File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = vec![0u8; HEADER_BYTES];
    let mut total = 0usize;
    while total < HEADER_BYTES {
        let read = file
            .read(&mut bytes[total..])
            .map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        total += read;
    }
    bytes.truncate(total);
    Ok(bytes)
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

fn run(request: Request) -> Result<Value, String> {
    if let Some(paths) = &request.paths {
        let sizes: Vec<Value> = paths
            .iter()
            .map(|path| match read_header(path) {
                Ok(bytes) => size_value(&bytes),
                Err(_) => Value::Null,
            })
            .collect();
        let mut result = Map::new();
        result.insert("sizes".to_string(), Value::Array(sizes));
        return Ok(Value::Object(result));
    }
    let bytes = if let Some(path) = &request.path {
        read_header(path)?
    } else if let Some(hex) = &request.bytes_hex {
        decode_hex(hex)?
    } else {
        return Err("The image size request has no path or bytes.".to_string());
    };
    let mut result = Map::new();
    result.insert("size".to_string(), size_value(&bytes));
    Ok(Value::Object(result))
}

fn main() {
    let stdin = io::stdin();
    let line = stdin.lock().lines().next();
    let Some(Ok(line)) = line else {
        return;
    };
    let answer = match serde_json::from_str::<Request>(&line) {
        Ok(request) => match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }),
            Err(message) => serde_json::json!({ "ok": false, "message": message }),
        },
        Err(error) => serde_json::json!({ "ok": false, "message": error.to_string() }),
    };
    let mut out = io::stdout();
    let _ = writeln!(out, "{answer}");
    let _ = out.flush();
}
