use std::sync::OnceLock;

pub fn picker_script_template() -> Result<&'static str, String> {
    static SCRIPT: OnceLock<Option<String>> = OnceLock::new();
    SCRIPT
        .get_or_init(|| {
            let lines: Vec<String> = serde_json::from_str(include_str!("template.json")).ok()?;
            Some(lines.join("\n"))
        })
        .as_deref()
        .ok_or_else(|| "invalidRequest".to_string())
}
