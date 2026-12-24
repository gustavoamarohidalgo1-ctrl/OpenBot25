use crate::account;
use crate::activity::Timing;
use crate::engine::{Host, state};
use crate::logic;
use crate::wire::{Failure, flag, strings};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub fn keep_host(params: &mut Value) {
    let host = params
        .as_object_mut()
        .and_then(|params| params.remove("host"))
        .filter(Value::is_object);
    if let Some(host) = host {
        account::seed(&host);
        state().host = Arc::new(Host { fields: host });
    }
}

pub fn configure(params: &Value) -> Result<Value, Failure> {
    let settings = params.get("settings").ok_or_else(logic::unavailable)?;
    let mut state = state();
    state.settings = settings.clone();
    state.timing = params
        .get("timing")
        .and_then(|timing| Timing::deserialize(timing).ok())
        .unwrap_or_default();
    let saved = params.get("saved").unwrap_or(&Value::Null);
    if saved.is_object() {
        state.on_api_key = flag(saved, "onApiKey");
        state.cli_api_key = flag(saved, "cliApiKey");
        state.account_read = flag(saved, "accountRead");
        state.restarts = saved["restarts"].as_u64().unwrap_or_default();
        state.missing = strings(saved.get("missing")).into_iter().collect();
        state.replace_models(saved);
        for (thread_id, ids) in saved["takenPrompts"].as_object().into_iter().flatten() {
            state
                .taken_prompts
                .insert(thread_id.clone(), strings(Some(ids)));
        }
        for (thread_id, drop) in saved["drops"].as_object().into_iter().flatten() {
            state.drops.insert(thread_id.clone(), drop.clone());
        }
    }
    state.running = true;
    Ok(json!({}))
}

pub async fn stop() -> Value {
    let (saved, closing) = {
        let mut state = state();
        state.running = false;
        state.stop_all();
        let saved = json!({
            "onApiKey": state.on_api_key,
            "cliApiKey": state.cli_api_key,
            "accountRead": state.account_read,
            "restarts": state.restarts,
            "missing": state.missing,
            "effortCapabilities": state.capabilities.iter().collect::<Vec<_>>(),
            "sdkValues": state.sdk_values.iter().collect::<Vec<_>>(),
            "takenPrompts": state.taken_prompts,
            "drops": state.drops,
        });
        (saved, state.closing.values().cloned().collect::<Vec<_>>())
    };
    for mut closing in closing {
        let _ = closing.wait_for(|ended| *ended).await;
    }
    saved
}
