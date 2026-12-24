use serde_json::{Map, Value, json};

const WHATSAPP_HISTORY_KEEP_MS: f64 = 90.0 * 24.0 * 60.0 * 60.0 * 1000.0;
const WHATSAPP_APPEND_GRACE_MS: f64 = 60_000.0;
const WHATSAPP_HELD_MAX_AGE_MS: f64 = 20.0 * 60_000.0;
const WHATSAPP_DAILY_KEEP_MS: f64 = 86_400_000.0;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn text_string(input: &Map<String, Value>, key: &str) -> Option<String> {
    input.get(key).and_then(Value::as_str).map(str::to_string)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key) == Some(&Value::Bool(true))
}

fn string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn finite_number(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|item| item.is_finite())
}

fn finite_field(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    finite_number(input.get(key)).ok_or_else(invalid)
}

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

fn js_trim(value: &str) -> &str {
    value.trim_matches(is_js_space)
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|item| item != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn branch_value(value: Option<&Value>) -> Value {
    value.cloned().unwrap_or(Value::Null)
}

fn normalize_message_content(content: &Value) -> Option<Value> {
    if !js_truthy(Some(content)) {
        return None;
    }
    let mut current = content.clone();
    let wrappers = [
        "ephemeralMessage",
        "viewOnceMessage",
        "documentWithCaptionMessage",
        "viewOnceMessageV2",
        "viewOnceMessageV2Extension",
        "editedMessage",
        "associatedChildMessage",
        "groupStatusMessage",
        "groupStatusMessageV2",
    ];
    for _ in 0..5 {
        let inner = wrappers.iter().find_map(|key| {
            current
                .get(*key)
                .filter(|value| js_truthy(Some(value)))
                .cloned()
        });
        let Some(inner) = inner else {
            break;
        };
        let next = inner.get("message").cloned().unwrap_or(Value::Null);
        if !js_truthy(Some(&next)) {
            return None;
        }
        current = next;
    }
    Some(current)
}

fn jid_normalized_user(jid: &str) -> String {
    let Some(at) = jid.find('@') else {
        return String::new();
    };
    let server = &jid[at + 1..];
    let combined = &jid[..at];
    let user_agent = combined.split(':').next().unwrap_or("");
    let user = user_agent.split('_').next().unwrap_or("");
    let normalized_server = if server == "c.us" {
        "s.whatsapp.net"
    } else {
        server
    };
    format!("{user}@{normalized_server}")
}

fn user_of_jid(jid: &str) -> Option<String> {
    if jid.is_empty() {
        return None;
    }
    let user = match jid.split_once('@') {
        Some((before, _)) => before.split(':').next().unwrap_or(""),
        None => jid.split(':').next().unwrap_or(""),
    };
    if user.is_empty() {
        None
    } else {
        Some(user.to_string())
    }
}

fn user_jid(number: &str) -> String {
    format!("{number}@s.whatsapp.net")
}

fn is_me(user: Option<&str>, number: &str, lid: Option<&str>) -> bool {
    match user {
        None => false,
        Some(user_text) => {
            user_text == number
                || lid.is_some_and(|lid_text| format!("{user_text}@lid") == lid_text)
        }
    }
}

fn is_me_jid(jid: &str, number: &str, lid: Option<&str>) -> bool {
    let Some(user) = user_of_jid(jid) else {
        return false;
    };
    is_me(Some(&user), number, lid)
}

fn is_lid_user(jid: &str) -> bool {
    jid.ends_with("@lid")
}

fn is_pn_user(jid: &str) -> bool {
    jid.ends_with("@s.whatsapp.net")
}

fn is_digit(ch: char) -> bool {
    ch.is_ascii_digit()
}

fn brazil_form(number: &str) -> Option<String> {
    let chars: Vec<char> = number.chars().collect();
    if !chars.iter().all(|ch| is_digit(*ch)) {
        return None;
    }
    if chars.len() != 12 && chars.len() != 13 {
        return None;
    }
    if chars[0] != '5' || chars[1] != '5' {
        return None;
    }
    let area_first = chars[2];
    let area_second = chars[3];
    if !('1'..='9').contains(&area_first) || !('1'..='9').contains(&area_second) {
        return None;
    }
    let (nine, local_start) = if chars.len() == 13 {
        if chars[4] != '9' {
            return None;
        }
        (true, 5usize)
    } else {
        (false, 4usize)
    };
    let local: Vec<char> = chars[local_start..].to_vec();
    if local.len() != 8 || !('6'..='9').contains(&local[0]) {
        return None;
    }
    let area: String = chars[2..4].iter().collect();
    let local_text: String = local.iter().collect();
    if nine {
        Some(format!("55{area}{local_text}"))
    } else {
        Some(format!("55{area}9{local_text}"))
    }
}

fn mexico_form(number: &str) -> Option<String> {
    let chars: Vec<char> = number.chars().collect();
    if !chars.iter().all(|ch| is_digit(*ch)) {
        return None;
    }
    if chars.len() != 12 && chars.len() != 13 {
        return None;
    }
    if chars[0] != '5' || chars[1] != '2' {
        return None;
    }
    let (one, local_start) = if chars.len() == 13 {
        if chars[2] != '1' {
            return None;
        }
        (true, 3usize)
    } else {
        (false, 2usize)
    };
    let local: Vec<char> = chars[local_start..].to_vec();
    if local.len() != 10 || !('2'..='9').contains(&local[0]) {
        return None;
    }
    let local_text: String = local.iter().collect();
    if one {
        Some(format!("52{local_text}"))
    } else {
        Some(format!("521{local_text}"))
    }
}

fn number_forms(number: &str) -> Vec<String> {
    if let Some(alternate) = brazil_form(number) {
        return vec![number.to_string(), alternate];
    }
    if let Some(alternate) = mexico_form(number) {
        return vec![number.to_string(), alternate];
    }
    vec![number.to_string()]
}

fn any_form_in(number: &str, list: &[String]) -> bool {
    number_forms(number).iter().any(|form| list.contains(form))
}

fn sender_decision(
    rules: &Map<String, Value>,
    is_group: bool,
    chat_jid: &str,
    author_number: Option<&str>,
    contact_number: Option<&str>,
    is_self_chat: bool,
    from_me: bool,
) -> &'static str {
    if is_self_chat {
        return "allow";
    }
    let own_number = flag(rules, "ownNumber");
    let contacts = string_array(rules.get("contacts"));
    let groups = string_array(rules.get("groups"));
    let read_only = string_array(rules.get("readOnly"));
    let allowed_group = is_group && groups.iter().any(|group| group == chat_jid);
    let allowed_contact =
        !is_group && contact_number.is_some_and(|number| any_form_in(number, &contacts));
    if from_me {
        if allowed_group || allowed_contact {
            "save"
        } else {
            "ignore"
        }
    } else if is_group {
        if !allowed_group {
            "ignore"
        } else if read_only.iter().any(|chat| chat == chat_jid) {
            "save"
        } else {
            "allow"
        }
    } else if let Some(author) = author_number.filter(|value| !value.is_empty()) {
        if any_form_in(author, &contacts) {
            if any_form_in(author, &read_only) {
                "save"
            } else {
                "allow"
            }
        } else if own_number {
            "ignore"
        } else {
            "pair"
        }
    } else if own_number || author_number.is_none_or(|value| value.is_empty()) {
        "ignore"
    } else {
        "pair"
    }
}

fn answers_every_message(rules: &Map<String, Value>, group_jid: &str) -> bool {
    let every_message = string_array(rules.get("everyMessage"));
    let read_only = string_array(rules.get("readOnly"));
    every_message.iter().any(|group| group == group_jid)
        && !read_only.iter().any(|group| group == group_jid)
}

fn saved_change(type_value: Option<&Value>, revoke_type: f64, edit_type: f64) -> bool {
    match type_value {
        Some(Value::Number(number)) => number
            .as_f64()
            .is_some_and(|value| value == revoke_type || value == edit_type),
        _ => false,
    }
}

fn first_copy_levels(message: &Value) -> Vec<Value> {
    let second_uploads = [10.0, 5.0, 19.0];
    let mut levels: Vec<Value> = Vec::new();
    let mut current = if js_truthy(Some(message)) {
        Some(message.clone())
    } else {
        None
    };
    let mut depth = 0;
    while let Some(message) = &current {
        if depth >= 4 {
            break;
        }
        let Some(record) = message.as_object() else {
            break;
        };
        let association = record
            .get("messageContextInfo")
            .and_then(Value::as_object)
            .and_then(|info| info.get("messageAssociation"))
            .and_then(Value::as_object);
        let association_type = association
            .and_then(|entry| entry.get("associationType"))
            .and_then(Value::as_f64);
        let second_upload =
            association_type.is_some_and(|kind| second_uploads.iter().any(|value| *value == kind));
        let parent_id = association
            .and_then(|entry| entry.get("parentMessageKey"))
            .and_then(Value::as_object)
            .and_then(|key| key.get("id"))
            .filter(|value| value.is_string())
            .cloned()
            .unwrap_or(Value::Null);
        let mut level = Map::new();
        level.insert("secondUpload".to_string(), Value::Bool(second_upload));
        level.insert("parentId".to_string(), parent_id);
        levels.push(Value::Object(level));
        let next = record
            .get("ephemeralMessage")
            .and_then(Value::as_object)
            .and_then(|entry| entry.get("message"))
            .cloned()
            .or_else(|| {
                record
                    .get("associatedChildMessage")
                    .and_then(Value::as_object)
                    .and_then(|entry| entry.get("message"))
                    .cloned()
            });
        current = next.filter(|value| js_truthy(Some(value)));
        depth += 1;
    }
    levels
}

fn first_copy_id(levels: &[Value]) -> Option<String> {
    let mut selected: Option<String> = None;
    for item in levels {
        let Some(record) = item.as_object() else {
            continue;
        };
        let second_upload = record.get("secondUpload").and_then(Value::as_bool) == Some(true);
        let parent_id = record
            .get("parentId")
            .and_then(Value::as_str)
            .map(str::to_string);
        if second_upload {
            selected = parent_id;
            break;
        }
    }
    selected
}

fn has_context_info(content: &Value, field: &str) -> bool {
    content
        .get(field)
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("contextInfo"))
        .is_some_and(|value| !value.is_null())
}

fn context_flags(content: &Value) -> Map<String, Value> {
    let fields = [
        ("extendedText", "extendedTextMessage"),
        ("image", "imageMessage"),
        ("video", "videoMessage"),
        ("document", "documentMessage"),
        ("audio", "audioMessage"),
        ("contact", "contactMessage"),
        ("contactsArray", "contactsArrayMessage"),
    ];
    let mut out = Map::new();
    for (name, field) in fields {
        out.insert(
            name.to_string(),
            Value::Bool(has_context_info(content, field)),
        );
    }
    out
}

fn context_kind(content: &Value) -> Option<&'static str> {
    if has_context_info(content, "extendedTextMessage") {
        Some("extendedText")
    } else if has_context_info(content, "imageMessage") {
        Some("image")
    } else if has_context_info(content, "videoMessage") {
        Some("video")
    } else if has_context_info(content, "documentMessage") {
        Some("document")
    } else if has_context_info(content, "audioMessage") {
        Some("audio")
    } else if has_context_info(content, "contactMessage") {
        Some("contact")
    } else if has_context_info(content, "contactsArrayMessage") {
        Some("contactsArray")
    } else {
        None
    }
}

fn context_info_of_kind(content: &Value, kind: Option<&str>) -> Value {
    let field = match kind {
        Some("extendedText") => "extendedTextMessage",
        Some("image") => "imageMessage",
        Some("video") => "videoMessage",
        Some("document") => "documentMessage",
        Some("audio") => "audioMessage",
        Some("contact") => "contactMessage",
        Some("contactsArray") => "contactsArrayMessage",
        _ => return Value::Null,
    };
    content
        .get(field)
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("contextInfo"))
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null)
}

fn field_child(content: &Value, parent: &str, key: &str) -> Value {
    content
        .get(parent)
        .and_then(Value::as_object)
        .and_then(|entry| entry.get(key))
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null)
}

fn message_text_fields(content: &Value, contacts_text: &str) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert(
        "conversation".to_string(),
        content
            .get("conversation")
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(Value::Null),
    );
    out.insert(
        "extendedText".to_string(),
        field_child(content, "extendedTextMessage", "text"),
    );
    out.insert(
        "imageCaption".to_string(),
        field_child(content, "imageMessage", "caption"),
    );
    out.insert(
        "videoCaption".to_string(),
        field_child(content, "videoMessage", "caption"),
    );
    out.insert(
        "documentCaption".to_string(),
        field_child(content, "documentMessage", "caption"),
    );
    out.insert(
        "contactsText".to_string(),
        Value::String(contacts_text.to_string()),
    );
    out
}

fn contact_inputs(content: &Value) -> Vec<Value> {
    let contacts: Vec<Value> =
        if let Some(contact) = content.get("contactMessage").and_then(Value::as_object) {
            vec![Value::Object(contact.clone())]
        } else {
            content
                .get("contactsArrayMessage")
                .and_then(Value::as_object)
                .and_then(|entry| entry.get("contacts"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
    contacts
        .iter()
        .map(|contact| {
            let Some(record) = contact.as_object() else {
                return Value::Null;
            };
            let mut out = Map::new();
            out.insert(
                "displayName".to_string(),
                record
                    .get("displayName")
                    .filter(|value| !value.is_null())
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            out.insert(
                "vcard".to_string(),
                record
                    .get("vcard")
                    .filter(|value| !value.is_null())
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            Value::Object(out)
        })
        .collect()
}

fn contact_value(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let mut stage: Vec<char> = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '\\'
            && index + 1 < chars.len()
            && (chars[index + 1] == 'n' || chars[index + 1] == 'N')
        {
            stage.push(' ');
            index += 2;
        } else {
            stage.push(chars[index]);
            index += 1;
        }
    }
    let mut unescaped: Vec<char> = Vec::new();
    let mut index = 0usize;
    while index < stage.len() {
        if stage[index] == '\\'
            && index + 1 < stage.len()
            && (stage[index + 1] == ',' || stage[index + 1] == ';' || stage[index + 1] == '\\')
        {
            unescaped.push(stage[index + 1]);
            index += 2;
        } else {
            unescaped.push(stage[index]);
            index += 1;
        }
    }
    let mut joined = String::new();
    let mut in_space = false;
    for ch in unescaped {
        if is_js_space(ch) {
            if !in_space {
                joined.push(' ');
            }
            in_space = true;
        } else {
            in_space = false;
            joined.push(ch);
        }
    }
    let trimmed = js_trim(&joined);
    let units: Vec<u16> = trimmed.encode_utf16().take(128).collect();
    String::from_utf16_lossy(&units).to_string()
}

fn vcard_fields(vcard: Option<&str>) -> (String, Vec<String>) {
    let raw = vcard.unwrap_or("");
    let chars: Vec<char> = raw.chars().collect();
    let mut unfolded: Vec<char> = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '\r'
            && index + 2 < chars.len()
            && chars[index + 1] == '\n'
            && (chars[index + 2] == ' ' || chars[index + 2] == '\t')
        {
            index += 3;
            continue;
        }
        if chars[index] == '\n'
            && index + 1 < chars.len()
            && (chars[index + 1] == ' ' || chars[index + 1] == '\t')
        {
            index += 2;
            continue;
        }
        unfolded.push(chars[index]);
        index += 1;
    }
    let unfolded_text: String = unfolded.into_iter().collect();
    let normalized = unfolded_text.replace("\r\n", "\n");
    let mut full_name = String::new();
    let mut structured_name = String::new();
    let mut phones: Vec<String> = Vec::new();
    for line in normalized.split('\n') {
        let Some(colon) = line.find(':') else {
            continue;
        };
        let key_part = line[..colon].split(';').next().unwrap_or("");
        let key_last = key_part.split('.').next_back().unwrap_or("");
        let key = key_last.trim().to_uppercase();
        let value = contact_value(&line[colon + 1..]);
        if value.is_empty() {
            continue;
        }
        if key == "FN" {
            if full_name.is_empty() {
                full_name = value;
            }
        } else if key == "N" {
            if structured_name.is_empty() {
                structured_name = contact_value(&value.replace(';', " "));
            }
        } else if key == "TEL" && phones.len() < 5 {
            let stripped = if value
                .get(..4)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("tel:"))
            {
                value[4..].trim().to_string()
            } else {
                value.trim().to_string()
            };
            phones.push(stripped);
        }
    }
    let kept: Vec<String> = phones
        .into_iter()
        .filter(|phone| !phone.is_empty())
        .collect();
    (
        if full_name.is_empty() {
            structured_name
        } else {
            full_name
        },
        kept,
    )
}

fn contacts_text(content: &Value) -> String {
    let contacts = contact_inputs(content);
    let mut lines: Vec<String> = Vec::new();
    for item in contacts.iter().take(20) {
        let Some(record) = item.as_object() else {
            continue;
        };
        let display_name = record
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or("");
        let vcard = record.get("vcard").and_then(Value::as_str);
        let (card_name, phones) = vcard_fields(vcard);
        let contact_name = contact_value(display_name);
        let name = if contact_name.is_empty() {
            card_name
        } else {
            contact_name
        };
        let mut parts: Vec<String> = Vec::new();
        if !name.is_empty() {
            parts.push(name);
        }
        let joined_phones = phones.join(", ");
        if !joined_phones.is_empty() {
            parts.push(joined_phones);
        }
        let details = parts.join(" ");
        lines.push(if details.is_empty() {
            "[Contact]".to_string()
        } else {
            format!("[Contact: {details}]")
        });
    }
    lines.join("\n")
}

fn message_text(content: &Value) -> String {
    let fields = message_text_fields(content, &contacts_text(content));
    let keys = [
        "conversation",
        "extendedText",
        "imageCaption",
        "videoCaption",
        "documentCaption",
    ];
    let selected = keys
        .iter()
        .find_map(|key| fields.get(*key).and_then(Value::as_str))
        .or_else(|| fields.get("contactsText").and_then(Value::as_str))
        .unwrap_or("");
    js_trim(selected).to_string()
}

fn message_text_with_contacts(content: &Value, contacts: &str) -> String {
    let fields = message_text_fields(content, contacts);
    let keys = [
        "conversation",
        "extendedText",
        "imageCaption",
        "videoCaption",
        "documentCaption",
    ];
    let selected = keys
        .iter()
        .find_map(|key| fields.get(*key).and_then(Value::as_str))
        .or_else(|| fields.get("contactsText").and_then(Value::as_str))
        .unwrap_or("");
    js_trim(selected).to_string()
}

fn with_mentions_text(text: &str, mentioned: &[String], mine: &[String]) -> String {
    let mut result = text.to_string();
    for jid in mentioned {
        let Some(user) = user_of_jid(jid) else {
            continue;
        };
        let replacement = if mine.contains(jid) {
            String::new()
        } else {
            format!("@{user}")
        };
        result = result.replace(&format!("@{user}"), &replacement);
    }
    let mut collapsed = String::new();
    let mut run_length = 0usize;
    for ch in result.chars() {
        if is_js_space(ch) {
            run_length += 1;
            if run_length == 1 {
                collapsed.push(ch);
            }
        } else {
            if run_length >= 2 {
                collapsed.pop();
                collapsed.push(' ');
            }
            run_length = 0;
            collapsed.push(ch);
        }
    }
    if run_length >= 2 {
        collapsed.pop();
        collapsed.push(' ');
    }
    js_trim(&collapsed).to_string()
}

fn file_extension(mime_type: Option<&str>, fallback: &str) -> String {
    let subtype = mime_type
        .and_then(|value| value.split(';').next())
        .and_then(|value| value.split('/').nth(1))
        .map(js_trim)
        .unwrap_or("");
    let valid = !subtype.is_empty()
        && subtype.len() <= 12
        && subtype.chars().all(|ch| {
            ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '+' | '-')
        });
    if valid {
        subtype.replacen("jpeg", "jpg", 1)
    } else {
        fallback.to_string()
    }
}

fn js_number(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        Some(Value::String(text)) => text.trim().parse::<f64>().unwrap_or(f64::NAN),
        Some(Value::Bool(flag)) => {
            if *flag {
                1.0
            } else {
                0.0
            }
        }
        Some(Value::Object(record)) => {
            let low = record.get("low").and_then(Value::as_f64).unwrap_or(0.0);
            let high = record.get("high").and_then(Value::as_f64).unwrap_or(0.0);
            let unsigned = record
                .get("unsigned")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let low_part = low.rem_euclid(4_294_967_296.0);
            if unsigned {
                high.rem_euclid(4_294_967_296.0) * 4_294_967_296.0 + low_part
            } else {
                high * 4_294_967_296.0 + low_part
            }
        }
        _ => 0.0,
    }
}

fn nullable_string_or_default(value: Option<&Value>, fallback: &str) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        _ => fallback.to_string(),
    }
}

fn inbound_files(content: &Value, chat_jid: &str, message_id: &str) -> Vec<Value> {
    let id = format!("{chat_jid}|{message_id}");
    let make = |name: String, mime_type: String, size: f64| {
        json!({
            "id": id,
            "name": name,
            "mimeType": mime_type,
            "size": size,
            "url": id,
        })
    };
    if let Some(image) = content.get("imageMessage").and_then(Value::as_object) {
        let raw_mime = image.get("mimetype").and_then(Value::as_str);
        let mime = nullable_string_or_default(image.get("mimetype"), "image/jpeg");
        let name = format!("image-{message_id}.{}", file_extension(raw_mime, "jpg"));
        return vec![make(name, mime, js_number(image.get("fileLength")))];
    }
    if let Some(video) = content.get("videoMessage").and_then(Value::as_object) {
        let raw_mime = video.get("mimetype").and_then(Value::as_str);
        let mime = nullable_string_or_default(video.get("mimetype"), "video/mp4");
        let name = format!("video-{message_id}.{}", file_extension(raw_mime, "mp4"));
        return vec![make(name, mime, js_number(video.get("fileLength")))];
    }
    if let Some(audio) = content.get("audioMessage").and_then(Value::as_object) {
        let raw_mime = audio.get("mimetype").and_then(Value::as_str);
        let mime = nullable_string_or_default(audio.get("mimetype"), "audio/ogg");
        let prefix = if audio.get("ptt").and_then(Value::as_bool) == Some(true) {
            "voice"
        } else {
            "audio"
        };
        let name = format!("{prefix}-{message_id}.{}", file_extension(raw_mime, "ogg"));
        return vec![make(name, mime, js_number(audio.get("fileLength")))];
    }
    if let Some(document) = content.get("documentMessage").and_then(Value::as_object) {
        let mime = nullable_string_or_default(document.get("mimetype"), "application/octet-stream");
        let trimmed = document
            .get("fileName")
            .and_then(Value::as_str)
            .map(js_trim)
            .unwrap_or("");
        let name = if trimmed.is_empty() {
            format!("file-{message_id}")
        } else {
            trimmed.to_string()
        };
        return vec![make(name, mime, js_number(document.get("fileLength")))];
    }
    Vec::new()
}

fn iso_time(ms: i64) -> String {
    let total_seconds = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    let days = total_seconds.div_euclid(86_400);
    let day_seconds = total_seconds.rem_euclid(86_400);
    let hour = day_seconds / 3600;
    let minute = (day_seconds % 3600) / 60;
    let second = day_seconds % 60;
    let (year, month, day) = {
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let day_of_era = z - era * 146_097;
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let year = year_of_era + era * 400;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_prime = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
        let month = if month_prime < 10 {
            month_prime + 3
        } else {
            month_prime - 9
        };
        (if month <= 2 { year + 1 } else { year }, month, day)
    };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

fn current_time_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn wa_sent_at_op(input: &Value) -> Result<Value, String> {
    let Some(seconds) = input.as_object().and_then(|record| record.get("seconds")) else {
        return Ok(Value::Null);
    };
    let Some(seconds) = seconds.as_f64().filter(|value| value.is_finite()) else {
        return Ok(Value::Null);
    };
    let ms = seconds * 1000.0;
    serde_json::Number::from_f64(ms)
        .map(Value::Number)
        .ok_or_else(invalid)
}

fn wa_iso_time_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let ms = record.get("ms").and_then(Value::as_i64).unwrap_or(0);
    Ok(Value::String(iso_time(ms)))
}

fn fresh_upsert_value(
    event_type: &str,
    sent_ms: f64,
    opened_at: f64,
    synced: bool,
    now: f64,
) -> bool {
    if event_type == "notify" {
        true
    } else if event_type != "append" {
        false
    } else {
        sent_ms >= opened_at - WHATSAPP_APPEND_GRACE_MS
            || (synced && sent_ms >= now - WHATSAPP_HELD_MAX_AGE_MS)
    }
}

fn wa_fresh_upsert_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let event_type = text(record, "type").ok_or_else(invalid)?;
    let sent_ms = finite_field(record, "sentMs")?;
    let opened_at = finite_field(record, "openedAt")?;
    let synced = bool_field(record, "synced")?;
    let now = finite_field(record, "now")?;
    Ok(Value::Bool(fresh_upsert_value(
        event_type, sent_ms, opened_at, synced, now,
    )))
}

fn wa_sender_policy_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let senders = record
        .get("senders")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut names: Vec<Value> = Vec::new();
    let mut groups: Vec<Value> = Vec::new();
    let mut read_only: Vec<Value> = Vec::new();
    let mut every_message: Vec<Value> = Vec::new();
    for sender in senders {
        let id = sender
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let kind = sender.get("kind").and_then(Value::as_str).unwrap_or("");
        let is_read_only = sender
            .get("readOnly")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if kind == "contact" {
            let raw_name = sender.get("name").and_then(Value::as_str).unwrap_or("");
            let trimmed = js_trim(raw_name);
            let saved = if !trimmed.is_empty() && trimmed.chars().all(|ch| ch.is_ascii_digit()) {
                ""
            } else {
                trimmed
            };
            names.push(Value::Array(vec![
                Value::String(id.to_string()),
                Value::String(saved.to_string()),
            ]));
        }
        if kind == "group" {
            groups.push(Value::String(id.to_string()));
            if sender.get("everyMessage").and_then(Value::as_bool) == Some(true) && !is_read_only {
                every_message.push(Value::String(id.to_string()));
            }
        }
        if is_read_only {
            read_only.push(Value::String(id.to_string()));
        }
    }
    Ok(json!({
        "names": names,
        "groups": groups,
        "readOnly": read_only,
        "everyMessage": every_message,
    }))
}

fn wa_number_forms_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let number = text(record, "number").ok_or_else(invalid)?;
    Ok(json!(
        number_forms(number)
            .into_iter()
            .map(Value::String)
            .collect::<Vec<_>>()
    ))
}

fn wa_contact_sender_id_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let forms = string_array(record.get("forms"));
    let existing = text(record, "existing").unwrap_or("");
    let force = flag(record, "force");
    let registered = record.get("registered").filter(|value| !value.is_null());
    let Some(registered) = registered else {
        return Ok(Value::String(existing.to_string()));
    };
    let registered = registered.as_array().ok_or_else(invalid)?;
    let matched = forms.iter().find(|form| {
        let jid = user_jid(form);
        registered
            .iter()
            .any(|item| item.as_str() == Some(jid.as_str()))
    });
    if let Some(form) = matched {
        return Ok(Value::String(form.clone()));
    }
    if force && registered.is_empty() {
        return Ok(Value::Null);
    }
    Ok(Value::String(existing.to_string()))
}

fn slice_utf16(value: &str, limit: usize) -> Result<String, String> {
    let mut units: Vec<u16> = value.encode_utf16().take(limit).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| invalid())
}

fn wa_group_list_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let groups = record
        .get("groups")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let name_limit = record
        .get("nameLimit")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)? as usize;
    let mut out: Vec<Value> = Vec::with_capacity(groups.len());
    for group in groups {
        let id = group
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let subject = group
            .get("subject")
            .and_then(Value::as_str)
            .map(js_trim)
            .filter(|value| !value.is_empty());
        let name = subject.unwrap_or(id);
        let sliced = slice_utf16(name, name_limit)?;
        out.push(json!({"id": id, "name": sliced}));
    }
    Ok(Value::Array(out))
}

fn user_part(jid: &str) -> &str {
    let before_at = jid.split('@').next().unwrap_or("");
    before_at.split(':').next().unwrap_or("")
}

fn masked_number(number: &str) -> String {
    let units: Vec<u16> = number.encode_utf16().collect();
    if units.len() <= 4 {
        return number.to_string();
    }
    let bullets = "•".repeat(units.len() - 4);
    let tail = String::from_utf16_lossy(&units[units.len() - 4..]);
    format!("+{bullets}{tail}")
}

fn wa_finish_details_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let me_id = record
        .get("meId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let Some(number) = me_id.map(user_part).filter(|value| !value.is_empty()) else {
        return Ok(Value::Null);
    };
    let me_name = record
        .get("meName")
        .and_then(Value::as_str)
        .map(js_trim)
        .filter(|value| !value.is_empty());
    let masked = masked_number(number);
    let workspace_name = match me_name {
        Some(name) => format!("{name} ({masked})"),
        None => masked,
    };
    Ok(json!({
        "number": number,
        "workspaceName": workspace_name,
    }))
}

fn parse_js_number(text: &str) -> f64 {
    let trimmed = js_trim(text);
    if trimmed.is_empty() {
        return 0.0;
    }
    let (sign, rest) = if let Some(stripped) = trimmed.strip_prefix('-') {
        (-1.0, stripped)
    } else if let Some(stripped) = trimmed.strip_prefix('+') {
        (1.0, stripped)
    } else {
        (1.0, trimmed)
    };
    if let Some(hex) = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X")) {
        return sign
            * i64::from_str_radix(hex, 16)
                .map(|value| value as f64)
                .unwrap_or(f64::NAN);
    }
    trimmed.parse::<f64>().unwrap_or(f64::NAN)
}

fn is_safe_integer(value: f64) -> bool {
    value.is_finite() && value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0
}

fn telegram_reply_thread_id(input: &Map<String, Value>) -> Option<String> {
    input
        .get("replyThreadId")
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn tg_placement_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let reply_thread_id = telegram_reply_thread_id(record).unwrap_or_default();
    let mut parts = reply_thread_id.split(':');
    let thread_key = parts.next().unwrap_or("");
    let reply_to = parts.next().unwrap_or("");
    let topic = thread_key
        .strip_prefix('t')
        .map(parse_js_number)
        .unwrap_or(0.0);
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let reply_id = if digits(reply_to) {
        parse_js_number(reply_to)
    } else if digits(thread_key) {
        parse_js_number(thread_key)
    } else {
        0.0
    };
    let mut out = Map::new();
    if is_safe_integer(topic) && topic > 0.0 {
        out.insert("message_thread_id".to_string(), json!(topic));
    }
    if is_safe_integer(reply_id) && reply_id > 0.0 {
        out.insert(
            "reply_parameters".to_string(),
            json!({"message_id": reply_id, "allow_sending_without_reply": true}),
        );
    }
    Ok(Value::Object(out))
}

fn tg_thread_key_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let value = match telegram_reply_thread_id(record) {
        None => "dm".to_string(),
        Some(text) => text.split(':').next().unwrap_or("").to_string(),
    };
    Ok(Value::String(value))
}

fn tg_reply_thread_key_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let thread_key = text(record, "threadKey").ok_or_else(invalid)?;
    let answered = record.get("answeredId").and_then(Value::as_f64);
    let value = if answered.is_some() {
        text(record, "rememberedThreadKey")
            .map(str::to_string)
            .unwrap_or_else(|| thread_key.to_string())
    } else {
        thread_key.to_string()
    };
    Ok(Value::String(value))
}

fn tg_mention_ids(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut numbers: Vec<String> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '\u{e000}' && chars.get(index + 1) == Some(&'@') {
            let mut cursor = index + 2;
            if chars.get(cursor) == Some(&'\u{2060}') {
                cursor += 1;
            }
            let start = cursor;
            while cursor < chars.len() && chars[cursor].is_ascii_digit() {
                cursor += 1;
            }
            if cursor > start && chars.get(cursor) == Some(&'\u{e000}') {
                let number: String = chars[start..cursor].iter().collect();
                if !numbers.contains(&number) {
                    numbers.push(number);
                }
                index = cursor + 1;
                continue;
            }
        }
        index += 1;
    }
    numbers
}

fn tg_mention_ids_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let text = record.get("text").and_then(Value::as_str).unwrap_or("");
    Ok(Value::Array(
        tg_mention_ids(text)
            .into_iter()
            .map(Value::String)
            .collect(),
    ))
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn tg_content_plan_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let rendered = text(record, "rendered").unwrap_or("");
    let names: Vec<(String, String)> = record
        .get("names")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|pair| {
                    let pair = pair.as_array()?;
                    let id = pair.first()?.as_str()?;
                    let name = pair.get(1)?.as_str()?;
                    Some((id.to_string(), name.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let marker = '\u{E000}';
    let invisible = '\u{2060}';
    let mut text = String::with_capacity(rendered.len());
    let mut rest = rendered;
    while let Some(start) = rest.find(marker) {
        let after_marker = start + marker.len_utf8();
        let mut cursor = &rest[after_marker..];
        let mut matched: Option<(String, &str)> = None;
        if let Some(stripped) = cursor.strip_prefix('@') {
            cursor = stripped.strip_prefix(invisible).unwrap_or(stripped);
            let digits_len = cursor
                .bytes()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            if digits_len > 0 && cursor[digits_len..].starts_with(marker) {
                matched = Some((
                    cursor[..digits_len].to_string(),
                    &cursor[digits_len + marker.len_utf8()..],
                ));
            }
        }
        match matched {
            Some((user_id, remaining)) => {
                text.push_str(&rest[..start]);
                let name = names
                    .iter()
                    .find(|(id, _)| *id == user_id)
                    .map(|(_, name)| name.as_str())
                    .unwrap_or(user_id.as_str());
                text.push_str(&format!(
                    "<a href=\"tg://user?id={user_id}\">{}</a>",
                    escape_html(name)
                ));
                rest = remaining;
            }
            None => {
                text.push_str(&rest[..after_marker]);
                rest = &rest[after_marker..];
            }
        }
    }
    text.push_str(rest);
    let prefixes: Map<String, Value> = record
        .get("prefixes")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_else(|| {
            let mut map = Map::new();
            map.insert("accept".to_string(), Value::String("a:".to_string()));
            map.insert("decline".to_string(), Value::String("d:".to_string()));
            map.insert("stop".to_string(), Value::String("s:".to_string()));
            map
        });
    let buttons: Vec<Value> = record
        .get("buttons")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|button| {
                    let label = button.get("label").and_then(Value::as_str).unwrap_or("");
                    let action = button.get("action").and_then(Value::as_str).unwrap_or("");
                    let token = button.get("token").and_then(Value::as_str).unwrap_or("");
                    let prefix = prefixes.get(action).and_then(Value::as_str).unwrap_or("");
                    json!({"text": label, "callback_data": format!("{prefix}{token}")})
                })
                .collect()
        })
        .unwrap_or_default();
    let reply_markup = if buttons.is_empty() {
        Value::Null
    } else {
        json!({"inline_keyboard": [buttons]})
    };
    Ok(json!({"text": text, "replyMarkup": reply_markup}))
}

fn tg_reaction_plan(chat_id: i64, message_id: i64, reaction: Value) -> Value {
    json!({
        "method": "setMessageReaction",
        "params": {"chat_id": chat_id, "message_id": message_id, "reaction": reaction},
    })
}

fn tg_react_plan_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let chat_id = record
        .get("chatId")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let message_id = record
        .get("messageId")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let on = record
        .get("on")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let emoji = match text(record, "reaction") {
        Some("received") => "\u{1F440}",
        Some("done") => "\u{1F44C}",
        Some("failed") => "\u{1F494}",
        Some("stopped") => "\u{1FAE1}",
        _ => return Err("unknown reaction".to_string()),
    };
    let reaction = if on {
        json!([{"type": "emoji", "emoji": emoji}])
    } else {
        json!([])
    };
    Ok(tg_reaction_plan(chat_id, message_id, reaction))
}

fn tg_add_emoji_plan_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let chat_id = record
        .get("chatId")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let message_id = record
        .get("messageId")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let emoji = text(record, "emoji").ok_or_else(invalid)?;
    Ok(tg_reaction_plan(
        chat_id,
        message_id,
        json!([{"type": "emoji", "emoji": emoji}]),
    ))
}

fn tg_upload_gate_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let size = record.get("size").and_then(Value::as_i64).unwrap_or(0);
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(0);
    Ok(Value::Bool(size == 0 || size > limit))
}

fn tg_download_gate_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let has_token = flag(record, "hasFileToken");
    if !has_token {
        return Ok(json!({"action": "fail", "code": "no_file_token"}));
    }
    let file_size = record.get("fileSize").and_then(Value::as_i64).unwrap_or(0);
    let max_bytes = record.get("maxBytes").and_then(Value::as_i64).unwrap_or(0);
    if file_size > max_bytes {
        return Ok(json!({"action": "fail", "code": "file_too_large"}));
    }
    Ok(json!({"action": "download", "code": null}))
}

fn tg_answer_mode_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let byte_length = record
        .get("byteLength")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(0);
    Ok(Value::String(
        if byte_length > limit { "plain" } else { "html" }.to_string(),
    ))
}

fn tg_error_match_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let phase = text(record, "phase").unwrap_or("");
    let needle = match phase {
        "notModified" => "not modified",
        "unparsable" => "parse entities",
        _ => return Err(invalid()),
    };
    let is_call_error = flag(record, "isCallError");
    let error_code = record.get("errorCode").and_then(Value::as_i64);
    let message = text(record, "message").unwrap_or("");
    let matched =
        is_call_error && error_code == Some(400) && message.to_lowercase().contains(needle);
    Ok(Value::Bool(matched))
}

fn tg_rate_limit_step_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let is_call_error = flag(record, "isCallError");
    let error_code = record.get("errorCode").and_then(Value::as_i64);
    let retry_after = record.get("retryAfter").and_then(Value::as_f64);
    let attempt = record.get("attempt").and_then(Value::as_i64).unwrap_or(0);
    let retries = record.get("retries").and_then(Value::as_i64).unwrap_or(0);
    let wait_limit_s = record
        .get("waitLimitS")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let notice_s = record.get("noticeS").and_then(Value::as_f64).unwrap_or(0.0);
    if !is_call_error || error_code != Some(429) || attempt >= retries {
        return Ok(json!({"action": "fail", "waitS": 0, "notice": false}));
    }
    let wait_s = retry_after.unwrap_or(1.0).max(1.0).min(wait_limit_s);
    Ok(json!({"action": "retry", "waitS": wait_s, "notice": wait_s > notice_s}))
}

fn slack_reaction_name_value(reaction: &str) -> Option<&'static str> {
    match reaction {
        "received" => Some("eyes"),
        "done" => Some("white_check_mark"),
        "failed" => Some("x"),
        "stopped" => Some("black_square_for_stop"),
        _ => None,
    }
}

fn slack_lookup_failure_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let kind = text(record, "kind").ok_or_else(invalid)?;
    let code = record.get("code").and_then(Value::as_str);
    Ok(
        json!({"kind": kind, "code": code.map_or(Value::Null, |value| Value::String(value.to_string()))}),
    )
}

fn slack_response_messages_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let messages = record
        .get("response")
        .and_then(|response| response.get("messages"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_object())
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(Value::Array(messages))
}

fn slack_reaction_name_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let reaction = text(record, "reaction").unwrap_or("");
    Ok(slack_reaction_name_value(reaction)
        .map_or(Value::Null, |name| Value::String(name.to_string())))
}

fn slack_is_user_id_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let id = text(record, "id").unwrap_or("");
    let bytes = id.as_bytes();
    let valid = bytes.len() >= 2
        && matches!(bytes[0], b'U' | b'W')
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
    Ok(Value::Bool(valid))
}

fn slack_mention_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let user_id = text(record, "userId").unwrap_or("");
    let valid = !user_id.is_empty()
        && user_id
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
    Ok(Value::String(if valid {
        format!("\u{E000}@{user_id}\u{E000}")
    } else {
        user_id.to_string()
    }))
}

fn slack_temporary_lookup_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let kind = text(record, "kind").unwrap_or("");
    let temporary = if kind == "connection" {
        false
    } else if kind != "api" {
        true
    } else {
        match text(record, "code") {
            None => true,
            Some(code) => {
                code.starts_with("http_")
                    || matches!(
                        code,
                        "ratelimited"
                            | "internal_error"
                            | "fatal_error"
                            | "service_unavailable"
                            | "request_timeout"
                    )
            }
        }
    };
    Ok(Value::Bool(temporary))
}

fn slack_author_label_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let message = record.get("message").and_then(Value::as_object);
    let bot_user_id = text(record, "botUserId").unwrap_or("");
    let user_text = message
        .and_then(|entry| entry.get("user"))
        .and_then(Value::as_str);
    if user_text == Some(bot_user_id) {
        return Ok(Value::String("OpenBot".to_string()));
    }
    let Some(message) = message else {
        return Ok(Value::Null);
    };
    if message.get("bot_id").is_some() || user_text.is_none() {
        let profile_name = message
            .get("bot_profile")
            .and_then(Value::as_object)
            .and_then(|entry| entry.get("name"))
            .and_then(Value::as_str);
        let name = message
            .get("username")
            .and_then(Value::as_str)
            .or(profile_name)
            .unwrap_or("a bot");
        return Ok(Value::String(format!("{name} (bot)")));
    }
    Ok(Value::Null)
}

fn slack_author_name_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let user_id = text(record, "userId").unwrap_or("");
    let payload = record.get("payload").cloned().unwrap_or(Value::Null);
    let user = payload.get("user").and_then(Value::as_object);
    let profile = user
        .and_then(|entry| entry.get("profile"))
        .and_then(Value::as_object);
    let candidates = [
        profile
            .and_then(|entry| entry.get("display_name"))
            .and_then(Value::as_str),
        profile
            .and_then(|entry| entry.get("real_name"))
            .and_then(Value::as_str),
        user.and_then(|entry| entry.get("real_name"))
            .and_then(Value::as_str),
        user.and_then(|entry| entry.get("name"))
            .and_then(Value::as_str),
    ];
    for candidate in candidates.into_iter().flatten() {
        let trimmed = js_trim(candidate);
        if !trimmed.is_empty() {
            return Ok(Value::String(trimmed.to_string()));
        }
    }
    Ok(Value::String(user_id.to_string()))
}

fn slack_place_name_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let channel_id = text(record, "channelId").unwrap_or("");
    let name = record
        .get("payload")
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("channel"))
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("name"))
        .and_then(Value::as_str);
    Ok(Value::String(match name {
        Some(name) => format!("#{name}"),
        None => channel_id.to_string(),
    }))
}

fn slack_action_ids() -> Value {
    json!({"accept": "openbot_accept", "decline": "openbot_decline", "stop": "openbot_stop"})
}

fn slack_native_request_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let kind = text(record, "kind").ok_or_else(invalid)?;
    let token = branch_value(record.get("token"));
    let origin = branch_value(record.get("origin"));
    let target = record.get("target").and_then(Value::as_object);
    let body = record.get("body").and_then(Value::as_object);
    let channel_id = target
        .and_then(|entry| entry.get("platformChannelId"))
        .cloned()
        .unwrap_or(Value::Null);
    let thread_id = target
        .and_then(|entry| entry.get("replyThreadId"))
        .cloned()
        .unwrap_or(Value::Null);
    let buttons = body
        .and_then(|entry| entry.get("buttons"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    let text = body
        .and_then(|entry| entry.get("text"))
        .cloned()
        .unwrap_or(Value::Null);
    let request = match kind {
        "post" => json!({
            "token": token,
            "origin": origin,
            "channelId": channel_id,
            "threadId": thread_id,
            "text": text,
            "buttons": buttons,
            "actionIds": slack_action_ids(),
        }),
        "edit" => json!({
            "token": token,
            "origin": origin,
            "channelId": channel_id,
            "threadId": thread_id,
            "messageId": branch_value(record.get("messageId")),
            "text": text,
            "buttons": buttons,
            "actionIds": slack_action_ids(),
        }),
        "remove" => json!({
            "token": token,
            "origin": origin,
            "channelId": channel_id,
            "messageId": branch_value(record.get("messageId")),
        }),
        "postPrivate" => json!({
            "token": token,
            "origin": origin,
            "channelId": channel_id,
            "threadId": thread_id,
            "userId": branch_value(record.get("userId")),
            "text": branch_value(record.get("text")),
        }),
        "react" => json!({
            "token": token,
            "origin": origin,
            "channelId": channel_id,
            "messageId": branch_value(record.get("messageId")),
            "reaction": branch_value(record.get("reaction")),
            "on": branch_value(record.get("on")),
        }),
        "addEmoji" => json!({
            "token": token,
            "origin": origin,
            "channelId": channel_id,
            "messageId": branch_value(record.get("messageId")),
            "emoji": branch_value(record.get("emoji")),
        }),
        "postAnswer" => json!({
            "token": token,
            "origin": origin,
            "channelId": channel_id,
            "threadId": thread_id,
            "markdown": branch_value(record.get("markdown")),
            "replaceMessageId": branch_value(record.get("replaceMessageId")),
        }),
        "upload" => json!({
            "token": token,
            "origin": origin,
            "channelId": channel_id,
            "threadId": thread_id,
            "files": branch_value(record.get("files")),
        }),
        "history" => json!({
            "token": token,
            "origin": origin,
            "botUserId": branch_value(record.get("botUserId")),
            "channelId": branch_value(record.get("channelId")),
            "threadKey": branch_value(record.get("threadKey")),
            "afterId": branch_value(record.get("afterId")),
            "beforeId": branch_value(record.get("beforeId")),
        }),
        "recent" => json!({
            "token": token,
            "origin": origin,
            "botUserId": branch_value(record.get("botUserId")),
            "channelId": branch_value(record.get("channelId")),
            "threadKey": branch_value(record.get("threadKey")),
            "limit": branch_value(record.get("limit")),
        }),
        "places" | "joinPublicPlaces" => json!({"token": token, "origin": origin}),
        "place" => json!({
            "token": token,
            "origin": origin,
            "placeId": branch_value(record.get("placeId")),
        }),
        "authorLookup" => json!({
            "token": token,
            "origin": origin,
            "userId": branch_value(record.get("userId")),
        }),
        _ => return Err(invalid()),
    };
    Ok(request)
}

fn slack_fallback_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let kind = text(record, "kind").ok_or_else(invalid)?;
    let target = record.get("target").and_then(Value::as_object);
    let channel = target
        .and_then(|entry| entry.get("platformChannelId"))
        .cloned()
        .unwrap_or(Value::Null);
    let thread_id = target
        .and_then(|entry| entry.get("replyThreadId"))
        .and_then(Value::as_str);
    let mut params = Map::new();
    let method = match kind {
        "post" => {
            params.insert("channel".to_string(), channel);
            if let Some(thread_id) = thread_id {
                params.insert(
                    "thread_ts".to_string(),
                    Value::String(thread_id.to_string()),
                );
            }
            params.insert("unfurl_links".to_string(), Value::Bool(false));
            params.insert("unfurl_media".to_string(), Value::Bool(false));
            "chat.postMessage"
        }
        "edit" => {
            params.insert("channel".to_string(), channel);
            params.insert("ts".to_string(), branch_value(record.get("messageId")));
            "chat.update"
        }
        "remove" => {
            params.insert("channel".to_string(), channel);
            params.insert("ts".to_string(), branch_value(record.get("messageId")));
            "chat.delete"
        }
        "react" => {
            params.insert("channel".to_string(), channel);
            params.insert(
                "timestamp".to_string(),
                branch_value(record.get("messageId")),
            );
            let reaction = text(record, "reaction").unwrap_or("");
            params.insert(
                "name".to_string(),
                slack_reaction_name_value(reaction)
                    .map_or(Value::Null, |name| Value::String(name.to_string())),
            );
            if flag(record, "on") {
                "reactions.add"
            } else {
                "reactions.remove"
            }
        }
        "addEmoji" => {
            params.insert("channel".to_string(), channel);
            params.insert(
                "timestamp".to_string(),
                branch_value(record.get("messageId")),
            );
            params.insert("name".to_string(), branch_value(record.get("emoji")));
            "reactions.add"
        }
        "history" => {
            params.insert("channel".to_string(), branch_value(record.get("channelId")));
            params.insert("ts".to_string(), branch_value(record.get("threadKey")));
            params.insert("latest".to_string(), branch_value(record.get("beforeId")));
            if let Some(after) = record.get("afterId").and_then(Value::as_str) {
                params.insert("oldest".to_string(), Value::String(after.to_string()));
            }
            params.insert("inclusive".to_string(), Value::Bool(false));
            params.insert("limit".to_string(), json!(100));
            "conversations.replies"
        }
        "place" => {
            params.insert("channel".to_string(), branch_value(record.get("placeId")));
            "conversations.info"
        }
        "joinPlace" => {
            params.insert(
                "channel".to_string(),
                branch_value(record.get("platformChannelId")),
            );
            "conversations.join"
        }
        "places" => {
            params.insert(
                "types".to_string(),
                Value::String("public_channel,private_channel".to_string()),
            );
            params.insert("exclude_archived".to_string(), Value::Bool(true));
            params.insert("limit".to_string(), json!(200));
            "users.conversations"
        }
        "joinPublicPlaces" => {
            params.insert(
                "types".to_string(),
                Value::String("public_channel".to_string()),
            );
            params.insert("exclude_archived".to_string(), Value::Bool(true));
            params.insert("limit".to_string(), json!(200));
            "conversations.list"
        }
        _ => return Err(invalid()),
    };
    Ok(json!({"method": method, "params": Value::Object(params)}))
}

fn discord_clip_text(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() > limit {
        let take = limit.saturating_sub(1);
        format!("{}…", String::from_utf16_lossy(&units[..take]))
    } else {
        text.to_string()
    }
}

fn discord_buttons(input: &Map<String, Value>) -> Vec<Value> {
    input
        .get("buttons")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|button| {
                    let action = button.get("action").and_then(Value::as_str).unwrap_or("");
                    let token = button.get("token").and_then(Value::as_str).unwrap_or("");
                    let label = button.get("label").and_then(Value::as_str).unwrap_or("");
                    let style = match button.get("style").and_then(Value::as_str) {
                        Some("primary") => "primary",
                        Some("danger") => "danger",
                        _ => "secondary",
                    };
                    json!({"customId": format!("openbot:{action}:{token}"), "label": label, "style": style})
                })
                .collect()
        })
        .unwrap_or_default()
}

fn discord_input_text(input: &Map<String, Value>, key: &str) -> String {
    text(input, key).unwrap_or("").to_string()
}

fn discord_input_opt_text(input: &Map<String, Value>, key: &str) -> Value {
    input
        .get(key)
        .and_then(Value::as_str)
        .map_or(Value::Null, |value| Value::String(value.to_string()))
}

fn discord_upload_text_plan(input: &Map<String, Value>) -> Value {
    let markdown = discord_input_text(input, "markdown");
    let chunks = chunk_markdown_text(&markdown, 1_960);
    let content = if chunks.len() == 1 {
        chunks.into_iter().next().unwrap_or_default()
    } else {
        String::new()
    };
    if content.chars().all(is_js_trim_char) {
        return Value::Null;
    }
    json!({
        "op": "upload",
        "guildId": discord_input_text(input, "guildId"),
        "channelId": discord_input_text(input, "channelId"),
        "replyTo": discord_input_opt_text(input, "threadId"),
        "filename": discord_input_text(input, "filename"),
        "content": content,
    })
}

fn discord_plan_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let kind = text(record, "kind").ok_or_else(invalid)?;
    let guild_id = discord_input_text(record, "guildId");
    let channel_id = discord_input_text(record, "channelId");
    let plan = match kind {
        "post" => {
            let mut plan = json!({
                "op": "createMessage",
                "guildId": guild_id,
                "channelId": channel_id,
                "content": discord_clip_text(&discord_input_text(record, "text"), 2_000),
                "replyTo": discord_input_opt_text(record, "threadId"),
                "buttons": discord_buttons(record),
            });
            if let Some(embeds) = record.get("embeds").and_then(Value::as_array) {
                if !embeds.is_empty() {
                    plan["embeds"] = Value::Array(embeds.clone());
                }
            }
            plan
        }
        "edit" => json!({
            "op": "editMessage",
            "guildId": guild_id,
            "channelId": channel_id,
            "messageId": discord_input_text(record, "messageId"),
            "content": discord_clip_text(&discord_input_text(record, "text"), 2_000),
            "buttons": discord_buttons(record),
        }),
        "delete" => json!({
            "op": "deleteMessage",
            "guildId": guild_id,
            "channelId": channel_id,
            "messageId": discord_input_text(record, "messageId"),
        }),
        "react" => json!({
            "op": "react",
            "guildId": guild_id,
            "channelId": channel_id,
            "messageId": discord_input_text(record, "messageId"),
            "emoji": branch_value(record.get("emoji")),
            "on": flag(record, "on"),
        }),
        "statusReact" => {
            let emoji = match text(record, "reaction").unwrap_or("") {
                "received" => "\u{1F440}",
                "done" => "\u{2705}",
                "failed" => "\u{274C}",
                "stopped" => "\u{23F9}\u{FE0F}",
                _ => return Err("unknown reaction".to_string()),
            };
            json!({
                "op": "react",
                "guildId": guild_id,
                "channelId": channel_id,
                "messageId": discord_input_text(record, "messageId"),
                "emoji": emoji,
                "on": flag(record, "on"),
            })
        }
        "interactionReply" => json!({
            "op": "interactionReply",
            "guildId": guild_id,
            "interactionId": discord_input_text(record, "interactionId"),
            "content": discord_clip_text(&discord_input_text(record, "text"), 2_000),
        }),
        "upload" => {
            let mut plan = json!({
                "op": "upload",
                "guildId": guild_id,
                "channelId": channel_id,
                "replyTo": discord_input_opt_text(record, "threadId"),
                "filename": discord_input_text(record, "filename"),
            });
            if let Some(content) = record.get("content").and_then(Value::as_str) {
                plan["content"] = Value::String(content.to_string());
            }
            plan
        }
        "uploadText" => discord_upload_text_plan(record),
        "listMessages" => json!({
            "op": "listMessages",
            "guildId": guild_id,
            "channelId": channel_id,
            "after": discord_input_text(record, "after"),
            "limit": record.get("limit").and_then(Value::as_u64).unwrap_or(100),
        }),
        "member" => json!({
            "op": "member",
            "guildId": guild_id,
            "userId": discord_input_text(record, "userId"),
        }),
        "channel" => json!({
            "op": "channel",
            "guildId": guild_id,
            "channelId": channel_id,
        }),
        "listChannels" => json!({"op": "listChannels", "guildId": guild_id}),
        "listRoles" => json!({"op": "listRoles", "guildId": guild_id}),
        _ => return Err(invalid()),
    };
    Ok(plan)
}

fn is_js_trim_char(ch: char) -> bool {
    matches!(
        ch,
        '\t'..='\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn chunk_markdown_text(text: &str, limit: usize) -> Vec<String> {
    let fence = "```";
    let reserve = fence.len() + 1;
    let threshold = limit.saturating_sub(reserve * 2);
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_fence = false;
    for line in text.split('\n') {
        let pieces: Vec<String> = if threshold > 0 && line.encode_utf16().count() > threshold {
            hard_split_text(line, threshold)
        } else {
            vec![line.to_string()]
        };
        for piece in pieces {
            let next = if current.is_empty() {
                piece.clone()
            } else {
                format!("{current}\n{piece}")
            };
            let fence_extra = if in_fence { reserve } else { 0 };
            if next.encode_utf16().count() + fence_extra > limit {
                if !current.chars().all(is_js_trim_char) {
                    chunks.push(if in_fence {
                        format!("{current}\n{fence}")
                    } else {
                        current.clone()
                    });
                    current = if in_fence {
                        fence.to_string()
                    } else {
                        String::new()
                    };
                }
                current = if current.is_empty() {
                    piece.clone()
                } else {
                    format!("{current}\n{piece}")
                };
            } else {
                current = next;
            }
        }
        if line.trim_start_matches(is_js_trim_char).starts_with(fence) {
            in_fence = !in_fence;
        }
    }
    if !current.chars().all(is_js_trim_char) && current != fence {
        chunks.push(current);
    }
    if chunks.is_empty() {
        vec![String::new()]
    } else {
        chunks
    }
}

fn hard_split_text(line: &str, size: usize) -> Vec<String> {
    if size == 0 {
        return vec![line.to_string()];
    }
    let units: Vec<u16> = line.encode_utf16().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut index = 0;
    while index < units.len() {
        let mut end = (index + size).min(units.len());
        if end - index > 1 && end < units.len() {
            let before = units[end - 1];
            let after = units[end];
            if (0xD800..=0xDBFF).contains(&before) && (0xDC00..=0xDFFF).contains(&after) {
                end -= 1;
            }
        }
        parts.push(String::from_utf16_lossy(&units[index..end]));
        index = end;
    }
    parts
}

fn discord_chunks_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let value = text(record, "text").unwrap_or("");
    let limit = record
        .get("limit")
        .and_then(Value::as_u64)
        .map(|item| item as usize)
        .unwrap_or(1_960);
    Ok(Value::Array(
        chunk_markdown_text(value, limit)
            .into_iter()
            .map(Value::String)
            .collect(),
    ))
}

fn wa_transport_state_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let state = text(record, "state").unwrap_or("");
    let sink_present = flag(record, "sinkPresent");
    let mapped = matches!(
        state,
        "connecting"
            | "open"
            | "reconnecting"
            | "failing"
            | "logged_out"
            | "replaced"
            | "unreachable"
            | "stopped"
    );
    let mapped_state = match state {
        "connecting" => Some("connecting"),
        "open" => Some("connected"),
        "reconnecting" => Some("reconnecting"),
        "failing" => Some("error"),
        "logged_out" => Some("invalid_token"),
        "replaced" => Some("error"),
        "unreachable" => Some("reconnecting"),
        _ => None,
    };
    Ok(json!({
        "forward": mapped && sink_present,
        "state": mapped_state.map_or(Value::Null, |value| Value::String(value.to_string())),
    }))
}

fn wa_transport_initial_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    Ok(Value::String(
        if flag(record, "sessionOpen") {
            "connected"
        } else {
            "connecting"
        }
        .to_string(),
    ))
}

fn wa_transport_upsert_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let event_type = text(record, "type").ok_or_else(invalid)?;
    let sent_ms = finite_field(record, "sentMs")?;
    let opened_at = finite_field(record, "openedAt")?;
    let synced = bool_field(record, "synced")?;
    let now = finite_field(record, "now")?;
    let fresh = fresh_upsert_value(event_type, sent_ms, opened_at, synced, now);
    let code = if fresh {
        "fresh"
    } else if event_type == "append" {
        "append"
    } else {
        "skip"
    };
    Ok(Value::String(code.to_string()))
}

fn wa_dedup_key_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let chat = record
        .get("chat")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(jid_normalized_user)
        .filter(|value| !value.is_empty());
    let id = record
        .get("id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    Ok(match (chat, id) {
        (Some(chat), Some(id)) => Value::String(format!("{chat}:{id}")),
        _ => Value::Null,
    })
}

fn wa_self_chat_limit_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let at = finite_field(record, "at")?;
    let is_cancel = bool_field(record, "isCancel")?;
    let spans_input: Vec<f64> = record
        .get("spans")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .map(|value| finite_number(Some(value)).ok_or_else(invalid))
        .collect::<Result<Vec<_>, _>>()?;
    let paused_until = finite_field(record, "pausedUntil")?;
    let span_ms = 10_000.0;
    let kept_ms = 6.0 * 60.0 * 60.0 * 1000.0;
    let pause_ms = 10.0 * 60.0 * 1000.0;
    let windows = [
        (10.0 * 60.0 * 1000.0, 30.0),
        (60.0 * 60.0 * 1000.0, 120.0),
        (6.0 * 60.0 * 60.0 * 1000.0, 360.0),
    ];
    let outcome = |action: &str, spans: Vec<f64>, paused: f64| -> Result<Value, String> {
        let span_values: Vec<Value> = spans
            .iter()
            .map(|span| {
                serde_json::Number::from_f64(*span)
                    .map(Value::Number)
                    .ok_or_else(invalid)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let paused_value = serde_json::Number::from_f64(paused)
            .map(Value::Number)
            .ok_or_else(invalid)?;
        Ok(json!({
            "action": action,
            "spans": span_values,
            "pausedUntil": paused_value,
        }))
    };
    if is_cancel {
        return outcome("allow", spans_input, paused_until);
    }
    if at < paused_until {
        return outcome("paused", spans_input, paused_until);
    }
    let kept_bound = ((at - kept_ms) / span_ms).floor();
    let mut spans: Vec<f64> = Vec::new();
    for kept in spans_input {
        if kept > kept_bound && !spans.contains(&kept) {
            spans.push(kept);
        }
    }
    let current = (at / span_ms).floor();
    if !spans.contains(&current) {
        spans.push(current);
    }
    for (window_ms, max_spans) in windows {
        let oldest = ((at - window_ms) / span_ms).floor();
        let count = spans.iter().filter(|kept| **kept > oldest).count() as f64;
        if count > max_spans {
            return outcome("pause", Vec::new(), at + pause_ms);
        }
    }
    outcome("allow", spans, paused_until)
}

fn merge_mentioned_ids(first: Option<&Value>, second: Option<&Value>) -> Vec<Value> {
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for value in [first, second] {
        if let Some(items) = value.and_then(Value::as_array) {
            for item in items {
                if let Some(text) = item.as_str() {
                    if !seen.iter().any(|entry| entry == text) {
                        seen.push(text.to_string());
                        out.push(Value::String(text.to_string()));
                    }
                }
            }
        }
    }
    out
}

fn wa_queue_step_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let pending = record.get("pending").filter(|value| js_truthy(Some(value)));
    let incoming = record
        .get("incoming")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let files_empty = incoming
        .get("files")
        .and_then(Value::as_array)
        .is_none_or(|items| items.is_empty());
    let text_only = files_empty && !js_truthy(incoming.get("replyTo"));
    if pending.is_some() && text_only {
        let previous = pending
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut merged = previous.clone();
        let previous_text = previous.get("text").and_then(Value::as_str).unwrap_or("");
        let incoming_text = incoming.get("text").and_then(Value::as_str).unwrap_or("");
        merged.insert(
            "text".to_string(),
            Value::String(format!("{previous_text}\n{incoming_text}")),
        );
        merged.insert(
            "mentionedUserIds".to_string(),
            Value::Array(merge_mentioned_ids(
                previous.get("mentionedUserIds"),
                incoming.get("mentionedUserIds"),
            )),
        );
        merged.insert(
            "requiresLink".to_string(),
            Value::Bool(
                js_truthy(previous.get("requiresLink")) && js_truthy(incoming.get("requiresLink")),
            ),
        );
        if let Some(value) = incoming.get("platformMessageId") {
            merged.insert("platformMessageId".to_string(), value.clone());
        }
        if let Some(value) = incoming.get("target") {
            merged.insert("target".to_string(), value.clone());
        }
        return Ok(json!({"action": "merge", "message": Value::Object(merged)}));
    }
    if pending.is_some() {
        return Ok(json!({"action": "flushDirect"}));
    }
    if !text_only {
        return Ok(json!({"action": "direct"}));
    }
    Ok(json!({"action": "pending"}))
}

fn wa_context_flags_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let content = record.get("content").cloned().unwrap_or(Value::Null);
    Ok(Value::Object(context_flags(&content)))
}

fn wa_context_info_of_kind_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let content = record.get("content").cloned().unwrap_or(Value::Null);
    let kind = record.get("kind").and_then(Value::as_str);
    Ok(context_info_of_kind(&content, kind))
}

fn wa_message_text_fields_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let content = record.get("content").cloned().unwrap_or(Value::Null);
    let contacts = text(record, "contacts").ok_or_else(invalid)?;
    Ok(Value::Object(message_text_fields(&content, contacts)))
}

fn wa_contact_inputs_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let content = record.get("content").cloned().unwrap_or(Value::Null);
    Ok(Value::Array(contact_inputs(&content)))
}

fn wa_first_copy_levels_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let message = record.get("message").cloned().unwrap_or(Value::Null);
    Ok(Value::Array(first_copy_levels(&message)))
}

fn wa_user_jid_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let number = text(record, "number").ok_or_else(invalid)?;
    Ok(Value::String(user_jid(number)))
}

fn wa_user_of_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let jid = record.get("jid").and_then(Value::as_str).unwrap_or("");
    Ok(user_of_jid(jid).map_or(Value::Null, Value::String))
}

fn wa_normalized_user_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let jid = text(record, "jid").ok_or_else(invalid)?;
    let normalized = jid_normalized_user(jid);
    let user = normalized
        .split('@')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("");
    Ok(Value::String(user.to_string()))
}

fn number_for_lid(lid_numbers: &Map<String, Value>, lid: &str) -> Option<String> {
    lid_numbers
        .get(lid)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn z_lookup(candidates: &[Option<String>], lid_numbers: &Map<String, Value>) -> Option<String> {
    for candidate in candidates {
        if let Some(value) = candidate.as_deref() {
            if is_pn_user(value) {
                return user_of_jid(&jid_normalized_user(value));
            }
        }
    }
    for candidate in candidates {
        if let Some(value) = candidate.as_deref() {
            if is_lid_user(value) {
                let normalized = jid_normalized_user(value);
                if let Some(number) = number_for_lid(lid_numbers, &normalized) {
                    return Some(number);
                }
            }
        }
    }
    None
}

fn y_is_me(
    jid: &str,
    remote_jid_alt: Option<&str>,
    me_number: &str,
    me_lid: Option<&str>,
    lid_numbers: &Map<String, Value>,
) -> bool {
    if is_me_jid(jid, me_number, me_lid) {
        return true;
    }
    if let Some(alt) = remote_jid_alt.filter(|value| !value.is_empty()) {
        if is_me_jid(&jid_normalized_user(alt), me_number, me_lid) {
            return true;
        }
    }
    if is_lid_user(jid) {
        return number_for_lid(lid_numbers, jid).as_deref() == Some(me_number);
    }
    false
}

fn push_lid_candidate(candidates: &mut Vec<String>, value: &str) {
    let normalized = jid_normalized_user(value);
    let candidate = if is_lid_user(value) {
        value.to_string()
    } else if is_lid_user(&normalized) {
        normalized
    } else {
        return;
    };
    if !candidates.contains(&candidate) {
        candidates.push(candidate);
    }
}

fn lid_candidates(
    key: &Map<String, Value>,
    from_me: bool,
    is_group: bool,
    jid: &str,
    content: &Value,
) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();
    let participant_alt = key.get("participantAlt").and_then(Value::as_str);
    let remote_jid_alt = key.get("remoteJidAlt").and_then(Value::as_str);
    let participant = key.get("participant").and_then(Value::as_str);
    if !from_me {
        if let Some(value) = participant_alt {
            push_lid_candidate(&mut candidates, value);
        }
        if let Some(value) = remote_jid_alt {
            push_lid_candidate(&mut candidates, value);
        }
        let l = if is_group { participant } else { Some(jid) };
        if let Some(value) = l {
            push_lid_candidate(&mut candidates, value);
        }
    }
    if is_lid_user(jid) {
        push_lid_candidate(&mut candidates, jid);
    }
    if let Some(value) = remote_jid_alt {
        push_lid_candidate(&mut candidates, value);
    }
    if let Some(value) = participant {
        push_lid_candidate(&mut candidates, value);
    }
    let kind = context_kind(content);
    if let Some(context) = context_info_of_kind(content, kind).as_object() {
        if let Some(mentions) = context.get("mentionedJid").and_then(Value::as_array) {
            for mention in mentions {
                if let Some(text) = mention.as_str() {
                    push_lid_candidate(&mut candidates, text);
                }
            }
        }
    }
    candidates
}

fn inbound_all(input: &Map<String, Value>) -> Result<(Value, Vec<Value>), String> {
    let chat_jid = text(input, "chatJid").unwrap_or("");
    let id = text(input, "id").unwrap_or("");
    let author_id = text(input, "authorId").unwrap_or("");
    let is_group = flag(input, "isGroup");
    let name = text(input, "name").unwrap_or("");
    let decision_type = text(input, "decisionType").unwrap_or("");
    let age_ms = input.get("ageMs").and_then(Value::as_f64).unwrap_or(0.0);
    let history_only = decision_type == "save"
        || flag(input, "historyOnlyFlag")
        || age_ms > WHATSAPP_DAILY_KEEP_MS;
    let mut mutations: Vec<Value> = Vec::new();
    if decision_type == "pair" {
        let event = match input.get("authorNumber").and_then(Value::as_str) {
            Some(number) if !history_only => json!({
                "type": "pairing",
                "chatJid": chat_jid,
                "senderId": number,
                "name": name,
            }),
            _ => Value::Null,
        };
        return Ok((event, mutations));
    }
    let push_name = input
        .get("pushName")
        .filter(|value| !value.is_null())
        .and_then(Value::as_str)
        .map(|value| Value::String(value.to_string()))
        .unwrap_or(Value::Null);
    mutations.push(json!({
        "kind": "rememberName",
        "userId": author_id,
        "name": if flag(input, "fromMe") { Value::Null } else { push_name },
    }));
    if flag(input, "isSelfChat") && flag(input, "otherOpenBotPost") {
        let event = if history_only {
            Value::Null
        } else {
            json!({"type": "otherOpenBot", "chatJid": chat_jid})
        };
        return Ok((event, mutations));
    }
    let files: Vec<Value> = input
        .get("files")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    mutations.push(json!({
        "kind": "rememberKey",
        "id": id,
        "facts": {
            "fromMe": flag(input, "fromMe"),
            "participant": branch_value(input.get("participant")),
            "text": text(input, "text").unwrap_or(""),
        },
    }));
    if let Some(first) = files.first() {
        let file_id = first.get("id").and_then(Value::as_str).unwrap_or("");
        mutations.push(json!({
            "kind": "rememberMedia",
            "fileId": file_id,
            "message": branch_value(input.get("message")),
        }));
    }
    let quoted_thread = text_string(input, "quotedThread");
    let every_message = flag(input, "everyMessage");
    let thread_key = if !is_group {
        "dm".to_string()
    } else if let Some(value) = quoted_thread.clone() {
        value
    } else if every_message {
        "dm".to_string()
    } else {
        id.to_string()
    };
    let target = json!({
        "platformChannelId": chat_jid,
        "replyThreadId": if is_group {
            Value::String(format!("{thread_key}:{id}"))
        } else if flag(input, "isSelfChat") {
            Value::String(format!("dm:{id}"))
        } else {
            Value::Null
        },
    });
    let raw_text = text(input, "text").unwrap_or("");
    let trimmed = js_trim(raw_text).to_lowercase();
    let approve = matches!(trimmed.as_str(), "1" | "approve" | "yes");
    let decline = matches!(trimmed.as_str(), "2" | "deny" | "no");
    if !history_only && (approve || decline) && files.is_empty() {
        let menus = input
            .get("menus")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut hit: Option<(String, Value)> = None;
        if let Some(quoted_id) = text(input, "quotedId") {
            for entry in &menus {
                let Some(pair) = entry.as_array() else {
                    continue;
                };
                if pair.first().and_then(Value::as_str) == Some(quoted_id) {
                    hit = Some((
                        quoted_id.to_string(),
                        pair.get(1).cloned().unwrap_or(Value::Null),
                    ));
                    break;
                }
            }
        }
        let hit = hit.or_else(|| {
            if every_message {
                return None;
            }
            let mut found: Option<(String, Value)> = None;
            for entry in &menus {
                let Some(pair) = entry.as_array() else {
                    continue;
                };
                let mid = pair
                    .first()
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let menu = pair.get(1).cloned().unwrap_or(Value::Null);
                if menu.get("chatJid").and_then(Value::as_str) == Some(chat_jid)
                    && menu.get("threadKey").and_then(Value::as_str) == Some(thread_key.as_str())
                {
                    found = Some((mid, menu));
                }
            }
            found
        });
        if let Some((mid, menu)) = hit {
            let want = if approve { "accept" } else { "decline" };
            let button = menu
                .get("buttons")
                .and_then(Value::as_array)
                .and_then(|buttons| {
                    buttons
                        .iter()
                        .find(|button| button.get("action").and_then(Value::as_str) == Some(want))
                        .cloned()
                });
            if let Some(button) = button {
                let event = json!({
                    "type": "action",
                    "action": {
                        "type": "approval",
                        "decision": if approve { "accept" } else { "decline" },
                        "token": branch_value(button.get("token")),
                        "actorId": author_id,
                        "target": target,
                        "platformMessageId": mid,
                    },
                });
                return Ok((event, mutations));
            }
        }
    }
    let mentions_of_me = string_array(input.get("mentionsOfMe"));
    let names_me = !mentions_of_me.is_empty();
    let replies_to_post = flag(input, "repliesToPost");
    let addressed = !is_group || names_me || (every_message && !flag(input, "otherOpenBotPost"));
    let remembered_text = if !raw_text.is_empty() {
        raw_text.to_string()
    } else {
        files
            .iter()
            .filter_map(|file| file.get("name").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut remembered = json!({
        "id": id,
        "chatJid": chat_jid,
        "threadKey": thread_key,
        "authorId": author_id,
        "authorName": name,
        "text": remembered_text,
        "sentAt": text(input, "sentAtIso").unwrap_or(""),
    });
    if !files.is_empty() {
        if let Some(record) = remembered.as_object_mut() {
            record.insert("files".to_string(), Value::Array(files.clone()));
        }
    }
    if history_only || (is_group && !addressed && quoted_thread.is_none()) {
        mutations.push(json!({"kind": "rememberMessage", "message": remembered}));
        return Ok((Value::Null, mutations));
    }
    let mentioned = string_array(input.get("mentioned"));
    let mentioned_user_ids: Vec<Value> = mentioned
        .iter()
        .filter(|jid| !mentions_of_me.contains(jid))
        .filter_map(|jid| {
            let user = jid
                .split('@')
                .next()
                .unwrap_or("")
                .split(':')
                .next()
                .unwrap_or("");
            if user.is_empty() {
                None
            } else {
                Some(Value::String(user.to_string()))
            }
        })
        .collect();
    let mut inbound = json!({
        "dedupKey": format!("{chat_jid}:{id}"),
        "platformChannelId": chat_jid,
        "threadKey": thread_key,
        "target": target,
        "platformMessageId": id,
        "isDirect": !is_group,
        "requiresLink": is_group && !names_me && !replies_to_post && !every_message,
        "authorId": author_id,
        "text": text(input, "mentionedText").unwrap_or(""),
        "mentionedUserIds": mentioned_user_ids,
        "files": files,
    });
    if every_message && (names_me || replies_to_post) {
        if let Some(record) = inbound.as_object_mut() {
            record.insert("mentioned".to_string(), Value::Bool(true));
        }
    }
    if let Some(reply_to) = input.get("replyTo") {
        if !reply_to.is_null() {
            if let Some(record) = inbound.as_object_mut() {
                record.insert("replyTo".to_string(), reply_to.clone());
            }
        }
    }
    mutations.push(json!({"kind": "rememberMessage", "message": remembered}));
    let event = json!({
        "type": "message",
        "message": inbound,
        "chatJid": chat_jid,
        "isGroup": is_group,
    });
    Ok((event, mutations))
}

fn quoted_reply(
    raw_chat: &str,
    chat_jid: &str,
    quoted_id: &str,
    is_group: bool,
    context: &Map<String, Value>,
    now: f64,
    resolved: &Map<String, Value>,
) -> Option<(Value, Option<Value>)> {
    let quoted_message = context.get("quotedMessage")?;
    let content = normalize_message_content(quoted_message)?;
    let participant = context
        .get("participant")
        .and_then(Value::as_str)
        .map(jid_normalized_user);
    let quote_user = participant.as_deref().and_then(user_of_jid);
    let media = resolved
        .get("quoteMedia")
        .filter(|value| js_truthy(Some(value)));
    let media_content = media
        .and_then(|value| value.get("message"))
        .filter(|value| js_truthy(Some(value)))
        .and_then(normalize_message_content);
    let chosen = media_content.unwrap_or(content);
    let files = inbound_files(&chosen, chat_jid, quoted_id);
    let mut mutation: Option<Value> = None;
    if !files.is_empty() && media.is_none() {
        let file_id = files[0].get("id").and_then(Value::as_str).unwrap_or("");
        let mut key = Map::new();
        key.insert("remoteJid".to_string(), Value::String(raw_chat.to_string()));
        key.insert("id".to_string(), Value::String(quoted_id.to_string()));
        key.insert("fromMe".to_string(), Value::Bool(false));
        if is_group {
            if let Some(participant) = context.get("participant").and_then(Value::as_str) {
                key.insert(
                    "participant".to_string(),
                    Value::String(participant.to_string()),
                );
            }
        }
        mutation = Some(json!({
            "kind": "rememberMedia",
            "fileId": file_id,
            "message": {
                "key": Value::Object(key),
                "message": value_or_null(context.get("quotedMessage")),
            },
        }));
    }
    let contacts = contacts_text(&chosen);
    let message_text_value = message_text_with_contacts(&chosen, &contacts);
    let files_note = if files.is_empty() {
        String::new()
    } else {
        format!(
            "(Attached files: {})",
            files
                .iter()
                .filter_map(|file| file.get("name").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let text = if files_note.is_empty() {
        message_text_value
    } else if message_text_value.is_empty() {
        files_note
    } else {
        format!("{message_text_value}\n{files_note}")
    };
    let quote_name = match quote_user.as_deref() {
        Some(user) if !user.is_empty() => match resolved.get("quoteName") {
            Some(Value::String(name)) => name.clone(),
            _ => user.to_string(),
        },
        _ => "WhatsApp".to_string(),
    };
    let author_name = if quote_user.as_deref().is_some_and(|user| !user.is_empty()) {
        quote_name
    } else {
        "WhatsApp".to_string()
    };
    let reply = json!({
        "authorName": author_name,
        "text": text,
        "mentionedUserIds": [],
        "sentAt": iso_time(now as i64),
        "messageId": quoted_id,
        "files": files,
    });
    Some((reply, mutation))
}

fn value_or_null(value: Option<&Value>) -> Value {
    value.cloned().unwrap_or(Value::Null)
}

fn wa_inbound_op(input: &Value) -> Result<Value, String> {
    let record = object_of(input)?;
    let message = record.get("message").ok_or_else(invalid)?;
    let resolved = record
        .get("resolved")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let key = message
        .get("key")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let remote_jid = key.get("remoteJid").and_then(Value::as_str).unwrap_or("");
    let id = key.get("id").and_then(Value::as_str).unwrap_or("");
    let body = message
        .get("message")
        .filter(|value| js_truthy(Some(value)));
    if remote_jid.is_empty() || id.is_empty() || body.is_none() {
        return Ok(json!({"event": null, "mutations": []}));
    }
    let stub_type = message.get("messageStubType").and_then(Value::as_f64);
    if stub_type == Some(2.0) {
        return Ok(json!({"event": null, "mutations": []}));
    }
    if remote_jid == "status@broadcast"
        || remote_jid.ends_with("@newsletter")
        || remote_jid.ends_with("@broadcast")
    {
        return Ok(json!({"event": null, "mutations": []}));
    }
    let from_me = js_truthy(key.get("fromMe"));
    if from_me {
        let Some(own_post) = resolved.get("ownPostMessage").and_then(Value::as_bool) else {
            return Ok(json!({"need": {"ownPostMessage": id}}));
        };
        if own_post {
            return Ok(json!({"event": null, "mutations": []}));
        }
    }
    let sent_at_ms = record
        .get("sentAtMs")
        .and_then(Value::as_f64)
        .unwrap_or(f64::NAN);
    let now = record
        .get("now")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let age_ms = now - sent_at_ms;
    if age_ms > WHATSAPP_HISTORY_KEEP_MS {
        return Ok(json!({"event": null, "mutations": []}));
    }
    let content_value = message.get("message").cloned().unwrap_or(Value::Null);
    let content = normalize_message_content(&content_value);
    let Some(content) = content else {
        return Ok(json!({"event": null, "mutations": []}));
    };
    if js_truthy(content.get("reactionMessage")) {
        return Ok(json!({"event": null, "mutations": []}));
    }
    let protocol = content
        .get("protocolMessage")
        .filter(|value| js_truthy(Some(value)))
        .cloned();
    if let Some(protocol_value) = &protocol {
        let protocol_record = protocol_value.as_object();
        let has_id = protocol_record
            .and_then(|entry| entry.get("key"))
            .and_then(Value::as_object)
            .and_then(|entry| entry.get("id"))
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty());
        let is_revoke = protocol_record
            .and_then(|entry| entry.get("type"))
            .and_then(Value::as_f64)
            == Some(0.0);
        let edited_text = protocol_record
            .and_then(|entry| entry.get("editedMessage"))
            .and_then(normalize_message_content)
            .map(|edited| message_text(&edited))
            .unwrap_or_default();
        let kind = protocol_record.and_then(|entry| entry.get("type"));
        if !saved_change(kind, 0.0, 14.0) {
            return Ok(json!({"event": null, "mutations": []}));
        }
        let code = if !has_id {
            "none"
        } else if is_revoke {
            "forget"
        } else if !edited_text.is_empty() {
            "edit"
        } else {
            "none"
        };
        if code == "none" {
            return Ok(json!({"event": null, "mutations": []}));
        }
    }
    let me = record
        .get("me")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let me_number = me.get("number").and_then(Value::as_str).unwrap_or("");
    let me_lid = me.get("lid").and_then(Value::as_str);
    let rules = record
        .get("rules")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let j = jid_normalized_user(remote_jid);
    let is_group = j.ends_with("@g.us");
    let participant = key.get("participant").and_then(Value::as_str);
    let l = if is_group {
        participant.map(str::to_string)
    } else if from_me {
        None
    } else {
        Some(j.clone())
    };
    let participant_alt = key.get("participantAlt").and_then(Value::as_str);
    let remote_jid_alt = key.get("remoteJidAlt").and_then(Value::as_str);
    let candidates = lid_candidates(key, from_me, is_group, &j, &content);
    if !candidates.is_empty() && resolved.get("lids").and_then(Value::as_object).is_none() {
        return Ok(json!({"need": {"lids": candidates}}));
    }
    let empty_lids = Map::new();
    let lid_numbers = resolved
        .get("lids")
        .and_then(Value::as_object)
        .unwrap_or(&empty_lids);
    let m: Option<String> = if from_me {
        Some(me_number.to_string())
    } else {
        let z_candidates = [
            participant_alt.map(str::to_string),
            remote_jid_alt.map(str::to_string),
            l.clone(),
        ];
        z_lookup(&z_candidates, lid_numbers)
    };
    let self_chat = !is_group && y_is_me(&j, remote_jid_alt, me_number, me_lid, lid_numbers);
    let o: Option<String> = if is_group || self_chat {
        None
    } else if from_me {
        z_lookup(
            &[remote_jid_alt.map(str::to_string), Some(j.clone())],
            lid_numbers,
        )
    } else {
        m.clone()
    };
    let p = if is_group {
        j.clone()
    } else if self_chat {
        user_jid(me_number)
    } else if let Some(o_value) = o.as_deref().filter(|value| !value.is_empty()) {
        user_jid(o_value)
    } else {
        j.clone()
    };
    let decision = sender_decision(
        rules,
        is_group,
        &p,
        m.as_deref(),
        o.as_deref(),
        self_chat,
        from_me,
    );
    if decision == "ignore" {
        return Ok(json!({"event": null, "mutations": []}));
    }
    let r = m
        .clone()
        .or_else(|| l.as_deref().and_then(user_of_jid))
        .unwrap_or_else(|| me_number.to_string());
    if let Some(protocol_value) = &protocol {
        let protocol_record = protocol_value.as_object();
        let protocol_id = protocol_record
            .and_then(|entry| entry.get("key"))
            .and_then(Value::as_object)
            .and_then(|entry| entry.get("id"))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let is_revoke = protocol_record
            .and_then(|entry| entry.get("type"))
            .and_then(Value::as_f64)
            == Some(0.0);
        let edited_text = protocol_record
            .and_then(|entry| entry.get("editedMessage"))
            .and_then(normalize_message_content)
            .map(|edited| message_text(&edited))
            .unwrap_or_default();
        let mut mutations: Vec<Value> = Vec::new();
        if let Some(protocol_id) = protocol_id {
            if is_revoke {
                mutations.push(json!({
                    "kind": "forgetMessage",
                    "chatJid": p,
                    "authorId": r,
                    "messageId": protocol_id,
                }));
            } else if !edited_text.is_empty() {
                mutations.push(json!({
                    "kind": "editMessage",
                    "chatJid": p,
                    "authorId": r,
                    "messageId": protocol_id,
                    "text": edited_text,
                }));
            }
        }
        return Ok(json!({"event": null, "mutations": mutations}));
    }
    let raw_levels_source = message.get("message").cloned().unwrap_or(Value::Null);
    let levels = first_copy_levels(&raw_levels_source);
    let copy_id = first_copy_id(&levels);
    let copy_needs_check = copy_id.as_deref().is_some_and(|value| !value.is_empty());
    if copy_needs_check && !resolved.contains_key("copyKnown") {
        return Ok(json!({"need": {"copyId": copy_id}}));
    }
    if copy_needs_check && resolved.get("copyKnown") == Some(&Value::Bool(true)) {
        return Ok(json!({"event": null, "mutations": []}));
    }
    let context = context_info_of_kind(&content, context_kind(&content))
        .as_object()
        .cloned()
        .unwrap_or_default();
    let quoted_id = context
        .get("stanzaId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let mentioned: Vec<String> = context
        .get("mentionedJid")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(jid_normalized_user)
                .collect()
        })
        .unwrap_or_default();
    let mut mine: Vec<String> = Vec::new();
    for jid in &mentioned {
        if is_me_jid(jid, me_number, me_lid)
            || (is_lid_user(jid) && number_for_lid(lid_numbers, jid).as_deref() == Some(me_number))
        {
            if !mine.contains(jid) {
                mine.push(jid.clone());
            }
        }
    }
    if let Some(id) = &quoted_id {
        let participant = context.get("participant").and_then(Value::as_str);
        let quote_user = participant
            .map(jid_normalized_user)
            .as_deref()
            .and_then(user_of_jid);
        if !resolved.contains_key("quoteResolved") {
            return Ok(json!({"need": {
                "quoteId": id,
                "quoteUser": quote_user,
                "chatJid": p,
            }}));
        }
    }
    let contacts_value = contacts_text(&content);
    let text_value = message_text_with_contacts(&content, &contacts_value);
    if !resolved.contains_key("otherOpenBotPost") {
        return Ok(json!({"need": {"text": text_value}}));
    }
    let other_open_bot_post = resolved
        .get("otherOpenBotPost")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let push_name_value = message.get("pushName").and_then(Value::as_str);
    let trimmed_push = push_name_value
        .map(js_trim)
        .filter(|value| !value.is_empty());
    let name = trimmed_push
        .map(str::to_string)
        .or_else(|| m.clone().filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "WhatsApp".to_string());
    let sender_is_me = quoted_id
        .as_ref()
        .is_some_and(|_| resolved.get("quoteOwnPost") == Some(&Value::Bool(true)));
    let participant_user = context
        .get("participant")
        .and_then(Value::as_str)
        .map(jid_normalized_user);
    let mentions_self_quote = quoted_id.is_some()
        && (sender_is_me
            || participant_user
                .as_deref()
                .is_some_and(|value| is_me_jid(value, me_number, me_lid)));
    let quoted_thread = resolved
        .get("quoteThread")
        .and_then(Value::as_str)
        .map(str::to_string);
    let (mut mutations_prefix, reply_to) = if quoted_id
        .as_deref()
        .is_some_and(|value| !value.is_empty())
        && js_truthy(context.get("quotedMessage"))
        && !mentions_self_quote
    {
        match quoted_reply(
            remote_jid,
            &p,
            quoted_id.as_deref().unwrap_or(""),
            is_group,
            &context,
            now,
            &resolved,
        ) {
            Some((reply, mutation)) => (mutation.into_iter().collect::<Vec<Value>>(), Some(reply)),
            None => (Vec::new(), None),
        }
    } else {
        (Vec::new(), None)
    };
    let every_message = is_group && answers_every_message(rules, &p);
    let files = inbound_files(&content, &p, id);
    let mentioned_text = with_mentions_text(&text_value, &mentioned, &mine);
    let age_ms_value = now - sent_at_ms;
    let sent_at_iso = {
        let ms = if sent_at_ms.is_finite() && sent_at_ms != 0.0 {
            sent_at_ms
        } else {
            current_time_ms() as f64
        };
        iso_time(ms as i64)
    };
    let mut fields = Map::new();
    fields.insert("message".to_string(), message.clone());
    fields.insert("chatJid".to_string(), Value::String(p));
    fields.insert("isGroup".to_string(), Value::Bool(is_group));
    fields.insert("authorId".to_string(), Value::String(r));
    fields.insert(
        "authorNumber".to_string(),
        m.map_or(Value::Null, Value::String),
    );
    fields.insert("id".to_string(), Value::String(id.to_string()));
    fields.insert("fromMe".to_string(), Value::Bool(from_me));
    fields.insert(
        "participant".to_string(),
        key.get("participant").cloned().unwrap_or(Value::Null),
    );
    fields.insert(
        "pushName".to_string(),
        message.get("pushName").cloned().unwrap_or(Value::Null),
    );
    fields.insert(
        "decisionType".to_string(),
        Value::String(decision.to_string()),
    );
    fields.insert(
        "historyOnlyFlag".to_string(),
        Value::Bool(flag(record, "historyOnly")),
    );
    fields.insert("ageMs".to_string(), json!(age_ms_value));
    fields.insert("sentAtIso".to_string(), Value::String(sent_at_iso));
    fields.insert("name".to_string(), Value::String(name));
    fields.insert(
        "quotedId".to_string(),
        quoted_id.map_or(Value::Null, Value::String),
    );
    fields.insert(
        "mentioned".to_string(),
        Value::Array(mentioned.iter().cloned().map(Value::String).collect()),
    );
    fields.insert(
        "mentionsOfMe".to_string(),
        Value::Array(mine.iter().cloned().map(Value::String).collect()),
    );
    fields.insert("repliesToPost".to_string(), Value::Bool(sender_is_me));
    fields.insert("repliesToMe".to_string(), Value::Bool(mentions_self_quote));
    fields.insert(
        "quotedThread".to_string(),
        quoted_thread.map_or(Value::Null, Value::String),
    );
    fields.insert("everyMessage".to_string(), Value::Bool(every_message));
    fields.insert("isSelfChat".to_string(), Value::Bool(self_chat));
    fields.insert(
        "otherOpenBotPost".to_string(),
        Value::Bool(other_open_bot_post),
    );
    fields.insert("files".to_string(), Value::Array(files));
    fields.insert("replyTo".to_string(), reply_to.unwrap_or(Value::Null));
    fields.insert("mentionedText".to_string(), Value::String(mentioned_text));
    fields.insert("text".to_string(), Value::String(text_value));
    fields.insert(
        "menus".to_string(),
        record.get("menus").cloned().unwrap_or_else(|| json!([])),
    );
    let (event, mut mutations) = inbound_all(&fields)?;
    if !mutations_prefix.is_empty() {
        mutations_prefix.append(&mut mutations);
        mutations = mutations_prefix;
    }
    Ok(json!({"event": event, "mutations": mutations}))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text(input, "op").ok_or_else(invalid)?;
    let op = op
        .strip_prefix("messagingDriverLogic.")
        .ok_or_else(invalid)?;
    let value = match op {
        "waSentAt" => wa_sent_at_op(&request)?,
        "waIsoTime" => wa_iso_time_op(&request)?,
        "waFreshUpsert" => wa_fresh_upsert_op(&request)?,
        "waContextFlags" => wa_context_flags_op(&request)?,
        "waContextInfoOfKind" => wa_context_info_of_kind_op(&request)?,
        "waMessageTextFields" => wa_message_text_fields_op(&request)?,
        "waContactInputs" => wa_contact_inputs_op(&request)?,
        "waFirstCopyLevels" => wa_first_copy_levels_op(&request)?,
        "waUserJid" => wa_user_jid_op(&request)?,
        "waUserOf" => wa_user_of_op(&request)?,
        "waNormalizedUser" => wa_normalized_user_op(&request)?,
        "waInbound" => wa_inbound_op(&request)?,
        "waTransportState" => wa_transport_state_op(&request)?,
        "waTransportInitial" => wa_transport_initial_op(&request)?,
        "waTransportUpsert" => wa_transport_upsert_op(&request)?,
        "waDedupKey" => wa_dedup_key_op(&request)?,
        "waSelfChatLimit" => wa_self_chat_limit_op(&request)?,
        "waQueueStep" => wa_queue_step_op(&request)?,
        "waSenderPolicy" => wa_sender_policy_op(&request)?,
        "waNumberForms" => wa_number_forms_op(&request)?,
        "waContactSenderId" => wa_contact_sender_id_op(&request)?,
        "waGroupList" => wa_group_list_op(&request)?,
        "waFinishDetails" => wa_finish_details_op(&request)?,
        "tgPlacement" => tg_placement_op(&request)?,
        "tgThreadKey" => tg_thread_key_op(&request)?,
        "tgReplyThreadKey" => tg_reply_thread_key_op(&request)?,
        "tgMentionIds" => tg_mention_ids_op(&request)?,
        "tgContentPlan" => tg_content_plan_op(&request)?,
        "tgReactPlan" => tg_react_plan_op(&request)?,
        "tgAddEmojiPlan" => tg_add_emoji_plan_op(&request)?,
        "tgUploadGate" => tg_upload_gate_op(&request)?,
        "tgDownloadGate" => tg_download_gate_op(&request)?,
        "tgAnswerMode" => tg_answer_mode_op(&request)?,
        "tgErrorMatch" => tg_error_match_op(&request)?,
        "tgRateLimitStep" => tg_rate_limit_step_op(&request)?,
        "slackLookupFailure" => slack_lookup_failure_op(&request)?,
        "slackResponseMessages" => slack_response_messages_op(&request)?,
        "slackReactionName" => slack_reaction_name_op(&request)?,
        "slackIsUserId" => slack_is_user_id_op(&request)?,
        "slackMention" => slack_mention_op(&request)?,
        "slackTemporaryLookup" => slack_temporary_lookup_op(&request)?,
        "slackAuthorLabel" => slack_author_label_op(&request)?,
        "slackAuthorName" => slack_author_name_op(&request)?,
        "slackPlaceName" => slack_place_name_op(&request)?,
        "slackNativeRequest" => slack_native_request_op(&request)?,
        "slackFallback" => slack_fallback_op(&request)?,
        "discordPlan" => discord_plan_op(&request)?,
        "discordChunks" => discord_chunks_op(&request)?,
        _ => return Err(invalid()),
    };
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}
