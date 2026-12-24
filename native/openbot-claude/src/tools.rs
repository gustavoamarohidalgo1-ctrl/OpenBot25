use crate::activity::TOOL_STALL_MINUTES;
use crate::engine::{Control, HostCallEnd, State, state};
use crate::logic::{self, helper, helper_document, pure};
use crate::wire::{self, Callback, Failure, flag, localized, now_ms, record, text};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::oneshot;

const LATEST_PROTOCOL: &str = "2025-11-25";
const PROTOCOLS: [&str; 5] = [
    LATEST_PROTOCOL,
    "2025-06-18",
    "2025-03-26",
    "2024-11-05",
    "2024-10-07",
];
const TOOL_CALL: &str = "mcp__openbot__tool_call";
const PERSON_TOOLS: [&str; 2] = [
    "mcp__openbot_browser__request_takeover",
    "mcp__openbot_browser__submit_secret",
];

static NEXT_HOST_CALL: AtomicU64 = AtomicU64::new(1);

fn qualified_part(name: &str) -> Option<String> {
    let allowed = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '-'))
    };
    name.match_indices("__")
        .map(|(index, separator)| (&name[..index], &name[index + separator.len()..]))
        .find(|(namespace, tool)| allowed(namespace) && allowed(tool))
        .map(|(namespace, tool)| format!("{namespace}.{tool}"))
}

fn qualified_name(asked: &str) -> String {
    let name = asked.trim_matches(|letter: char| {
        letter == '\u{feff}' || (letter.is_whitespace() && letter != '\u{85}')
    });
    name.strip_prefix("mcp__")
        .and_then(qualified_part)
        .or_else(|| qualified_part(name))
        .unwrap_or_else(|| name.to_string())
}

pub fn bridged_name(name: &str, input: &Value, settings: &Value) -> String {
    if name != TOOL_CALL {
        return name.to_string();
    }
    let asked = input.get("name").or_else(|| input.get("tool"));
    let qualified = asked.and_then(Value::as_str).map(qualified_name);
    settings["toolCatalog"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|entry| qualified.is_some() && text(entry, "name") == qualified.as_deref())
        .and_then(|entry| {
            Some(format!(
                "mcp__{}__{}",
                text(entry, "namespace")?,
                text(entry, "tool")?
            ))
        })
        .unwrap_or_else(|| name.to_string())
}

struct OpenRequest {
    key: u64,
    turn_id: Option<String>,
    person: bool,
}

impl OpenRequest {
    fn begin(key: u64, person: bool) -> Self {
        let turn_id = state().turn_mut(key).map(|turn| {
            turn.host_requests += 1;
            turn.person_requests += i64::from(person);
            turn.id.clone()
        });
        Self {
            key,
            turn_id,
            person,
        }
    }

    fn turn_id(&self) -> String {
        self.turn_id.clone().unwrap_or_else(wire::random_uuid)
    }
}

impl Drop for OpenRequest {
    fn drop(&mut self) {
        let mut state = state();
        if let Some(turn) = state
            .turn_mut(self.key)
            .filter(|turn| Some(&turn.id) == self.turn_id.as_ref())
        {
            turn.host_requests -= 1;
            turn.person_requests -= i64::from(self.person);
            turn.last_activity = now_ms();
        }
    }
}

struct Permission<'a> {
    key: u64,
    thread_id: &'a str,
    control_id: &'a str,
    item_id: String,
}

impl Permission<'_> {
    async fn ask_person(
        &self,
        method: &str,
        fields: Value,
        plan: Option<&Value>,
        cancels: bool,
    ) -> Result<Value, Failure> {
        let open = OpenRequest::begin(self.key, true);
        let mut params = Map::new();
        params.insert("threadId".to_string(), json!(self.thread_id));
        params.insert("turnId".to_string(), json!(open.turn_id()));
        params.extend(record(Some(&fields)));
        let mut request = Map::new();
        request.insert("kind".to_string(), json!("request"));
        request.insert("method".to_string(), json!(method));
        request.insert("params".to_string(), Value::Object(params));
        if let Some(plan) = plan {
            request.insert("plan".to_string(), plan.clone());
        }
        let callback = Callback::open(self.thread_id, Value::Object(request));
        match state()
            .runtimes
            .get_mut(&self.key)
            .map(|runtime| runtime.controls.get_mut(self.control_id))
        {
            None | Some(Some(Control::Cancelled)) => wire::cancel(callback.id()),
            Some(Some(control)) if cancels => *control = Control::Asked(callback.id().to_string()),
            _ => {}
        }
        callback.answer().await
    }

    async fn user_input(&self, input: &Value) -> Result<Value, Failure> {
        let questions =
            helper("userInputQuestions", json!({ "input": input }))?["questions"].clone();
        let answer = self
            .ask_person(
                "item/tool/requestUserInput",
                json!({ "itemId": self.item_id, "questions": questions }),
                None,
                false,
            )
            .await?;
        helper(
            "userInputResult",
            json!({ "input": input, "questions": questions, "result": answer }),
        )
    }

    async fn plan_approval(&self, input: &Value) -> Result<Value, Failure> {
        let answer = self
            .ask_person(
                "item/tool/requestUserInput",
                json!({ "itemId": self.item_id }),
                Some(input.get("plan").unwrap_or(&Value::Null)),
                true,
            )
            .await
            .unwrap_or_default();
        let mut request = state()
            .setting("planApproval")
            .as_object()
            .cloned()
            .unwrap_or_default();
        request.insert("result".to_string(), answer);
        request.insert("questionId".to_string(), json!("question-0"));
        let decision = helper("planApprovalDecision", Value::Object(request))?;
        match text(&decision, "action") {
            Some("allow") => return Ok(allow(input)),
            Some("changes") => {}
            _ => {
                let cli = state()
                    .runtimes
                    .get(&self.key)
                    .map(|runtime| runtime.cli.clone());
                if let Some(cli) = cli
                    && let Err(failure) = cli
                        .control(json!({ "subtype": "set_permission_mode", "mode": "default" }))
                        .await
                {
                    wire::warn(
                        "Claude stays in plan mode after the plan approval.",
                        json!({ "error": failure.message_text() }),
                    );
                }
            }
        }
        Ok(deny(text(&decision, "message").unwrap_or_default()))
    }

    async fn workspace_refusal(
        &self,
        tool: &str,
        input: &Value,
        config: &Value,
    ) -> Result<Option<Value>, Failure> {
        let path = match write_check(self.thread_id, tool, input, config).await? {
            WriteCheck::Allowed => return Ok(None),
            WriteCheck::Excluded(message) => return Ok(Some(deny(&message))),
            WriteCheck::Outside(path) => path,
        };
        let answer = self
            .ask_person(
                "item/fileChange/requestApproval",
                json!({
                    "itemId": self.item_id,
                    "reason": localized(
                        "status.agent.claudeWriteOutside",
                        json!({ "path": path }),
                    ),
                }),
                None,
                false,
            )
            .await?;
        helper(
            "writeApprovalResult",
            json!({ "result": answer, "toolInput": input }),
        )
        .map(Some)
    }

    async fn decide(&self, tool: &str, input: &Value, config: &Value) -> Result<Value, Failure> {
        if flag(config, "profileGeneration") {
            return Ok(deny("Profile generation has no tools."));
        }
        if flag(config, "workspaceOnly")
            && let Some(answer) = self.workspace_refusal(tool, input, config).await?
        {
            return Ok(answer);
        }
        match tool {
            "ExitPlanMode" => self.plan_approval(input).await,
            "AskUserQuestion" => self.user_input(input).await,
            _ => Ok(allow(input)),
        }
    }
}

enum WriteCheck {
    Allowed,
    Excluded(String),
    Outside(String),
}

async fn write_check(
    thread_id: &str,
    tool: &str,
    input: &Value,
    config: &Value,
) -> Result<WriteCheck, Failure> {
    let check = wire::ask(
        thread_id,
        json!({ "kind": "writeCheck", "tool": tool, "input": input, "config": config }),
    )
    .await?;
    let path = |name: &str| text(&check, name).filter(|path| !path.is_empty());
    if let Some(path) = path("excluded") {
        return Ok(WriteCheck::Excluded(format!(
            "Workspace only: the user excluded the folder that holds {path}. Do not write there."
        )));
    }
    if let Some(path) = path("outside") {
        return Ok(WriteCheck::Outside(path.to_string()));
    }
    if check.is_object() {
        Ok(WriteCheck::Allowed)
    } else {
        Err(logic::unavailable())
    }
}

async fn workspace_hook(thread_id: &str, input: &Value, config: &Value) -> Result<Value, Failure> {
    if text(input, "hook_event_name") != Some("PreToolUse") {
        return Ok(json!({}));
    }
    let tool = text(input, "tool_name").unwrap_or_default();
    let tool_input = input.get("tool_input").unwrap_or(&Value::Null);
    let (decision, reason) = match write_check(thread_id, tool, tool_input, config).await? {
        WriteCheck::Allowed => return Ok(json!({})),
        WriteCheck::Excluded(message) => ("deny", message),
        WriteCheck::Outside(path) => (
            "ask",
            format!(
                "Workspace only: {path} is outside the agent's workspace, the shared folder, \
                 the folders the user gave it and the temporary folders."
            ),
        ),
    };
    Ok(json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": decision,
            "permissionDecisionReason": reason,
        },
    }))
}

fn allow(input: &Value) -> Value {
    json!({ "behavior": "allow", "updatedInput": input })
}

fn deny(message: &str) -> Value {
    json!({ "behavior": "deny", "message": message })
}

async fn elicitation(permission: &Permission<'_>, request: &Value) -> Result<Value, Failure> {
    let field = |snake: &str, camel: &str| {
        request
            .get(snake)
            .or_else(|| request.get(camel))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let mode = match field("mode", "mode") {
        Value::Null => json!("form"),
        mode => mode,
    };
    let answer = permission
        .ask_person(
            "mcpServer/elicitation/request",
            json!({
                "serverName": field("mcp_server_name", "serverName"),
                "mode": mode,
                "message": field("message", "message"),
                "requestedSchema": field("requested_schema", "requestedSchema"),
                "url": field("url", "url"),
                "elicitationId": field("elicitation_id", "elicitationId"),
            }),
            None,
            true,
        )
        .await
        .unwrap_or_else(|_| json!({ "action": "cancel" }));
    helper("elicitationResult", json!({ "result": answer }))
}

fn tool_failure(message: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": message }], "isError": true })
}

async fn host_answer(
    callback: Callback,
    mut stopped: oneshot::Receiver<HostCallEnd>,
) -> Result<Option<Value>, Failure> {
    let callback_id = callback.id().to_string();
    let answer = callback.answer();
    tokio::pin!(answer);
    tokio::select! {
        answer = &mut answer => answer.map(Some),
        Ok(end) = &mut stopped => {
            wire::cancel(&callback_id);
            match end {
                HostCallEnd::Stalled => Ok(None),
                HostCallEnd::Stopped => {
                    Err(Failure::plain("The provider cancelled the request."))
                }
            }
        }
    }
}

fn takes_open_input(tool: &Value) -> bool {
    text(tool, "name") == Some("tool_call")
}

fn known_arguments(tool: &Value, arguments: Option<&Value>) -> Value {
    let mut known = record(arguments);
    if !takes_open_input(tool) {
        let properties = &tool["inputSchema"]["properties"];
        known.retain(|name, _| properties.get(name).is_some());
    }
    Value::Object(known)
}

async fn call_tool(
    key: u64,
    thread_id: &str,
    server: &str,
    definition: &Value,
    params: &Value,
) -> Value {
    let tool = text(definition, "name").unwrap_or_default();
    let arguments = known_arguments(definition, params.get("arguments"));
    let bridged = bridged_name(
        &format!("mcp__{server}__{tool}"),
        &arguments,
        &state().settings,
    );
    let open = OpenRequest::begin(key, PERSON_TOOLS.contains(&bridged.as_str()));
    let callback = Callback::open(
        thread_id,
        json!({
            "kind": "tool",
            "server": server,
            "tool": tool,
            "arguments": arguments,
            "turnId": open.turn_id(),
        }),
    );
    let call = NEXT_HOST_CALL.fetch_add(1, Ordering::Relaxed);
    let (stop, stopped) = oneshot::channel();
    if let Some(turn) = state().turn_mut(key) {
        turn.host_calls.insert(call, stop);
    }
    let answer = host_answer(callback, stopped).await;
    if let Some(turn) = state().turn_mut(key) {
        turn.host_calls.remove(&call);
    }
    drop(open);
    let answer = match answer {
        Ok(Some(answer)) => answer,
        Ok(None) => {
            return tool_failure(&format!(
                "OpenBot stopped this tool call because it sent no answer for {TOOL_STALL_MINUTES} minutes. \
                 Its action can be incomplete. Check the result before you call the tool again."
            ));
        }
        Err(failure) => return tool_failure(&failure.message_text()),
    };
    if !answer.is_object() {
        return json!({ "content": [{ "type": "text", "text": shown(&answer) }] });
    }
    let mut content = Vec::new();
    for item in answer["contentItems"].as_array().into_iter().flatten() {
        match helper_document("dynamicContent", json!({ "value": item })) {
            Ok(Value::Array(parts)) => content.extend(parts),
            Ok(_) => {}
            Err(failure) => return tool_failure(&failure.message_text()),
        }
    }
    let refused = pure(
        "terminalRefusal",
        json!({ "namespace": server, "name": tool, "content": content }),
    )
    .is_ok_and(|refused| refused == Value::Bool(true));
    json!({
        "content": content,
        "isError": answer.get("success") == Some(&Value::Bool(false)) || refused,
    })
}

fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

impl State {
    fn server_tools(&self, key: u64, server: &str) -> Option<Vec<Value>> {
        let channel_tools = self
            .runtimes
            .get(&key)
            .is_some_and(|runtime| flag(&runtime.config, "channelTools"));
        let tools = self.settings.get("tools")?.get(server)?.as_array()?;
        Some(
            tools
                .iter()
                .filter(|tool| channel_tools || !flag(tool, "channel"))
                .cloned()
                .collect(),
        )
    }
}

fn listed_tool(tool: &Value) -> Value {
    let mut schema = record(tool.get("inputSchema"));
    schema.shift_remove("additionalProperties");
    if takes_open_input(tool) {
        schema.insert("additionalProperties".to_string(), json!({}));
    }
    let mut listed = Map::new();
    listed.insert("name".to_string(), tool["name"].clone());
    listed.insert("description".to_string(), tool["description"].clone());
    listed.insert("inputSchema".to_string(), Value::Object(schema));
    if flag(tool, "alwaysLoad") {
        listed.insert("_meta".to_string(), json!({ "anthropic/alwaysLoad": true }));
    }
    Value::Object(listed)
}

async fn mcp_answer(key: u64, thread_id: &str, server: &str, message: &Value) -> Value {
    let Some(id) = message.get("id").filter(|id| !id.is_null()) else {
        return json!({ "jsonrpc": "2.0", "result": {}, "id": 0 });
    };
    let params = message.get("params").unwrap_or(&Value::Null);
    let tools = state().server_tools(key, server).unwrap_or_default();
    let result = match text(message, "method").unwrap_or_default() {
        "initialize" => {
            let asked = text(params, "protocolVersion").unwrap_or_default();
            let version = PROTOCOLS
                .into_iter()
                .find(|known| *known == asked)
                .unwrap_or(LATEST_PROTOCOL);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": true } },
                "serverInfo": { "name": server, "version": "0.1.0" },
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools.iter().map(listed_tool).collect::<Vec<_>>() }),
        "tools/call" => {
            let name = text(params, "name").unwrap_or_default();
            match tools.iter().find(|tool| text(tool, "name") == Some(name)) {
                Some(tool) => call_tool(key, thread_id, server, tool, params).await,
                None => tool_failure(&format!("MCP error -32602: Tool {name} not found")),
            }
        }
        _ => {
            return json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": "Method not found" },
            });
        }
    };
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

async fn control_answer(
    key: u64,
    thread_id: &str,
    control_id: &str,
    request: &Value,
) -> Result<Value, Failure> {
    let config = state()
        .runtimes
        .get(&key)
        .map(|runtime| runtime.config.clone())
        .unwrap_or_default();
    let tool_use_id = text(request, "tool_use_id");
    let permission = Permission {
        key,
        thread_id,
        control_id,
        item_id: tool_use_id.map_or_else(wire::random_uuid, str::to_string),
    };
    let input = request.get("input").unwrap_or(&Value::Null);
    match text(request, "subtype").unwrap_or_default() {
        "can_use_tool" => {
            let tool = text(request, "tool_name").unwrap_or_default();
            let mut answer = permission.decide(tool, input, &config).await?;
            if let (Some(fields), Some(id)) = (answer.as_object_mut(), tool_use_id) {
                fields.insert("toolUseID".to_string(), json!(id));
            }
            Ok(answer)
        }
        "elicitation" => elicitation(&permission, request).await,
        "hook_callback" => workspace_hook(thread_id, input, &config).await,
        "mcp_message" => {
            let server = text(request, "server_name").unwrap_or_default();
            if state().server_tools(key, server).is_none() {
                return Err(Failure::plain(format!(
                    "SDK MCP server not found: {server}"
                )));
            }
            let message = request.get("message").unwrap_or(&Value::Null);
            let answer = mcp_answer(key, thread_id, server, message).await;
            Ok(json!({ "mcp_response": answer }))
        }
        other => Err(Failure::plain(format!(
            "Unsupported control request subtype: {other}"
        ))),
    }
}

pub async fn control_request(key: u64, thread_id: String, id: String, request: Value) {
    let answer = control_answer(key, &thread_id, &id, &request).await;
    let mut state = state();
    let Some(runtime) = state.runtimes.get_mut(&key) else {
        return;
    };
    runtime.controls.remove(&id);
    let response = match answer {
        Ok(response) => json!({ "subtype": "success", "request_id": id, "response": response }),
        Err(failure) => json!({
            "subtype": "error",
            "request_id": id,
            "error": failure.message_text(),
        }),
    };
    runtime
        .cli
        .write(&json!({ "type": "control_response", "response": response }));
}
