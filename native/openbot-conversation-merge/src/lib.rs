use serde_json::{Map, Value};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const DAY_MS: i64 = 86_400_000;
const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = floor_div(y, 400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_iso_ms(value: &str) -> Option<i64> {
    let (date_part, time_part) = match value.split_once('T') {
        Some((date, time)) => (date, Some(time)),
        None => (value, None),
    };
    let mut date_split = date_part.split('-');
    let year: i64 = date_split.next()?.parse().ok()?;
    let month: i64 = date_split.next()?.parse().ok()?;
    let day: i64 = date_split.next()?.parse().ok()?;
    if date_split.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (hour, minute, second, zone_offset_ms) = match time_part {
        Some(time) => {
            let (clock, offset) = if let Some(stripped) = time.strip_suffix('Z') {
                (stripped, 0i64)
            } else if time.len() > 6 && matches!(time.as_bytes()[time.len() - 6], b'+' | b'-') && time.as_bytes()[time.len() - 3] == b':' {
                let sign: i64 = if time.as_bytes()[time.len() - 6] == b'-' { -1 } else { 1 };
                let zh: i64 = time[time.len() - 5..time.len() - 3].parse().ok()?;
                let zm: i64 = time[time.len() - 2..].parse().ok()?;
                (&time[..time.len() - 6], sign * (zh * 3_600_000 + zm * 60_000))
            } else if time.len() > 5 && matches!(time.as_bytes()[time.len() - 5], b'+' | b'-') {
                let sign: i64 = if time.as_bytes()[time.len() - 5] == b'-' { -1 } else { 1 };
                let zh: i64 = time[time.len() - 4..time.len() - 2].parse().ok()?;
                let zm: i64 = time[time.len() - 2..].parse().ok()?;
                (&time[..time.len() - 5], sign * (zh * 3_600_000 + zm * 60_000))
            } else {
                (time, 0i64)
            };
            let mut clock_split = clock.split(':');
            let hour: i64 = clock_split.next()?.parse().ok()?;
            let minute: i64 = clock_split.next()?.parse().ok()?;
            let second_part = clock_split.next().unwrap_or("0");
            let second_text = second_part.split('.').next().unwrap_or(second_part);
            let second: i64 = second_text.parse().ok()?;
            if clock_split.next().is_some() || hour > 23 || minute > 59 || second > 60 {
                return None;
            }
            (hour, minute, second, offset)
        }
        None => (0, 0, 0, 0),
    };
    Some(days_from_civil(year, month, day) * DAY_MS + hour * 3_600_000 + minute * 60_000 + second * 1000 - zone_offset_ms)
}

fn is_nullish(value: Option<&Value>) -> bool {
    matches!(value, None | Some(Value::Null))
}

fn as_str(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str)
}

fn image_pixel_size(value: Option<&Value>) -> Option<(i64, i64)> {
    let text = js_trim(as_str(value)?);
    let separator = text.find(['x', 'X', '×'])?;
    let (left, right) = (&text[..separator], &text[separator + text[separator..].chars().next()?.len_utf8()..]);
    let parse_part = |part: &str| -> Option<i64> {
        let trimmed = js_trim(part);
        if trimmed.is_empty() || trimmed.len() > 5 || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        trimmed.parse().ok()
    };
    let width = parse_part(left)?;
    let height = parse_part(right)?;
    if width > 0 && height > 0 {
        Some((width, height))
    } else {
        None
    }
}

fn merge_image_info(stored: Option<&Value>, update: Option<&Value>) -> Option<Value> {
    if is_nullish(stored) {
        return update.cloned();
    }
    if is_nullish(update) {
        return stored.cloned();
    }
    let stored_obj = stored.and_then(Value::as_object)?;
    let update_obj = update.and_then(Value::as_object)?;
    let mut result = update_obj.clone();
    if !update_obj.contains_key("prompt") && stored_obj.contains_key("prompt") {
        result.insert("prompt".to_string(), stored_obj.get("prompt")?.clone());
    }
    let keep_size = image_pixel_size(Some(&Value::String(stored_obj.get("resolution").and_then(Value::as_str).unwrap_or("").to_string()))).is_some()
        && image_pixel_size(Some(&Value::String(update_obj.get("resolution").and_then(Value::as_str).unwrap_or("").to_string()))).is_none();
    if keep_size {
        if let Some(resolution) = stored_obj.get("resolution") {
            result.insert("resolution".to_string(), resolution.clone());
        }
        if let Some(aspect) = stored_obj.get("aspectRatio") {
            result.insert("aspectRatio".to_string(), aspect.clone());
        }
    }
    Some(Value::Object(result))
}

fn merge_two(previous: &Value, message: &Value) -> Value {
    let previous_obj = previous.as_object().cloned().unwrap_or_default();
    let message_obj = message.as_object().cloned().unwrap_or_default();
    let mut merged = previous_obj.clone();
    for (key, value) in &message_obj {
        merged.insert(key.clone(), value.clone());
    }
    let live_exchange = message_obj.get("exchange");
    let live_deliveries_len = live_exchange
        .and_then(|exchange| exchange.get("deliveries"))
        .and_then(Value::as_array)
        .map(|deliveries| deliveries.len())
        .unwrap_or(0);
    let exchange = if live_deliveries_len > 0 {
        live_exchange.cloned()
    } else if let Some(previous_exchange) = previous_obj.get("exchange").filter(|value| !value.is_null()) {
        Some(previous_exchange.clone())
    } else {
        live_exchange.cloned()
    };
    if let Some(exchange_value) = exchange && exchange_value.is_object() {
        merged.insert("exchange".to_string(), exchange_value);
    }
    if is_nullish(message_obj.get("attachments")) {
        match previous_obj.get("attachments") {
            Some(value) if !value.is_null() => {
                merged.insert("attachments".to_string(), value.clone());
            }
            _ => {
                merged.remove("attachments");
            }
        }
    }
    match merge_image_info(previous_obj.get("imageGeneration"), message_obj.get("imageGeneration")) {
        Some(value) if !value.is_null() => {
            merged.insert("imageGeneration".to_string(), value);
        }
        _ => {
            merged.remove("imageGeneration");
        }
    }
    if is_nullish(message_obj.get("videoGeneration")) {
        match previous_obj.get("videoGeneration") {
            Some(value) if !value.is_null() => {
                merged.insert("videoGeneration".to_string(), value.clone());
            }
            _ => {
                merged.remove("videoGeneration");
            }
        }
    }
    Value::Object(merged)
}

fn message_time(message: &Value) -> i64 {
    as_str(message.get("createdAt")).and_then(parse_iso_ms).unwrap_or(MAX_SAFE_INTEGER)
}

fn turn_rank(message: &Value) -> i64 {
    let direction = message.get("exchange").and_then(|exchange| exchange.get("direction")).and_then(Value::as_str);
    let author = as_str(message.get("author")).unwrap_or("");
    let item_type = as_str(message.get("itemType")).unwrap_or("");
    if direction == Some("incoming") || author == "user" {
        return 0;
    }
    if author == "assistant" && (item_type == "commentary" || item_type == "plan") {
        return 1;
    }
    if direction == Some("outgoing") {
        return 2;
    }
    if author == "assistant" {
        return 3;
    }
    2
}

fn turn_of(message: &Value) -> Option<String> {
    match as_str(message.get("turnId")) {
        Some(turn) if !turn.is_empty() => Some(turn.to_string()),
        _ => None,
    }
}

fn sort_messages(messages: &mut Vec<Value>) {
    let original_indexes: Vec<usize> = (0..messages.len()).collect();
    let mut groups: HashMap<String, (i64, usize)> = HashMap::new();
    let mut group_keys: Vec<String> = Vec::with_capacity(messages.len());
    for (index, message) in messages.iter().enumerate() {
        let key = match turn_of(message) {
            Some(turn) => format!("turn:{turn}"),
            None => format!("message:{index}"),
        };
        let time = message_time(message);
        match groups.get_mut(&key) {
            Some((started_at, first_index)) => {
                *started_at = (*started_at).min(time);
                *first_index = (*first_index).min(index);
            }
            None => {
                groups.insert(key.clone(), (time, index));
            }
        }
        group_keys.push(key);
    }
    let mut user_times: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    let mut first_times: BTreeMap<String, i64> = BTreeMap::new();
    let mut question_times: BTreeMap<String, i64> = BTreeMap::new();
    for message in messages.iter() {
        let Some(turn) = turn_of(message) else { continue };
        let time = message_time(message);
        let entry = first_times.entry(turn.clone()).or_insert(time);
        *entry = (*entry).min(time);
        let has_question = message.get("questionPrompt").is_some_and(|value| !value.is_null());
        if has_question {
            let entry = question_times.entry(turn.clone()).or_insert(time);
            *entry = (*entry).min(time);
        }
        if turn_rank(message) != 0 {
            continue;
        }
        user_times.entry(turn).or_default().push(time);
    }
    let mut steered_at: BTreeMap<String, i64> = BTreeMap::new();
    for (turn, times) in &mut user_times {
        times.sort_unstable();
        if let Some(second) = times.get(1) {
            steered_at.insert(turn.clone(), *second);
        }
    }
    for message in messages.iter() {
        let Some(turn) = turn_of(message) else { continue };
        if turn_rank(message) != 0 {
            continue;
        }
        let time = message_time(message);
        let steered = message.get("steered").and_then(Value::as_bool).unwrap_or(false);
        let starts_after = if steered { first_times.get(&turn) } else { question_times.get(&turn) };
        if let Some(starts_after) = starts_after
            && time > *starts_after
            && steered_at.get(&turn).is_none_or(|steer_at| time < *steer_at)
        {
            steered_at.insert(turn, time);
        }
    }
    let decorated: Vec<(Value, usize, String, i64, i64)> = messages
        .iter()
        .cloned()
        .zip(original_indexes)
        .zip(group_keys)
        .map(|((value, index), key)| {
            let time = message_time(&value);
            let rank = turn_rank(&value);
            (value, index, key, time, rank)
        })
        .collect();
    let mut sorted: Vec<(Value, usize, String, i64, i64)> = decorated;
    sorted.sort_by(|left, right| {
        let left_group = groups.get(&left.2);
        let right_group = groups.get(&right.2);
        if let (Some(left_group), Some(right_group)) = (left_group, right_group)
            && left.2 != right.2
        {
            if left_group.0 != right_group.0 {
                return left_group.0.cmp(&right_group.0);
            }
            if left_group.1 != right_group.1 {
                return left_group.1.cmp(&right_group.1);
            }
        }
        let left_turn = turn_of(&left.0);
        let right_turn = turn_of(&right.0);
        if let (Some(left_turn), Some(right_turn)) = (&left_turn, &right_turn)
            && left_turn == right_turn
        {
            let steer_at = steered_at.get(left_turn);
            let left_steered = steer_at.is_some_and(|at| left.3 >= *at);
            let right_steered = steer_at.is_some_and(|at| right.3 >= *at);
            if left_steered != right_steered {
                return if left_steered { Ordering::Greater } else { Ordering::Less };
            }
            let rank_diff = if left_steered { Ordering::Equal } else { left.4.cmp(&right.4) };
            if rank_diff != Ordering::Equal {
                return rank_diff;
            }
        }
        let time_diff = left.3.cmp(&right.3);
        if time_diff != Ordering::Equal {
            return time_diff;
        }
        left.1.cmp(&right.1)
    });
    *messages = sorted.into_iter().map(|(value, _, _, _, _)| value).collect();
}

fn merge_messages(stored: &[Value], live: &[Value]) -> Result<Vec<Value>, String> {
    let mut order: Vec<String> = Vec::new();
    let mut by_id: HashMap<String, Value> = HashMap::new();
    for message in stored {
        let id = as_str(message.get("id")).ok_or_else(|| "invalidRequest".to_string())?;
        if !by_id.contains_key(id) {
            order.push(id.to_string());
        }
        by_id.insert(id.to_string(), message.clone());
    }
    for message in live {
        let id = as_str(message.get("id")).ok_or_else(|| "invalidRequest".to_string())?;
        match by_id.get(id) {
            Some(previous) => {
                let merged = merge_two(previous, message);
                by_id.insert(id.to_string(), merged);
            }
            None => {
                order.push(id.to_string());
                by_id.insert(id.to_string(), message.clone());
            }
        }
    }
    let mut merged: Vec<Value> = order.iter().filter_map(|id| by_id.remove(id)).collect();
    sort_messages(&mut merged);
    Ok(merged)
}

fn js_trim(value: &str) -> &str {
    value.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
}

fn text_of(message: &Value) -> String {
    as_str(message.get("text")).unwrap_or("").to_string()
}

fn is_claude_reasoning(message: &Value) -> bool {
    as_str(message.get("author")) == Some("assistant")
        && as_str(message.get("itemType")) == Some("commentary")
        && as_str(message.get("id")).unwrap_or("").ends_with(":reasoning")
}

fn is_claude_narration(message: &Value) -> bool {
    as_str(message.get("author")) == Some("assistant")
        && as_str(message.get("itemType")) == Some("commentary")
        && turn_of(message).is_some()
        && !is_claude_reasoning(message)
}

fn is_claude_answer(message: &Value) -> bool {
    as_str(message.get("author")) == Some("assistant")
        && matches!(as_str(message.get("itemType")), Some("agentMessage") | Some("routine_quiet_answer"))
}

fn is_stored_claude_notice(message: &Value) -> bool {
    if as_str(message.get("author")) != Some("user") {
        return false;
    }
    if message.get("delivery").is_some_and(|delivery| !delivery.is_null()) {
        return false;
    }
    let text = text_of(message);
    let trimmed_start = text.trim_start();
    if text.starts_with("<task-notification>") || text.starts_with("<openbot_lost_background_work>") {
        return true;
    }
    if trimmed_start.starts_with("<command-name>")
        || trimmed_start.starts_with("<local-command-stdout>")
        || trimmed_start.starts_with("<local-command-stderr>")
    {
        return true;
    }
    if interrupt_marker(&text) {
        return true;
    }
    text.starts_with("This session is being continued from a previous conversation that ran out of context.")
}

fn is_provider_assistant(message: &Value) -> bool {
    as_str(message.get("author")) == Some("assistant")
        && turn_of(message).is_some()
        && (!text_of(message).is_empty()
            || message.get("imageGeneration").is_some_and(|value| !value.is_null())
            || message.get("videoGeneration").is_some_and(|value| !value.is_null()))
}

fn provider_identity(message: &Value) -> String {
    let mut identity: Vec<Value> = vec![
        message.get("turnId").cloned().unwrap_or(Value::Null),
        message.get("itemType").cloned().unwrap_or(Value::Null),
        Value::String(text_of(message)),
    ];
    match message.get("imageGeneration") {
        Some(image) if image.is_object() => {
            let mut entry = image.as_object().cloned().unwrap_or_default();
            entry.insert("resolution".to_string(), Value::Null);
            entry.insert("aspectRatio".to_string(), Value::Null);
            identity.push(Value::Object(entry));
        }
        _ => identity.push(Value::Null),
    }
    if let Some(video) = message.get("videoGeneration").filter(|value| !value.is_null()) {
        identity.push(video.clone());
    }
    serde_json::to_string(&Value::Array(identity)).unwrap_or_default()
}

fn group_indexes(_messages: &[Value], turns: &mut Vec<String>, groups: &mut HashMap<String, Vec<usize>>, message: &Value, index: usize) {
    if let Some(turn) = turn_of(message) {
        if !groups.contains_key(&turn) {
            turns.push(turn.clone());
            groups.insert(turn.clone(), Vec::new());
        }
        groups.get_mut(&turn).unwrap().push(index);
    }
}

fn spread_over(base: &Value, overlay: &Value) -> Value {
    let mut merged = base.as_object().cloned().unwrap_or_default();
    if let Some(overlay_obj) = overlay.as_object() {
        for (key, value) in overlay_obj {
            merged.insert(key.clone(), value.clone());
        }
    }
    Value::Object(merged)
}

fn reconcile_claude(kept: &[Value], imported: &[Value]) -> Vec<Value> {
    let mut stored_by_id: HashMap<String, Value> = HashMap::new();
    for message in kept {
        if let Some(id) = as_str(message.get("id")) {
            stored_by_id.insert(id.to_string(), message.clone());
        }
    }
    let mut stored_narration_turns: BTreeSet<String> = BTreeSet::new();
    let mut stored_reasoning: HashMap<String, Value> = HashMap::new();
    for message in kept {
        let Some(turn) = turn_of(message) else { continue };
        let quiet_narration = as_str(message.get("itemType")) == Some("routine_quiet_answer")
            && as_str(message.get("id")).unwrap_or("").starts_with(&format!("{turn}:narration:"));
        if is_claude_narration(message) || quiet_narration {
            stored_narration_turns.insert(turn.clone());
        }
        if is_claude_reasoning(message) && as_str(message.get("id")) == Some(format!("{turn}:reasoning").as_str()) {
            stored_reasoning.insert(turn, message.clone());
        }
    }
    let mut reasoning_turns: Vec<String> = Vec::new();
    let mut reasoning_groups: HashMap<String, Vec<usize>> = HashMap::new();
    let mut narration_turns: Vec<String> = Vec::new();
    let mut narration_groups: HashMap<String, Vec<usize>> = HashMap::new();
    let mut answer_turns: Vec<String> = Vec::new();
    let mut answer_groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, message) in imported.iter().enumerate() {
        if is_claude_reasoning(message) && turn_of(message).is_some() {
            group_indexes(imported, &mut reasoning_turns, &mut reasoning_groups, message, index);
            continue;
        }
        if is_claude_narration(message) {
            group_indexes(imported, &mut narration_turns, &mut narration_groups, message, index);
        }
    }
    for (index, message) in imported.iter().enumerate() {
        if is_claude_answer(message) {
            group_indexes(imported, &mut answer_turns, &mut answer_groups, message, index);
        }
    }
    let mut replacements: HashMap<String, Value> = HashMap::new();
    let mut omitted: BTreeSet<String> = BTreeSet::new();
    let mut appended: Vec<Value> = Vec::new();
    for turn in &reasoning_turns {
        let Some(existing) = stored_reasoning.get(turn) else { continue };
        let existing_text = text_of(existing);
        let mut canonical_placed = false;
        for &index in &reasoning_groups[turn] {
            let part = &imported[index];
            if !existing_text.contains(&text_of(part)) {
                continue;
            }
            let part_id = as_str(part.get("id")).unwrap_or("").to_string();
            if !canonical_placed {
                replacements.insert(part_id, existing.clone());
                canonical_placed = true;
            } else {
                omitted.insert(part_id);
            }
        }
        if !canonical_placed {
            appended.push(existing.clone());
        }
    }
    for turn in &answer_turns {
        let parts = &answer_groups[turn];
        let Some(answer) = stored_by_id.get(&format!("{turn}:assistant")) else { continue };
        if !is_claude_answer(answer) || turn_of(answer).as_deref() != Some(turn.as_str()) {
            continue;
        }
        let text: String = parts.iter().map(|&index| text_of(&imported[index])).collect();
        let narration: Vec<usize> = narration_groups.get(turn).cloned().unwrap_or_default();
        let narration_text: String = narration.iter().map(|&index| text_of(&imported[index])).collect();
        let aggregate = !narration.is_empty() && text_of(answer) == format!("{narration_text}{text}");
        let omit_narration = |omitted: &mut BTreeSet<String>| {
            if stored_narration_turns.contains(turn) {
                for &index in &narration {
                    let part_id = as_str(imported[index].get("id")).unwrap_or("").to_string();
                    if !stored_by_id.contains_key(&part_id) {
                        omitted.insert(part_id);
                    }
                }
            }
        };
        if parts.iter().any(|&index| stored_by_id.contains_key(as_str(imported[index].get("id")).unwrap_or(""))) {
            for &index in parts {
                let part = &imported[index];
                let part_id = as_str(part.get("id")).unwrap_or("").to_string();
                let Some(existing) = stored_by_id.get(&part_id) else { continue };
                if !(aggregate || as_str(existing.get("itemType")) == Some("commentary")) {
                    continue;
                }
                let mut merged = spread_over(existing, part);
                if let Some(obj) = merged.as_object_mut() {
                    obj.insert("itemType".to_string(), Value::String("commentary".to_string()));
                }
                replacements.insert(part_id, merged);
            }
            if aggregate && !text_of(answer).is_empty() {
                let mut merged = answer.clone();
                if let Some(obj) = merged.as_object_mut() {
                    obj.insert("text".to_string(), Value::String(text.clone()));
                }
                appended.push(merged);
            } else {
                omit_narration(&mut omitted);
            }
            continue;
        }
        if text_of(answer).is_empty() || !(aggregate || text.starts_with(&text_of(answer))) {
            continue;
        }
        let Some((first, last)) = parts.first().and_then(|first| parts.last().map(|last| (first, last))) else { continue };
        let mut merged = answer.clone();
        if let Some(obj) = merged.as_object_mut() {
            obj.insert("text".to_string(), Value::String(text.clone()));
            obj.insert("status".to_string(), imported[*last].get("status").cloned().unwrap_or(Value::Null));
        }
        replacements.insert(as_str(imported[*first].get("id")).unwrap_or("").to_string(), merged);
        for &index in parts.iter().skip(1) {
            omitted.insert(as_str(imported[index].get("id")).unwrap_or("").to_string());
        }
        omit_narration(&mut omitted);
    }
    for turn in &narration_turns {
        if answer_groups.contains_key(turn) {
            continue;
        }
        let narration = &narration_groups[turn];
        if stored_narration_turns.contains(turn) {
            for &index in narration {
                let part_id = as_str(imported[index].get("id")).unwrap_or("").to_string();
                if !stored_by_id.contains_key(&part_id) {
                    omitted.insert(part_id);
                }
            }
            continue;
        }
        let Some(answer) = stored_by_id.get(&format!("{turn}:assistant")) else { continue };
        if as_str(answer.get("author")) != Some("assistant")
            || as_str(answer.get("itemType")) != Some("agentMessage")
            || turn_of(answer).as_deref() != Some(turn.as_str())
        {
            continue;
        }
        if narration.iter().any(|&index| stored_by_id.contains_key(as_str(imported[index].get("id")).unwrap_or(""))) {
            continue;
        }
        let text: String = narration.iter().map(|&index| text_of(&imported[index])).collect();
        if text_of(answer).is_empty() || text_of(answer) != text {
            continue;
        }
        let Some((first, last)) = narration.first().and_then(|first| narration.last().map(|last| (first, last))) else { continue };
        let mut merged = answer.clone();
        if let Some(obj) = merged.as_object_mut() {
            obj.insert("itemType".to_string(), Value::String("commentary".to_string()));
            obj.insert("text".to_string(), Value::String(text.clone()));
            obj.insert("status".to_string(), imported[*last].get("status").cloned().unwrap_or(Value::Null));
        }
        replacements.insert(as_str(imported[*first].get("id")).unwrap_or("").to_string(), merged);
        for &index in narration.iter().skip(1) {
            omitted.insert(as_str(imported[index].get("id")).unwrap_or("").to_string());
        }
    }
    let mut result: Vec<Value> = imported
        .iter()
        .filter(|message| !omitted.contains(as_str(message.get("id")).unwrap_or("")))
        .map(|message| replacements.get(as_str(message.get("id")).unwrap_or("")).cloned().unwrap_or_else(|| message.clone()))
        .collect();
    result.extend(appended);
    result
}

fn merge_provider_history(stored: &[Value], imported: &[Value], provider: Option<&str>) -> Result<Vec<Value>, String> {
    if provider == Some("claude") {
        let kept: Vec<Value> = stored.iter().filter(|message| !is_stored_claude_notice(message)).cloned().collect();
        let reconciled = reconcile_claude(&kept, imported);
        return merge_messages(&kept, &reconciled);
    }
    let imported_ids: BTreeSet<String> = imported.iter().filter_map(|message| as_str(message.get("id")).map(str::to_string)).collect();
    let imported_identities: BTreeSet<String> = imported
        .iter()
        .filter(|message| is_provider_assistant(message))
        .map(provider_identity)
        .collect();
    let reconciled_stored: Vec<Value> = stored
        .iter()
        .filter(|message| {
            imported_ids.contains(as_str(message.get("id")).unwrap_or(""))
                || !is_provider_assistant(message)
                || !imported_identities.contains(&provider_identity(message))
        })
        .cloned()
        .collect();
    merge_messages(&reconciled_stored, imported)
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn prompt_message(delivery: Option<&Value>, row_id: &str, turn_id: Option<&str>, row_text: &str, created_at: &str) -> Value {
    let mut obj = Map::new();
    let agent = delivery.and_then(|fields| field_str(fields, "senderKind")) == Some("agent");
    let delivery_id = delivery.and_then(|fields| field_str(fields, "id"));
    obj.insert("id".to_string(), Value::String(delivery_id.unwrap_or(row_id).to_string()));
    if let Some(turn_id) = turn_id {
        obj.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    }
    obj.insert("author".to_string(), Value::String(if agent { "agent" } else { "user" }.to_string()));
    obj.insert("source".to_string(), Value::String(if agent { "agent" } else { "user" }.to_string()));
    if agent && let Some(sender) = delivery.and_then(|fields| field_str(fields, "senderAgentId")) {
        obj.insert("senderAgentId".to_string(), Value::String(sender.to_string()));
    }
    if let Some(fields) = delivery {
        if let Some(reply) = fields.get("replyToMessageId") {
            obj.insert("replyToMessageId".to_string(), reply.clone());
        }
        if let Some(attachments) = fields.get("attachments") {
            obj.insert("attachments".to_string(), attachments.clone());
        }
        let mut sub = Map::new();
        if let Some(id) = field_str(fields, "id") {
            sub.insert("id".to_string(), Value::String(id.to_string()));
        }
        if let Some(status) = field_str(fields, "status") {
            sub.insert("status".to_string(), Value::String(status.to_string()));
        }
        if let Some(position) = fields.get("position") {
            sub.insert("position".to_string(), position.clone());
        }
        obj.insert("delivery".to_string(), Value::Object(sub));
    }
    let text = delivery.and_then(|fields| field_str(fields, "text")).unwrap_or(row_text);
    obj.insert("text".to_string(), Value::String(text.to_string()));
    let created = delivery.and_then(|fields| field_str(fields, "createdAt")).unwrap_or(created_at);
    obj.insert("createdAt".to_string(), Value::String(created.to_string()));
    obj.insert("status".to_string(), Value::String("completed".to_string()));
    if agent && let Some(fields) = delivery {
        obj.insert("itemType".to_string(), Value::String("agent-exchange".to_string()));
        obj.insert("exchange".to_string(), incoming_exchange(fields));
    }
    Value::Object(obj)
}

fn incoming_exchange(fields: &Value) -> Value {
    let mut exchange = Map::new();
    exchange.insert("direction".to_string(), Value::String("incoming".to_string()));
    exchange.insert("messageId".to_string(), fields.get("messageId").cloned().unwrap_or(Value::Null));
    exchange.insert("senderAgentId".to_string(), fields.get("senderAgentId").cloned().unwrap_or(Value::Null));
    let recipient = fields.get("recipientAgentId").cloned().unwrap_or(Value::Null);
    exchange.insert("recipientAgentIds".to_string(), Value::Array(vec![recipient]));
    exchange.insert("replyToMessageId".to_string(), fields.get("replyToMessageId").cloned().unwrap_or(Value::Null));
    exchange.insert("deliveries".to_string(), Value::Array(Vec::new()));
    if fields.get("expectsReply").and_then(Value::as_bool) == Some(false) {
        exchange.insert("expectsReply".to_string(), Value::Bool(false));
    }
    if let Some(task_id) = field_str(fields, "senderTaskId") && !task_id.is_empty() {
        exchange.insert("senderTaskId".to_string(), Value::String(task_id.to_string()));
    }
    Value::Object(exchange)
}

fn teammate_message(agent_id: &str, teammate: &Value, row_id: &str, turn_id: &str, created_at: &str) -> Value {
    let mut obj = Map::new();
    obj.insert("id".to_string(), Value::String(row_id.to_string()));
    obj.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    obj.insert("createdAt".to_string(), Value::String(created_at.to_string()));
    obj.insert("author".to_string(), Value::String("agent".to_string()));
    obj.insert("source".to_string(), Value::String("agent".to_string()));
    obj.insert("senderAgentId".to_string(), teammate.get("senderAgentId").cloned().unwrap_or(Value::Null));
    obj.insert("replyToMessageId".to_string(), teammate.get("replyToMessageId").cloned().unwrap_or(Value::Null));
    let mut exchange = Map::new();
    exchange.insert("direction".to_string(), Value::String("incoming".to_string()));
    exchange.insert("messageId".to_string(), teammate.get("messageId").cloned().unwrap_or(Value::Null));
    exchange.insert("senderAgentId".to_string(), teammate.get("senderAgentId").cloned().unwrap_or(Value::Null));
    exchange.insert("recipientAgentIds".to_string(), Value::Array(vec![Value::String(agent_id.to_string())]));
    exchange.insert("replyToMessageId".to_string(), teammate.get("replyToMessageId").cloned().unwrap_or(Value::Null));
    exchange.insert("deliveries".to_string(), Value::Array(Vec::new()));
    if teammate.get("expectsReply").and_then(Value::as_bool) != Some(true) {
        exchange.insert("expectsReply".to_string(), Value::Bool(false));
    }
    obj.insert("exchange".to_string(), Value::Object(exchange));
    obj.insert("text".to_string(), teammate.get("text").cloned().unwrap_or(Value::Null));
    obj.insert("status".to_string(), Value::String("completed".to_string()));
    obj.insert("itemType".to_string(), Value::String("agent-exchange".to_string()));
    Value::Object(obj)
}

fn normalize_status(status: &str) -> String {
    match status {
        "failed" => "failed".to_string(),
        "interrupted" => "interrupted".to_string(),
        _ => "completed".to_string(),
    }
}

fn generation_failure(item: &Value) -> Option<String> {
    if let Some(message) = item.get("failure").and_then(|failure| failure.get("message")).and_then(Value::as_str) {
        return Some(message.to_string());
    }
    if let Some(error) = field_str(item, "error") {
        return Some(error.to_string());
    }
    field_str(item, "failure").map(str::to_string)
}

fn generation_aspect(item: &Value) -> Option<String> {
    let value = field_str(item, "aspectRatio").or_else(|| field_str(item, "aspect_ratio"))?;
    match value {
        "landscape" | "portrait" | "square" => Some(value.to_string()),
        _ => None,
    }
}

fn messages_from_items(request: &Value) -> Result<Vec<Value>, String> {
    let agent_id = field_str(request, "agentId").unwrap_or("");
    let turn_id = field_str(request, "turnId").unwrap_or("");
    let turn_status = field_str(request, "turnStatus");
    let items = request.get("items").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    let mut messages = Vec::new();
    for resolved in items {
        let item = resolved.get("item").ok_or_else(|| "invalidRequest".to_string())?;
        let created_at = field_str(resolved, "createdAt").unwrap_or("");
        let item_type = field_str(item, "type").unwrap_or("");
        let item_id = field_str(item, "id");
        if item_type == "userMessage" && let Some(id) = item_id {
            let text = item
                    .get("content")
                    .and_then(Value::as_array)
                    .map(|parts| {
                        parts
                            .iter()
                            .filter(|part| field_str(part, "type") == Some("text"))
                            .filter_map(|part| field_str(part, "text"))
                            .collect::<Vec<&str>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                if text.is_empty() {
                    continue;
                }
                let delivery = resolved.get("delivery").filter(|value| !value.is_null());
                if let Some(delivery_fields) = delivery {
                    messages.push(prompt_message(Some(delivery_fields), id, Some(turn_id), &text, created_at));
                } else if text.trim_start().starts_with("<realtime_delegation>") {
                    continue;
                } else {
                    let teammates = resolved.get("teammates").and_then(Value::as_array).cloned().unwrap_or_default();
                    let from_teammates = !teammates.is_empty()
                        && teammates.iter().all(|entry| {
                            entry.get("found").is_none_or(|found| found.is_null()) || entry.get("promptOf").and_then(Value::as_bool) == Some(true)
                        });
                    if !from_teammates {
                        messages.push(prompt_message(None, id, Some(turn_id), &text, created_at));
                    } else {
                        for (index, entry) in teammates.iter().enumerate() {
                            let teammate = entry.get("teammate").cloned().unwrap_or(Value::Null);
                            match entry.get("found").filter(|found| !found.is_null()) {
                                Some(found) => messages.push(prompt_message(Some(found), id, Some(turn_id), &text, created_at)),
                                None => {
                                    let row_id = if index == 0 {
                                        id.to_string()
                                    } else {
                                        format!("{id}:{}", field_str(&teammate, "messageId").unwrap_or(""))
                                    };
                                    messages.push(teammate_message(agent_id, &teammate, &row_id, turn_id, created_at));
                                }
                            }
                        }
                    }
                }
        }
        if item_type == "agentMessage" && let (Some(id), Some(text)) = (item_id, field_str(item, "text")) && !text.is_empty() {
            let mut obj = Map::new();
                    obj.insert("id".to_string(), Value::String(id.to_string()));
                    obj.insert("turnId".to_string(), Value::String(turn_id.to_string()));
                    obj.insert("author".to_string(), Value::String("assistant".to_string()));
                    obj.insert("text".to_string(), Value::String(text.to_string()));
                    obj.insert("createdAt".to_string(), Value::String(created_at.to_string()));
                    obj.insert("status".to_string(), Value::String(normalize_status(turn_status.unwrap_or("completed"))));
                    let phase = field_str(item, "phase").unwrap_or("agentMessage");
                    obj.insert("itemType".to_string(), Value::String(phase.to_string()));
                    messages.push(Value::Object(obj));
        }
        if (item_type == "image_generation_call" || item_type == "imageGeneration") && let Some(id) = item_id {
                let provider_status = field_str(item, "status").or(turn_status);
                let failed = provider_status == Some("failed");
                let failure = generation_failure(item);
                let mut generation = Map::new();
                let prompt = field_str(item, "revisedPrompt")
                    .or_else(|| field_str(item, "revised_prompt"))
                    .or_else(|| field_str(item, "prompt"));
                if let Some(prompt) = prompt {
                    generation.insert("prompt".to_string(), Value::String(prompt.to_string()));
                }
                generation.insert(
                    "resolution".to_string(),
                    Value::String(field_str(item, "resolution").unwrap_or("").to_string()),
                );
                generation.insert(
                    "aspectRatio".to_string(),
                    Value::String(generation_aspect(item).unwrap_or_else(|| "square".to_string())),
                );
                if let Some(failure_text) = &failure {
                    generation.insert("error".to_string(), Value::String(failure_text.clone()));
                }
                let mut obj = Map::new();
                obj.insert("id".to_string(), Value::String(id.to_string()));
                obj.insert("turnId".to_string(), Value::String(turn_id.to_string()));
                obj.insert("author".to_string(), Value::String("assistant".to_string()));
                obj.insert("text".to_string(), Value::String(String::new()));
                obj.insert("createdAt".to_string(), Value::String(created_at.to_string()));
                let status = if failed {
                    "failed"
                } else if provider_status == Some("interrupted") {
                    "interrupted"
                } else {
                    "completed"
                };
                obj.insert("status".to_string(), Value::String(status.to_string()));
                obj.insert("itemType".to_string(), Value::String("image_generation".to_string()));
                obj.insert("imageGeneration".to_string(), Value::Object(generation));
                messages.push(Value::Object(obj));
        }
        if item_type == "videoGeneration" && let Some(id) = item_id {
                let provider_status = field_str(item, "status").or(turn_status);
                let failure = generation_failure(item);
                let mut generation = Map::new();
                if let Some(prompt) = field_str(item, "prompt") {
                    generation.insert("prompt".to_string(), Value::String(prompt.to_string()));
                }
                generation.insert(
                    "aspectRatio".to_string(),
                    Value::String(generation_aspect(item).unwrap_or_else(|| "landscape".to_string())),
                );
                if let Some(duration) = item.get("duration").filter(|value| value.is_number()) && duration.as_f64().is_some_and(|value| value > 0.0) {
                    generation.insert("durationSeconds".to_string(), duration.clone());
                }
                if let Some(resolution) = field_str(item, "resolution") && resolution.encode_utf16().count() <= 40 {
                    generation.insert("resolution".to_string(), Value::String(resolution.to_string()));
                }
                if let Some(failure_text) = &failure {
                    generation.insert("error".to_string(), Value::String(failure_text.clone()));
                }
                let mut obj = Map::new();
                obj.insert("id".to_string(), Value::String(id.to_string()));
                obj.insert("turnId".to_string(), Value::String(turn_id.to_string()));
                obj.insert("author".to_string(), Value::String("assistant".to_string()));
                obj.insert("text".to_string(), Value::String(String::new()));
                obj.insert("createdAt".to_string(), Value::String(created_at.to_string()));
                let status = if provider_status == Some("failed") {
                    "failed"
                } else if provider_status == Some("interrupted") {
                    "interrupted"
                } else {
                    "completed"
                };
                obj.insert("status".to_string(), Value::String(status.to_string()));
                obj.insert("itemType".to_string(), Value::String("video_generation".to_string()));
                obj.insert("videoGeneration".to_string(), Value::Object(generation));
                messages.push(Value::Object(obj));
        }
    }
    Ok(messages)
}

fn interrupt_marker(text: &str) -> bool {
    match js_trim(text).strip_prefix("[Request interrupted by user") {
        Some(rest) => rest.ends_with(']') && !rest[..rest.len() - 1].contains(']'),
        None => false,
    }
}

fn claude_marker(op: &str, text: &str) -> Option<bool> {
    match op {
        "isClaudeTaskNotification" => Some(
            text.starts_with("<task-notification>") || text.starts_with("<openbot_lost_background_work>"),
        ),
        "isClaudeCompactionSummary" => Some(text.starts_with(
            "This session is being continued from a previous conversation that ran out of context.",
        )),
        "isClaudeLocalCommand" => {
            let trimmed = text.trim_start();
            Some(
                trimmed.starts_with("<command-name>")
                    || trimmed.starts_with("<local-command-stdout>")
                    || trimmed.starts_with("<local-command-stderr>"),
            )
        }
        "isClaudeInterruptMarker" => Some(interrupt_marker(text)),
        _ => None,
    }
}

fn mailbox_copy(request: &Value) -> Result<bool, String> {
    if request.get("deliveryPresent").and_then(Value::as_bool).unwrap_or(false) {
        return Ok(false);
    }
    if request.get("exchangeId").and_then(Value::as_str).is_some() {
        return Ok(request.get("mailboxHasExchange").and_then(Value::as_bool).unwrap_or(false));
    }
    if field_str(request, "author") != Some("user") {
        return Ok(false);
    }
    let teammates = request.get("teammates").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    if teammates.is_empty() {
        return Ok(false);
    }
    Ok(teammates.iter().all(|entry| {
        entry.get("exists").and_then(Value::as_bool) == Some(true)
            && entry.get("promptOf").and_then(Value::as_bool) == Some(true)
    }))
}

fn document_reply(value: &Value) -> Result<Value, String> {
    let text = serde_json::to_string(value).map_err(|_| "invalidRequest".to_string())?;
    let mut result = Map::new();
    result.insert("json".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn prompt_message_from_request(request: &Value) -> Result<Value, String> {
    let row = request.get("row").ok_or_else(|| "invalidRequest".to_string())?;
    let delivery = request.get("delivery").filter(|value| !value.is_null());
    Ok(prompt_message(
        delivery,
        field_str(row, "id").unwrap_or(""),
        field_str(row, "turnId"),
        field_str(row, "text").unwrap_or(""),
        field_str(row, "createdAt").unwrap_or(""),
    ))
}

fn new_assistant_message_from_request(request: &Value) -> Value {
    let mut message = Map::new();
    message.insert("id".to_string(), request.get("id").cloned().unwrap_or(Value::Null));
    message.insert("turnId".to_string(), request.get("turnId").cloned().unwrap_or(Value::Null));
    message.insert("author".to_string(), Value::String("assistant".to_string()));
    message.insert("text".to_string(), Value::String(String::new()));
    message.insert("createdAt".to_string(), request.get("nowIso").cloned().unwrap_or(Value::Null));
    message.insert("status".to_string(), Value::String("streaming".to_string()));
    message.insert("itemType".to_string(), Value::String("agentMessage".to_string()));
    Value::Object(message)
}

fn incoming_exchange_reply(request: &Value) -> Result<Value, String> {
    let text_field = |key: &str| {
        request
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())
            .map(str::to_string)
    };
    let reply_to = match request.get("replyToMessageId") {
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(Value::Null) => Value::Null,
        _ => return Err("invalidRequest".to_string()),
    };
    let mut exchange = Map::new();
    exchange.insert("direction".to_string(), Value::String("incoming".to_string()));
    exchange.insert("messageId".to_string(), Value::String(text_field("messageId")?));
    exchange.insert(
        "senderAgentId".to_string(),
        Value::String(text_field("senderAgentId")?),
    );
    exchange.insert(
        "recipientAgentIds".to_string(),
        Value::Array(vec![Value::String(text_field("recipientAgentId")?)]),
    );
    exchange.insert("replyToMessageId".to_string(), reply_to);
    exchange.insert("deliveries".to_string(), Value::Array(Vec::new()));
    if request.get("expectsReply") == Some(&Value::Bool(false)) {
        exchange.insert("expectsReply".to_string(), Value::Bool(false));
    }
    if let Some(Value::String(task_id)) = request.get("senderTaskId")
        && !task_id.is_empty()
    {
        exchange.insert("senderTaskId".to_string(), Value::String(task_id.clone()));
    }
    Ok(Value::Object(exchange))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    if let Some(value) = claude_marker(op, field_str(&request, "text").unwrap_or("")) {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Bool(value));
        return Ok(Value::Object(result));
    }
    if op == "normalizeCompletionStatus" {
        let status = field_str(&request, "status").unwrap_or("");
        let normalized = match status {
            "failed" => "failed",
            "interrupted" => "interrupted",
            _ => "completed",
        };
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String(normalized.to_string()));
        return Ok(Value::Object(result));
    }
    if op == "isMailboxMessageCopy" {
        let value = mailbox_copy(&request)?;
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Bool(value));
        return Ok(Value::Object(result));
    }
    if op == "threadTurnBaseTime" {
        let chosen = ["deliveryMs", "startedAtMs"]
            .iter()
            .find_map(|key| request.get(*key).filter(|value| value.is_number()).cloned());
        let value = chosen.or_else(|| request.get("nowMs").cloned()).ok_or_else(|| "invalidRequest".to_string())?;
        let mut result = Map::new();
        result.insert("value".to_string(), value);
        return Ok(Value::Object(result));
    }
    if op == "newAssistantMessage" {
        let mut result = Map::new();
        result.insert("message".to_string(), new_assistant_message_from_request(&request));
        return Ok(Value::Object(result));
    }
    if op == "newAssistantMessageDocument" {
        return document_reply(&new_assistant_message_from_request(&request));
    }
    if op == "promptMessage" {
        let mut result = Map::new();
        result.insert("message".to_string(), prompt_message_from_request(&request)?);
        return Ok(Value::Object(result));
    }
    if op == "promptMessageDocument" {
        return document_reply(&prompt_message_from_request(&request)?);
    }
    if op == "messagesFromThreadItems" {
        let messages = messages_from_items(&request)?;
        let mut result = Map::new();
        result.insert("messages".to_string(), Value::Array(messages));
        return Ok(Value::Object(result));
    }
    if op == "mergeProviderHistory" {
        let stored = request.get("stored").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
        let imported = request.get("imported").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
        let provider = request.get("provider").and_then(Value::as_str);
        let messages = merge_provider_history(stored, imported, provider)?;
        let mut result = Map::new();
        result.insert("messages".to_string(), Value::Array(messages));
        return Ok(Value::Object(result));
    }
    if op == "incomingAgentExchange" {
        let mut result = Map::new();
        result.insert("exchange".to_string(), incoming_exchange_reply(&request)?);
        return Ok(Value::Object(result));
    }
    if op == "incomingAgentExchangeDocument" {
        return document_reply(&incoming_exchange_reply(&request)?);
    }
    if op != "mergeMessages" {
        return Err("invalidRequest".to_string());
    }
    let stored = request.get("stored").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    let live = request.get("live").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    let messages = merge_messages(stored, live)?;
    let mut result = Map::new();
    result.insert("messages".to_string(), Value::Array(messages));
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_conversation_merge_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_conversation_merge_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
