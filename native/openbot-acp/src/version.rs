use std::cmp::Ordering;

pub fn reaches_release(version: &str, release: &str) -> bool {
    is_version(version) && compare_releases(version, release).is_ge()
}

fn is_version(text: &str) -> bool {
    let (numbers, build) = match text.split_once('-') {
        Some((numbers, build)) => (numbers, Some(build)),
        None => (text, None),
    };
    let parts: Vec<&str> = numbers.split('.').collect();
    parts.len() == 3 && parts.iter().all(|part| is_number(part)) && build.is_none_or(is_commit)
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_commit(text: &str) -> bool {
    (7..=40).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn compare_releases(left: &str, right: &str) -> Ordering {
    let left_key = release_key(left);
    let right_key = release_key(right);
    let left_parts: Vec<&str> = left_key.split('.').collect();
    let right_parts: Vec<&str> = right_key.split('.').collect();
    (0..left_parts.len().max(right_parts.len()))
        .map(|index| {
            let left_part = left_parts.get(index).copied().unwrap_or("");
            let right_part = right_parts.get(index).copied().unwrap_or("");
            compare_parts(left_part, right_part)
        })
        .find(|order| order.is_ne())
        .unwrap_or(Ordering::Equal)
}

fn release_key(version: &str) -> String {
    let release = match version.rsplit_once('-') {
        Some((release, commit)) if is_commit(commit) => release,
        _ => version,
    };
    release.replace('-', ".")
}

fn compare_parts(left: &str, right: &str) -> Ordering {
    if !is_number(left) || !is_number(right) {
        return left.cmp(right);
    }
    let left_digits = left.trim_start_matches('0');
    let right_digits = right.trim_start_matches('0');
    left_digits
        .len()
        .cmp(&right_digits.len())
        .then_with(|| left_digits.cmp(right_digits))
}

pub fn older_version(installed: &str, target: &str) -> bool {
    is_version(installed) && is_version(target) && compare_releases(installed, target).is_lt()
}
