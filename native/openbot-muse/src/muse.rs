use crate::connection::{Connection, Launch};
use crate::failure::{Failure, Outcome};
use crate::history::Reads;
use crate::input::Prompt;
use crate::output::Output;
use crate::schema::{Page, integer, models, ready_items, session_history, text};
use crate::session::{Read, Session, Thread};
use crate::{ids, lock};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time;

pub const SHUTDOWN_WAIT: Duration = Duration::from_secs(10);
const DEFAULT_TIMEOUT_MS: u64 = 30_000;

#[derive(Default)]
struct Link {
    connection: Option<Arc<Connection>>,
    accepts_servers: bool,
    unsupported_request: Option<String>,
    stopping: bool,
}

pub struct Muse {
    pub output: Output,
    pub reads: Mutex<Reads>,
    link: Mutex<Link>,
    session: Mutex<Session>,
}

impl Muse {
    pub fn new(output: Output) -> Self {
        Muse {
            session: Mutex::new(Session::new(output.clone())),
            link: Mutex::default(),
            reads: Mutex::default(),
            output,
        }
    }

    pub fn connection(&self) -> Result<Arc<Connection>, Failure> {
        lock(&self.link)
            .connection
            .clone()
            .ok_or_else(|| Failure::known("museNotStarted"))
    }

    pub fn unsupported_request_text(&self) -> Option<String> {
        lock(&self.link).unsupported_request.clone()
    }

    pub fn diagnostic(&self, chunk: &str) {
        if !chunk.is_empty() {
            self.output.event("diagnostic", json!({ "chunk": chunk }));
        }
    }

    pub fn connection_failed(&self) {
        lock(&self.session).fail();
    }

    pub async fn stop(self: &Arc<Self>, timeout: Duration) {
        lock(&self.session).stop();
        let connection = {
            let mut link = lock(&self.link);
            link.stopping = true;
            link.connection.take()
        };
        if let Some(connection) = connection {
            connection.close(self, timeout).await;
        }
    }

    pub async fn ensure_host(self: &Arc<Self>, params: &Value) -> Outcome {
        let timeout = params.get("timeoutMs").and_then(Value::as_u64);
        let timeout = Duration::from_millis(timeout.unwrap_or(DEFAULT_TIMEOUT_MS));
        let connection = Connection::open(launch(params)?, timeout, self)?;
        lock(&self.link).connection = Some(connection.clone());
        let answer = time::timeout(timeout, connection.initialize())
            .await
            .unwrap_or_else(|_| Err(Failure::known("museStartTimeout")));
        let accepted = answer.and_then(|host| self.accept_host(&host, params, connection.pid));
        if accepted.is_err() {
            connection.close(self, SHUTDOWN_WAIT).await;
        }
        accepted
    }

    fn accept_host(&self, host: &Value, params: &Value, process_id: Option<u32>) -> Outcome {
        let mut link = lock(&self.link);
        let version = host.get("schema").and_then(|schema| schema.get("version"));
        if link.stopping {
            return Err(Failure::known("museStartStopped"));
        }
        if version.and_then(integer) != Some(1) {
            return Err(Failure::known("museProtocolVersion"));
        }
        if text(host, "sessionDurability") == Some("ephemeral") {
            return Err(Failure::known("museHistoryRequired"));
        }
        let granted = host.get("grantedCapabilities").and_then(Value::as_array);
        link.accepts_servers = granted.is_some_and(|granted| {
            granted
                .iter()
                .any(|capability| capability.as_str() == Some("sessionMcp"))
        });
        link.unsupported_request = Some(
            text(params, "unsupportedRequest")
                .unwrap_or_default()
                .to_owned(),
        );
        lock(&self.session).run();
        Ok(json!({ "sessionId": ids::mint(), "processId": process_id }))
    }

    pub async fn thread_start(&self, request: &Value) -> Outcome {
        let params = request.get("params").unwrap_or(&Value::Null);
        let id = text(request, "sessionId").unwrap_or_default();
        let servers = request.get("mcpServers").cloned().unwrap_or(json!({}));
        let has_servers = servers
            .as_object()
            .is_some_and(|servers| !servers.is_empty());
        if has_servers && !lock(&self.link).accepts_servers {
            return Err(Failure::known("museMcpRequired"));
        }
        lock(&self.session).thread = Some(Thread::new(
            id.to_owned(),
            requested_roots(params),
            text(params, "developerInstructions")
                .unwrap_or_default()
                .to_owned(),
        ));
        let resume = request.get("resume") == Some(&Value::Bool(true));
        let opened = self.open_session(id, resume, params, servers).await;
        if opened.is_err() {
            lock(&self.session).thread = None;
        }
        opened
    }

    async fn open_session(
        &self,
        id: &str,
        resume: bool,
        params: &Value,
        servers: Value,
    ) -> Outcome {
        let mut command = json!({ "sessionId": id, "config": { "mcpServers": servers } });
        if resume {
            command["excludeItems"] = Value::Bool(true);
        } else {
            command["workspaceRoot"] = Value::from(text(params, "cwd"));
            command["providerId"] = Value::from("meta");
            command["approvalMode"] = Value::from("promptUnmatched");
            if let Some(model) = requested_model(params) {
                command["modelId"] = Value::from(model);
            }
        }
        let method = if resume {
            "session/resume"
        } else {
            "session/start"
        };
        let opened = self.connection()?.command(method, command).await?;
        session_history(&opened, id, "museSessionMismatch")?;
        Ok(json!({}))
    }

    pub fn thread_update(&self, params: &Value) {
        let mut session = lock(&self.session);
        if let (Some(thread), Some(instructions)) = (
            session.thread.as_mut(),
            text(params, "developerInstructions"),
        ) {
            thread.instructions = instructions.to_owned();
        }
    }

    pub async fn turn_prepare(&self, request: &Value) -> Outcome {
        let compact = request.get("compact") == Some(&Value::Bool(true));
        let params = request.get("params").unwrap_or(&Value::Null);
        let (id, roots) = {
            let session = lock(&self.session);
            let thread = session.idle_thread()?;
            (thread.id.clone(), thread.roots.clone())
        };
        if let Some(model) = requested_model(params) {
            let model = json!({ "modelId": model, "providerId": "meta" });
            self.connection()?
                .command(
                    "session/setModel",
                    json!({ "sessionId": id, "model": model }),
                )
                .await?;
        }
        if compact {
            return lock(&self.session).prepare(true, None, json!({ "sessionId": id }));
        }
        let prompt = Prompt::read(params).await?;
        let mut command = json!({
            "sessionId": id,
            "workspaceRoots": workspace_roots(&roots).await,
            "ifBusy": "queue",
        });
        if let Some(effort) = text(params, "effort").filter(|effort| !effort.is_empty()) {
            command["reasoningEffort"] = Value::from(effort);
        }
        lock(&self.session).prepare(false, Some(prompt), command)
    }

    pub fn begin_turn(self: &Arc<Self>, request: &Value) -> impl Future<Output = Outcome> + use<> {
        let call = request.get("call").and_then(Value::as_u64).unwrap_or(0);
        let begun = lock(&self.session).begin_turn(call);
        let blocks = request.get("blocks").cloned().unwrap_or(Value::Null);
        let muse = self.clone();
        async move {
            let (id, prepared) = begun?;
            let mut params = prepared.params;
            if let Some(prompt) = prepared.prompt {
                params["input"] = Value::from(prompt.with_context(prepared.instructions, &blocks));
            }
            let answered = match muse.connection() {
                Ok(connection) => connection.turn_command(prepared.compact, params, &id).await,
                Err(failure) => Err(failure),
            };
            if answered.is_err() {
                lock(&muse.session).end_turn(&id, "failed");
            }
            answered.map(|_| json!({ "turn": { "id": id, "status": "inProgress" } }))
        }
    }

    pub fn turn_answered(&self, turn_id: &str, compact: bool, outcome: Outcome) -> Outcome {
        lock(&self.session).turn_answered(turn_id, compact, outcome)
    }

    pub fn turn_abandon(&self, request: &Value) {
        if let Some(call) = request.get("call").and_then(Value::as_u64) {
            lock(&self.session).abandon(call);
        }
    }

    pub async fn turn_steer(&self, params: &Value) -> Outcome {
        let (id, turn) = lock(&self.session).active_turn()?;
        let turn = turn.ok_or_else(|| Failure::known("museNoActiveTurn"))?;
        let input = Prompt::read(params).await?.parts;
        let command = json!({ "sessionId": id, "expectedTurnId": turn, "input": input });
        self.connection()?.command("turn/steer", command).await?;
        Ok(json!({ "turn": { "id": turn, "status": "inProgress" }, "turnId": turn }))
    }

    pub async fn turn_interrupt(&self) -> Outcome {
        let (id, turn) = lock(&self.session).active_turn()?;
        if let Some(turn) = turn {
            let command = json!({ "sessionId": id, "turnId": turn });
            self.connection()?
                .command("turn/interrupt", command)
                .await?;
        }
        Ok(json!({}))
    }

    pub async fn model_list(&self) -> Outcome {
        models(&self.connection()?.read("model/list", json!({})).await?)
    }

    pub async fn answer(&self, request: &Value) {
        let request_id = request
            .get("requestId")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let command = {
            let mut session = lock(&self.session);
            let Some((id, question)) = session.question(request_id) else {
                return;
            };
            match request
                .get("result")
                .and_then(|result| question.answer(id, result))
            {
                Some(command) => command,
                None => return session.fail(),
            }
        };
        let sent = match self.connection() {
            Ok(connection) => connection.command(command.method, command.params).await,
            Err(failure) => Err(failure),
        };
        let mut session = lock(&self.session);
        if sent.is_err() && session.question(request_id).is_some() {
            session.fail();
        }
    }

    pub fn receive_notification(self: &Arc<Self>, method: &str, params: Value) {
        let read = lock(&self.session).receive_live(method.to_owned(), params);
        if let Some(read) = read {
            tokio::spawn(self.clone().finish_reads(read));
        }
    }

    async fn finish_reads(self: Arc<Self>, mut read: Read) {
        loop {
            let finished = self.finish_read(read).await;
            let mut session = lock(&self.session);
            if finished.is_err() {
                session.fail();
            }
            match session.next_read() {
                Some(next) => read = next,
                None => return,
            }
        }
    }

    async fn finish_read(&self, read: Read) -> Result<(), Failure> {
        match read {
            Read::Gap { after, next } => self.replay(after, &next).await,
            Read::TurnEnd(terminal) => {
                let id = lock(&self.session).thread_id()?.to_owned();
                let items = self.current_items(&id).await?;
                lock(&self.session).finish_turn(&terminal, &items)
            }
        }
    }

    async fn current_items(&self, id: &str) -> Result<Vec<Value>, Failure> {
        let connection = self.connection()?;
        let answer = connection.read_session(id).await?;
        let history = session_history(&answer, id, "museHistoryOwner")?
            .ok_or_else(|| Failure::known("museHistoryMissing"))?;
        match ready_items(history) {
            Some(items) => Ok(items.clone()),
            None => Ok(connection.read_pages(id, false).await?.items),
        }
    }

    async fn replay(&self, mut after: String, next: &str) -> Result<(), Failure> {
        let id = lock(&self.session).thread_id()?.to_owned();
        let connection = self.connection()?;
        let mut visited = HashSet::new();
        while visited.insert(after.clone()) {
            let answer = connection.read_page(&id, Some(&after)).await?;
            let page = Page::decode(&answer)?;
            for event in &page.events {
                if text(event.params, "viewCursor") == Some(next) {
                    return Ok(());
                }
                if text(event.params, "sessionId") != Some(&id) {
                    return Err(Failure::known("museHistoryMismatch"));
                }
                let read = lock(&self.session).receive_replayed(event)?;
                if let Some(read) = read {
                    Box::pin(self.finish_read(read)).await?;
                }
                lock(&self.session).note_replayed(event.params);
            }
            after = page
                .next_cursor
                .ok_or_else(|| Failure::known("museRecoveryFailed"))?
                .to_owned();
        }
        Err(Failure::known("museHistoryStalled"))
    }
}

fn launch(params: &Value) -> Result<Launch, Failure> {
    let target = params.get("target").unwrap_or(&Value::Null);
    if target.get("windowsVerbatimArguments") == Some(&Value::Bool(true)) {
        return Err(Failure::known("museNativeWindows"));
    }
    let args = target.get("args").and_then(Value::as_array);
    Ok(Launch {
        command: text(target, "command").unwrap_or_default().to_owned(),
        args: strings(args),
        environment: environment(params),
    })
}

fn environment(params: &Value) -> std::collections::BTreeMap<String, String> {
    let sources = params.get("environment").and_then(Value::as_array);
    let mut environment: std::collections::BTreeMap<String, String> = sources
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .flat_map(Map::iter)
        .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned())))
        .filter(|(name, _)| name.to_uppercase() != "META_API_KEY")
        .collect();
    environment.insert("MUSE_NO_AUTO_UPDATE".to_string(), "1".to_string());
    if let Some(key) = text(params, "apiKey").filter(|key| !key.is_empty()) {
        environment.insert("META_API_KEY".to_string(), key.to_owned());
    }
    environment
}

fn strings(values: Option<&Vec<Value>>) -> Vec<String> {
    values
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn requested_model(params: &Value) -> Option<&str> {
    text(params, "model").filter(|model| !model.is_empty() && *model != "default")
}

fn requested_roots(params: &Value) -> Vec<String> {
    let extra = params
        .get("runtimeWorkspaceRoots")
        .and_then(Value::as_array);
    text(params, "cwd")
        .map(str::to_owned)
        .into_iter()
        .chain(strings(extra))
        .collect()
}

async fn workspace_roots(paths: &[String]) -> Vec<String> {
    let mut roots = Vec::new();
    for path in paths {
        let real = tokio::fs::canonicalize(Path::new(path)).await.ok();
        let real = real.and_then(|real| real.to_str().map(str::to_owned));
        let root = namespaced(real.unwrap_or_else(|| path.clone()));
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    roots
}

#[cfg(windows)]
fn namespaced(path: String) -> String {
    let drive = path.as_bytes().get(1) == Some(&b':');
    match path.strip_prefix(r"\\") {
        Some(rest) if rest.starts_with(r"?\") => path,
        Some(rest) => format!(r"\\?\UNC\{rest}"),
        None if drive || path.starts_with('\\') => format!(r"\\?\{path}"),
        None => path,
    }
}

#[cfg(not(windows))]
fn namespaced(path: String) -> String {
    path
}
