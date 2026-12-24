use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const IMAGE_ROLES: [&str; 4] = ["start_image", "end_image", "image_references", "image"];
const VIDEO_ROLES: [&str; 2] = ["video_references", "video"];
const AUDIO_ROLES: [&str; 2] = ["audio_references", "audio"];
const RESERVED_OPTIONS: [&str; 22] = [
    "model",
    "prompt",
    "count",
    "use_unlim",
    "get_cost",
    "medias",
    "aspect_ratio",
    "duration",
    "resolution",
    "quality",
    "background",
    "remove_bg",
    "is_inpaint",
    "multi_shots",
    "multi_shot_mode",
    "batch_size",
    "seed",
    "extension_mode",
    "draft_job_id",
    "output_format",
    "prompt_language",
    "folder_id",
];
fn invalid() -> String {
    "invalidRequest".to_string()
}
struct Params {
    aspects: Vec<String>,
    durations_max: usize,
    media_inputs: Vec<String>,
    mode_option: String,
    options_max: usize,
    option_values_max: usize,
    option_text_max: usize,
}
fn parse_params(request: &Value) -> Result<Params, String> {
    let string_list = |field: &str| -> Result<Vec<String>, String> {
        match request.get(field) {
            Some(Value::Array(items)) => {
                let mut values: Vec<String> = Vec::new();
                for item in items {
                    match item {
                        Value::String(text) => values.push(text.clone()),
                        _ => return Err(invalid()),
                    }
                }
                Ok(values)
            }
            _ => Err(invalid()),
        }
    };
    let count = |field: &str| -> Result<usize, String> {
        match request.get(field) {
            Some(Value::Number(number)) => {
                let value = number.as_i64().ok_or_else(invalid)?;
                if value < 0 {
                    return Err(invalid());
                }
                Ok(value as usize)
            }
            _ => Err(invalid()),
        }
    };
    Ok(Params {
        aspects: string_list("aspects")?,
        durations_max: count("durationsMax")?,
        media_inputs: string_list("mediaInputs")?,
        mode_option: match request.get("modeOption") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        },
        options_max: count("optionsMax")?,
        option_values_max: count("optionValuesMax")?,
        option_text_max: count("optionTextMax")?,
    })
}
fn trim_ascii(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
}
fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}
fn strings_of(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(ToString::to_string))
            .collect(),
        _ => Vec::new(),
    }
}
fn numbers_of(value: Option<&Value>) -> Vec<f64> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_f64)
            .filter(|number| number.fract() == 0.0 && *number > 0.0)
            .collect(),
        _ => Vec::new(),
    }
}
fn whole_number(value: Option<&Value>) -> Option<f64> {
    match value.and_then(Value::as_f64) {
        Some(number) if number.fract() == 0.0 && number > 0.0 => Some(number),
        _ => None,
    }
}
fn records_of(value: Option<&Value>) -> Vec<Map<String, Value>> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_object().cloned())
            .collect(),
        _ => Vec::new(),
    }
}
fn set_entry(entries: &mut Vec<(String, String)>, key: &str, value: &str) {
    if let Some(existing) = entries.iter_mut().find(|(entry_key, _)| entry_key == key) {
        existing.1 = value.to_string();
    } else {
        entries.push((key.to_string(), value.to_string()));
    }
}
fn map_get<'a>(entries: &'a [(String, String)], key: &str) -> Option<&'a str> {
    entries
        .iter()
        .find(|(entry_key, _)| entry_key == key)
        .map(|(_, value)| value.as_str())
}
fn role_texts(description: &str) -> Vec<(String, String)> {
    let lowered = description.to_ascii_lowercase();
    let body: &str = if let Some(rest) = lowered.strip_prefix("media roles:") {
        let skip = rest.len() - rest.trim_start_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}']).len();
        let _ = skip;
        let after_colon = &description["media roles:".len()..];
        after_colon.trim_start_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
    } else {
        description
    };
    let mut texts: Vec<(String, String)> = Vec::new();
    for part in body.split(" | ") {
        let trimmed = part.trim_start_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}']);
        let role_end = trimmed
            .find(|ch: char| !(ch.is_ascii_lowercase() || ch == '_'))
            .unwrap_or(trimmed.len());
        if role_end == 0 {
            continue;
        }
        let role = &trimmed[..role_end];
        let rest = &trimmed[role_end..];
        let rest = rest.trim_start_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}']);
        let Some(content) = rest.strip_prefix('\u{2014}') else {
            continue;
        };
        let content = content.trim_start_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}']);
        set_entry(&mut texts, role, content);
    }
    texts
}
fn text_limit(value: Option<&str>) -> Option<f64> {
    let text = value?;
    if text.is_empty() {
        return None;
    }
    let lowered = text.to_ascii_lowercase();
    let bytes = lowered.as_bytes();
    let mut position = 0usize;
    while position < bytes.len() {
        for word in ["max", "at most", "up to"] {
            if lowered[position..].starts_with(word) {
                let mut cursor = position + word.len();
                let ws_start = cursor;
                while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
                    cursor += 1;
                }
                if cursor > ws_start {
                    let digits_start = cursor;
                    while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                        cursor += 1;
                    }
                    if cursor > digits_start {
                        return lowered[digits_start..cursor].parse::<f64>().ok();
                    }
                }
            }
        }
        position += 1;
    }
    None
}
fn canvas_aspects(value: Option<&Value>, aspects: &[String]) -> Vec<String> {
    let listed = strings_of(value);
    aspects
        .iter()
        .filter(|aspect| listed.contains(aspect))
        .cloned()
        .collect()
}
fn catalog_durations(all: &[f64], max: usize) -> Vec<f64> {
    let mut sorted: Vec<f64> = Vec::new();
    for value in all {
        if !sorted.contains(value) {
            sorted.push(*value);
        }
    }
    sorted.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    if sorted.len() <= max {
        return sorted;
    }
    if max < 2 {
        return sorted;
    }
    let step = (sorted.len() - 1) as f64 / (max - 1) as f64;
    let mut kept: Vec<usize> = Vec::new();
    for place in 0..max {
        let index = (place as f64 * step + 0.5).floor() as usize;
        if !kept.contains(&index) {
            kept.push(index);
        }
    }
    sorted
        .iter()
        .enumerate()
        .filter(|(index, _)| kept.contains(index))
        .map(|(_, value)| *value)
        .collect()
}
fn range_durations(min: f64, max: f64) -> Vec<f64> {
    if max >= min && max - min <= 120.0 {
        let mut values = Vec::new();
        let mut current = min;
        while current <= max {
            values.push(current);
            current += 1.0;
        }
        values
    } else {
        Vec::new()
    }
}
fn duration_span(text: &str) -> Option<(f64, f64)> {
    let bytes = text.as_bytes();
    let mut search = 0usize;
    while search < bytes.len() {
        let open = (search..bytes.len()).find(|index| bytes[*index] == b'(')?;
        let mut cursor = open + 1;
        let first_start = cursor;
        while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
            cursor += 1;
        }
        if cursor > first_start {
            let first_digits = &text[first_start..cursor];
            while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
                cursor += 1;
            }
            if bytes.get(cursor) == Some(&b'-') {
                cursor += 1;
                while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
                    cursor += 1;
                }
                let second_start = cursor;
                while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                    cursor += 1;
                }
                if cursor > second_start && bytes.get(cursor) == Some(&b')') {
                    let first: f64 = first_digits.parse().ok()?;
                    let second: f64 = text[second_start..cursor].parse().ok()?;
                    return Some((first, second));
                }
            }
        }
        search = open + 1;
    }
    None
}
fn video_durations(item: &Map<String, Value>, duration: Option<&Map<String, Value>>) -> Vec<f64> {
    if let Some(duration) = duration {
        let options = numbers_of(duration.get("options"));
        if !options.is_empty() {
            return options;
        }
        let span = duration_span(&text_of(duration.get("description")));
        let min = whole_number(duration.get("min")).or_else(|| span.map(|values| values.0));
        let max = whole_number(duration.get("max"))
            .or_else(|| span.map(|values| values.1))
            .or_else(|| whole_number(duration.get("default")));
        if let (Some(min), Some(max)) = (min, max) {
            return range_durations(min, max);
        }
    }
    let listed = numbers_of(item.get("durations"));
    if !listed.is_empty() {
        return listed;
    }
    let span = item.get("duration_range").and_then(Value::as_object);
    let min = span.and_then(|record| whole_number(record.get("min")));
    let max = span.and_then(|record| whole_number(record.get("max")));
    match (min, max) {
        (Some(min), Some(max)) => range_durations(min, max),
        _ => Vec::new(),
    }
}
fn is_option_value(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max
}
fn option_name_valid(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
}
fn size_option(value: &str) -> bool {
    let lowered = value.to_ascii_lowercase();
    if let Some(body) = lowered.strip_suffix('k') {
        if body.is_empty() {
            return false;
        }
        let parts: Vec<&str> = body.split('.').collect();
        return match parts.as_slice() {
            [digits] => !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()),
            [first, second] => {
                !first.is_empty()
                    && !second.is_empty()
                    && first.bytes().all(|byte| byte.is_ascii_digit())
                    && second.bytes().all(|byte| byte.is_ascii_digit())
            }
            _ => false,
        };
    }
    if let Some(body) = lowered.strip_suffix('p') {
        return !body.is_empty() && body.bytes().all(|byte| byte.is_ascii_digit());
    }
    false
}
fn canvas_resolution(value: &str) -> String {
    if let Some(stripped) = value.strip_suffix('k') {
        format!("{stripped}K")
    } else {
        value.to_string()
    }
}
fn id_name(id: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    for word in id.split(['_', '-']).filter(|part| !part.is_empty()) {
        let last_ends_digit = words
            .last()
            .map(|last| last.chars().last().is_some_and(|ch| ch.is_ascii_digit()))
            .unwrap_or(false);
        let word_all_digits = word.bytes().all(|byte| byte.is_ascii_digit());
        if last_ends_digit && word_all_digits {
            let last = words.pop().unwrap();
            words.push(format!("{last}.{word}"));
        } else {
            let mut capitalized = String::new();
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                capitalized.push(first.to_ascii_uppercase());
                capitalized.push_str(chars.as_str());
            }
            words.push(capitalized);
        }
    }
    let joined = words.join(" ");
    if joined.is_empty() {
        id.to_string()
    } else {
        joined
    }
}
fn dedupe_strings(values: Vec<String>) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for value in values {
        if !result.contains(&value) {
            result.push(value);
        }
    }
    result
}
struct ModeChoice {
    text: String,
    frames: Option<String>,
    references: Option<String>,
}
fn mode_choice(parameter: Option<&Map<String, Value>>) -> Option<ModeChoice> {
    let options = strings_of(parameter.and_then(|record| record.get("options")));
    let contains = |needle: &str| options.iter().any(|option| option == needle);
    if contains("text-to-video") {
        return Some(ModeChoice {
            text: "text-to-video".to_string(),
            frames: if contains("image-to-video") {
                Some("image-to-video".to_string())
            } else {
                None
            },
            references: if contains("reference-to-video") {
                Some("reference-to-video".to_string())
            } else {
                None
            },
        });
    }
    if contains("t2v") {
        return Some(ModeChoice {
            text: "t2v".to_string(),
            frames: if contains("omni_reference") {
                Some("omni_reference".to_string())
            } else {
                None
            },
            references: if contains("omni_reference") {
                Some("omni_reference".to_string())
            } else {
                None
            },
        });
    }
    None
}
fn match_prefixed_video(name: &str, prefix: &str, plain: &str) -> bool {
    if name == plain {
        return true;
    }
    let Some(rest) = name.strip_prefix(prefix) else {
        return false;
    };
    let rest = rest.strip_prefix('-').or_else(|| rest.strip_prefix('_')).unwrap_or(rest);
    let Some(rest) = rest.strip_prefix("to") else {
        return false;
    };
    let rest = rest.strip_prefix('-').or_else(|| rest.strip_prefix('_')).unwrap_or(rest);
    rest == "video"
}
fn mode_inputs(value: &str, takes: &[String], media_inputs: &[String]) -> Option<Vec<String>> {
    let name = value.to_ascii_lowercase();
    let wanted: Vec<String> = if name == "t2v" || match_prefixed_video(&name, "text", "t2v") {
        Vec::new()
    } else if name == "i2v"
        || match_prefixed_video(&name, "image", "i2v")
        || name.contains("frame")
    {
        vec!["frames".to_string()]
    } else if name == "r2v" || match_prefixed_video(&name, "reference", "r2v") {
        vec![
            "references".to_string(),
            "videos".to_string(),
            "audios".to_string(),
        ]
    } else if name.contains("omni") || name.contains("reference") {
        media_inputs.to_vec()
    } else {
        return None;
    };
    Some(
        wanted
            .into_iter()
            .filter(|input| takes.contains(input))
            .collect(),
    )
}
fn chosen_modes(
    parameter: Option<&Map<String, Value>>,
    takes: &[String],
    params: &Params,
) -> Vec<(String, Vec<String>)> {
    let mut modes: Vec<(String, Vec<String>)> = Vec::new();
    let options = dedupe_strings(strings_of(parameter.and_then(|record| record.get("options"))));
    for value in options {
        if let Some(inputs) = mode_inputs(&value, takes, &params.media_inputs)
            && is_option_value(&value, params.option_text_max)
            && modes.len() < params.option_values_max
        {
            modes.push((value, inputs));
        }
    }
    if modes.len() >= 2 {
        modes
    } else {
        Vec::new()
    }
}
struct OptionChoice {
    name: String,
    kind: String,
    values: Vec<String>,
    default: String,
    sent: Vec<(String, Value)>,
}
fn option_choice(parameter: &Map<String, Value>, params: &Params) -> Option<OptionChoice> {
    let name = text_of(parameter.get("name"));
    let values_raw: Vec<Value> = match parameter.get("options") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let flags = !values_raw.is_empty() && values_raw.iter().all(|value| value.is_boolean());
    let default_is_true = parameter.get("default") == Some(&Value::Bool(true));
    if parameter.get("type") == Some(&Value::String("boolean".to_string()))
        || parameter.get("default").is_some_and(Value::is_boolean)
        || flags
    {
        return Some(OptionChoice {
            name,
            kind: "switch".to_string(),
            values: vec!["off".to_string(), "on".to_string()],
            default: if default_is_true {
                "on".to_string()
            } else {
                "off".to_string()
            },
            sent: vec![
                ("off".to_string(), Value::Bool(false)),
                ("on".to_string(), Value::Bool(true)),
            ],
        });
    }
    let listed = dedupe_strings(strings_of(Some(&Value::Array(values_raw.clone()))));
    if listed.len() != values_raw.len() {
        return None;
    }
    let options: Vec<String> = listed
        .into_iter()
        .filter(|value| value != "custom" && value != "user")
        .collect();
    if options.len() < 2 {
        return None;
    }
    let fallback = text_of(parameter.get("default"));
    if options.len() == 2 && options.contains(&"on".to_string()) && options.contains(&"off".to_string()) {
        return Some(OptionChoice {
            name,
            kind: "switch".to_string(),
            values: vec!["off".to_string(), "on".to_string()],
            default: if fallback == "on" {
                "on".to_string()
            } else {
                "off".to_string()
            },
            sent: vec![
                ("off".to_string(), Value::String("off".to_string())),
                ("on".to_string(), Value::String("on".to_string())),
            ],
        });
    }
    let sent_from_options = |values: &[String]| -> Vec<(String, Value)> {
        values
            .iter()
            .map(|value| (value.clone(), Value::String(value.clone())))
            .collect()
    };
    if name == "bitrate_mode" && options.contains(&"high".to_string()) {
        if options.len() > params.option_values_max
            || !options.iter().all(|value| is_option_value(value, params.option_text_max))
        {
            return None;
        }
        return Some(OptionChoice {
            kind: "choice".to_string(),
            sent: sent_from_options(&options),
            name,
            values: options,
            default: "high".to_string(),
        });
    }
    let chosen = if options.contains(&fallback) {
        fallback.clone()
    } else {
        "auto".to_string()
    };
    let shown: Vec<String> = if options.contains(&chosen) {
        options.clone()
    } else {
        let mut values = vec!["auto".to_string()];
        values.extend(options.clone());
        values
    };
    if shown.len() > params.option_values_max
        || !options
            .iter()
            .all(|value| is_option_value(value, params.option_text_max))
    {
        return None;
    }
    Some(OptionChoice {
        kind: "choice".to_string(),
        sent: sent_from_options(&options),
        name,
        values: shown,
        default: chosen,
    })
}
struct Settings {
    options: Vec<OptionChoice>,
    sent: Vec<(String, Vec<(String, Value)>)>,
    defaults: Vec<(String, String)>,
}
fn option_choices(
    parameters: &[Map<String, Value>],
    reserved_extra: &[String],
    first: Option<OptionChoice>,
    params: &Params,
) -> Settings {
    let mut options: Vec<OptionChoice> = Vec::new();
    let mut sent: Vec<(String, Vec<(String, Value)>)> = Vec::new();
    let mut defaults: Vec<(String, String)> = Vec::new();
    if let Some(first_choice) = first {
        sent.push((first_choice.name.clone(), first_choice.sent.clone()));
        options.push(first_choice);
    }
    for parameter in parameters {
        let name = text_of(parameter.get("name"));
        if !option_name_valid(&name)
            || RESERVED_OPTIONS.contains(&name.as_str())
            || reserved_extra.contains(&name)
            || sent.iter().any(|(key, _)| *key == name)
        {
            continue;
        }
        let Some(choice) = option_choice(parameter, params) else {
            continue;
        };
        if name == "bitrate_mode" && choice.default == "high" {
            defaults.push((name.clone(), choice.default.clone()));
        }
        sent.push((name, choice.sent.clone()));
        options.push(choice);
        if options.len() == params.options_max {
            break;
        }
    }
    Settings {
        options,
        sent,
        defaults,
    }
}
struct ResolutionChoice {
    param: String,
    values: Vec<(String, String)>,
    shown: Vec<String>,
}
fn resolution_choice(parameters: &[Map<String, Value>]) -> Option<ResolutionChoice> {
    for name in ["resolution", "quality"] {
        let parameter = parameters
            .iter()
            .find(|entry| entry.get("name") == Some(&Value::String(name.to_string())));
        let options: Vec<String> = match parameter {
            Some(record) => strings_of(record.get("options"))
                .into_iter()
                .filter(|option| size_option(option))
                .collect(),
            None => Vec::new(),
        };
        let Some(parameter) = parameter else {
            continue;
        };
        if options.is_empty() {
            continue;
        }
        let fallback = text_of(parameter.get("default"));
        let ordered: Vec<String> = if options.contains(&fallback) {
            let mut values = vec![fallback.clone()];
            for option in &options {
                if *option != fallback {
                    values.push(option.clone());
                }
            }
            values
        } else {
            options.clone()
        };
        let mut values: Vec<(String, String)> = Vec::new();
        for option in &ordered {
            set_entry(&mut values, &canvas_resolution(option), option);
        }
        return Some(ResolutionChoice {
            param: name.to_string(),
            values,
            shown: ordered.iter().map(|option| canvas_resolution(option)).collect(),
        });
    }
    None
}
fn needs_input(text: &str) -> bool {
    let lowered = text.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(offset) = lowered[search_from..].find("exactly one") {
        let start = search_from + offset;
        let after = start + "exactly one".len();
        let segment_end = lowered[after..]
            .find(['.', '|'])
            .map(|end| after + end)
            .unwrap_or(lowered.len());
        let segment = &lowered[after..segment_end];
        let mut blocked = false;
        for phrase in ["for edit", "for extend"] {
            let mut phrase_from = 0usize;
            while let Some(phrase_offset) = segment[phrase_from..].find(phrase) {
                let phrase_start = phrase_from + phrase_offset;
                let before_ok = phrase_start == 0
                    || !matches!(segment.as_bytes()[phrase_start - 1], b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_');
                let after_index = phrase_start + phrase.len();
                let after_ok = after_index >= segment.len()
                    || !matches!(segment.as_bytes()[after_index], b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_');
                if before_ok && after_ok {
                    blocked = true;
                    break;
                }
                phrase_from = phrase_start + 1;
            }
            if blocked {
                break;
            }
        }
        if !blocked {
            return true;
        }
        search_from = start + 1;
    }
    false
}
fn contains_ci(text: &str, needle_lower: &str) -> bool {
    text.to_ascii_lowercase().contains(needle_lower)
}
fn valid_catalog_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 117
        && id.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}
struct KnownLimit {
    references: Option<f64>,
    total: Option<f64>,
    videos: Option<f64>,
    audios: Option<f64>,
}
fn known_limit(id: &str) -> Option<KnownLimit> {
    match id {
        "gpt_image_2_6" => Some(KnownLimit {
            references: Some(16.0),
            total: None,
            videos: None,
            audios: None,
        }),
        "nano_banana_pro" => Some(KnownLimit {
            references: Some(14.0),
            total: None,
            videos: None,
            audios: None,
        }),
        "seedream_v5_pro" => Some(KnownLimit {
            references: Some(10.0),
            total: None,
            videos: None,
            audios: None,
        }),
        "flux_3_image" => Some(KnownLimit {
            references: Some(10.0),
            total: None,
            videos: None,
            audios: None,
        }),
        "seedance_2_0" => Some(KnownLimit {
            references: Some(9.0),
            total: Some(9.0),
            videos: Some(3.0),
            audios: Some(3.0),
        }),
        "seedance_2_0_mini" => Some(KnownLimit {
            references: None,
            total: None,
            videos: Some(3.0),
            audios: Some(3.0),
        }),
        "kling4_0" => Some(KnownLimit {
            references: Some(10.0),
            total: Some(10.0),
            videos: None,
            audios: None,
        }),
        _ => None,
    }
}
fn number_value(value: f64) -> Value {
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}
fn string_array(values: &[String]) -> Value {
    Value::Array(values.iter().cloned().map(Value::String).collect())
}
fn number_array(values: &[f64]) -> Value {
    Value::Array(values.iter().cloned().map(number_value).collect())
}

fn pairs_to_map(entries: &[(String, String)]) -> Value {
    let mut record = Map::new();
    for (key, value) in entries {
        record.insert(key.clone(), Value::String(value.clone()));
    }
    Value::Object(record)
}

fn sent_to_map(entries: &[(String, Vec<(String, Value)>)]) -> Value {
    let mut record = Map::new();
    for (key, sent) in entries {
        let mut inner = Map::new();
        for (sent_key, sent_value) in sent {
            inner.insert(sent_key.clone(), sent_value.clone());
        }
        record.insert(key.clone(), Value::Object(inner));
    }
    Value::Object(record)
}

fn option_to_value(choice: &OptionChoice) -> Value {
    let mut record = Map::new();
    record.insert("name".to_string(), Value::String(choice.name.clone()));
    record.insert("kind".to_string(), Value::String(choice.kind.clone()));
    record.insert("values".to_string(), string_array(&choice.values));
    record.insert("default".to_string(), Value::String(choice.default.clone()));
    Value::Object(record)
}

fn catalog_entry(item: &Map<String, Value>, params: &Params) -> Value {
    let id = text_of(item.get("id"));
    let kind: Option<&str> = match item.get("output_type") {
        Some(Value::String(text)) if text == "image" => Some("image"),
        Some(Value::String(text)) if text == "video" => Some("video"),
        _ => None,
    };
    let Some(kind) = kind else {
        return Value::Null;
    };
    if !valid_catalog_id(&id) {
        return Value::Null;
    }
    let aspects = canvas_aspects(item.get("aspect_ratios"), &params.aspects);
    if aspects.is_empty() {
        return Value::Null;
    }
    let parameters = records_of(item.get("parameters"));
    let mode_parameter = parameters
        .iter()
        .find(|entry| entry.get("name") == Some(&Value::String("mode".to_string())));
    let mode = mode_choice(mode_parameter);
    if parameters.iter().any(|entry| {
        entry.get("required") == Some(&Value::String("required".to_string()))
            && !(entry.get("name") == Some(&Value::String("mode".to_string())) && mode.is_some())
    }) {
        return Value::Null;
    }
    let medias = records_of(item.get("medias"));
    if medias
        .iter()
        .any(|media| media.get("required") == Some(&Value::Bool(true)))
    {
        return Value::Null;
    }
    let mut roles: Vec<String> = Vec::new();
    for media in &medias {
        for role in strings_of(media.get("roles")) {
            if !roles.contains(&role) {
                roles.push(role);
            }
        }
    }
    let mut texts: Vec<(String, String)> = Vec::new();
    for media in &medias {
        for (key, value) in role_texts(&text_of(media.get("description"))) {
            set_entry(&mut texts, &key, &value);
        }
    }
    if !roles.is_empty() && !IMAGE_ROLES.iter().any(|role| roles.contains(&role.to_string())) {
        return Value::Null;
    }
    if texts.iter().any(|(_, value)| needs_input(value)) {
        return Value::Null;
    }
    let durations: Vec<f64> = if kind == "video" {
        let duration_parameter = parameters
            .iter()
            .find(|entry| entry.get("name") == Some(&Value::String("duration".to_string())));
        catalog_durations(
            &video_durations(item, duration_parameter),
            params.durations_max,
        )
    } else {
        Vec::new()
    };
    if kind == "video" && durations.is_empty() {
        return Value::Null;
    }
    let known = known_limit(&id);
    let reference_role: Option<String> = if roles.contains(&"image_references".to_string()) {
        Some("image_references".to_string())
    } else if roles.contains(&"image".to_string()) {
        Some("image".to_string())
    } else {
        None
    };
    let reference_text: Option<String> = reference_role
        .as_deref()
        .and_then(|role| map_get(&texts, role))
        .map(ToString::to_string);
    let listed_max: Option<f64> = medias
        .iter()
        .filter(|media| {
            reference_role.is_some()
                && strings_of(media.get("roles")).contains(reference_role.as_ref().unwrap())
        })
        .filter_map(|media| whole_number(media.get("max")))
        .next();
    let references: f64 = if reference_role.is_some() {
        known
            .as_ref()
            .and_then(|limit| limit.references)
            .or(listed_max)
            .or_else(|| text_limit(reference_text.as_deref()))
            .unwrap_or(16.0)
    } else {
        0.0
    };
    let total: Option<f64> = known
        .as_ref()
        .and_then(|limit| limit.total)
        .or_else(|| {
            if let Some(text) = &reference_text
                && contains_ci(text, "across")
            {
                text_limit(reference_text.as_deref())
            } else {
                None
            }
        });
    let clips = |candidates: &[&str], limit: Option<f64>| -> Option<(String, f64)> {
        if kind != "video" {
            return None;
        }
        let role = candidates
            .iter()
            .find(|name| roles.contains(&name.to_string()))?;
        let max = limit
            .or_else(|| text_limit(map_get(&texts, role)))
            .unwrap_or(3.0);
        Some((role.to_string(), max))
    };
    let videos = clips(&VIDEO_ROLES, known.as_ref().and_then(|limit| limit.videos));
    let audios = clips(&AUDIO_ROLES, known.as_ref().and_then(|limit| limit.audios));
    let mut takes: Vec<String> = Vec::new();
    if roles.contains(&"start_image".to_string()) || roles.contains(&"end_image".to_string()) {
        takes.push("frames".to_string());
    }
    if reference_role.is_some() {
        takes.push("references".to_string());
    }
    if videos.is_some() {
        takes.push("videos".to_string());
    }
    if audios.is_some() {
        takes.push("audios".to_string());
    }
    let modes: Vec<(String, Vec<String>)> = if mode.is_some() {
        chosen_modes(mode_parameter, &takes, params)
    } else {
        Vec::new()
    };
    let start_text = map_get(&texts, "start_image").unwrap_or("");
    let end_text = map_get(&texts, "end_image").unwrap_or("");
    let resolution = resolution_choice(&parameters);
    let background = parameters
        .iter()
        .find(|entry| entry.get("name") == Some(&Value::String("background".to_string())));
    let removes_background = parameters
        .iter()
        .any(|entry| entry.get("name") == Some(&Value::String("remove_bg".to_string())));
    let transparent = kind == "image"
        && (background
            .map(|record| strings_of(record.get("options")).contains(&"transparent".to_string()))
            .unwrap_or(false)
            || removes_background);
    let mode_option_choice: Option<OptionChoice> = if modes.is_empty() {
        None
    } else {
        let mode_text = mode.as_ref().map(|choice| choice.text.clone()).unwrap_or_default();
        let default = if mode.is_some() && modes.iter().any(|(value, _)| *value == mode_text) {
            mode_text
        } else {
            modes.first().map(|(value, _)| value.clone()).unwrap_or_default()
        };
        Some(OptionChoice {
            name: params.mode_option.clone(),
            kind: "choice".to_string(),
            values: modes.iter().map(|(value, _)| value.clone()).collect(),
            default,
            sent: modes
                .iter()
                .map(|(value, _)| (value.clone(), Value::String(value.clone())))
                .collect(),
        })
    };
    let mut reserved_extra: Vec<String> = Vec::new();
    if mode.is_some() {
        reserved_extra.push("mode".to_string());
    }
    if let Some(resolution) = &resolution {
        reserved_extra.push(resolution.param.clone());
    }
    let settings_parameters: Vec<Map<String, Value>> = parameters
        .iter()
        .filter(|entry| entry.get("required") != Some(&Value::String("required".to_string())))
        .cloned()
        .collect();
    let settings = option_choices(
        &settings_parameters,
        &reserved_extra,
        mode_option_choice,
        params,
    );
    let exclusive = contains_ci(start_text, "cannot be combined with reference")
        || (mode.as_ref().is_some_and(|choice| choice.text == "text-to-video")
            && reference_text.is_some()
            && !contains_ci(reference_text.as_deref().unwrap(), "image-to-video"));
    let mut plan = Map::new();
    let plan_reference_role: Option<String> = match &mode {
        Some(choice) if choice.references.is_none() && choice.frames.is_none() => None,
        _ => reference_role.clone(),
    };
    plan.insert(
        "referenceRole".to_string(),
        plan_reference_role.map_or(Value::Null, Value::String),
    );
    let plan_references = if mode.as_ref().is_some_and(|choice| choice.references.is_none()) {
        0.0
    } else {
        references
    };
    plan.insert("references".to_string(), number_value(plan_references));
    plan.insert(
        "start".to_string(),
        Value::Bool(
            roles.contains(&"start_image".to_string())
                && mode.as_ref().is_none_or(|choice| choice.frames.is_some()),
        ),
    );
    plan.insert(
        "end".to_string(),
        Value::Bool(
            roles.contains(&"end_image".to_string())
                && mode.as_ref().is_none_or(|choice| choice.frames.is_some()),
        ),
    );
    if let Some(total) = total {
        plan.insert("total".to_string(), number_value(total));
    }
    if exclusive {
        plan.insert("exclusive".to_string(), Value::Bool(true));
    }
    if contains_ci(end_text, "requires start_image") {
        plan.insert("endNeedsStart".to_string(), Value::Bool(true));
    }
    if let Some(mode) = &mode {
        let mut mode_record = Map::new();
        mode_record.insert("text".to_string(), Value::String(mode.text.clone()));
        mode_record.insert(
            "frames".to_string(),
            mode.frames.clone().map_or(Value::Null, Value::String),
        );
        mode_record.insert(
            "references".to_string(),
            mode.references.clone().map_or(Value::Null, Value::String),
        );
        plan.insert("mode".to_string(), Value::Object(mode_record));
    }
    if !modes.is_empty() {
        let mut modes_record = Map::new();
        for (value, inputs) in &modes {
            modes_record.insert(value.clone(), string_array(inputs));
        }
        plan.insert("modes".to_string(), Value::Object(modes_record));
    }
    if let Some((role, max)) = &videos {
        let mut entry = Map::new();
        entry.insert("role".to_string(), Value::String(role.clone()));
        entry.insert("max".to_string(), number_value(*max));
        plan.insert("videos".to_string(), Value::Object(entry));
    }
    if let Some((role, max)) = &audios {
        let mut entry = Map::new();
        entry.insert("role".to_string(), Value::String(role.clone()));
        entry.insert("max".to_string(), number_value(*max));
        plan.insert("audios".to_string(), Value::Object(entry));
    }
    if let Some(resolution) = &resolution {
        let mut entry = Map::new();
        entry.insert("param".to_string(), Value::String(resolution.param.clone()));
        entry.insert("values".to_string(), pairs_to_map(&resolution.values));
        plan.insert("resolution".to_string(), Value::Object(entry));
    }
    if transparent {
        let background_record: Map<String, Value> = if background
            .map(|record| strings_of(record.get("options")).contains(&"transparent".to_string()))
            .unwrap_or(false)
        {
            let mut entry = Map::new();
            entry.insert(
                "param".to_string(),
                Value::String("background".to_string()),
            );
            entry.insert(
                "opaque".to_string(),
                Value::Bool(
                    background
                        .map(|record| strings_of(record.get("options")).contains(&"opaque".to_string()))
                        .unwrap_or(false),
                ),
            );
            entry
        } else {
            let mut entry = Map::new();
            entry.insert(
                "param".to_string(),
                Value::String("remove_bg".to_string()),
            );
            entry
        };
        plan.insert("background".to_string(), Value::Object(background_record));
    }
    if !settings.options.is_empty() {
        plan.insert("options".to_string(), sent_to_map(&settings.sent));
    }
    if !settings.defaults.is_empty() {
        plan.insert("defaults".to_string(), pairs_to_map(&settings.defaults));
    }
    let name_text = text_of(item.get("name"));
    let trimmed_name = trim_ascii(&name_text);
    let name: String = {
        let sliced: String = trimmed_name.chars().take(160).collect();
        if sliced.is_empty() {
            id_name(&id)
        } else {
            sliced
        }
    };
    let maker_text = text_of(item.get("provider_name"));
    let trimmed_maker = trim_ascii(&maker_text);
    let maker: String = {
        let sliced: String = trimmed_maker.chars().take(120).collect();
        if sliced.is_empty() {
            "Higgsfield".to_string()
        } else {
            sliced
        }
    };
    let mut model = Map::new();
    model.insert(
        "id".to_string(),
        Value::String(format!("higgsfield-{id}")),
    );
    model.insert(
        "provider".to_string(),
        Value::String("higgsfield".to_string()),
    );
    model.insert("providerModel".to_string(), Value::String(id.clone()));
    model.insert("name".to_string(), Value::String(name));
    model.insert("maker".to_string(), Value::String(maker));
    model.insert("kinds".to_string(), string_array(&[kind.to_string()]));
    model.insert("aspects".to_string(), string_array(&aspects));
    model.insert("durations".to_string(), number_array(&durations));
    let resolutions: Vec<String> = resolution
        .as_ref()
        .map(|choice| choice.shown.iter().take(16).cloned().collect())
        .unwrap_or_default();
    model.insert("resolutions".to_string(), string_array(&resolutions));
    model.insert("transparent".to_string(), Value::Bool(transparent));
    if !settings.options.is_empty() {
        model.insert(
            "options".to_string(),
            Value::Array(settings.options.iter().map(option_to_value).collect()),
        );
    }
    if kind == "video" {
        let inputs: Vec<String> = params
            .media_inputs
            .iter()
            .filter(|input| takes.contains(input))
            .cloned()
            .collect();
        model.insert("inputs".to_string(), string_array(&inputs));
    }
    if kind == "video" && takes.contains(&"frames".to_string()) {
        let frame_count = if roles.contains(&"end_image".to_string()) {
            2
        } else {
            1
        };
        model.insert("frameCount".to_string(), Value::Number(frame_count.into()));
    }
    if !modes.is_empty() {
        let mode_values: Vec<Value> = modes
            .iter()
            .map(|(value, inputs)| {
                let mut entry = Map::new();
                entry.insert("value".to_string(), Value::String(value.clone()));
                entry.insert("inputs".to_string(), string_array(inputs));
                Value::Object(entry)
            })
            .collect();
        model.insert("modes".to_string(), Value::Array(mode_values));
    }
    let mut entry = Map::new();
    entry.insert("model".to_string(), Value::Object(model));
    entry.insert("plan".to_string(), Value::Object(plan));
    Value::Object(entry)
}

fn catalog_entry_op(request: &Value) -> Result<Value, String> {
    let item = match request.get("item") {
        Some(Value::Object(record)) => record.clone(),
        _ => return Err(invalid()),
    };
    let params = parse_params(request)?;
    let mut result = Map::new();
    result.insert("entry".to_string(), catalog_entry(&item, &params));
    Ok(Value::Object(result))
}

fn fixed_plan_op(request: &Value) -> Result<Value, String> {
    let model = match request.get("model") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let kind = match request.get("kind") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let plan: Map<String, Value> = match model.as_str() {
        "gpt_image_2_6" => {
            let mut record = Map::new();
            record.insert(
                "referenceRole".to_string(),
                Value::String("image_references".to_string()),
            );
            record.insert("references".to_string(), Value::Number(16.into()));
            record.insert("start".to_string(), Value::Bool(false));
            record.insert("end".to_string(), Value::Bool(false));
            let mut background = Map::new();
            background.insert(
                "param".to_string(),
                Value::String("background".to_string()),
            );
            background.insert("opaque".to_string(), Value::Bool(true));
            record.insert("background".to_string(), Value::Object(background));
            record
        }
        "nano_banana_pro" => {
            let mut record = Map::new();
            record.insert(
                "referenceRole".to_string(),
                Value::String("image_references".to_string()),
            );
            record.insert("references".to_string(), Value::Number(14.into()));
            record.insert("start".to_string(), Value::Bool(false));
            record.insert("end".to_string(), Value::Bool(false));
            record
        }
        "seedream_v5_pro" => {
            let mut record = Map::new();
            record.insert(
                "referenceRole".to_string(),
                Value::String("image_references".to_string()),
            );
            record.insert("references".to_string(), Value::Number(10.into()));
            record.insert("start".to_string(), Value::Bool(false));
            record.insert("end".to_string(), Value::Bool(false));
            let mut background = Map::new();
            background.insert(
                "param".to_string(),
                Value::String("remove_bg".to_string()),
            );
            record.insert("background".to_string(), Value::Object(background));
            record
        }
        "flux_3_image" => {
            let mut record = Map::new();
            record.insert(
                "referenceRole".to_string(),
                Value::String("image_references".to_string()),
            );
            record.insert("references".to_string(), Value::Number(10.into()));
            record.insert("start".to_string(), Value::Bool(false));
            record.insert("end".to_string(), Value::Bool(false));
            record
        }
        "seedance_2_0" => {
            let mut record = Map::new();
            record.insert(
                "referenceRole".to_string(),
                Value::String("image_references".to_string()),
            );
            record.insert("references".to_string(), Value::Number(9.into()));
            record.insert("start".to_string(), Value::Bool(true));
            record.insert("end".to_string(), Value::Bool(true));
            record.insert("total".to_string(), Value::Number(9.into()));
            let mut videos = Map::new();
            videos.insert(
                "role".to_string(),
                Value::String("video_references".to_string()),
            );
            videos.insert("max".to_string(), Value::Number(3.into()));
            record.insert("videos".to_string(), Value::Object(videos));
            let mut audios = Map::new();
            audios.insert(
                "role".to_string(),
                Value::String("audio_references".to_string()),
            );
            audios.insert("max".to_string(), Value::Number(3.into()));
            record.insert("audios".to_string(), Value::Object(audios));
            record
        }
        "kling4_0" => {
            let mut record = Map::new();
            record.insert(
                "referenceRole".to_string(),
                Value::String("image_references".to_string()),
            );
            record.insert("references".to_string(), Value::Number(10.into()));
            record.insert("start".to_string(), Value::Bool(true));
            record.insert("end".to_string(), Value::Bool(true));
            record.insert("total".to_string(), Value::Number(10.into()));
            let mut mode = Map::new();
            mode.insert(
                "text".to_string(),
                Value::String("text-to-video".to_string()),
            );
            mode.insert(
                "frames".to_string(),
                Value::String("image-to-video".to_string()),
            );
            mode.insert(
                "references".to_string(),
                Value::String("reference-to-video".to_string()),
            );
            record.insert("mode".to_string(), Value::Object(mode));
            record
        }
        "wan2_7" => {
            let mut record = Map::new();
            record.insert("referenceRole".to_string(), Value::Null);
            record.insert("references".to_string(), Value::Number(0.into()));
            record.insert("start".to_string(), Value::Bool(true));
            record.insert("end".to_string(), Value::Bool(true));
            record
        }
        _ => {
            let mut record = Map::new();
            record.insert("referenceRole".to_string(), Value::Null);
            record.insert("references".to_string(), Value::Number(0.into()));
            record.insert("start".to_string(), Value::Bool(kind == "video"));
            record.insert("end".to_string(), Value::Bool(kind == "video"));
            record
        }
    };
    let mut result = Map::new();
    result.insert("plan".to_string(), Value::Object(plan));
    Ok(Value::Object(result))
}

fn hf_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn hf_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn hf_strings(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    }
}

fn hf_whole(value: Option<&Value>) -> Option<Value> {
    match value {
        Some(number @ Value::Number(_)) => {
            let float = number.as_f64()?;
            if float.is_finite() && float.fract() == 0.0 && float > 0.0 {
                Some(number.clone())
            } else {
                None
            }
        }
        _ => None,
    }
}

fn hf_numbers(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter(|item| hf_whole(Some(item)).is_some())
            .cloned()
            .collect(),
        _ => Vec::new(),
    }
}

fn hf_range(min: &Value, max: &Value) -> Vec<Value> {
    let min_int = min.as_f64().unwrap_or(0.0) as i64;
    let max_int = max.as_f64().unwrap_or(0.0) as i64;
    if max_int >= min_int && max_int - min_int <= 120 {
        (min_int..=max_int).map(Value::from).collect()
    } else {
        Vec::new()
    }
}

fn hf_span(text: &str) -> Option<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '(' {
            let mut cursor = index + 1;
            let start = cursor;
            while cursor < chars.len() && chars[cursor].is_ascii_digit() {
                cursor += 1;
            }
            if cursor > start {
                let first: String = chars[start..cursor].iter().collect();
                let mut dash = cursor;
                while dash < chars.len() && chars[dash].is_whitespace() {
                    dash += 1;
                }
                if dash < chars.len() && chars[dash] == '-' {
                    let mut second_start = dash + 1;
                    while second_start < chars.len() && chars[second_start].is_whitespace() {
                        second_start += 1;
                    }
                    let end_start = second_start;
                    while second_start < chars.len() && chars[second_start].is_ascii_digit() {
                        second_start += 1;
                    }
                    if second_start > end_start && second_start < chars.len() && chars[second_start] == ')' {
                        let second: String = chars[end_start..second_start].iter().collect();
                        return Some((first, second));
                    }
                }
            }
        }
        index += 1;
    }
    None
}

fn hf_catalog_durations(request: &Value) -> Result<Value, String> {
    let all: Vec<Value> = match request.get("all") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let max = request.get("max").and_then(Value::as_i64).unwrap_or(64);
    let mut sorted: Vec<f64> = Vec::new();
    for item in &all {
        if let Some(number) = item.as_f64() {
            if !sorted.contains(&number) {
                sorted.push(number);
            }
        }
    }
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let to_values = |numbers: &[f64]| -> String {
        Value::Array(
            numbers
                .iter()
                .map(|number| {
                    if number.fract() == 0.0 && number.abs() < 9.0e15 {
                        Value::from(*number as i64)
                    } else {
                        serde_json::Number::from_f64(*number).map_or(Value::Null, Value::Number)
                    }
                })
                .collect(),
        )
        .to_string()
    };
    let max_usize = if max < 0 { 0 } else { max as usize };
    if sorted.len() <= max_usize {
        return hf_string_result(to_values(&sorted));
    }
    if max_usize < 2 {
        return hf_string_result(Value::Array(Vec::new()).to_string());
    }
    let step = (sorted.len() - 1) as f64 / (max_usize - 1) as f64;
    let mut kept_indices: Vec<usize> = Vec::new();
    for place in 0..max_usize {
        let index = (place as f64 * step).round() as usize;
        if !kept_indices.contains(&index) {
            kept_indices.push(index);
        }
    }
    let kept: Vec<f64> = sorted
        .iter()
        .enumerate()
        .filter(|(index, _)| kept_indices.contains(index))
        .map(|(_, number)| *number)
        .collect();
    hf_string_result(to_values(&kept))
}

fn hf_video_durations(request: &Value) -> Result<Value, String> {
    let item = request.get("item").and_then(Value::as_object).cloned().unwrap_or_default();
    let duration = request.get("duration").and_then(Value::as_object).cloned();
    if let Some(duration) = &duration {
        let options = hf_numbers(duration.get("options"));
        if !options.is_empty() {
            return hf_string_result(Value::Array(options).to_string());
        }
        let span = hf_span(&hf_text(duration, "description"));
        let min = hf_whole(duration.get("min")).or_else(|| {
            span.as_ref().and_then(|(first, _)| first.parse::<i64>().ok()).map(Value::from)
        });
        let max = hf_whole(duration.get("max"))
            .or_else(|| span.as_ref().and_then(|(_, second)| second.parse::<i64>().ok()).map(Value::from))
            .or_else(|| hf_whole(duration.get("default")));
        if let (Some(min), Some(max)) = (min, max) {
            return hf_string_result(Value::Array(hf_range(&min, &max)).to_string());
        }
    }
    let listed = hf_numbers(item.get("durations"));
    if !listed.is_empty() {
        return hf_string_result(Value::Array(listed).to_string());
    }
    let span_record = item.get("duration_range").and_then(Value::as_object).cloned();
    let min = span_record.as_ref().and_then(|record| hf_whole(record.get("min")));
    let max = span_record.as_ref().and_then(|record| hf_whole(record.get("max")));
    match (min, max) {
        (Some(min), Some(max)) => hf_string_result(Value::Array(hf_range(&min, &max)).to_string()),
        _ => hf_string_result("[]".to_string()),
    }
}

fn hf_option_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    name.chars().count() <= 64 && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn hf_is_option_value(value: &str) -> bool {
    !value.is_empty() && value.chars().count() <= 64
}

fn hf_option_choice(parameter: &Map<String, Value>) -> Option<Map<String, Value>> {
    let name = hf_text(parameter, "name");
    let values: Vec<Value> = match parameter.get("options") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let flags = !values.is_empty() && values.iter().all(|value| value.is_boolean());
    let type_text = hf_text(parameter, "type");
    let default_is_bool = parameter.get("default").map_or(false, Value::is_boolean);
    if type_text == "boolean" || default_is_bool || flags {
        let default_value = if parameter.get("default") == Some(&Value::Bool(true)) {
            "on"
        } else {
            "off"
        };
        let mut option = Map::new();
        option.insert("name".to_string(), Value::String(name));
        option.insert("kind".to_string(), Value::String("switch".to_string()));
        option.insert(
            "values".to_string(),
            Value::Array(vec![Value::String("off".to_string()), Value::String("on".to_string())]),
        );
        option.insert("default".to_string(), Value::String(default_value.to_string()));
        let mut sent = Map::new();
        sent.insert("off".to_string(), Value::Bool(false));
        sent.insert("on".to_string(), Value::Bool(true));
        let mut out = Map::new();
        out.insert("option".to_string(), Value::Object(option));
        out.insert("sent".to_string(), Value::Object(sent));
        return Some(out);
    }
    let mut listed: Vec<String> = Vec::new();
    for entry in &values {
        if let Some(text) = entry.as_str() {
            if !listed.contains(&text.to_string()) {
                listed.push(text.to_string());
            }
        }
    }
    if listed.len() != values.len() {
        return None;
    }
    let options: Vec<String> = listed
        .into_iter()
        .filter(|value| value != "custom" && value != "user")
        .collect();
    if options.len() < 2 {
        return None;
    }
    let fallback = hf_text(parameter, "default");
    if options.len() == 2 && options.iter().any(|value| value == "on") && options.iter().any(|value| value == "off") {
        let mut option = Map::new();
        option.insert("name".to_string(), Value::String(name));
        option.insert("kind".to_string(), Value::String("switch".to_string()));
        option.insert(
            "values".to_string(),
            Value::Array(vec![Value::String("off".to_string()), Value::String("on".to_string())]),
        );
        option.insert(
            "default".to_string(),
            Value::String(if fallback == "on" { "on".to_string() } else { "off".to_string() }),
        );
        let mut sent = Map::new();
        sent.insert("off".to_string(), Value::String("off".to_string()));
        sent.insert("on".to_string(), Value::String("on".to_string()));
        let mut out = Map::new();
        out.insert("option".to_string(), Value::Object(option));
        out.insert("sent".to_string(), Value::Object(sent));
        return Some(out);
    }
    let build_choice = |values_list: Vec<String>, chosen: String| -> Map<String, Value> {
        let mut option = Map::new();
        option.insert("name".to_string(), Value::String(name.clone()));
        option.insert("kind".to_string(), Value::String("choice".to_string()));
        option.insert(
            "values".to_string(),
            Value::Array(values_list.iter().map(|value| Value::String(value.clone())).collect()),
        );
        option.insert("default".to_string(), Value::String(chosen));
        let mut sent = Map::new();
        for value in &values_list {
            sent.insert(value.clone(), Value::String(value.clone()));
        }
        let mut out = Map::new();
        out.insert("option".to_string(), Value::Object(option));
        out.insert("sent".to_string(), Value::Object(sent));
        out
    };
    if name == "bitrate_mode" && options.iter().any(|value| value == "high") {
        if options.len() > 16 || !options.iter().all(|value| hf_is_option_value(value)) {
            return None;
        }
        return Some(build_choice(options, "high".to_string()));
    }
    let chosen = if options.contains(&fallback) {
        fallback.clone()
    } else {
        "auto".to_string()
    };
    let shown: Vec<String> = if options.contains(&chosen) {
        options.clone()
    } else {
        let mut shown = vec!["auto".to_string()];
        shown.extend(options.iter().cloned());
        shown
    };
    if shown.len() > 16 || !options.iter().all(|value| hf_is_option_value(value)) {
        return None;
    }
    Some(build_choice(shown, chosen))
}

const HF_RESERVED: [&str; 22] = [
    "model", "prompt", "count", "use_unlim", "get_cost", "medias", "aspect_ratio", "duration",
    "resolution", "quality", "background", "remove_bg", "is_inpaint", "multi_shots", "multi_shot_mode",
    "batch_size", "seed", "extension_mode", "draft_job_id", "output_format", "prompt_language", "folder_id",
];

fn hf_option_choices(request: &Value) -> Result<Value, String> {
    let parameters: Vec<Value> = match request.get("parameters") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    let reserved: Vec<String> = hf_strings(request.get("reserved"));
    let first = request.get("first").filter(|value| !value.is_null()).cloned();
    let mut options: Vec<Value> = Vec::new();
    let mut sent = Map::new();
    if let Some(first) = &first {
        if let Some(option) = first.get("option").cloned() {
            options.push(option);
        }
        if let Some(first_option) = first.get("option").and_then(Value::as_object) {
            let name = hf_text(first_option, "name");
            if let Some(sent_value) = first.get("sent").cloned() {
                sent.insert(name, sent_value);
            }
        }
    }
    let mut defaults = Map::new();
    for parameter in &parameters {
        let Some(record) = parameter.as_object() else {
            continue;
        };
        let name = hf_text(record, "name");
        if !hf_option_name_ok(&name)
            || HF_RESERVED.contains(&name.as_str())
            || reserved.contains(&name)
            || sent.contains_key(&name)
        {
            continue;
        }
        let Some(choice) = hf_option_choice(record) else {
            continue;
        };
        let choice_option = choice.get("option").cloned().unwrap_or(Value::Null);
        let default_value = choice_option
            .as_object()
            .and_then(|option| option.get("default"))
            .cloned()
            .unwrap_or(Value::Null);
        options.push(choice_option);
        if let Some(sent_value) = choice.get("sent").cloned() {
            sent.insert(name.clone(), sent_value);
        }
        if name == "bitrate_mode" && default_value == Value::String("high".to_string()) {
            defaults.insert(name.clone(), default_value);
        }
        if options.len() >= 16 {
            break;
        }
    }
    let mut out = Map::new();
    out.insert("options".to_string(), Value::Array(options));
    out.insert("sent".to_string(), Value::Object(sent));
    if !defaults.is_empty() {
        out.insert("defaults".to_string(), Value::Object(defaults));
    }
    hf_string_result(Value::Object(out).to_string())
}

fn hf_id_name(request: &Value) -> Result<Value, String> {
    let id = request.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let mut words: Vec<String> = Vec::new();
    for word in id.split(|ch: char| ch == '_' || ch == '-').filter(|word| !word.is_empty()) {
        let last_ends_digit = words
            .last()
            .map_or(false, |last| last.chars().next_back().map_or(false, |ch| ch.is_ascii_digit()));
        let word_all_digits = word.chars().all(|ch| ch.is_ascii_digit());
        if last_ends_digit && word_all_digits {
            let last = words.pop().unwrap_or_default();
            words.push(format!("{}.{}", last, word));
        } else {
            let mut capitalized = String::new();
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                capitalized.extend(first.to_uppercase());
                capitalized.push_str(chars.as_str());
            }
            words.push(capitalized);
        }
    }
    let joined = words.join(" ");
    hf_string_result(if joined.is_empty() { id } else { joined })
}

fn hf_size_option(option: &str) -> bool {
    let lower = option.to_lowercase();
    let numeric = |text: &str| -> bool {
        !text.is_empty()
            && text.matches('.').count() <= 1
            && text.chars().all(|ch| ch.is_ascii_digit() || ch == '.')
            && text.chars().next().map_or(false, |ch| ch.is_ascii_digit())
            && text.chars().last().map_or(false, |ch| ch.is_ascii_digit())
    };
    if let Some(prefix) = lower.strip_suffix('k') {
        return numeric(prefix);
    }
    if let Some(prefix) = lower.strip_suffix('p') {
        return prefix.chars().all(|ch| ch.is_ascii_digit()) && !prefix.is_empty();
    }
    false
}

fn hf_resolution_choice(request: &Value) -> Result<Value, String> {
    let parameters: Vec<Value> = match request.get("parameters") {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    };
    for name in ["resolution", "quality"] {
        let parameter = parameters.iter().find_map(|entry| {
            let record = entry.as_object()?;
            if hf_text(record, "name") == name {
                Some(record.clone())
            } else {
                None
            }
        });
        let Some(parameter) = parameter else {
            continue;
        };
        let options: Vec<String> = hf_strings(parameter.get("options"))
            .into_iter()
            .filter(|option| hf_size_option(option))
            .collect();
        if options.is_empty() {
            continue;
        }
        let fallback = hf_text(&parameter, "default");
        let ordered: Vec<String> = if options.contains(&fallback) {
            let mut ordered = vec![fallback.clone()];
            ordered.extend(options.iter().filter(|option| *option != &fallback).cloned());
            ordered
        } else {
            options.clone()
        };
        let canvas = |option: &str| -> String {
            if let Some(prefix) = option.strip_suffix('k') {
                format!("{}K", prefix)
            } else {
                option.to_string()
            }
        };
        let mut values = Map::new();
        for option in &ordered {
            values.insert(canvas(option), Value::String(option.clone()));
        }
        let mut out = Map::new();
        out.insert("param".to_string(), Value::String(name.to_string()));
        out.insert("values".to_string(), Value::Object(values));
        out.insert(
            "shown".to_string(),
            Value::Array(ordered.iter().map(|option| Value::String(canvas(option))).collect()),
        );
        return hf_string_result(Value::Object(out).to_string());
    }
    hf_string_result("null".to_string())
}

fn hf_mode_choice(request: &Value) -> Result<Value, String> {
    let parameter = request.get("parameter").and_then(Value::as_object).cloned();
    let options: Vec<String> = parameter
        .as_ref()
        .map_or_else(Vec::new, |record| hf_strings(record.get("options")));
    let contains = |name: &str| options.iter().any(|option| option == name);
    let build = |text: &str, frames_name: &str, refs_name: &str| -> String {
        let mut out = Map::new();
        out.insert("text".to_string(), Value::String(text.to_string()));
        out.insert(
            "frames".to_string(),
            if contains(frames_name) {
                Value::String(frames_name.to_string())
            } else {
                Value::Null
            },
        );
        out.insert(
            "references".to_string(),
            if contains(refs_name) {
                Value::String(refs_name.to_string())
            } else {
                Value::Null
            },
        );
        Value::Object(out).to_string()
    };
    if contains("text-to-video") {
        return hf_string_result(build("text-to-video", "image-to-video", "reference-to-video"));
    }
    if contains("t2v") {
        return hf_string_result(build("t2v", "omni_reference", "omni_reference"));
    }
    hf_string_result("null".to_string())
}

fn hf_mode_inputs(request: &Value) -> Result<Value, String> {
    let value = request.get("value").and_then(Value::as_str).unwrap_or("").to_lowercase();
    let takes: Vec<String> = hf_strings(request.get("takes"));
    let all: Vec<String> = hf_strings(request.get("allInputs"));
    let joined = |first: &str, second: &str| -> bool {
        value == first
            || value == format!("{}-{}", first, second)
            || value == format!("{}_{}", first, second)
            || value == format!("{}{}", first, second)
    };
    let matches_text = value == "t2v" || joined("text-to", "video") || joined("text", "to-video") || joined("text", "tovideo");
    let matches_frames = value == "i2v" || joined("image-to", "video") || joined("image", "to-video") || joined("image", "tovideo") || value.contains("frame");
    let matches_refs = value == "r2v" || joined("reference-to", "video") || joined("reference", "to-video") || joined("reference", "tovideo");
    let wanted: Option<Vec<String>> = if matches_text {
        Some(Vec::new())
    } else if matches_frames {
        Some(vec!["frames".to_string()])
    } else if matches_refs {
        Some(vec![
            "references".to_string(),
            "videos".to_string(),
            "audios".to_string(),
        ])
    } else if value.contains("omni") || value.contains("reference") {
        Some(all)
    } else {
        None
    };
    match wanted {
        Some(wanted) => {
            let filtered: Vec<String> = wanted.into_iter().filter(|input| takes.contains(input)).collect();
            hf_string_result(Value::Array(filtered.into_iter().map(Value::String).collect()).to_string())
        }
        None => hf_string_result("null".to_string()),
    }
}

fn hf_chosen_modes(request: &Value) -> Result<Value, String> {
    let parameter = request.get("parameter").and_then(Value::as_object).cloned();
    let options: Vec<String> = parameter
        .as_ref()
        .map_or_else(Vec::new, |record| hf_strings(record.get("options")));
    let takes: Vec<String> = hf_strings(request.get("takes"));
    let all: Vec<String> = hf_strings(request.get("allInputs"));
    let mut seen: Vec<String> = Vec::new();
    let mut modes: Vec<Value> = Vec::new();
    for value in &options {
        if seen.contains(value) {
            continue;
        }
        seen.push(value.clone());
        let inputs_request = serde_json::json!({ "value": value, "takes": takes, "allInputs": all });
        let inputs_text = match hf_mode_inputs(&inputs_request)? {
            result => result
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or("null")
                .to_string(),
        };
        if inputs_text == "null" {
            continue;
        }
        if !hf_is_option_value(value) {
            continue;
        }
        if modes.len() >= 16 {
            continue;
        }
        let inputs_value: Value = serde_json::from_str(&inputs_text).unwrap_or(Value::Null);
        let mut entry = Map::new();
        entry.insert("value".to_string(), Value::String(value.clone()));
        entry.insert("inputs".to_string(), inputs_value);
        modes.push(Value::Object(entry));
    }
    if modes.len() >= 2 {
        hf_string_result(Value::Array(modes).to_string())
    } else {
        hf_string_result("[]".to_string())
    }
}

fn hf_role_texts(request: &Value) -> Result<Value, String> {
    let description = request.get("description").and_then(Value::as_str).unwrap_or("").to_string();
    let stripped = {
        let lower = description.to_lowercase();
        if let Some(rest) = lower.strip_prefix("media roles:") {
            let byte_index = "media roles:".len();
            let after = &description[byte_index..];
            let _ = rest;
            after.trim_start().to_string()
        } else {
            description.clone()
        }
    };
    let mut out = Map::new();
    for part in stripped.split(" | ") {
        let trimmed = part.trim_start();
        let mut key_end = 0usize;
        for ch in trimmed.chars() {
            if ch.is_ascii_lowercase() || ch == '_' {
                key_end += ch.len_utf8();
            } else {
                break;
            }
        }
        if key_end == 0 {
            continue;
        }
        let key = &trimmed[..key_end];
        if !trimmed[key_end..].starts_with(|ch: char| ch.is_whitespace()) {
            continue;
        }
        let rest = trimmed[key_end..].trim_start();
        let Some(value) = rest.strip_prefix('\u{2014}') else {
            continue;
        };
        let value = value.trim_start();
        out.insert(key.to_string(), Value::String(value.to_string()));
    }
    hf_string_result(Value::Object(out).to_string())
}

fn hf_text_limit(request: &Value) -> Result<Value, String> {
    let value = match request.get("value") {
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    };
    if value.is_empty() {
        return hf_string_result("null".to_string());
    }
    let lower = value.to_lowercase();
    for needle in ["max", "at most", "up to"] {
        let mut from = 0usize;
        while let Some(found) = lower[from..].find(needle) {
            let start = from + found + needle.len();
            let after = &lower[start..];
            let trimmed = after.trim_start();
            let digits: String = trimmed.chars().take_while(|ch| ch.is_ascii_digit()).collect();
            if !digits.is_empty() {
                return hf_string_result(digits);
            }
            from = start;
            if from >= lower.len() {
                break;
            }
        }
    }
    hf_string_result("null".to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "catalogEntry" => catalog_entry_op(&request),
        "fixedPlan" => fixed_plan_op(&request),
        "optionChoice" => {
            let params = parse_params(&request)?;
            let parameter = request
                .get("parameter")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let rendered = match option_choice(parameter, &params) {
                Some(choice) => {
                    let mut sent = Map::new();
                    for (key, value) in &choice.sent {
                        sent.insert(key.clone(), value.clone());
                    }
                    serde_json::json!({ "option": option_to_value(&choice), "sent": Value::Object(sent) })
                }
                None => Value::Null,
            };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "catalogDurations" => hf_catalog_durations(&request),
        "videoDurations" => hf_video_durations(&request),
        "optionChoices" => hf_option_choices(&request),
        "idName" => hf_id_name(&request),
        "resolutionChoice" => hf_resolution_choice(&request),
        "modeChoice" => hf_mode_choice(&request),
        "modeInputs" => hf_mode_inputs(&request),
        "chosenModes" => hf_chosen_modes(&request),
        "roleTexts" => hf_role_texts(&request),
        "textLimit" => hf_text_limit(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_higgsfield_catalog_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_higgsfield_catalog_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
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
