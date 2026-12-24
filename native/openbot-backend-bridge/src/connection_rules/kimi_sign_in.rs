use crate::js_text::{js_trim, optional_text};
use serde_json::{Map, Value, json};

const CODE_BASE_URL: &str = "https://api.kimi.com/coding/v1";
const DEFAULT_CREDENTIAL_KEY: &str = "oauth/kimi-code";

pub fn sign_in_source(input: &Map<String, Value>) -> Result<Value, String> {
    let key = optional_text(input, "providerKey")?.unwrap_or(DEFAULT_CREDENTIAL_KEY);
    let name = key.strip_prefix("oauth/").unwrap_or(key);
    let safe_name = !name.is_empty() && !name.contains(['/', '\\']) && !name.starts_with('.');
    let filled = |text: &&str| !text.is_empty();
    let base_url = optional_text(input, "configuredBaseUrl")?
        .map(js_trim)
        .filter(filled)
        .or(optional_text(input, "providerBaseUrl")?.filter(filled))
        .unwrap_or(CODE_BASE_URL);
    Ok(json!({
        "credentialFile": safe_name.then(|| format!("{name}.json")),
        "baseUrl": base_url,
    }))
}
