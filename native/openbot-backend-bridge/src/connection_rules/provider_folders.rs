use crate::js_text::{flag_field, js_trim, optional_text, record_field, text_field};
use serde_json::{Map, Value, json};

type Place = Vec<String>;

fn configured(fields: &Map<String, Value>, key: &str) -> Result<Option<Place>, String> {
    let chosen = optional_text(fields, key)?
        .map(js_trim)
        .filter(|text| !text.is_empty());
    Ok(chosen.map(|text| vec![text.to_string()]))
}

fn within(base: &Place, name: &str) -> Place {
    base.iter().cloned().chain([name.to_string()]).collect()
}

pub fn cline_state_folders(input: &Map<String, Value>) -> Result<Value, String> {
    let environment = record_field(input, "environment")?;
    let home = vec![text_field(input, "home")?.to_string()];
    let place = |key: &str, base: &Place, name: &str| -> Result<Place, String> {
        Ok(configured(environment, key)?.unwrap_or_else(|| within(base, name)))
    };
    let root = place("CLINE_DIR", &home, ".cline")?;
    let data = place("CLINE_DATA_DIR", &root, "data")?;
    let database = place("CLINE_DB_DATA_DIR", &data, "db")?;
    let connectors = place("CLINE_CONNECTOR_DATA_DIR", &data, "connectors")?;
    Ok(json!({
        "databases": [
            place("CLINE_CONNECTORS_DB_PATH", &database, "connectors.db")?,
            place("CLINE_CRON_DB_PATH", &database, "cron.db")?,
            place("CLINE_TASKS_DB_PATH", &database, "tasks.db")?,
        ],
        "sessionDir": place("CLINE_SESSION_DATA_DIR", &data, "sessions")?,
        "globalSettings": place(
            "CLINE_GLOBAL_SETTINGS_PATH",
            &data,
            "settings/global-settings.json",
        )?,
        "mcpSettings": place(
            "CLINE_MCP_SETTINGS_PATH",
            &data,
            "settings/cline_mcp_settings.json",
        )?,
        "connectorSettings": place(
            "CLINE_CONNECTOR_SETTINGS_PATH",
            &connectors,
            "settings.json",
        )?,
        "data": data,
        "db": database,
        "connectors": connectors,
    }))
}

fn hermes_home(input: &Map<String, Value>, home: &Place) -> Result<Place, String> {
    if let Some(chosen) = configured(input, "configured")? {
        let below_home = chosen[0]
            .strip_prefix('~')
            .filter(|rest| rest.is_empty() || rest.starts_with('/'));
        return Ok(match below_home {
            Some(rest) => within(home, rest),
            None => chosen,
        });
    }
    if !flag_field(input, "windowsFolders")? {
        return Ok(within(home, ".hermes"));
    }
    let local_data =
        configured(input, "localAppData")?.unwrap_or_else(|| within(home, "AppData/Local"));
    Ok(within(&local_data, "hermes"))
}

fn cursor_home(input: &Map<String, Value>, home: &Place) -> Result<Place, String> {
    if let Some(chosen) = configured(input, "configured")? {
        return Ok(chosen);
    }
    Ok(match configured(input, "configHome")? {
        Some(folder) => within(&folder, "cursor"),
        None => within(home, ".cursor"),
    })
}

pub fn provider_home(input: &Map<String, Value>) -> Result<Value, String> {
    let home = vec![text_field(input, "home")?.to_string()];
    let place = match text_field(input, "provider")? {
        "antigravity" => {
            configured(input, "configured")?.unwrap_or_else(|| within(&home, ".gemini"))
        }
        "cursor" => cursor_home(input, &home)?,
        "hermes" => hermes_home(input, &home)?,
        _ => return Err("invalidField:provider".to_string()),
    };
    Ok(json!(place))
}
