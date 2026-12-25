use crate::js_text::js_trim;
use serde_json::{Value, json};

const SUPPORTED_EXTENSIONS: [&str; 83] = [
    "png",
    "jpg",
    "jpeg",
    "gif",
    "webp",
    "avif",
    "mp3",
    "mov",
    "m4a",
    "wav",
    "aac",
    "ogg",
    "oga",
    "opus",
    "flac",
    "zip",
    "mp4",
    "svg",
    "pdf",
    "doc",
    "docx",
    "odt",
    "rtf",
    "xls",
    "xlsx",
    "ods",
    "ppt",
    "pptx",
    "odp",
    "txt",
    "md",
    "markdown",
    "csv",
    "json",
    "jsonl",
    "log",
    "xml",
    "yaml",
    "yml",
    "bash",
    "c",
    "cc",
    "conf",
    "cpp",
    "cs",
    "css",
    "cts",
    "env",
    "eml",
    "fish",
    "go",
    "gradle",
    "h",
    "hpp",
    "htm",
    "html",
    "ini",
    "ipynb",
    "java",
    "js",
    "jsx",
    "kt",
    "kts",
    "lock",
    "mjs",
    "mts",
    "php",
    "properties",
    "ps1",
    "py",
    "rb",
    "rs",
    "scala",
    "sh",
    "sql",
    "svelte",
    "swift",
    "toml",
    "ts",
    "tsx",
    "tex",
    "vue",
    "zsh",
];

fn attachment_extension(name: &str) -> Option<String> {
    let name = base_name(name);
    name.rsplit_once('.').map(|(_, extension)| extension.to_string()).filter(|extension| !extension.is_empty())
}

fn base_name(name: &str) -> String {
    name.rsplit(['/', '\\']).next().unwrap_or("").trim().to_lowercase()
}

pub fn is_supported_attachment_name(name: &str) -> bool {
    matches!(base_name(name).as_str(), "dockerfile" | "makefile" | "procfile")
        || attachment_extension(name).is_some_and(|extension| SUPPORTED_EXTENSIONS.contains(&extension.as_str()))
}

fn mime_for_name(name: &str) -> String {
    let extension = attachment_extension(name);
    let mime = match extension.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("mp3") => "audio/mpeg",
        Some("m4a") => "audio/mp4",
        Some("wav") => "audio/wav",
        Some("aac") => "audio/aac",
        Some("ogg" | "oga" | "opus") => "audio/ogg",
        Some("flac") => "audio/flac",
        Some("mov") => "video/quicktime",
        Some("mp4") => "video/mp4",
        Some("zip") => "application/zip",
        Some("pdf") => "application/pdf",
        Some("svg") => "image/svg+xml",
        Some("eml") => "message/rfc822",
        Some("doc") => "application/msword",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("odt") => "application/vnd.oasis.opendocument.text",
        Some("rtf") => "application/rtf",
        Some("xls") => "application/vnd.ms-excel",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("ods") => "application/vnd.oasis.opendocument.spreadsheet",
        Some("ppt") => "application/vnd.ms-powerpoint",
        Some("pptx") => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Some("odp") => "application/vnd.oasis.opendocument.presentation",
        Some("md" | "markdown") => "text/markdown",
        Some("html" | "htm") => "text/html",
        Some("json" | "jsonl" | "ipynb") => "application/json",
        _ if is_supported_attachment_name(name) => "text/plain",
        _ => "application/octet-stream",
    };
    mime.to_string()
}

fn is_fixed_mime(mime: &str) -> bool {
    mime.starts_with("audio/") || mime.starts_with("video/") || mime == "application/zip" || mime == "image/svg+xml"
}

fn mime_of(attachment: &Value, name: &str) -> String {
    let inferred = mime_for_name(name);
    let given = attachment.get("mimeType").and_then(Value::as_str).map(js_trim);
    match given.filter(|mime| !mime.is_empty() && !is_fixed_mime(&inferred)) {
        Some(mime) => mime.to_string(),
        None => inferred,
    }
}

fn is_svg(mime: &str) -> bool {
    mime.split(';').next().map(js_trim).is_some_and(|head| head.to_lowercase() == "image/svg+xml")
}

fn preview_kind(mime: &str) -> &'static str {
    match mime {
        _ if mime.starts_with("image/") => "image",
        "application/pdf" => "pdf",
        "application/json" | "message/rfc822" => "text",
        _ if mime.starts_with("text/") => "text",
        _ => "none",
    }
}

pub fn attachment_summary(attachment: &Value) -> Value {
    let given = |key: &str| attachment.get(key).cloned().unwrap_or(Value::Null);
    let name = attachment.get("name").and_then(Value::as_str).unwrap_or("");
    let mime = mime_of(attachment, name);
    let preview = preview_kind(&mime);
    let kind = if preview == "image" && !is_svg(&mime) { "image" } else { "file" };
    json!({
        "id": given("id"),
        "name": name,
        "size": given("size"),
        "kind": kind,
        "mimeType": mime,
        "previewKind": preview,
        "previewUrl": given("previewUrl"),
    })
}

pub fn attachment_summaries(message: &Value) -> Value {
    message.get("attachments").and_then(Value::as_array).into_iter().flatten().map(attachment_summary).collect()
}

pub fn managed_attachments(message: &Value) -> Value {
    let managed = |attachment: &Value| {
        let mut summary = attachment_summary(attachment);
        summary["path"] = attachment.get("path").cloned().unwrap_or(Value::Null);
        summary
    };
    message.get("attachments").and_then(Value::as_array).into_iter().flatten().map(managed).collect()
}
