use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

fn self_chat_limit(params: &Value) -> Result<Value, String> {
    let at = params.get("at").and_then(|entry| entry.as_i64()).unwrap_or(0);
    let is_cancel = params.get("isCancel").and_then(|entry| entry.as_bool()).unwrap_or(false);
    let spans: Vec<i64> = params
        .get("spans")
        .and_then(|entry| entry.as_array())
        .map(|array| array.iter().filter_map(|entry| entry.as_i64()).collect())
        .unwrap_or_default();
    let paused_until = params.get("pausedUntil").and_then(|entry| entry.as_i64()).unwrap_or(0);
    let span_ms = params.get("spanMs").and_then(|entry| entry.as_i64()).unwrap_or(0);
    if span_ms <= 0 {
        return Err("invalid spanMs".to_string());
    }
    let kept_ms = params.get("keptMs").and_then(|entry| entry.as_i64()).unwrap_or(0);
    let pause_ms = params.get("pauseMs").and_then(|entry| entry.as_i64()).unwrap_or(0);
    let windows: Vec<(i64, i64)> = params
        .get("windows")
        .and_then(|entry| entry.as_array())
        .map(|array| {
            array
                .iter()
                .filter_map(|pair| {
                    let pair = pair.as_array()?;
                    Some((pair.first()?.as_i64()?, pair.get(1)?.as_i64()?))
                })
                .collect()
        })
        .unwrap_or_default();
    let unchanged = |action: &str| json!({"action": action, "spans": spans, "pausedUntil": paused_until});
    if is_cancel {
        return Ok(unchanged("allow"));
    }
    if at < paused_until {
        return Ok(unchanged("paused"));
    }
    let span_of = |ms_ago: i64| (at - ms_ago).div_euclid(span_ms);
    let kept_floor = span_of(kept_ms);
    let mut next: Vec<i64> = spans.iter().copied().filter(|kept| *kept > kept_floor).collect();
    let span = at.div_euclid(span_ms);
    if !next.contains(&span) {
        next.push(span);
    }
    let over = windows.iter().any(|(window_ms, max_spans)| {
        let oldest = span_of(*window_ms);
        next.iter().filter(|kept| **kept > oldest).count() as i64 > *max_spans
    });
    if !over {
        return Ok(json!({"action": "allow", "spans": next, "pausedUntil": paused_until}));
    }
    Ok(json!({"action": "pause", "spans": [], "pausedUntil": at + pause_ms}))
}

const CHUNK_FENCE: &str = "```";

fn js_trim_char(ch: char) -> bool {
    matches!(ch, '\t'..='\r' | ' ' | '\u{00a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

fn is_line_terminator(ch: char) -> bool {
    matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn replace_links(chars: &[char]) -> Vec<char> {
    let mut out: Vec<char> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let bracket = if chars[index] == '!' && chars.get(index + 1) == Some(&'[') {
            index + 1
        } else if chars[index] == '[' {
            index
        } else {
            out.push(chars[index]);
            index += 1;
            continue;
        };
        let mut label_end = None;
        let mut cursor = bracket + 1;
        while cursor < chars.len() {
            if chars[cursor] == ']' {
                label_end = Some(cursor);
                break;
            }
            cursor += 1;
        }
        let mut matched = false;
        if let Some(end) = label_end
            && end > bracket + 1
            && chars.get(end + 1) == Some(&'(')
        {
            let url_start = end + 2;
            let mut url_end = url_start;
            while url_end < chars.len() && !js_trim_char(chars[url_end]) && chars[url_end] != ')' {
                url_end += 1;
            }
            if url_end > url_start && url_end < chars.len() && chars[url_end] == ')' {
                let label: String = chars[bracket + 1..end].iter().collect();
                let url: String = chars[url_start..url_end].iter().collect();
                if label == url {
                    out.extend(url.chars());
                } else {
                    out.extend(format!("{label} ({url})").chars());
                }
                index = url_end + 1;
                matched = true;
            }
        }
        if !matched {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

fn replace_paired(
    chars: &[char],
    is_opener: &dyn Fn(&[char], usize) -> Option<char>,
    placeholder: Option<char>,
) -> Vec<char> {
    let mut out: Vec<char> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let Some(delim) = is_opener(chars, index) else {
            out.push(chars[index]);
            index += 1;
            continue;
        };
        let mut found = None;
        let mut cursor = index + 2;
        while cursor < chars.len() {
            if is_line_terminator(chars[cursor]) {
                break;
            }
            if cursor >= index + 3 && chars[cursor] == delim && chars.get(cursor + 1) == Some(&delim) {
                found = Some(cursor);
                break;
            }
            cursor += 1;
        }
        match found {
            Some(end) => {
                match placeholder {
                    Some(mark) => {
                        out.push(mark);
                        out.extend(&chars[index + 2..end]);
                        out.push(mark);
                    }
                    None => {
                        out.push(delim);
                        out.extend(&chars[index + 2..end]);
                        out.push(delim);
                    }
                }
                index = end + 2;
            }
            None => {
                out.push(chars[index]);
                index += 1;
            }
        }
    }
    out
}

fn replace_italic(chars: &[char]) -> Vec<char> {
    fn is_word(ch: char) -> bool {
        ch.is_ascii_alphanumeric() || ch == '_'
    }
    let mut out: Vec<char> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] != '*' {
            out.push(chars[index]);
            index += 1;
            continue;
        }
        let prev_ok = index == 0 || (!is_word(chars[index - 1]) && chars[index - 1] != '*');
        if !prev_ok || index + 1 >= chars.len() || js_trim_char(chars[index + 1]) {
            out.push('*');
            index += 1;
            continue;
        }
        let mut found = None;
        let mut cursor = index + 2;
        while cursor < chars.len() {
            if chars[cursor] == '\n' {
                break;
            }
            if chars[cursor] == '*' {
                if cursor + 1 >= chars.len() || !is_word(chars[cursor + 1]) {
                    found = Some(cursor);
                }
                break;
            }
            cursor += 1;
        }
        match found {
            Some(end) => {
                out.push('_');
                out.extend(&chars[index + 1..end]);
                out.push('_');
                index = end + 1;
            }
            None => {
                out.push('*');
                index += 1;
            }
        }
    }
    out
}

fn inline_text(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let chars = replace_links(&chars);
    let chars = replace_paired(
        &chars,
        &|current: &[char], at: usize| {
            if current[at] == '*' && current.get(at + 1) == Some(&'*') {
                Some('*')
            } else if current[at] == '_' && current.get(at + 1) == Some(&'_') {
                Some('_')
            } else {
                None
            }
        },
        Some('\u{e00f}'),
    );
    let chars = replace_italic(&chars);
    let chars = replace_paired(
        &chars,
        &|current: &[char], at: usize| {
            if current[at] == '~' && current.get(at + 1) == Some(&'~') {
                Some('~')
            } else {
                None
            }
        },
        None,
    );
    chars
        .iter()
        .map(|ch| if *ch == '\u{e00f}' { '*' } else { *ch })
        .collect()
}

fn inline_line(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut spaces = 0;
    while spaces < chars.len() && js_trim_char(chars[spaces]) {
        spaces += 1;
    }
    let mut hashes = 0;
    while spaces + hashes < chars.len() && chars[spaces + hashes] == '#' {
        hashes += 1;
    }
    let heading =
        spaces <= 3 && (1..=6).contains(&hashes) && chars.get(spaces + hashes).map(|ch| js_trim_char(*ch)).unwrap_or(false);
    let body: Vec<char> = if heading {
        let mut start = spaces + hashes;
        while start < chars.len() && js_trim_char(chars[start]) {
            start += 1;
        }
        chars[start..].to_vec()
    } else {
        chars.clone()
    };
    let mut converted = String::new();
    let mut segment_start = 0;
    let mut index = 0;
    while index < body.len() {
        if body[index] == '`'
            && let Some(relative) = body[index + 1..].iter().position(|ch| *ch == '`')
        {
            let end = index + 1 + relative;
            if end > index + 1 {
                if segment_start < index {
                    let segment: String = body[segment_start..index].iter().collect();
                    converted.push_str(&inline_text(&segment));
                }
                converted.extend(&body[index..=end]);
                index = end + 1;
                segment_start = index;
                continue;
            }
        }
        index += 1;
    }
    if segment_start < body.len() {
        let segment: String = body[segment_start..].iter().collect();
        converted.push_str(&inline_text(&segment));
    }
    let bullet_chars: Vec<char> = converted.chars().collect();
    let mut leading = 0;
    while leading < bullet_chars.len() && js_trim_char(bullet_chars[leading]) {
        leading += 1;
    }
    let bulleted = if leading < bullet_chars.len() && (bullet_chars[leading] == '*' || bullet_chars[leading] == '+') {
        let mut cursor = leading + 1;
        let mut space_count = 0;
        while cursor < bullet_chars.len() && js_trim_char(bullet_chars[cursor]) {
            cursor += 1;
            space_count += 1;
        }
        if space_count > 0 {
            let mut text: String = bullet_chars[..leading].iter().collect();
            text.push('•');
            text.push(' ');
            text.extend(&bullet_chars[cursor..]);
            text
        } else {
            converted.clone()
        }
    } else {
        converted.clone()
    };
    if heading {
        format!("*{}*", bulleted.trim_matches(|ch: char| js_trim_char(ch)))
    } else {
        bulleted
    }
}

fn whats_app_text(markdown: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_fence = false;
    for line in markdown.split('\n') {
        if line.trim_start_matches(|ch: char| js_trim_char(ch)).starts_with(CHUNK_FENCE) {
            in_fence = !in_fence;
            out.push(CHUNK_FENCE.to_string());
            continue;
        }
        out.push(if in_fence { line.to_string() } else { inline_line(line) });
    }
    out.join("\n")
}

fn param_strings(params: &Value, key: &str) -> Vec<String> {
    params
        .get(key)
        .and_then(|entry| entry.as_array())
        .map(|array| array.iter().filter_map(|entry| entry.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default()
}

fn param_bool(params: &Value, key: &str) -> bool {
    params.get(key).and_then(|entry| entry.as_bool()).unwrap_or(false)
}

fn param_opt_string(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(|entry| entry.as_str()).map(|text| text.to_string())
}

fn number_forms(number: &str) -> Vec<String> {
    let digits: Vec<char> = number.chars().collect();
    let all_digits = !digits.is_empty() && digits.iter().all(|ch| ch.is_ascii_digit());
    if all_digits && number.starts_with("55") {
        let area_ok = digits.get(2).map(|ch| ('1'..='9').contains(ch)).unwrap_or(false)
            && digits.get(3).map(|ch| ('1'..='9').contains(ch)).unwrap_or(false);
        if area_ok && digits.len() == 13 && digits[4] == '9' && ('6'..='9').contains(&digits[5]) {
            let area: String = digits[2..4].iter().collect();
            let local: String = digits[5..].iter().collect();
            return vec![number.to_string(), format!("55{area}{local}")];
        }
        if area_ok && digits.len() == 12 && ('6'..='9').contains(&digits[4]) {
            let area: String = digits[2..4].iter().collect();
            let local: String = digits[4..].iter().collect();
            return vec![number.to_string(), format!("55{area}9{local}")];
        }
    }
    if all_digits && number.starts_with("52") {
        if digits.len() == 13 && digits[2] == '1' && ('2'..='9').contains(&digits[3]) {
            let local: String = digits[3..].iter().collect();
            return vec![number.to_string(), format!("52{local}")];
        }
        if digits.len() == 12 && ('2'..='9').contains(&digits[2]) {
            let local: String = digits[2..].iter().collect();
            return vec![number.to_string(), format!("521{local}")];
        }
    }
    vec![number.to_string()]
}

fn any_form_in(number: &str, set: &[String]) -> bool {
    number_forms(number).iter().any(|form| set.iter().any(|entry| entry == form))
}

fn sender_decision(params: &Value) -> Result<Value, String> {
    let rules = params.get("rules").cloned().unwrap_or(Value::Null);
    let facts = params.get("facts").cloned().unwrap_or(Value::Null);
    let own_number = param_bool(&rules, "ownNumber");
    let contacts = param_strings(&rules, "contacts");
    let groups = param_strings(&rules, "groups");
    let read_only = param_strings(&rules, "readOnly");
    let is_group = param_bool(&facts, "isGroup");
    let chat_jid = param_opt_string(&facts, "chatJid").unwrap_or_default();
    let author_number = param_opt_string(&facts, "authorNumber");
    let contact_number = param_opt_string(&facts, "contactNumber");
    let is_self_chat = param_bool(&facts, "isSelfChat");
    let from_me = param_bool(&facts, "fromMe");
    let decision = if is_self_chat {
        "allow"
    } else {
        let allowed_group = is_group && groups.contains(&chat_jid);
        let allowed_contact = !is_group
            && contact_number.as_deref().map(|number| any_form_in(number, &contacts)).unwrap_or(false);
        if from_me {
            if allowed_group || allowed_contact { "save" } else { "ignore" }
        } else if is_group {
            if !allowed_group {
                "ignore"
            } else if read_only.contains(&chat_jid) {
                "save"
            } else {
                "allow"
            }
        } else if let Some(author) = author_number.as_deref() {
            if any_form_in(author, &contacts) {
                if any_form_in(author, &read_only) { "save" } else { "allow" }
            } else if own_number {
                "ignore"
            } else {
                "pair"
            }
        } else {
            "ignore"
        }
    };
    Ok(json!({"type": decision}))
}

fn every_message(params: &Value) -> Result<Value, String> {
    let rules = params.get("rules").cloned().unwrap_or(Value::Null);
    let group_jid = param_opt_string(params, "groupJid").unwrap_or_default();
    let every = param_strings(&rules, "everyMessage");
    let read_only = param_strings(&rules, "readOnly");
    let value = every.contains(&group_jid) && !read_only.contains(&group_jid);
    Ok(json!({"value": value}))
}

fn is_read_only_chat(params: &Value) -> Result<Value, String> {
    let rules = params.get("rules").cloned().unwrap_or(Value::Null);
    let chat_jid = param_opt_string(params, "chatJid").unwrap_or_default();
    let read_only = param_strings(&rules, "readOnly");
    let mut parts = chat_jid.split('@');
    let user = parts.next().unwrap_or_default();
    let domain = parts.next().unwrap_or_default();
    let value = if domain == "g.us" {
        read_only.contains(&chat_jid)
    } else {
        let number = user.split(':').next().unwrap_or_default();
        any_form_in(number, &read_only)
    };
    Ok(json!({"value": value}))
}

fn mention_numbers(text: &str) -> Vec<String> {
    fn is_word(ch: char) -> bool {
        ch.is_ascii_alphanumeric() || ch == '_'
    }
    let chars: Vec<char> = text.chars().collect();
    let mut prose: Vec<char> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index..].starts_with(&['`', '`', '`']) {
            let mut cursor = index + 3;
            let mut end = chars.len();
            while cursor + 2 < chars.len() {
                if chars[cursor] == '`' && chars[cursor + 1] == '`' && chars[cursor + 2] == '`' {
                    end = cursor + 3;
                    break;
                }
                cursor += 1;
            }
            index = end;
            continue;
        }
        if chars[index] == '`'
            && let Some(relative) = chars[index + 1..].iter().position(|ch| *ch == '`')
        {
            let close = index + 1 + relative;
            if close > index + 1 && !chars[index + 1..close].contains(&'\n') {
                index = close + 1;
                continue;
            }
        }
        prose.push(chars[index]);
        index += 1;
    }
    let mut numbers: Vec<String> = Vec::new();
    let mut at = 0;
    while at < prose.len() {
        if prose[at] == '@'
            && (at == 0 || (!is_word(prose[at - 1]) && prose[at - 1] != '@'))
        {
            let start = at + 1;
            let mut end = start;
            while end < prose.len() && prose[end].is_ascii_digit() {
                end += 1;
            }
            let run = end - start;
            if (5..=20).contains(&run) && (end == prose.len() || !is_word(prose[end])) {
                let number: String = prose[start..end].iter().collect();
                if !numbers.contains(&number) {
                    numbers.push(number);
                }
                at = end;
                continue;
            }
        }
        at += 1;
    }
    numbers
}

fn opt_field(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(|entry| entry.as_str()).map(|text| text.to_string())
}

fn trim_js(text: &str) -> &str {
    text.trim_matches(js_trim_char)
}

fn message_text(params: &Value) -> Result<Value, String> {
    let contacts_text = opt_field(params, "contactsText").unwrap_or_default();
    let selected = ["conversation", "extendedText", "imageCaption", "videoCaption", "documentCaption"]
        .iter()
        .find_map(|key| opt_field(params, key))
        .unwrap_or(contacts_text);
    Ok(json!({"text": trim_js(&selected)}))
}

fn context_kind(params: &Value) -> Result<Value, String> {
    let kinds = ["extendedText", "image", "video", "document", "audio", "contact", "contactsArray"];
    let found = kinds.iter().find(|key| param_bool(params, key));
    Ok(json!({"kind": found}))
}

fn with_mentions_text(params: &Value) -> Result<Value, String> {
    let mut result = param_opt_string(params, "text").unwrap_or_default();
    if let Some(mentions) = params.get("mentions").and_then(|entry| entry.as_array()) {
        for mention in mentions {
            let Some(user) = opt_field(mention, "user") else { continue };
            if user.is_empty() {
                continue;
            }
            if param_bool(mention, "isMe") {
                result = result.replace(&format!("@{user}"), "");
            }
        }
    }
    let mut collapsed = String::with_capacity(result.len());
    let mut run_count = 0usize;
    let mut run_char = ' ';
    let flush_run = |out: &mut String, count: usize, ch: char| {
        if count == 1 {
            out.push(ch);
        } else if count >= 2 {
            out.push(' ');
        }
    };
    for ch in result.chars() {
        if js_trim_char(ch) {
            if run_count == 0 {
                run_char = ch;
            }
            run_count += 1;
        } else {
            flush_run(&mut collapsed, run_count, run_char);
            run_count = 0;
            collapsed.push(ch);
        }
    }
    flush_run(&mut collapsed, run_count, run_char);
    Ok(json!({"text": trim_js(&collapsed)}))
}

fn dedup_key(params: &Value) -> Result<Value, String> {
    let chat = opt_field(params, "chat");
    let id = opt_field(params, "id");
    let key = match (&chat, &id) {
        (Some(chat), Some(id)) if !chat.is_empty() && !id.is_empty() => Some(format!("{chat}:{id}")),
        _ => None,
    };
    Ok(json!({"key": key}))
}

fn contact_value(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut step1: Vec<char> = Vec::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() && (chars[i + 1] == 'n' || chars[i + 1] == 'N') {
            step1.push(' ');
            i += 2;
        } else {
            step1.push(chars[i]);
            i += 1;
        }
    }
    let mut step2: Vec<char> = Vec::with_capacity(step1.len());
    let mut j = 0;
    while j < step1.len() {
        if step1[j] == '\\' && j + 1 < step1.len() && (step1[j + 1] == ',' || step1[j + 1] == ';' || step1[j + 1] == '\\') {
            step2.push(step1[j + 1]);
            j += 2;
        } else {
            step2.push(step1[j]);
            j += 1;
        }
    }
    let mut collapsed = String::new();
    let mut in_run = false;
    for ch in step2 {
        if js_trim_char(ch) {
            if !in_run {
                collapsed.push(' ');
                in_run = true;
            }
        } else {
            in_run = false;
            collapsed.push(ch);
        }
    }
    let trimmed = collapsed.trim_matches(|ch: char| js_trim_char(ch));
    let units: Vec<u16> = trimmed.encode_utf16().take(128).collect();
    String::from_utf16_lossy(&units)
}

fn unfold_vcard(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\r' && chars.get(i + 1) == Some(&'\n') && matches!(chars.get(i + 2), Some(' ') | Some('\t')) {
            i += 3;
        } else if chars[i] == '\n' && matches!(chars.get(i + 1), Some(' ') | Some('\t')) {
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn vcard_fields(vcard: Option<String>) -> (String, Vec<String>) {
    let unfolded = unfold_vcard(vcard.as_deref().unwrap_or_default());
    let pieces: Vec<&str> = unfolded.split('\n').collect();
    let last = pieces.len().saturating_sub(1);
    let mut full_name = String::new();
    let mut structured_name = String::new();
    let mut phones: Vec<String> = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        let line = if index < last { piece.strip_suffix('\r').unwrap_or(piece) } else { piece };
        let Some(colon) = line.find(':') else { continue };
        let key_part = &line[..colon];
        let first_segment = key_part.split(';').next().unwrap_or_default();
        let key_raw = first_segment.rsplit('.').next().unwrap_or_default();
        let key = key_raw.trim_matches(|ch: char| js_trim_char(ch)).to_uppercase();
        let value = contact_value(&line[colon + 1..]);
        if value.is_empty() {
            continue;
        }
        match key.as_str() {
            "FN" => {
                if full_name.is_empty() {
                    full_name = value;
                }
            }
            "N" => {
                if structured_name.is_empty() {
                    structured_name = contact_value(&value.replace(';', " "));
                }
            }
            "TEL" if phones.len() < 5 => {
                let stripped = if value.get(..4).is_some_and(|prefix| prefix.eq_ignore_ascii_case("tel:")) {
                    &value[4..]
                } else {
                    value.as_str()
                };
                phones.push(stripped.trim_matches(|ch: char| js_trim_char(ch)).to_string());
            }
            _ => {}
        }
    }
    let name = if !full_name.is_empty() { full_name } else { structured_name };
    let phones = phones.into_iter().filter(|phone| !phone.is_empty()).collect();
    (name, phones)
}

fn contacts_text(params: &Value) -> Result<Value, String> {
    let contacts = params.get("contacts").and_then(|entry| entry.as_array()).cloned().unwrap_or_default();
    let lines: Vec<String> = contacts.iter().take(20).map(|contact| {
        let (card_name, phones) = vcard_fields(opt_field(contact, "vcard"));
        let display = contact_value(opt_field(contact, "displayName").as_deref().unwrap_or_default());
        let name = if !display.is_empty() { display } else { card_name };
        let phones_text = phones.join(", ");
        let mut parts: Vec<&str> = Vec::new();
        if !name.is_empty() {
            parts.push(&name);
        }
        if !phones_text.is_empty() {
            parts.push(&phones_text);
        }
        let details = parts.join(" ");
        if details.is_empty() {
            "[Contact]".to_string()
        } else {
            format!("[Contact: {details}]")
        }
    }).collect();
    Ok(json!({"text": lines.join("\n")}))
}

const SAVED_NAME_BYTES: usize = 200;

fn saved_name_part(params: &Value) -> Result<Value, String> {
    let name = params.get("name").and_then(|entry| entry.as_str()).unwrap_or_default();
    let mut collapsed = String::new();
    let mut in_run = false;
    for ch in name.chars() {
        if ch.is_alphanumeric() || ch == '.' || ch == '_' || ch == '-' {
            collapsed.push(ch);
            in_run = false;
        } else if !in_run {
            collapsed.push('_');
            in_run = true;
        }
    }
    let stripped = collapsed.trim_start_matches(['.', '_']);
    let kept = stripped
        .char_indices()
        .rev()
        .take(100)
        .take_while(|(index, _)| stripped.len() - index <= SAVED_NAME_BYTES)
        .last()
        .map_or("", |(index, _)| &stripped[index..]);
    Ok(json!({"name": kept}))
}

fn file_extension(params: &Value) -> Result<Value, String> {
    let fallback = opt_field(params, "fallback").unwrap_or_default();
    let subtype = opt_field(params, "mimeType").and_then(|mime| {
        mime.split(';')
            .next()
            .and_then(|segment| segment.split('/').nth(1))
            .map(|part| trim_js(part).to_string())
    });
    let result = match subtype {
        Some(subtype)
            if !subtype.is_empty()
                && subtype.chars().count() <= 12
                && subtype
                    .chars()
                    .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '.' || ch == '+' || ch == '-') =>
        {
            subtype.replacen("jpeg", "jpg", 1)
        }
        _ => fallback,
    };
    Ok(json!({"extension": result}))
}

fn first_copy_id(params: &Value) -> Result<Value, String> {
    let levels = params.get("levels").and_then(|entry| entry.as_array()).cloned().unwrap_or_default();
    for level in &levels {
        if param_bool(level, "secondUpload") {
            return Ok(json!({"id": opt_field(level, "parentId")}));
        }
    }
    Ok(json!({"id": Value::Null}))
}

fn saved_change(params: &Value) -> Result<Value, String> {
    let kind = params.get("type").and_then(|entry| entry.as_i64());
    let revoke = params.get("revokeType").and_then(|entry| entry.as_i64());
    let edit = params.get("editType").and_then(|entry| entry.as_i64());
    Ok(json!({"saved": kind.is_some() && (kind == revoke || kind == edit)}))
}

fn thread_key_of(params: &Value) -> Result<Value, String> {
    let base = opt_field(params, "replyThreadId").unwrap_or_else(|| "dm".to_string());
    let first = base.split(':').next().unwrap_or_default();
    Ok(json!({"threadKey": first}))
}

fn quote_id_of(params: &Value) -> Result<Value, String> {
    let Some(reply) = opt_field(params, "replyThreadId") else {
        return Ok(json!({"quoteId": Value::Null}));
    };
    let mut parts = reply.split(':');
    let thread_key = parts.next().unwrap_or_default();
    let reply_to = parts.next().unwrap_or_default();
    if !reply_to.is_empty() {
        return Ok(json!({"quoteId": reply_to}));
    }
    if !thread_key.is_empty() && thread_key != "dm" {
        return Ok(json!({"quoteId": thread_key}));
    }
    Ok(json!({"quoteId": Value::Null}))
}

fn directions(params: &Value) -> Result<Value, String> {
    let own_chat = param_bool(params, "ownChat");
    let own_number = opt_field(params, "ownNumber");
    let author_ids = param_strings(params, "authorIds");
    let values: Vec<Value> = author_ids
        .iter()
        .map(|author| {
            if own_chat || author.is_empty() {
                Value::Null
            } else if own_number.as_deref() == Some(author.as_str()) {
                json!("outgoing")
            } else {
                json!("incoming")
            }
        })
        .collect();
    Ok(json!({"directions": values}))
}

fn masked_number(params: &Value) -> Result<Value, String> {
    let number = opt_field(params, "number").unwrap_or_default();
    let units: Vec<u16> = number.encode_utf16().collect();
    if units.len() <= 4 {
        return Ok(json!({"masked": number}));
    }
    let bullets = "•".repeat(units.len() - 4);
    let tail = String::from_utf16_lossy(&units[units.len() - 4..]);
    Ok(json!({"masked": format!("+{bullets}{tail}")}))
}

fn dispatch(method: &str, params: Value) -> Result<Value, String> {
    match method {
        "selfChatLimit" => self_chat_limit(&params),
        "senderDecision" => sender_decision(&params),
        "everyMessage" => every_message(&params),
        "isReadOnlyChat" => is_read_only_chat(&params),
        "numberForms" => Ok(json!({"forms": number_forms(params.get("number").and_then(|entry| entry.as_str()).unwrap_or_default())})),
        "whatsAppText" => {
            let markdown = params.get("markdown").and_then(|entry| entry.as_str()).unwrap_or_default();
            Ok(json!({"text": whats_app_text(markdown)}))
        }
        "messageText" => message_text(&params),
        "contextKind" => context_kind(&params),
        "withMentionsText" => with_mentions_text(&params),
        "dedupKey" => dedup_key(&params),
        "contactsText" => contacts_text(&params),
        "fileExtension" => file_extension(&params),
        "firstCopyId" => first_copy_id(&params),
        "savedChange" => saved_change(&params),
        "threadKeyOf" => thread_key_of(&params),
        "quoteIdOf" => quote_id_of(&params),
        "directions" => directions(&params),
        "maskedNumber" => masked_number(&params),
        "savedNamePart" => saved_name_part(&params),
        "mentionNumbers" => {
            let text = params.get("text").and_then(|entry| entry.as_str()).unwrap_or_default();
            Ok(json!({"numbers": mention_numbers(text)}))
        }
        other => Err(format!("unknown method {other}")),
    }
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    {
        let mut out = stdout.lock();
        let _ = writeln!(out, "{{\"kind\":\"ready\"}}");
        let _ = out.flush();
    }
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(request) = serde_json::from_str::<Value>(&line) else { continue };
        let id = request.get("id").and_then(|value| value.as_u64()).unwrap_or(0);
        let method = request.get("method").and_then(|value| value.as_str()).unwrap_or_default().to_string();
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let answer = match dispatch(&method, params) {
            Ok(result) => json!({"id": id, "result": result}),
            Err(message) => json!({"id": id, "error": {"message": message}}),
        };
        let mut out = stdout.lock();
        let _ = writeln!(out, "{answer}");
        let _ = out.flush();
    }
}
