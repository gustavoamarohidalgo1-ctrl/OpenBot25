use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn invalid() -> String {
    "invalidRequest".to_string()
}


fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn text_of<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn count_of(input: &Map<String, Value>, key: &str) -> i64 {
    input.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn consider_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let chained = flag(input, "chained");
    let previous_kind = text_of(input, "previousKind").unwrap_or("");
    let count = count_of(input, "count");
    let limit = count_of(input, "limit");
    let open_count = count_of(input, "openCount");
    let answer_length = count_of(input, "answerLength");
    let worked = flag(input, "worked");
    let progressed = flag(input, "progressed");
    let may_repeat = flag(input, "mayRepeat");
    let stopped_before = flag(input, "stoppedBefore");
    let mode = text_of(input, "mode").unwrap_or("no");
    let mut out = Map::new();
    let check_at_limit = |out: &mut Map<String, Value>| -> bool {
        if !chained || mode == "no" {
            out.insert("outcome".to_string(), Value::String("null".to_string()));
            return true;
        }
        out.insert("keepMode".to_string(), Value::String("checkFinal".to_string()));
        out.insert("keepShownKind".to_string(), Value::String("previous".to_string()));
        out.insert("outcome".to_string(), Value::String("check".to_string()));
        true
    };
    if chained
        && previous_kind == "finishCheck"
        && !worked
        && open_count == 0
        && answer_length > 0
        && !stopped_before
    {
        check_at_limit(&mut out);
        return Ok(Value::Object(out));
    }
    if count >= limit {
        if chained && open_count > 0 {
            out.insert("outcome".to_string(), Value::String("stopped".to_string()));
            return Ok(Value::Object(out));
        }
        check_at_limit(&mut out);
        return Ok(Value::Object(out));
    }
    let kind: Option<&str> = if open_count > 0 && mode != "only" {
        if chained && previous_kind != "nextStep" && previous_kind != "finishCheck" && !progressed {
            out.insert("outcome".to_string(), Value::String("stopped".to_string()));
            return Ok(Value::Object(out));
        }
        Some("plan")
    } else if mode != "only" && flag(input, "nextStepNotFalse") && may_repeat && stopped_before {
        Some("nextStep")
    } else if mode != "no" && may_repeat {
        out.insert("keepMode".to_string(), Value::String("checkFinal".to_string()));
        out.insert("keepShownKind".to_string(), Value::String("idle".to_string()));
        out.insert("outcome".to_string(), Value::String("check".to_string()));
        out.insert("continuations".to_string(), Value::from(count));
        return Ok(Value::Object(out));
    } else {
        check_at_limit(&mut out);
        return Ok(Value::Object(out));
    };
    let kind_text = kind.unwrap_or("");
    out.insert("outcome".to_string(), Value::String("kind".to_string()));
    out.insert("kind".to_string(), Value::String(kind_text.to_string()));
    out.insert(
        "shownIdle".to_string(),
        Value::String(if kind_text == "plan" { "zero" } else { "idle" }.to_string()),
    );
    Ok(Value::Object(out))
}

fn after_failure_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let count = count_of(input, "count");
    let limit = count_of(input, "limit");
    let proceed = count < limit && !(flag(input, "chained") && flag(input, "previousFailureContinued"));
    Ok(Value::Bool(proceed))
}

fn claim_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if !flag(input, "chainPresent") || !flag(input, "deliveryIncluded") || flag(input, "othersQueued") {
        out.insert("action".to_string(), Value::String("none".to_string()));
        return Ok(Value::Object(out));
    }
    let kind = text_of(input, "chainKind").unwrap_or("");
    let action = match kind {
        "compaction" => "compaction",
        "providerExit" => "providerExit",
        "finishCheck" if flag(input, "gapPresent") => "finishCheck",
        "plan" if flag(input, "hasPlan") => "plan",
        _ => "nextStep",
    };
    out.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(out))
}

fn lowered(text: &str) -> String {
    text.to_ascii_lowercase()
}

fn folded(text: &str) -> String {
    lowered(text)
        .chars()
        .filter(|character| !matches!(character, '\u{300}'..='\u{36f}'))
        .map(|character| match character {
            'à'..='å' | 'À'..='Å' => 'a',
            'ç' | 'Ç' => 'c',
            'è'..='ë' | 'È'..='Ë' => 'e',
            'ì'..='ï' | 'Ì'..='Ï' => 'i',
            'ñ' | 'Ñ' => 'n',
            'ò'..='ö' | 'Ò'..='Ö' => 'o',
            'ù'..='ü' | 'Ù'..='Ü' => 'u',
            other => other,
        })
        .collect()
}

fn is_word_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_' || character == '\''
}

fn is_letter(character: char) -> bool {
    character.is_ascii_alphabetic()
}

fn word_at(text: &str, start: usize, word: &str) -> bool {
    if !text.is_char_boundary(start) {
        return false;
    }
    let Some(slice) = text.get(start..) else {
        return false;
    };
    if !slice.to_ascii_lowercase().starts_with(word) {
        return false;
    }
    let after = start + word.len();
    match text.get(after..).and_then(|rest| rest.chars().next()) {
        Some(character) => !is_word_char(character),
        None => true,
    }
}

fn find_word(text: &str, word: &str, from: usize) -> Option<usize> {
    let lowered_text = lowered(text);
    let mut index = from;
    while index < lowered_text.len() {
        if !lowered_text.is_char_boundary(index) {
            index += 1;
            continue;
        }
        if word_at(&lowered_text, index, word) {
            let before_ok = index == 0
                || !is_word_char(lowered_text[..index].chars().last().unwrap_or(' '));
            if before_ok {
                return Some(index);
            }
        }
        let width = lowered_text[index..].chars().next().map_or(1, char::len_utf8);
        index += width;
    }
    None
}

fn last_line(answer: Option<&str>) -> String {
    let text = answer.unwrap_or("").trim_end();
    let last = text.rsplit('\n').next().unwrap_or("");
    last.chars().filter(|c| !matches!(c, '*' | '_' | '`' | '>' | '#')).collect::<String>().trim().to_string()
}

fn asks_to_continue_line(line: &str) -> bool {
    let lower = lowered(line);
    let trimmed = lower.trim();
    if !trimmed.ends_with('?') {
        return false;
    }
    let mut starts: Vec<usize> = vec![0];
    for (index, character) in trimmed.char_indices() {
        if character == '.' || character == '!' {
            let mut next = index + character.len_utf8();
            while next < trimmed.len() && trimmed.as_bytes()[next] == b' ' {
                next += 1;
            }
            if next > index + 1 && next < trimmed.len() {
                starts.push(next);
            }
        }
    }
    for start in starts {
        if asks_from(&trimmed[start..]) {
            return true;
        }
    }
    false
}

fn asks_from(text: &str) -> bool {
    let mut rest = text;
    for prefix in ["shall i", "should i", "can i", "may i"] {
        if let Some(after) = rest.strip_prefix(prefix) {
            rest = after;
            break;
        }
    }
    if rest == text {
        for prefix in ["do you want me to", "want me to", "would you like me to", "ok to", "okay to", "ok if i", "okay if i"] {
            if let Some(after) = rest.strip_prefix(prefix) {
                rest = after;
                break;
            }
        }
    }
    let rest = rest.trim_start();
    for verb in ["continue", "keep going", "go on", "carry on", "move on"] {
        if let Some(after) = rest.strip_prefix(verb) {
            return rest_of_work_ok(after);
        }
    }
    false
}

fn rest_of_work_ok(after: &str) -> bool {
    let after = after.trim_end();
    let after = after.trim_end_matches('?');
    let after = after.trim_end();
    if after.is_empty() {
        return true;
    }
    let mut parts = after.split_whitespace();
    let Some(prep) = parts.next() else {
        return true;
    };
    if prep != "with" && prep != "to" && prep != "on" {
        return false;
    }
    let rest: Vec<&str> = parts.collect();
    let joined = rest.join(" ");
    let joined = joined.strip_prefix("the ").unwrap_or(&joined);
    if joined == "next" {
        return true;
    }
    for prefix in ["next step", "next steps", "next one", "next ones", "next part", "next parts", "next phase", "next phases", "next item", "next items"] {
        if joined == prefix {
            return true;
        }
    }
    if joined == "rest" {
        return true;
    }
    for prefix in ["rest of it", "rest of them"] {
        if joined == prefix {
            return true;
        }
    }
    if let Some(inner) = joined.strip_prefix("rest of the ") {
        return ["steps", "work", "items", "parts", "ones", "tasks", "files", "tests", "changes", "fixes", "edits", "checks", "pages", "sections", "list", "plan"]
            .contains(&inner);
    }
    if joined == "remaining" {
        return true;
    }
    if let Some(inner) = joined.strip_prefix("remaining ") {
        return ["steps", "step", "work", "items", "item", "parts", "part", "ones", "one", "tasks", "task", "files", "tests", "changes", "fixes", "edits", "checks", "pages", "sections", "list", "plan"]
            .contains(&inner);
    }
    if let Some(digits) = joined.strip_prefix("step ").or_else(|| joined.strip_prefix("steps ")) {
        return !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit());
    }
    false
}

fn waits_for_user_phrase(line: &str) -> bool {
    let lower = lowered(line);
    for phrase in ["i'll", "i will", "i'm going to", "let me"] {
        let mut from = 0;
        while let Some(at) = find_word(&lower, phrase, from) {
            let mut rest = &lower[at + phrase.len()..];
            rest = rest.trim_start();
            if let Some(after_now) = rest.strip_prefix("now") {
                let after = after_now.trim_start();
                if word_at(after, 0, "wait") || word_at(after, 0, "hold") || word_at(after, 0, "pause") || word_at(after, 0, "stop") {
                    return true;
                }
            }
            if word_at(rest, 0, "wait") || word_at(rest, 0, "hold") || word_at(rest, 0, "pause") || word_at(rest, 0, "stop") {
                return true;
            }
            from = at + phrase.len();
        }
    }
    for prep in ["for", "on"] {
        let mut from = 0;
        while let Some(at) = find_word(&lower, "waiting", from) {
            let rest = &lower[at + "waiting".len()..];
            let rest = rest.trim_start();
            if word_at(rest, 0, prep) {
                let after = rest[prep.len()..].trim_start();
                if word_at(after, 0, "you") || word_at(after, 0, "your") {
                    return true;
                }
            }
            from = at + "waiting".len();
        }
    }
    false
}

fn waits_for_user_op(text: Option<&str>) -> bool {
    let line = last_line(text);
    let has_question = line.contains('?');
    (has_question && !asks_to_continue_line(&line)) || waits_for_user_phrase(&line)
}

fn sentence_starts(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut starts = vec![0usize];
    let mut index = 0usize;
    while index < bytes.len() {
        let character = text[index..].chars().next().unwrap_or(' ');
        if character == '.' || character == '!' || character == ':' || character == '…' || character == '–' || character == '—' {
            let mut next = index + character.len_utf8();
            let mut spaces = 0usize;
            while next < bytes.len() && bytes[next] == b' ' {
                next += 1;
                spaces += 1;
            }
            if spaces > 0 && next < bytes.len() {
                starts.push(next);
            }
        }
        if character == '\n' {
            let mut next = index + 1;
            while next < bytes.len() && (bytes[next] == b' ' || bytes[next] == b'\t') {
                next += 1;
            }
            if next < bytes.len() {
                starts.push(next);
            }
        }
        index += character.len_utf8();
    }
    // "- " sentence starts
    let mut dash = 0usize;
    while let Some(at) = text[dash..].find(" - ") {
        let next = dash + at + 3;
        if next < text.len() {
            starts.push(next);
        }
        dash = dash + at + 3;
    }
    starts.sort();
    starts.dedup();
    starts
}

fn is_sentence_char_at(text: &str, index: usize) -> bool {
    let Some(character) = text.get(index..).and_then(|rest| rest.chars().next()) else {
        return false;
    };
    if character == '\n' {
        return false;
    }
    if character == '.' {
        let next = index + 1;
        return next < text.len() && !text[next..].starts_with(|c: char| c.is_whitespace());
    }
    character != '!' && character != '?'
}

fn previous_sentence_char_at(text: &str, index: usize) -> bool {
    let previous = text[..index].chars().next_back();
    let Some(character) = previous else {
        return true;
    };
    is_sentence_char_at(text, index - character.len_utf8())
}

fn not_waiting_at(text: &str, from: usize) -> bool {
    let lower = lowered(text);
    let mut index = from;
    let bytes = lower.as_bytes();
    while index < bytes.len() {
        if index > from && !previous_sentence_char_at(&lower, index) {
            break;
        }
        if !is_sentence_char_at(&lower, index) {
            break;
        }
        if waiting_ahead_at(&lower, index) {
            return false;
        }
        index += lower[index..].chars().next().map_or(1, |c| c.len_utf8());
    }
    true
}

fn waiting_ahead_at(text: &str, at: usize) -> bool {
    let triggers = [
        "if you", "if your", "when you", "when your", "once you", "once your", "after you", "after your",
        "unless you", "unless your", "until you", "until your", "as soon as you", "as soon as your",
        "get back", "once approved", "your approval", "your confirmation", "your permission",
        "the user's approval", "the user's confirmation", "the user's permission",
        "later", "tomorrow", "next week", "next month", "next time", "back in",
    ];
    for trigger in triggers {
        if word_at(text, at, trigger) {
            return true;
        }
    }
    if text[at..].starts_with("the user") {
        let rest = &text[at + "the user".len()..];
        let rest = rest.trim_start_matches('\'');

        for word in ["approval", "confirmation", "permission"] {
            if word_at(rest.trim_start(), 0, word) {
                return true;
            }
        }
    }
    false
}

fn tail_ok(text: &str, from: usize, max_chars: usize) -> bool {
    let mut index = from;
    let mut count = 0usize;
    while index < text.len() && count < max_chars {
        if !is_sentence_char_at(text, index) {
            break;
        }
        index += text[index..].chars().next().map_or(1, |c| c.len_utf8());
        count += 1;
    }
    let rest = &text[index..];
    let rest = rest.strip_prefix(|c| matches!(c, '.' | ':' | '…')).unwrap_or(rest);
    rest.trim().is_empty()
}

fn skip_intro(text: &str, mut pos: usize, intros: &[&str]) -> usize {
    loop {
        let lower = lowered(&text[pos..]);
        let mut advanced = false;
        for intro in intros {
            if word_at(&lower, 0, intro) {
                let mut next = pos + intro.len();
                let bytes = text.as_bytes();
                if next < bytes.len() && (bytes[next] == b',' || bytes[next] == b':') {
                    next += 1;
                }
                while next < bytes.len() && (bytes[next] == b' ' || bytes[next] == b'\t') {
                    next += 1;
                }
                if next > pos {
                    pos = next;
                    advanced = true;
                }
                break;
            }
        }
        if !advanced {
            return pos;
        }
    }
}

fn word_after(text: &str, pos: usize) -> Option<(String, usize)> {
    let rest = &text[pos..];
    let trimmed_len = rest.len() - rest.trim_start().len();
    let rest = rest.trim_start();
    let start = pos + trimmed_len;
    let mut end = start;
    for (offset, character) in rest.char_indices() {
        if is_word_char(character) {
            end = start + offset + character.len_utf8();
        } else {
            break;
        }
    }
    if end == start {
        None
    } else {
        Some((lowered(&text[start..end]), end))
    }
}

const WORK_VERBS: [&str; 42] = [
    "run", "re-run", "rerun", "check", "test", "fix", "update", "edit", "write", "create", "add", "build",
    "install", "open", "read", "look", "search", "inspect", "review", "verify", "start", "try", "apply",
    "implement", "rename", "move", "refactor", "debug", "finish", "continue", "configure", "set up",
    "generate", "download", "compile", "patch", "query", "consult", "fetch", "retrieve", "pull", "call",
];

fn names_a_result(after_call: &str) -> bool {
    ["it", "this", "that"]
        .iter()
        .filter(|object| word_at(after_call, 0, object))
        .any(|object| {
            let rest = &after_call[object.len()..];
            let next = rest.trim_start();
            rest.starts_with(char::is_whitespace) && next.starts_with(is_letter) && !word_at(next, 0, "now")
        })
}

fn match_work_verb(text: &str, pos: usize) -> Option<usize> {
    for verb in WORK_VERBS {
        if word_at(text, pos, verb) {
            let end = pos + verb.len();
            let lower_rest = lowered(&text[end..]);
            let rest_trim = lower_rest.trim_start();
            if verb == "consult" && (word_at(rest_trim, 0, "with")) {
                continue;
            }
            if verb == "call" && (word_at(rest_trim, 0, "back") || names_a_result(rest_trim)) {
                continue;
            }
            return Some(end);
        }
    }
    None
}

const WORK_GERUNDS: [&str; 36] = [
    "running", "rerunning", "re-running", "checking", "testing", "fixing", "updating", "editing", "writing",
    "creating", "adding", "building", "installing", "opening", "reading", "looking", "searching", "inspecting",
    "reviewing", "verifying", "trying", "applying", "implementing", "refactoring", "debugging", "configuring",
    "generating", "downloading", "compiling", "patching", "querying", "consulting", "fetching", "retrieving",
    "pulling", "calling",
];

fn match_work_gerund(text: &str, pos: usize) -> Option<usize> {
    for gerund in WORK_GERUNDS {
        if word_at(text, pos, gerund) {
            let end = pos + gerund.len();
            let lower_rest = lowered(&text[end..]);
            let rest_trim = lower_rest.trim_start();
            if gerund == "running"
                && (word_at(rest_trim, 0, "late")
                    || word_at(rest_trim, 0, "low")
                    || word_at(rest_trim, 0, "out")
                    || word_at(rest_trim, 0, "behind")
                    || word_at(rest_trim, 0, "into"))
            {
                continue;
            }
            if gerund == "checking" && word_at(rest_trim, 0, "with") {
                continue;
            }
            if gerund == "writing" && word_at(rest_trim, 0, "to") {
                continue;
            }
            if gerund == "looking"
                && !(word_at(rest_trim, 0, "at")
                    || word_at(rest_trim, 0, "into")
                    || word_at(rest_trim, 0, "up")
                    || word_at(rest_trim, 0, "through")
                    || (word_at(rest_trim, 0, "for")
                        && !word_at(rest_trim.trim_start_matches("for").trim_start(), 0, "your")))
            {
                continue;
            }
            if gerund == "trying" && (word_at(rest_trim, 0, "my") || word_at(rest_trim, 0, "our")) {
                continue;
            }
            if gerund == "consulting" && word_at(rest_trim, 0, "with") {
                continue;
            }
            if gerund == "calling" && names_a_result(rest_trim) {
                continue;
            }
            return Some(end);
        }
    }
    if word_at(text, pos, "asking") {
        let end = pos + "asking".len();
        let rest_trim = lowered(&text[end..]).trim_start().to_string();
        if word_at(&rest_trim, 0, "you") || word_at(&rest_trim, 0, "your") {
            return None;
        }
        return Some(end);
    }
    if word_at(text, pos, "retrying") {
        return Some(pos + "retrying".len());
    }
    if word_at(text, pos, "starting") {
        let end = pos + "starting".len();
        let rest_trim = lowered(&text[end..]).trim_start().to_string();
        if word_at(&rest_trim, 0, "to") {
            return None;
        }
        return Some(end);
    }
    if word_at(text, pos, "saving") {
        return Some(pos + "saving".len());
    }
    None
}

fn announces_work(text: &str) -> bool {
    let lower = lowered(text);
    for start in sentence_starts(&lower) {
        let pos = skip_intro(&lower, start, &["ok", "okay", "now", "next", "first", "then", "so"]);
        let mut rest = pos;
        let mut matched: Option<usize> = None;
        for phrase in ["let me", "i'll", "i will", "i'm going to", "i am going to"] {
            if word_at(&lower, rest, phrase) {
                rest += phrase.len();
                break;
            }
        }
        if rest == pos {
            continue;
        }
        if let Some((word, end)) = word_after(&lower, rest)
            && ["now", "first", "next", "then", "also", "quickly"].contains(&word.as_str()) {
                rest = end;
            }
        let rest_trim = lower[rest..].trim_start();
        let verb_pos = lower.len() - rest_trim.len();
        if let Some(verb_end) = match_work_verb(&lower, verb_pos) {
            if let Some((next_word, _)) = word_after(&lower, verb_end)
                && next_word == "you" {
                    continue;
                }
            matched = Some(verb_end);
        }
        if let Some(end) = matched
            && not_waiting_at(&lower, end) && tail_ok(&lower, end, 120) {
                return true;
            }
        let _ = start;
    }
    false
}

fn states_work(text: &str) -> bool {
    let lower = lowered(text);
    for start in sentence_starts(&lower) {
        let pos = skip_intro(&lower, start, &["ok", "okay", "now", "so"]);
        let mut gerund_end: Option<usize> = None;
        for phrase in ["i'm", "i am"] {
            if word_at(&lower, pos, phrase) {
                let mut rest = pos + phrase.len();
                if let Some((word, end)) = word_after(&lower, rest)
                    && word == "now" {
                        rest = end;
                    }
                let rest_trim = lower[rest..].trim_start();
                let gerund_pos = lower.len() - rest_trim.len();
                gerund_end = match_work_gerund(&lower, gerund_pos);
                break;
            }
        }
        if gerund_end.is_none() {
            gerund_end = match_work_gerund(&lower, pos);
            if let Some(end) = gerund_end
                && not_waiting_at(&lower, end)
            {
                let rest = &lower[end..];
                let trimmed = rest.trim_start();
                if trimmed.starts_with('…') || trimmed.starts_with("...") {
                    return true;
                }
                let mut index = end;
                let mut count = 0usize;
                while index < lower.len() && count < 120 && is_sentence_char_at(&lower, index) && !lower[index..].starts_with("...") && !lower[index..].starts_with('\u{2026}') {
                    index += lower[index..].chars().next().map_or(1, |c| c.len_utf8());
                    count += 1;
                }
                if lower[index..].starts_with('…') || lower[index..].starts_with("...") {
                    return true;
                }
            }
            continue;
        }
        let Some(end) = gerund_end else {
            continue;
        };
        if let Some((next_word, _)) = word_after(&lower, end)
            && next_word == "you" {
                continue;
            }
        if not_waiting_at(&lower, end) && tail_ok(&lower, end, 120) {
            return true;
        }
    }
    false
}

fn is_action_word(text: &str, pos: usize) -> Option<usize> {
    let rest = &text[pos..];
    let trimmed = rest.trim_start();
    let start = text.len() - trimmed.len();
    let mut end = start;
    for (offset, character) in trimmed.char_indices() {
        if character.is_whitespace() || matches!(character, '!' | '?' | ',') {
            break;
        }
        if character == '.' {
            let next_pos = start + offset + 1;
            if next_pos < text.len() && !text[next_pos..].starts_with(|c: char| c.is_whitespace()) {
                end = next_pos;
                continue;
            }
            break;
        }
        end = start + offset + character.len_utf8();
    }
    if end == start {
        return None;
    }
    let word = lowered(&text[start..end]);
    let state_words = [
        "works", "work", "worked", "pass", "passes", "passed", "fails", "failed", "is", "are", "was", "were", "be",
        "been", "succeed", "succeeds", "succeeded", "runs", "ran", "loads", "loaded", "shows", "showed", "looks",
        "looked", "returns", "returned", "takes", "took", "keeps", "kept", "crashes", "crashed", "fixes",
        "fixed", "solves", "solved", "resolves", "resolved", "helps", "helped", "makes", "made", "breaks",
        "broke", "needs", "needed", "gets", "got", "causes", "caused", "lets", "allows", "allowed", "stops",
        "stopped", "gave", "threw", "hit", "printed", "produced", "came", "went", "said", "told", "seems",
        "feels", "stays", "does", "did", "has", "have", "had", "can", "could", "will", "would", "should", "no",
        "not", "never", "doesn't", "didn't", "isn't", "aren't", "wasn't", "weren't", "can't", "won't", "hasn't",
        "haven't", "hadn't",
    ];
    if state_words.contains(&word.as_str()) {
        return None;
    }
    let after = &text[end..];
    let after_trim = after.trim_start();
    if word.ends_with('s')
        && !word.ends_with("ss")
        && word.len() > 1
        && !after_trim.is_empty()
        && !word_at(after_trim, 0, "now")
    {
        return None;
    }
    Some(end)
}

fn does_work_now(text: &str) -> bool {
    let lower = lowered(text);
    for start in sentence_starts(&lower) {
        let pos = skip_intro(&lower, start, &["ok", "okay", "now", "so"]);
        if let Some(first_word) = word_after(&lower, pos).map(|(word, _)| word)
            && first_word == "running" {
                let after = &lower[pos + first_word.len()..];
                let after_trim = after.trim_start();
                if word_at(after_trim, 0, "on") || word_at(after_trim, 0, "in") {
                    continue;
                }
            }
        if let Some(mut end) = match_work_gerund(&lower, pos) {
            if word_at(lower[end..].trim_start(), 0, "now")
                && lower[end..].trim_start().starts_with("now")
            {
                let now_end = lower.len() - lower[end..].trim_start()[3..].len();
                let rest = &lower[now_end..];
                if rest.trim_matches(|c| matches!(c, ' ' | '\t' | '.' | '!' | '…')).is_empty() {
                    return true;
                }
            }
            let objects = [
                "it", "them", "that", "this", "those", "these", "the", "a", "an", "for", "to", "up", "out", "in",
                "on", "into", "over", "back", "all", "each", "every", "my", "our",
            ];
            if let Some((object, object_end)) = word_after(&lower, end)
                && objects.contains(&object.as_str()) && not_waiting_at(&lower, object_end) {
                    let mut cursor = object_end;
                    let mut words = 0usize;
                    while let Some((peek, _)) = word_after(&lower, cursor)
                        && peek != "now"
                    {
                        let Some(next) = is_action_word(&lower, cursor) else {
                            break;
                        };
                        cursor = next;
                        words += 1;
                        if words > 6 {
                            break;
                        }
                    }
                    let rest = lower[cursor..].trim_start();
                    if (words == 0 || words <= 6) && word_at(rest, 0, "now") {
                        let tail = &rest[3..];
                        if tail.trim_matches(|c| matches!(c, ' ' | '\t' | '.' | '!' | '…')).is_empty() {
                            return true;
                        }
                    }
                }
            let _ = &mut end;
        }
        for retry_word in ["retrying", "starting", "restarting"] {
            if word_at(&lower, pos, retry_word) {
                let after = lower[pos + retry_word.len()..].trim_start();
                if word_at(after, 0, "with") || word_at(after, 0, "by") {
                    let start_pos = lower.len() - after.len() + (after.len() - after.trim_start_matches(|c| c == ' ' || c == 'w' && false).len());
                    let _ = start_pos;
                    let prep_end = lower.len() - after.trim_start().len() + after.split_whitespace().next().map_or(0, str::len);
                    if not_waiting_at(&lower, prep_end) {
                        let mut cursor = prep_end;
                        let mut words = 0usize;
                        while let Some(next) = is_action_word(&lower, cursor) {
                            cursor = next;
                            words += 1;
                            if words > 3 {
                                break;
                            }
                        }
                        if (1..=3).contains(&words) {
                            let rest = &lower[cursor..];
                            if rest.trim_matches(|c| matches!(c, ' ' | '\t' | '.' | '!' | '…')).is_empty() {
                                return true;
                            }
                        }
                    }
                }
            }
        }
        if word_at(&lower, pos, "trying again") {
            let after = lower[pos + "trying again".len()..].trim_start();
            if word_at(after, 0, "with") || word_at(after, 0, "by") {
                return true;
            }
        }
    }
    false
}

const PT_VERBS: [&str; 49] = [
    "ver", "olhar", "dar uma olhada", "rodar", "executar", "verificar", "checar", "conferir", "testar",
    "corrigir", "consertar", "atualizar", "editar", "escrever", "criar", "adicionar", "compilar", "instalar",
    "abrir", "ler", "procurar", "buscar", "pesquisar", "inspecionar", "revisar", "analisar", "investigar",
    "consultar", "acessar", "baixar", "carregar", "listar", "obter", "puxar", "aplicar", "implementar",
    "renomear", "mover", "refatorar", "depurar", "validar", "tentar", "iniciar", "comecar", "continuar",
    "terminar", "finalizar", "configurar", "gerar",
];

fn pt_gerund_of(verb: &str) -> String {
    let mut out = String::new();
    let mut done = false;
    for (index, character) in verb.char_indices() {
        if character == 'r' && !done {
            let rest = &verb[index + 1..];
            if rest.is_empty() || rest.starts_with(' ') {
                out.push_str("ndo");
                done = true;
                continue;
            }
        }
        out.push(character);
    }
    out
}

fn match_pt_verb(text: &str, pos: usize) -> Option<usize> {
    for verb in PT_VERBS {
        let normalized = verb;
        if word_at(text, pos, normalized) {
            return Some(pos + normalized.len());
        }
        let spaced: Vec<&str> = verb.split(' ').collect();
        if spaced.len() > 1 {
            let mut cursor = pos;
            let mut ok = true;
            for (index, part) in spaced.iter().enumerate() {
                if index > 0 {
                    let rest = &text[cursor..];
                    let spaces = rest.len() - rest.trim_start().len();
                    if spaces == 0 {
                        ok = false;
                        break;
                    }
                    cursor += spaces;
                }
                if word_at(text, cursor, part) {
                    cursor += part.len();
                } else {
                    ok = false;
                    break;
                }
            }
            if ok {
                return Some(cursor);
            }
        }
    }
    None
}

fn match_pt_gerund(text: &str, pos: usize) -> Option<usize> {
    for verb in PT_VERBS {
        if *verb == *"ver" {
            continue;
        }
        let gerund = pt_gerund_of(verb);
        if word_at(text, pos, &gerund) {
            return Some(pos + gerund.len());
        }
    }
    None
}

fn pt_not_waiting_at(text: &str, from: usize) -> bool {
    let lower = lowered(text);
    let mut index = from;
    while index < lower.len() {
        if index > from && !previous_sentence_char_at(&lower, index) {
            break;
        }
        if !is_sentence_char_at(&lower, index) {
            break;
        }
        if pt_waiting_at(&lower, index) {
            return false;
        }
        index += lower[index..].chars().next().map_or(1, |c| c.len_utf8());
    }
    true
}

fn pt_waiting_at(text: &str, at: usize) -> bool {
    for phrase in ["se voce", "se vc", "se o senhor", "se a senhora", "quando voce", "quando vc", "quando o senhor", "quando a senhora", "assim que voce", "assim que vc", "depois que voce", "depois que vc", "logo que voce", "logo que vc", "caso voce", "caso vc", "caso o senhor", "caso a senhora"] {
        if word_at(text, at, phrase) {
            return true;
        }
    }
    for phrase in ["se quiser", "se queira", "se preferir", "se prefira", "se desejar", "se deseje", "se puder", "se possa", "se achar", "se ache", "se precisar", "se precise", "caso quiser", "caso queira", "caso preferir", "caso prefira", "caso desejar", "caso deseje", "caso puder", "caso possa", "caso achar", "caso ache", "caso precisar", "caso precise", "quando quiser", "quando queira", "quando preferir", "quando prefira", "quando desejar", "quando deseje", "quando puder", "quando possa", "quando achar", "quando ache", "quando precisar", "quando precise"] {
        if word_at(text, at, phrase) {
            return true;
        }
    }
    for phrase in ["sua aprovacao", "sua confirmacao", "sua autorizacao", "sua permissao", "sua resposta", "tua aprovacao", "tua confirmacao", "tua autorizacao", "tua permissao", "tua resposta", "mais tarde", "em breve", "daqui a pouco", "amanha", "proxima semana", "proxima vez", "depois te aviso", "depois te falo", "depois lhe aviso", "depois lhe falo", "te retorno", "lhe retorno", "retorno em", "retorno mais", "retorno depois", "volto em", "volto mais", "volto depois", "depois"] {
        if word_at(text, at, phrase) {
            if phrase == "depois" {
                let rest = text[at + phrase.len()..].trim_start();
                let rest = rest.trim_start_matches(['.', '!', '…']);
                if rest.trim().is_empty() {
                    return true;
                }
                continue;
            }
            return true;
        }
    }
    false
}

fn pt_announces_work(text: &str) -> bool {
    let lower = folded(text);
    for start in sentence_starts(&lower) {
        let pos = skip_intro(&lower, start, &["ok", "okay", "certo", "beleza", "agora", "primeiro"]);
        // em seguida intro handled by skip of "em" then "seguida" not in list; accept pos as-is too
        let mut verb_end: Option<usize> = None;
        let mut cursor = pos;
        if word_at(&lower, cursor, "em seguida") {
            cursor += "em seguida".len();
            while cursor < lower.len() && lower.as_bytes()[cursor] == b' ' {
                cursor += 1;
            }
        }
        for phrase in ["vou", "irei"] {
            if word_at(&lower, cursor, phrase) {
                let mut rest = cursor + phrase.len();
                if let Some((word, end)) = word_after(&lower, rest)
                    && (word == "agora" || word == "ja" || word == "primeiro") {
                        rest = end;
                    }
                let rest_trim = lower[rest..].trim_start();
                verb_end = match_pt_verb(&lower, lower.len() - rest_trim.len());
                break;
            }
        }
        if verb_end.is_none() && word_at(&lower, cursor, "deixa-me") {
            let rest_trim = lower[cursor + "deixa-me".len()..].trim_start();
            verb_end = match_pt_verb(&lower, lower.len() - rest_trim.len());
        }
        if verb_end.is_none() && word_at(&lower, cursor, "deixa eu") {
            let rest_trim = lower[cursor + "deixa eu".len()..].trim_start();
            verb_end = match_pt_verb(&lower, lower.len() - rest_trim.len());
        }
        if let Some(end) = verb_end
            && pt_not_waiting_at(&lower, end) && tail_ok(&lower, end, 120) {
                return true;
            }
        for phrase in ["estou", "to"] {
            if word_at(&lower, pos, phrase) {
                let mut rest = pos + phrase.len();
                if let Some((word, end)) = word_after(&lower, rest)
                    && word == "agora" {
                        rest = end;
                    }
                let rest_trim = lower[rest..].trim_start();
                if let Some(gerund_end) = match_pt_gerund(&lower, lower.len() - rest_trim.len())
                    && pt_not_waiting_at(&lower, gerund_end) && tail_ok(&lower, gerund_end, 120) {
                        return true;
                    }
                break;
            }
        }
        if let Some(gerund_end) = match_pt_gerund(&lower, pos)
            && pt_not_waiting_at(&lower, gerund_end) {
                let rest = lower[gerund_end..].trim_start();
                if rest.starts_with('…') || rest.starts_with("...") {
                    return true;
                }
                let mut index = gerund_end;
                let mut count = 0usize;
                while index < lower.len() && count < 120 && is_sentence_char_at(&lower, index) && !lower[index..].starts_with("...") && !lower[index..].starts_with('\u{2026}') {
                    index += lower[index..].chars().next().map_or(1, |c| c.len_utf8());
                    count += 1;
                }
                if lower[index..].starts_with('…') || lower[index..].starts_with("...") {
                    return true;
                }
            }
    }
    false
}

fn names_next_step(text: &str) -> bool {
    let lower = lowered(text);
    let phrases = [
        "let me now", "now let me", "i'll now", "i will now", "now i'll", "now i will", "next i'll",
        "next i will", "next, i'll", "next, i will",
    ];
    for phrase in phrases {
        let mut from = 0;
        while let Some(at) = find_word(&lower, phrase, from) {
            let end = at + phrase.len();
            let rest = lower[end..].trim_start();
            if word_at(rest, 0, "wait") || word_at(rest, 0, "hold") || word_at(rest, 0, "pause") || word_at(rest, 0, "stop") {
                from = end;
                continue;
            }
            if !not_waiting_at(&lower, end) {
                from = end;
                continue;
            }
            let remainder = &lower[end..];
            let mut count = 0usize;
            let mut index = 0usize;
            while index < remainder.len() && count < 100 {
                let character = remainder[index..].chars().next().unwrap_or(' ');
                if character == '.' || character == '!' || character == '?' || character == '\n' {
                    break;
                }
                index += character.len_utf8();
                count += 1;
            }
            let tail = remainder[index..].trim_start_matches(['.', ':', '…']);
            if tail.trim().is_empty() {
                return true;
            }
            from = end;
        }
    }
    false
}

fn stopped_before_next_step(answer: Option<&str>) -> bool {
    if asks_to_continue(answer) {
        return true;
    }
    let text = answer.unwrap_or("").trim();
    if text.is_empty() || text.chars().count() > 400 {
        return false;
    }
    let tail_start = text.char_indices().nth_back(159).map_or(0, |(index, _)| index);
    let tail = &text[tail_start..];
    if names_next_step(tail) {
        return true;
    }
    let plain = strip_nothing_suffix(&strip_markdown_chars(text.trim_end()));
    announces_work(&plain) || states_work(&plain) || does_work_now(&plain) || pt_announces_work(&plain)
}

fn asks_to_continue(answer: Option<&str>) -> bool {
    asks_to_continue_line(&last_line(answer))
}

fn strip_markdown_chars(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '*' | '_' | '`' | '>' | '#')).collect()
}

fn strip_nothing_suffix(text: &str) -> String {
    let trimmed = text.trim_end();
    let core = trimmed.strip_suffix(['.', '!']).unwrap_or(trimmed);
    let ending = folded(core);
    let suffixes = [
        "nothing else needed from you",
        "nothing needed from you",
        "nothing required from you",
        "nothing else required from you",
        "nothing from you",
        "nothing else from you",
        "nothing for you to do",
        "nothing else for you to do",
        "no action needed from you",
        "no action required from you",
        "de voce, nada",
        "nada de voce",
        "nada mais de voce",
    ];
    for suffix in suffixes {
        if ending.ends_with(suffix) {
            let cut = core.char_indices().rfind(|(_, ch)| matches!(ch, '.' | '!' | '…')).map_or(0, |(index, ch)| index + ch.len_utf8());
            let kept = &text[..cut];
            return kept.trim_end().to_string();
        }
    }
    text.to_string()
}

fn sentence_list(text: &str) -> Vec<String> {
    let mut sentences: Vec<String> = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        let character = chars[index];
        current.push(character);
        if matches!(character, '.' | '!' | '…') {
            let mut lookahead = index + 1;
            let mut skipped_newline = false;
            while lookahead < chars.len() && chars[lookahead].is_whitespace() {
                if chars[lookahead] == '\n' {
                    skipped_newline = true;
                }
                lookahead += 1;
            }
            if lookahead >= chars.len() || skipped_newline || chars.get(index + 1).is_some_and(|c| c.is_whitespace()) {
                let sentence = current.trim().to_string();
                if !sentence.is_empty() {
                    sentences.push(sentence);
                }
                current = String::new();
                let _ = skipped_newline;
            }
        }
        index += 1;
    }
    let tail = current.trim().to_string();
    if !tail.is_empty() {
        sentences.push(tail);
    }
    sentences
}

fn closing_parts(plain: &str) -> Map<String, Value> {
    let lines: Vec<&str> = plain.split('\n').collect();
    let is_list_item = |line: &str| -> bool {
        let trimmed = line.trim_start();
        let mut rest = trimmed;
        if let Some(after) = rest.strip_prefix('-').or_else(|| rest.strip_prefix('*')).or_else(|| rest.strip_prefix('+')).or_else(|| rest.strip_prefix('•')) {
            return after.starts_with(' ') || after.starts_with('\t');
        }
        let digits: usize = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            rest = &rest[digits..];
            if let Some(after) = rest.strip_prefix('.').or_else(|| rest.strip_prefix(')')) {
                return after.starts_with(' ') || after.starts_with('\t');
            }
        }
        false
    };
    let strip_list_marker = |line: &str| -> String {
        let trimmed = line.trim_start();
        let rest = trimmed;
        if let Some(after) = rest.strip_prefix('-').or_else(|| rest.strip_prefix('*')).or_else(|| rest.strip_prefix('+')).or_else(|| rest.strip_prefix('•')) {
            return after.trim_start().to_string();
        }
        let digits: usize = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            let after_digits = &rest[digits..];
            if let Some(after) = after_digits.strip_prefix('.').or_else(|| after_digits.strip_prefix(')')) {
                return after.trim_start().to_string();
            }
        }
        line.to_string()
    };
    let mut end = lines.len();
    while end > 0 && (is_list_item(lines[end - 1]) || lines[end - 1].trim().is_empty()) {
        end -= 1;
    }
    let mut start = end;
    while start > 0 && !lines[start - 1].trim().is_empty() {
        start -= 1;
    }
    let items: Vec<String> = lines[end..]
        .iter()
        .filter(|line| is_list_item(line))
        .map(|line| strip_list_marker(line))
        .collect();
    let intro = lines.get(end.wrapping_sub(1)).copied().filter(|_| end > 0);
    let mut introduced: Vec<String> = Vec::new();
    if let (Some(intro_line), Some(first_item)) = (intro, items.first()) {
        let clean = intro_line.trim_end().trim_end_matches(':').trim_end();
        introduced.push(format!("{clean} {first_item}"));
    }
    let paragraph = lines[start..end].join("\n");
    let sentences = sentence_list(&paragraph);
    let earlier: Vec<Value> = if sentences.len() > 1 {
        sentences[..sentences.len() - 1].iter().map(|s| Value::String(s.clone())).collect()
    } else {
        Vec::new()
    };
    let mut closing: Vec<Value> = Vec::new();
    if let Some(last) = sentences.last() {
        closing.push(Value::String(last.clone()));
    }
    for item in &items {
        closing.push(Value::String(item.clone()));
    }
    for item in &introduced {
        closing.push(Value::String(item.clone()));
    }
    let asks_before_list = !items.is_empty()
        && intro.is_some_and(|line| line.contains('?'));
    let mut out = Map::new();
    out.insert("earlier".to_string(), Value::Array(earlier));
    out.insert("closing".to_string(), Value::Array(closing));
    out.insert("asksBeforeList".to_string(), Value::Bool(asks_before_list));
    out
}

fn promises_work(sentence: &str) -> bool {
    let lower = folded(sentence);
    let phrases = ["i'll", "i will", "let me", "i'm going to", "i am going to", "vou", "irei", "deixa-me", "deixa eu"];
    for phrase in phrases {
        let mut from = 0;
        while let Some(at) = find_word(&lower, phrase, from) {
            let before = &lower[..at];
            let before_trim = before.trim_end();
            let negated = before_trim.ends_with("nao") || before_trim.ends_with("nunca");
            if !negated {
                let rest = lower[at + phrase.len()..].trim_start();
                let blocked = ["not", "never", "know", "wait", "hold", "pause", "stop", "be here", "aguardar", "esperar"]
                    .iter()
                    .any(|word| {
                        word_at(rest, 0, word)
                            && !rest[word.len()..].chars().next().is_some_and(is_letter)
                    })
                    || rest.starts_with("ficar aguardando")
                    || rest.starts_with("ficar esperando")
                    || rest.starts_with("ficar no aguardo");
                if !blocked && rest.chars().next().is_some_and(is_letter) {
                    return true;
                }
            }
            from = at + phrase.len();
        }
    }
    false
}

fn talks_about_work(sentence: &str) -> bool {
    let lower = lowered(sentence);
    let phrases = ["i'll", "i will", "let me", "i'm going to", "i am going to"];
    let verbs = [
        "explain", "walk you", "summarize", "summarise", "recap", "clarify", "describe", "outline", "show you",
        "answer",
    ];
    for phrase in phrases {
        let mut from = 0;
        while let Some(at) = find_word(&lower, phrase, from) {
            let mut rest = lower[at + phrase.len()..].trim_start().to_string();
            for adverb in ["now", "first", "quickly"] {
                if word_at(&rest, 0, adverb) {
                    rest = rest[adverb.len()..].trim_start().to_string();
                }
            }
            if verbs.iter().any(|verb| word_at(&rest, 0, verb)) {
                return true;
            }
            if rest.starts_with("break") {
                return true;
            }
            if rest.starts_with("be honest") || rest.starts_with("be brief") || rest.starts_with("be clear") || rest.starts_with("be direct") {
                return true;
            }
            from = at + phrase.len();
        }
    }
    false
}

fn admits_not_done(sentence: &str) -> bool {
    let lower = folded(sentence);
    for prefix in ["i have not", "i had not", "i did not", "i haven't", "i hadn't", "i didn't"] {
        if let Some(at) = find_word(&lower, prefix, 0) {
            let rest = lower[at + prefix.len()..].trim_start();
            let rest = rest
                .strip_prefix("yet ")
                .or_else(|| rest.strip_prefix("actually "))
                .or_else(|| rest.strip_prefix("really "))
                .unwrap_or(rest);
            if work_done_verb_at(rest, 0) {
                return true;
            }
        }
    }
    for veto in ["not", "nothing"] {
        let mut from = 0;
        while let Some(at) = find_word(&lower, veto, from) {
            let rest = lower[at + veto.len()..].trim_start();
            let rest = rest
                .strip_prefix("has ")
                .or_else(|| rest.strip_prefix("have "))
                .or_else(|| rest.strip_prefix("was "))
                .or_else(|| rest.strip_prefix("were "))
                .unwrap_or(rest);
            let rest = rest.strip_prefix("been ").unwrap_or(rest);
            for verb in ["applied", "changed", "fixed", "implemented", "done", "sent", "started", "edited", "updated"] {
                if word_at(rest, 0, verb) {
                    let after = rest[verb.len()..].trim_start();
                    if word_at(after, 0, "yet") {
                        return true;
                    }
                }
            }
            from = at + veto.len();
        }
    }
    if find_word(&lower, "still", 0).is_none() && lower.contains("ainda nao") {
        for verb in ["fiz", "apliquei", "corrigi", "executei", "rodei", "enviei", "alterei", "implementei", "mudei", "editei", "atualizei", "criei", "terminei", "comecei"] {
            if find_word(&lower, verb, 0).is_some() {
                return true;
            }
        }
    }
    if lower.contains("ainda nao") || lower.contains("ainda nao foi") {
        for aux in ["foi", "foram", "esta", "estao"] {
            if find_word(&lower, aux, 0).is_some() {
                return true;
            }
        }
    }
    false
}

fn work_done_verb_at(text: &str, pos: usize) -> bool {
    for verb in ["applied", "apply", "changed", "change", "made", "make", "fixed", "fix", "run", "ran", "started", "start", "implemented", "implement", "edited", "edit", "updated", "update", "written", "write", "created", "create", "sent", "send", "done", "do", "executed", "execute", "touched", "touch", "finished", "finish"] {
        if word_at(text, pos, verb) {
            return true;
        }
    }
    false
}

fn still_open(sentence: &str) -> bool {
    let lower = folded(sentence);
    find_word(&lower, "yet", 0).is_some() || find_word(&lower, "ainda", 0).is_some()
}

fn pt_promise_word(text: &str) -> bool {
    let lower = folded(text);
    for phrase in ["vou", "irei"] {
        let mut from = 0;
        while let Some(at) = find_word(&lower, phrase, from) {
            let before = &lower[..at];
            if before.trim_end().ends_with("nao") {
                from = at + phrase.len();
                continue;
            }
            let rest = lower[at + phrase.len()..].trim_start();
            if match_pt_verb(&lower, lower.len() - rest.len()).is_some() {
                return true;
            }
            from = at + phrase.len();
        }
    }
    for phrase in ["deixa-me", "deixa eu"] {
        if let Some(at) = find_word(&lower, phrase, 0) {
            let rest = lower[at + phrase.len()..].trim_start();
            if match_pt_verb(&lower, lower.len() - rest.len()).is_some() {
                return true;
            }
        }
    }
    false
}

fn leaves_work_undone(answer: Option<&str>) -> bool {
    let text = answer.unwrap_or("").trim();
    if text.is_empty() || text.chars().count() > 1200 || waits_for_user_op(answer) {
        return false;
    }
    let plain = strip_nothing_suffix(
        text
            .lines()
            .map(|line| {
                let trimmed = line.trim_start();
                if let Some(rest) = trimmed.strip_prefix("* ") {
                    format!("{}- {}", &line[..line.len() - trimmed.len()], rest)
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<String>>()
            .join("\n")
            .chars()
            .filter(|c| !matches!(c, '*' | '_' | '`' | '>' | '#'))
            .collect::<String>()
            .trim_end(),
    );
    let parts = closing_parts(&plain);
    let asks_before_list = parts.get("asksBeforeList").and_then(Value::as_bool) == Some(true);
    if asks_before_list {
        return false;
    }
    let sentences_of = |key: &str| -> Vec<String> {
        parts
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default()
    };
    let closing = sentences_of("closing");
    let earlier = sentences_of("earlier");
    let admits_open = |sentence: &str| admits_not_done(sentence) && still_open(sentence);
    closing.iter().any(|sentence| promises_work(sentence) || pt_promise_word(sentence) || admits_open(sentence))
        || earlier
            .iter()
            .any(|sentence| (promises_work(sentence) || pt_promise_word(sentence)) && !talks_about_work(sentence) || admits_open(sentence))
}

fn continuation_plan_op(input: &Map<String, Value>) -> Result<Value, String> {
    let mark = text_of(input, "mark");
    let plan = input.get("plan").cloned().unwrap_or(Value::Null);
    if mark == Some("untracked") || (mark == Some("cleared") && plan.is_null()) {
        let mut empty = Map::new();
        empty.insert("explanation".to_string(), Value::Null);
        empty.insert("steps".to_string(), Value::Array(Vec::new()));
        return Ok(Value::Object(empty));
    }
    Ok(plan)
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "waitsForUser" => {
            let text = request.get("text").and_then(Value::as_str);
            value_result(Value::Bool(waits_for_user_op(text)))
        }
        "stoppedBeforeNextStep" => {
            let text = request.get("text").and_then(Value::as_str);
            value_result(Value::Bool(stopped_before_next_step(text)))
        }
        "closingParts" => {
            let text = request.get("text").and_then(Value::as_str).ok_or_else(invalid)?;
            let parts = closing_parts(text);
            let body = serde_json::to_string(&Value::Object(parts)).map_err(|_| invalid())?;
            value_result(Value::String(body))
        }
        "leavesWorkUndone" => {
            let text = request.get("text").and_then(Value::as_str);
            value_result(Value::Bool(leaves_work_undone(text)))
        }
        "continuationPlan" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(continuation_plan_op(input)?)
        }
        "planConsiderAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(consider_decision(input)?)
        }
        "planAfterFailureAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(after_failure_decision(input)?)
        }
        "planClaimAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(claim_decision(input)?)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_plan_continuation_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_plan_continuation_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
