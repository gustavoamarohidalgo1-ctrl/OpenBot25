use crate::values::text;
use serde_json::Value;

pub fn tool_file_paths(
    tool: Option<&str>,
    arguments: Option<&Value>,
    cwd: &str,
    home: &str,
) -> Option<String> {
    let path = text(arguments?, "path")?;
    let path = path.strip_prefix('@').unwrap_or(path);
    if !matches!(tool, Some("read" | "write" | "edit")) || path.is_empty() {
        return None;
    }
    let in_home = path
        .strip_prefix('~')
        .filter(|rest| {
            rest.is_empty() || rest.starts_with('/') || (cfg!(windows) && rest.starts_with('\\'))
        })
        .map(|rest| rest.get(1..).unwrap_or(""));
    let (base, relative) = in_home.map_or((cwd, path), |rest| (home, rest));
    let working_directory = std::env::current_dir().unwrap_or_default();
    let working_directory = working_directory.to_string_lossy();
    Some(if cfg!(windows) {
        resolve_windows(base, relative, &working_directory)
    } else {
        resolve_posix(base, relative, &working_directory)
    })
}

const SEPARATORS: [char; 2] = ['\\', '/'];

fn split_share(path: &str) -> Option<(String, &str)> {
    let rest = path.strip_prefix(SEPARATORS)?.strip_prefix(SEPARATORS)?;
    let (server, rest) = rest.split_once(SEPARATORS)?;
    let rest = rest.trim_start_matches(SEPARATORS);
    let share_end = rest.find(SEPARATORS).unwrap_or(rest.len());
    let (share, rest) = rest.split_at(share_end);
    (!server.is_empty() && !share.is_empty()).then(|| (format!("\\\\{server}\\{share}"), rest))
}

fn split_windows(path: &str) -> (String, bool, &str) {
    if let Some((share, rest)) = split_share(path) {
        return (share, true, rest);
    }
    let has_drive = path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && path.as_bytes().get(1) == Some(&b':');
    let (drive, rest) = path.split_at(if has_drive { 2 } else { 0 });
    (drive.to_string(), rest.starts_with(SEPARATORS), rest)
}

fn resolve_windows(base: &str, relative: &str, working_directory: &str) -> String {
    let mut device = String::new();
    let mut tail = String::new();
    for path in [relative, base, working_directory] {
        let (own_device, absolute, rest) = split_windows(path);
        if !own_device.is_empty() {
            if device.is_empty() {
                device = own_device;
            } else if !device.eq_ignore_ascii_case(&own_device) {
                continue;
            }
        }
        if !rest.is_empty() && !tail.starts_with(SEPARATORS) {
            tail = format!("{rest}\\{tail}");
        }
        if !device.is_empty() && (absolute || tail.starts_with(SEPARATORS)) {
            break;
        }
    }
    format!(
        "{device}\\{}",
        plain_segments(&tail, &SEPARATORS).join("\\")
    )
}

fn plain_segments<'a>(path: &'a str, separators: &[char]) -> Vec<&'a str> {
    let mut segments = Vec::new();
    for segment in path.split(separators) {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            name => segments.push(name),
        }
    }
    segments
}

fn resolve_posix(base: &str, relative: &str, working_directory: &str) -> String {
    let mut path = String::new();
    for part in [relative, base, working_directory] {
        if !part.is_empty() && !path.starts_with('/') {
            path = format!("{part}/{path}");
        }
    }
    format!("/{}", plain_segments(&path, &['/']).join("/"))
}
