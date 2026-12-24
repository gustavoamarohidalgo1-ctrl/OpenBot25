use crate::claude_history_flow;
use crate::client_pure_logic;
use crate::plan_updates;
use crate::subagent_updates;
use crate::turn_rules;
use crate::wire::{Failure, iso_now, text};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

pub const UNAVAILABLE: &str = "Native operation is unavailable.";
pub const LISTS: &str = include_str!("../../openbot-native/providers.json");

static CATALOG: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(LISTS).unwrap_or(Value::Null));

pub fn unavailable() -> Failure {
    Failure::plain(UNAVAILABLE)
}

pub fn catalog_list(name: &str) -> Value {
    CATALOG
        .get("lists")
        .and_then(|lists| lists.get(name))
        .cloned()
        .unwrap_or_else(|| json!([]))
}

pub fn initial_state(name: &str) -> Map<String, Value> {
    let Some(fields) = CATALOG
        .get("states")
        .and_then(|states| states.get(name))
        .and_then(Value::as_object)
    else {
        return Map::new();
    };
    fields
        .iter()
        .filter_map(|(field, marker)| {
            let kind = marker.as_object()?.keys().next()?;
            let value = match kind.as_str() {
                "none" => Value::Null,
                "zero" => json!(0),
                "empty" => json!(""),
                "enabled" => json!(true),
                "disabled" => json!(false),
                "list" => json!([]),
                _ => return None,
            };
            Some((field.clone(), value))
        })
        .collect()
}

fn answer(
    run: fn(Value) -> Result<Value, String>,
    prefix: &str,
    op: &str,
    mut request: Value,
) -> Result<Value, Failure> {
    if let Some(fields) = request.as_object_mut() {
        fields.insert("op".to_string(), Value::String(format!("{prefix}{op}")));
    }
    run(request)
        .map(|mut reply| {
            reply
                .get_mut("value")
                .map(Value::take)
                .unwrap_or(Value::Null)
        })
        .map_err(|_| unavailable())
}

pub fn helper(op: &str, request: Value) -> Result<Value, Failure> {
    answer(turn_rules::run, "", op, request)
}

pub fn helper_document(op: &str, request: Value) -> Result<Value, Failure> {
    match helper(op, request)? {
        Value::String(encoded) => serde_json::from_str(&encoded).map_err(|_| unavailable()),
        value => Ok(value),
    }
}

pub fn pure(op: &str, request: Value) -> Result<Value, Failure> {
    answer(client_pure_logic::run, "clientPureLogic.", op, request)
}

pub fn transcript_path(request: Value) -> Result<Option<String>, Failure> {
    Ok(answer(
        claude_history_flow::run,
        "claudeHistoryFlow.",
        "ft",
        request,
    )?
    .get("p")
    .and_then(Value::as_str)
    .map(str::to_string))
}

pub fn derived_turn_id(seed: &str) -> String {
    claude_history_flow::derived_turn_id(seed)
}

fn diagnostic(message: &str, name: &str) -> bool {
    openbot_provider_diagnostics::run(json!({ "op": "classify2", "message": message }))
        .ok()
        .and_then(|flags| flags.get(name).and_then(Value::as_bool))
        .unwrap_or(false)
}

pub fn is_plan_limit(message: &str) -> bool {
    diagnostic(message, "planLimit")
}

pub fn is_balance(message: &str) -> bool {
    diagnostic(message, "balance")
}

pub fn is_spent_balance(message: &str) -> bool {
    diagnostic(message, "spentBalance")
}

pub fn reports_missing_session(message: &str) -> bool {
    static PATTERN: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"(?-u:\b)No conversation found with session ID(?-u:\b)").ok());
    PATTERN
        .as_ref()
        .is_some_and(|pattern| pattern.is_match(message))
}

pub struct PlanState {
    instance: Value,
}

impl PlanState {
    pub fn new() -> Result<Self, Failure> {
        let created =
            plan_updates::run(json!({ "op": "planUpdates.create" })).map_err(|_| unavailable())?;
        Ok(Self {
            instance: created["value"]["instance"].clone(),
        })
    }

    fn call(&self, method: &str, input: Value) -> Value {
        plan_updates::run(json!({
            "op": "planUpdates.call",
            "instance": self.instance,
            "method": method,
            "input": input,
        }))
        .ok()
        .and_then(|mut reply| reply.get_mut("value").map(Value::take))
        .unwrap_or(Value::Null)
    }

    pub fn start_turn(&self) {
        self.call("startTurn", json!({}));
    }

    pub fn fold_call(&self, id: &str, name: &str, input: &Value) -> Value {
        self.call(
            "foldCall",
            json!({ "call": { "id": id, "name": name, "input": input } }),
        )
    }

    pub fn fold_result(&self, tool_use_id: &str, result: &Value, text: &str) {
        self.call(
            "foldResult",
            json!({ "toolUseId": tool_use_id, "result": result, "text": text }),
        );
    }
}

impl Drop for PlanState {
    fn drop(&mut self) {
        let _ = plan_updates::run(json!({
            "op": "planUpdates.drop",
            "instance": self.instance,
        }));
    }
}

pub struct Subagents {
    state: Value,
    step_limit: Value,
}

impl Subagents {
    pub fn new(step_limit: Value) -> Self {
        Self {
            state: json!({ "turns": [], "turnOf": [], "aliases": [], "streams": [] }),
            step_limit,
        }
    }

    fn fold(&mut self, op: &str, mut request: Value) -> Option<Value> {
        let fields = request.as_object_mut()?;
        fields.insert("op".to_string(), Value::String(op.to_string()));
        fields.insert("now".to_string(), Value::String(iso_now()));
        fields.insert("stepLimit".to_string(), self.step_limit.clone());
        let state_field = if op == "foldClaudeTask" {
            "serialized"
        } else {
            "state"
        };
        fields.insert(state_field.to_string(), self.state.clone());
        let reply = subagent_updates::run(request).ok()?;
        let state = text(&reply, "state")?;
        self.state = serde_json::from_str(state).ok()?;
        let change = text(&reply, "change").or_else(|| text(&reply, "changes"))?;
        serde_json::from_str(change).ok()
    }

    pub fn call(&mut self, turn_id: &str, id: &str, name: &str, input: &Value) -> Option<Value> {
        self.fold(
            "foldClaudeCall",
            json!({ "turnId": turn_id, "callId": id, "callName": name, "input": input }),
        )
    }

    pub fn message(&mut self, parent_id: &str, uuid: &str, message: &Value) -> Option<Value> {
        self.fold(
            "foldClaudeMessage",
            json!({ "parentToolUseId": parent_id, "messageId": uuid, "message": message }),
        )
    }

    pub fn result(
        &mut self,
        tool_use_id: &str,
        result: &Value,
        is_error: bool,
        output: &str,
    ) -> Option<Value> {
        self.fold(
            "foldClaudeResult",
            json!({
                "toolUseId": tool_use_id,
                "result": result,
                "isError": is_error,
                "text": output,
            }),
        )
    }

    pub fn task(&mut self, message: &Value) -> Option<Value> {
        self.fold("foldClaudeTask", json!({ "message": message }))
    }

    pub fn end_turn(&mut self, turn_id: &str) -> Option<Value> {
        self.fold("endSubagentTurn", json!({ "turnId": turn_id }))
    }

    pub fn stop(&mut self) -> Vec<Value> {
        match self.fold("stopSubagents", json!({ "turnIds": Value::Null })) {
            Some(Value::Array(changes)) => changes,
            _ => Vec::new(),
        }
    }

    pub fn has(&self, id: Option<&str>) -> bool {
        subagent_updates::run(json!({ "op": "subagentFor", "state": self.state, "id": id }))
            .ok()
            .and_then(|reply| reply.get("value").cloned())
            .is_some_and(|value| value.as_str().is_some_and(|encoded| encoded != "null"))
    }

    pub fn alias(&self, task_id: &str) -> Option<String> {
        self.state["aliases"]
            .as_array()?
            .iter()
            .find(|pair| pair[0] == task_id)
            .and_then(|pair| pair[1].as_str())
            .map(str::to_string)
    }
}
