use crate::js_text::{
    input_fields, js_truthy, list_field, optional_text, record_field, reply, text_field,
};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};

const DEFAULT_ACCOUNT: &str = "default";

type Fields = Map<String, Value>;

struct Choice<'a> {
    provider: &'a str,
    model: &'a str,
    account: Option<&'a str>,
}

impl<'a> Choice<'a> {
    fn read(fields: &'a Fields) -> Result<Self, String> {
        Ok(Self {
            provider: text_field(fields, "provider")?,
            model: text_field(fields, "model")?,
            account: optional_text(fields, "providerAccountId")?,
        })
    }

    fn account_or_default(&self) -> &'a str {
        self.account.unwrap_or(DEFAULT_ACCOUNT)
    }

    fn same_as(&self, other: &Self) -> bool {
        self.provider == other.provider
            && self.model == other.model
            && self.account_or_default() == other.account_or_default()
    }

    fn limit(&self) -> Value {
        json!({
            "provider": self.provider,
            "accountId": added_account(self.account),
            "model": self.model,
        })
    }
}

fn added_account(account: Option<&str>) -> Option<&str> {
    account.filter(|id| !id.is_empty() && *id != DEFAULT_ACCOUNT)
}

fn entry_fields<'a>(entry: &'a Value, list: &str) -> Result<&'a Fields, String> {
    entry
        .as_object()
        .ok_or_else(|| format!("invalidField:{list}"))
}

fn usage_limit(input: &Fields) -> Result<Value, String> {
    Ok(Choice::read(record_field(input, "choice")?)?.limit())
}

fn chosen_limit(input: &Fields) -> Result<Value, String> {
    let previous = planned_choice(record_field(input, "previous")?)?;
    let next = planned_choice(record_field(input, "next")?)?;
    Ok(if previous.same_as(&next) {
        Value::Null
    } else {
        next.limit()
    })
}

fn planned_choice(agent: &Fields) -> Result<Choice<'_>, String> {
    match agent.get("pendingRuntime") {
        None | Some(Value::Null) => Choice::read(agent),
        Some(_) => Choice::read(record_field(agent, "pendingRuntime")?),
    }
}

fn other_choices(input: &Fields) -> Result<Value, String> {
    let current = Choice::read(record_field(input, "current")?)?;
    let mut others = Vec::new();
    for (index, entry) in list_field(input, "choices")?.iter().enumerate() {
        let choice = Choice::read(entry_fields(entry, "choices")?)?;
        if !choice.same_as(&current) {
            others.push(json!({ "index": index, "limit": choice.limit() }));
        }
    }
    Ok(Value::Array(others))
}

fn choices_on_account(input: &Fields) -> Result<Value, String> {
    let provider = text_field(input, "provider")?;
    let account_id = text_field(input, "accountId")?;
    let mut indexes = Vec::new();
    for (index, entry) in list_field(input, "choices")?.iter().enumerate() {
        if entry.is_null() {
            continue;
        }
        let choice = Choice::read(entry_fields(entry, "choices")?)?;
        if choice.provider == provider && added_account(choice.account) == Some(account_id) {
            indexes.push(Value::from(index));
        }
    }
    Ok(Value::Array(indexes))
}

fn provider_agents(input: &Fields) -> Result<Value, String> {
    let provider = text_field(input, "provider")?;
    let except = optional_text(input, "exceptAgentId")?;
    let mut agent_ids = Vec::new();
    let mut first_model = None;
    let mut accounts: IndexMap<&str, usize> = IndexMap::new();
    for entry in list_field(input, "agents")? {
        let agent = entry_fields(entry, "agents")?;
        let id = text_field(agent, "id")?;
        let choice = Choice::read(agent)?;
        if Some(id) == except || choice.provider != provider {
            continue;
        }
        agent_ids.push(id);
        first_model.get_or_insert(choice.model);
        *accounts.entry(choice.account_or_default()).or_default() += 1;
    }
    Ok(json!({
        "agentIds": agent_ids,
        "firstModel": first_model,
        "accountCounts": accounts.into_iter().collect::<Vec<_>>(),
    }))
}

fn move_input(input: &Fields) -> Result<Value, String> {
    let kind = text_field(input, "move")?;
    let fields = record_field(input, "choice")?;
    let choice = Choice::read(fields)?;
    let agent_effort = text_field(input, "agentEffort")?;
    let wanted_effort = if kind == "retry" {
        agent_effort
    } else {
        optional_text(fields, "reasoningEffort")?
            .or(optional_text(input, "returnEffort")?)
            .unwrap_or(agent_effort)
    };
    let mut update = Map::new();
    let mut set = |key: &str, value: Value| update.insert(key.to_string(), value);
    set("agentId", Value::from(text_field(input, "agentId")?));
    set("provider", Value::from(choice.provider));
    set("model", Value::from(choice.model));
    if kind != "retry" {
        set("providerAccountId", Value::from(choice.account));
    }
    let effort = supported_effort(list_field(input, "models")?, &choice, wanted_effort)?;
    set("reasoningEffort", Value::from(effort));
    match kind {
        "return" if js_truthy(fields.get("fastMode")) => {
            set("fastMode", Value::Bool(true));
            if js_truthy(fields.get("ultrafast")) {
                set("ultrafast", Value::Bool(true));
            }
        }
        "backup" => {
            set("leaveUsageLimit", Value::Bool(true));
        }
        "retry" => {
            if let Some(account) = choice.account.filter(|id| !id.is_empty()) {
                set("providerAccountId", Value::from(account));
            }
        }
        "return" | "removed" => {}
        _ => return Err("invalidField:move".to_string()),
    }
    Ok(Value::Object(update))
}

fn supported_effort<'a>(
    models: &'a [Value],
    choice: &Choice,
    wanted: &'a str,
) -> Result<&'a str, String> {
    let is =
        |model: &Value, key: &str, text: &str| model.get(key).and_then(Value::as_str) == Some(text);
    let Some(model) = models
        .iter()
        .find(|model| is(model, "provider", choice.provider) && is(model, "id", choice.model))
    else {
        return Ok(wanted);
    };
    let supported = model
        .get("supportedReasoningEfforts")
        .and_then(Value::as_array)
        .is_some_and(|efforts| efforts.iter().any(|effort| effort.as_str() == Some(wanted)));
    if supported {
        return Ok(wanted);
    }
    text_field(entry_fields(model, "models")?, "defaultReasoningEffort")
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let value = match request.get("op").and_then(Value::as_str).unwrap_or("") {
        "serviceRules.usageLimit" => usage_limit(input)?,
        "serviceRules.chosenLimit" => chosen_limit(input)?,
        "serviceRules.otherChoices" => other_choices(input)?,
        "serviceRules.choicesOnAccount" => choices_on_account(input)?,
        "serviceRules.providerAgents" => provider_agents(input)?,
        "serviceRules.moveInput" => move_input(input)?,
        _ => return Err("unknownOperation".to_string()),
    };
    Ok(reply(value))
}
