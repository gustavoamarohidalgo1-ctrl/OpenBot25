use crate::agent::Agent;
use crate::base::*;
use crate::client::{Client, FIRST_UPDATE_MS, FireOnDrop, Opening, failure_text, turn_logic};
use crate::session::{Settings, Thread, Turn, TurnStart, Wake, fresh_leading};
use base64::Engine;
use serde_json::{Value, json};
use std::rc::Rc;
use tokio::task::spawn_local;

const AUDIO_LIMIT: usize = 19 * 1024 * 1024;
const PROMPT_MEDIA_LIMIT: f64 = 24.0 * 1024.0 * 1024.0;
const FIT_IMAGE_FROM: usize = 1024 * 1024;
const COMPACTING_STALL_MS: f64 = 3_600_000.0;
const RETRY_GRACE: f64 = 1.2;
const CANCEL_WAIT_MS: f64 = 10_000.0;
const STEER_REFUSAL_MS: f64 = 3000.0;
const RESEND_AFTER_PROMPTS: f64 = 10.0;
const NOTHING_OPEN: f64 = f64::INFINITY;
const TURN_ACTIVE: &str = "The ACP thread already has an active turn.";

enum Sent {
    Answer(Outcome<Value>),
    Silent,
}

fn read_failure(error: &std::io::Error, action: &str, path: &str) -> Fault {
    if error.kind() == std::io::ErrorKind::NotFound {
        return Fault::text(format!(
            "ENOENT: no such file or directory, {action} '{path}'"
        ))
        .with(json!({ "code": "ENOENT" }));
    }
    Fault::text(format!("{error}, {action} '{path}'"))
}

fn starts_with_command(blocks: &[Value]) -> bool {
    static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^/[^\s\u{feff}/]+(?:[\s\u{feff}]|$)").expect("valid pattern")
    });
    blocks.first().is_some_and(|block| {
        block["type"] == "text" && PATTERN.is_match(text_of(block, "text").unwrap_or(""))
    })
}

fn stop_reason(response: &Value) -> &str {
    text_of(response, "stopReason").unwrap_or("")
}

struct EndOpening<'a>(&'a Client, &'a str);

impl Drop for EndOpening<'_> {
    fn drop(&mut self) {
        if let Some(opening) = self.0.opening_turns.borrow_mut().remove(self.1) {
            opening.ended.fire();
        }
    }
}

fn shown_reason(response: &Value) -> Option<String> {
    let reason = response
        .get("stopReason")
        .filter(|reason| !reason.is_null())?;
    Some(
        reason
            .as_str()
            .map_or_else(|| js_number_text(reason), str::to_owned),
    )
    .filter(|text| !text.is_empty())
}

fn ended(response: &Value) -> bool {
    stop_reason(response) == "end_turn"
}

fn text_block(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

fn cancelled_reply() -> Outcome<Value> {
    Ok(json!({ "stopReason": "cancelled" }))
}

impl Client {
    pub async fn prompt_blocks(&self, params: &Value) -> Outcome<Vec<Value>> {
        let media_limit = self
            .limit("promptMediaBase64Bytes")
            .unwrap_or(PROMPT_MEDIA_LIMIT);
        let takes_audio =
            self.capability("agentCapabilities.promptCapabilities.audio") == Value::Bool(true);
        let takes_images = self.takes_images();
        let (mut audio, mut media, mut images_full) = (0usize, 0f64, false);
        let mut blocks = Vec::new();
        for entry in array_of(params, "input") {
            let path = text_of(&entry, "path");
            match (text_of(&entry, "type"), path) {
                (Some("text"), _) => {
                    if let Some(text) = text_of(&entry, "text") {
                        blocks.push(text_block(text));
                    }
                }
                (Some("mention"), Some(path)) => {
                    blocks.push(text_block(&format!("Attached local file: {path}")));
                    let mime = self.mime_of(path).await?;
                    if !takes_audio || !mime.starts_with("audio/") {
                        continue;
                    }
                    let size = tokio::fs::metadata(path)
                        .await
                        .map_err(|error| read_failure(&error, "stat", path))?
                        .len() as usize;
                    let encoded = size.div_ceil(3) * 4;
                    if audio + encoded > AUDIO_LIMIT || media + encoded as f64 > media_limit {
                        continue;
                    }
                    let bytes = tokio::fs::read(path)
                        .await
                        .map_err(|error| read_failure(&error, "open", path))?;
                    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                    audio += data.len();
                    media += data.len() as f64;
                    blocks.push(json!({ "type": "audio", "data": data, "mimeType": mime }));
                }
                (Some("localImage"), Some(path)) => {
                    let image = if images_full || !takes_images {
                        None
                    } else {
                        Some(self.prompt_image(path).await?)
                    };
                    match image.filter(|(data, _)| media + data.len() as f64 <= media_limit) {
                        Some((data, mime)) => {
                            media += data.len() as f64;
                            blocks.push(json!({ "type": "image", "data": data, "mimeType": mime, "uri": path }));
                        }
                        None => {
                            images_full = true;
                            blocks.push(text_block(&format!("Attached local file: {path}")));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(blocks)
    }
    async fn mime_of(&self, path: &str) -> Outcome<String> {
        let mime = self.link.call("mimeType", json!({ "path": path })).await?;
        Ok(mime.as_str().unwrap_or("").to_owned())
    }
    async fn prompt_image(&self, path: &str) -> Outcome<(String, String)> {
        let bytes = tokio::fs::read(path)
            .await
            .map_err(|error| read_failure(&error, "open", path))?;
        if bytes.len() > FIT_IMAGE_FROM && self.option("fitImage") {
            let fitted = self.link.call("fitImage", json!({ "path": path })).await?;
            let parts = fitted
                .as_str()
                .and_then(|url| url.strip_prefix("data:"))
                .and_then(|rest| rest.split_once(";base64,"));
            if let Some((mime, data)) = parts.filter(|(mime, data)| {
                !mime.is_empty() && !data.is_empty() && !mime.contains([';', ','])
            }) {
                return Ok((data.to_owned(), mime.to_owned()));
            }
        }
        Ok((
            base64::engine::general_purpose::STANDARD.encode(bytes),
            self.mime_of(path).await?,
        ))
    }
    pub async fn start_turn(self: &Rc<Self>, params: &Value) -> Outcome<Value> {
        let id = owned_text(params, "threadId")
            .filter(|id| !id.is_empty())
            .ok_or_else(|| Fault::text("threadId is required."))?;
        if self.is_opening(&id) {
            return Err(Fault::text(TURN_ACTIVE));
        }
        let turn = owned_text(params, "clientTurnId")
            .or_else(|| owned_text(params, "clientUserMessageId"))
            .unwrap_or_else(uuid);
        self.opening_turns.borrow_mut().insert(
            id.clone(),
            Opening {
                turn: turn.clone(),
                ended: Signal::default(),
            },
        );
        let opening = EndOpening(self, &id);
        self.publish();
        let answer = self.prepare_turn(&id, &turn, params).await;
        drop(opening);
        if let Some(thread) = self.thread(&id).filter(|thread| thread.turn().is_none()) {
            self.arm(&thread);
        }
        self.publish();
        answer
    }
    fn active_turn_fault(&self, turn: &Turn) -> Fault {
        if turn.data.flag("unprompted") || turn.wake {
            return Fault::new(
                "turnActive",
                format!("{} already has an active turn.", self.label()),
            );
        }
        Fault::text(TURN_ACTIVE)
    }
    async fn prepare_turn(
        self: &Rc<Self>,
        id: &str,
        turn_id: &str,
        params: &Value,
    ) -> Outcome<Value> {
        self.wake(id).await?;
        loop {
            let reading = self.replays.borrow().get(id).cloned();
            let Some(reading) = reading else { break };
            if within(self.open_limit(), reading.ended.wait())
                .await
                .is_none()
            {
                break;
            }
        }
        let mut thread = self.need_thread(id)?;
        self.await_background_replay(&thread).await?;
        if thread.needs_resume.get() && thread.turn().is_none() {
            self.reopen(&thread).await?;
            thread = self.need_thread(id)?;
        }
        if let Some(turn) = thread.turn() {
            return Err(self.active_turn_fault(&turn));
        }
        self.apply_turn_settings(&thread, params, true).await?;
        self.show_settings(&thread);
        let mut blocks = self.prompt_blocks(params).await?;
        if let Some(model) = thread
            .model()
            .filter(|model| !model.is_empty() && self.option("servesModel"))
            && self.ask_option("servesModel", json!([model]), None).await? != Value::Bool(true)
        {
            return Err(Fault::text(
                self.t("error.agent.endpointRemoved", json!({})),
            ));
        }
        let command = starts_with_command(&blocks);
        let instructions = thread.instructions.borrow().clone();
        let resend = {
            let prompts = thread.prompts.borrow();
            !command
                && !instructions.is_empty()
                && (prompts.instructions_sent.as_ref() != Some(&instructions)
                    || (prompts.context_used.is_none()
                        && prompts.since_instructions + 1.0 > RESEND_AFTER_PROMPTS))
        };
        let context = self
            .link
            .call(
                "turnContext",
                json!({ "threadId": id, "params": params, "resend": resend, "command": command }),
            )
            .await?;
        if let Some(turn) = thread.turn() {
            self.link.tell("resendContext", json!({ "threadId": id }));
            return Err(self.active_turn_fault(&turn));
        }
        let mut lead = Vec::new();
        if resend {
            lead.push(text_block(&format!("<openbot-developer-instructions>\n{instructions}\n</openbot-developer-instructions>")));
            let mut prompts = thread.prompts.borrow_mut();
            prompts.instructions_sent = Some(instructions);
            prompts.since_instructions = 1.0;
        } else {
            thread.prompts.borrow_mut().since_instructions += 1.0;
        }
        lead.extend(
            strings_of(&context, "texts")
                .iter()
                .map(|text| text_block(text)),
        );
        lead.append(&mut blocks);
        thread
            .wakes_after_commands
            .set(flag_of(params, "wakeAfterCommands"));
        let start = TurnStart {
            unprompted: false,
            answer_optional: flag_of(params, "answerOptional"),
            wake: false,
        };
        let turn = self.begin_turn(&thread, turn_id, &start);
        self.run_turn(&thread, &turn, lead, params.clone());
        Ok(json!({ "turn": { "id": turn.id, "status": "inProgress" } }))
    }
    pub fn run_turn(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        blocks: Vec<Value>,
        params: Value,
    ) {
        let (client, held, running) = (self.clone(), thread.clone(), turn.clone());
        let task = self.fork(async move {
            client
                .consume_prompt(&held, &running, blocks, &params)
                .await
        });
        *turn.task.borrow_mut() = Some(Rc::new(task));
        self.watch_turn(thread, turn);
    }
    pub fn watch_turn(self: &Rc<Self>, thread: &Rc<Thread>, turn: &Rc<Turn>) {
        let (client, held, running) = (self.clone(), thread.clone(), turn.clone());
        self.fork(async move { client.watch_stall(&held, &running).await });
    }
    pub fn begin_turn(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        id: &str,
        start: &TurnStart,
    ) -> Rc<Turn> {
        let started = (now_ms() / 1000.0).max(self.live.last_started.get() + 0.001);
        self.live.last_started.set(started);
        let turn = Turn::new(id, started, start);
        turn.completing.set(self.closing.get());
        thread.set_turn(Some(turn.clone()));
        thread.disarm();
        self.show_command_wait(thread, false);
        let mut params =
            json!({ "threadId": thread.id, "turn": { "id": turn.id, "status": "inProgress" } });
        if start.unprompted || start.wake {
            params["unprompted"] = json!(true);
        }
        self.publish();
        self.notify("turn/started", params);
        turn
    }
    async fn consume_prompt(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        blocks: Vec<Value>,
        params: &Value,
    ) {
        if let Err(fault) = self.follow_prompt(thread, turn, blocks, params).await {
            self.fail_prompt(thread, turn, fault).await;
        }
    }
    async fn fail_prompt(self: &Rc<Self>, thread: &Rc<Thread>, turn: &Rc<Turn>, fault: Fault) {
        if turn.stopped() {
            self.complete_turn(thread, turn, "interrupted", None).await;
            return;
        }
        if !turn.data.is_null("stallCancel") {
            return;
        }
        let transport = thread.transport();
        let lost = transport.is_none() && self.error_is("serverLost", &fault).await;
        let failure = match &transport {
            Some(agent) => agent.explain_end(fault, agent.ended(), false).await,
            None if lost => {
                self.main()
                    .explain_end(fault, self.main().ended(), true)
                    .await
            }
            None => self.main().explain_close(fault).await,
        };
        if lost && failure.is("processExit") {
            return;
        }
        if self.has("emptyAnswerError") && self.matches("emptyAnswerError", &failure_text(&failure))
        {
            if turn.data.flag("answerOptional") {
                self.complete_turn(thread, turn, "completed", None).await;
            } else if turn.data.flag("receivedOutput") {
                let error = turn
                    .data
                    .text("providerError")
                    .map(|text| Fault::new("text", text));
                self.complete_turn(
                    thread,
                    turn,
                    if error.is_some() {
                        "failed"
                    } else {
                        "completed"
                    },
                    error,
                )
                .await;
            } else {
                turn.data.set("failureCause", "empty_answer");
                self.fail_turn(thread, turn, self.t_label("error.provider.acpNoAnswer"))
                    .await;
            }
            return;
        }
        self.complete_turn(thread, turn, "failed", Some(failure.clone()))
            .await;
        if transport.is_some() {
            return;
        }
        if self.error_is("refusesUntilRestart", &failure).await {
            self.end_when_unused(
                &thread.id,
                self.t_label("error.provider.acpRefusedUntilRestart"),
                true,
            )
            .await;
        } else if self.error_is("lostServerUntilRestart", &failure).await {
            self.end_when_unused(
                &thread.id,
                self.t_label("error.provider.acpServerLostEnded"),
                false,
            )
            .await;
        }
    }
    async fn fail_turn(self: &Rc<Self>, thread: &Rc<Thread>, turn: &Rc<Turn>, message: String) {
        self.complete_turn(thread, turn, "failed", Some(Fault::new("text", message)))
            .await;
    }
    async fn first_answer(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        blocks: &[Value],
        params: &Value,
        sent_at: &mut f64,
    ) -> Outcome<Value> {
        let live = || thread.runs(turn) && !turn.stopped();
        *sent_at = now_ms();
        let mut sent = self.send_prompt(thread, turn, blocks, params).await;
        if let Err(fault) = &sent
            && live()
            && self.discard_lost_turns(&thread.id, fault).await
            && self.matches("lostTurns.unsent", &failure_text(fault))
            && live()
        {
            *sent_at = now_ms();
            sent = self.send_prompt(thread, turn, blocks, params).await;
        }
        if let Err(fault) = &sent
            && self.closes()
            && self.resumes()
            && live()
            && self.error_is("staleSession", fault).await
        {
            sent = self
                .send_after_stale_session(thread, turn, blocks, params, sent_at)
                .await;
        }
        sent
    }
    async fn follow_prompt(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        blocks: Vec<Value>,
        params: &Value,
    ) -> Outcome<()> {
        let mut sent_at = 0.0;
        let mut prompted_again = false;
        let mut response = self
            .first_answer(thread, turn, &blocks, params, &mut sent_at)
            .await?;
        if thread.transport().is_none() {
            self.live.answered_once.set(true);
        }
        while self
            .leave_out_failed_server(thread, turn, &response, params)
            .await?
        {
            sent_at = now_ms();
            response = self.send_prompt(thread, turn, &blocks, params).await?;
        }
        if !thread.open(turn) {
            return Ok(());
        }
        let stall = turn.data.text("stallCancel");
        if stall.is_some()
            && !turn.stopped()
            && (!ended(&response) || stall.as_deref() == Some("waiting"))
        {
            return Ok(());
        }
        let unstarted = |response: &Value| {
            stop_reason(response) == "cancelled"
                && !turn.stopped()
                && !turn.data.flag("answered")
                && turn.data.is_null("failureCause")
        };
        if unstarted(&response) {
            self.report_usage(thread, turn, &response).await?;
            turn.last_activity.set(now_ms());
            sent_at = now_ms();
            response = self.send_prompt(thread, turn, &blocks, params).await?;
            if !thread.open(turn) {
                return Ok(());
            }
            if unstarted(&response) && !turn.data.flag("answerOptional") {
                self.report_usage(thread, turn, &response).await?;
                turn.data.set("failureCause", "cancelled");
                let message = self.t(
                    "error.agent.promptCancelled",
                    json!({ "provider": self.served_by(thread).await }),
                );
                self.fail_turn(thread, turn, message).await;
                return Ok(());
            }
        }
        let mut stale_wake = false;
        loop {
            loop {
                let steer = turn.steer_replies.borrow_mut().pop_front();
                let Some(steer) = steer else { break };
                prompted_again = true;
                let run = self.hook("promptRun", json!([response])).await?;
                if run.is_null() {
                    self.report_usage(thread, turn, &response).await?;
                }
                let reply = steer.wait().await;
                let same_run = match &reply {
                    Ok(reply) if !run.is_null() => {
                        self.hook("promptRun", json!([reply])).await? == run
                    }
                    _ => false,
                };
                if !run.is_null() && !same_run {
                    self.report_usage(thread, turn, &response).await?;
                }
                if !thread.open(turn) {
                    return Ok(());
                }
                response = reply?;
            }
            let running = if ended(&response) && !stale_wake {
                self.running_commands(turn)
            } else {
                String::new()
            };
            if running.is_empty() || thread.wakes_after_commands.get() {
                break;
            }
            turn.data.set("ownReply", "none");
            turn.data.set("awaitingCommands", true);
            let wake = self.await_session_change(thread, turn).await;
            turn.data.set("awaitingCommands", false);
            if !thread.open(turn) {
                return Ok(());
            }
            match wake {
                "steered" => continue,
                "none" => break,
                "replied" => {
                    stale_wake = self.running_commands(turn) == running;
                    prompted_again = true;
                    continue;
                }
                _ => {}
            }
            self.report_usage(thread, turn, &response).await?;
            response = self
                .send_prompt(thread, turn, &[self.note("wake")], params)
                .await?;
            if !thread.open(turn) {
                return Ok(());
            }
            turn.last_activity.set(now_ms());
            stale_wake = self.running_commands(turn) == running;
            prompted_again = true;
        }
        self.finish_answer(thread, turn, &response, prompted_again, sent_at)
            .await
    }
    pub fn note(&self, name: &str) -> Value {
        text_block(
            self.config
                .get("notes")
                .and_then(|notes| text_of(notes, name))
                .unwrap_or(""),
        )
    }
    async fn finish_answer(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        response: &Value,
        prompted_again: bool,
        sent_at: f64,
    ) -> Outcome<()> {
        if self.has("leadingTaggedThoughts") {
            self.release_leading(thread, turn).await;
        }
        self.report_usage(thread, turn, response).await?;
        let normal = ended(response);
        if self.has("holdsTurnWhileAsking") && normal && !turn.stopped() && turn.waits_on_user() {
            let answered = Signal::default();
            *turn.user_answered.borrow_mut() = Some(answered.clone());
            answered.wait().await;
            if !thread.open(turn) {
                return Ok(());
            }
        }
        let empty = normal
            && !turn.data.flag("receivedOutput")
            && !turn.data.flag("answerOptional")
            && !turn.stopped();
        if empty && self.fail_empty_answer(thread, turn).await? {
            return Ok(());
        }
        if normal && !turn.stopped() && turn.data.is_null("providerError") && self.has("sdkHarness")
        {
            self.read_harness_failure(thread, turn).await?;
        }
        if !thread.tools_listed.get() {
            let listed = self.lists_tools(&thread.tools, sent_at, 0.0).await
                || thread.tools.called_since(self, sent_at).await;
            thread.tools_listed.set(listed);
        }
        let answered = !prompted_again
            && !turn.wake
            && turn.data.is_null("providerError")
            && !turn.stopped()
            && normal;
        if answered && (!thread.tools_listed.get() || self.drops_tools(thread).await) {
            turn.data.set("failureCause", "unknown");
            turn.data.set(
                "providerError",
                self.t_label("error.provider.acpToolsNotLoaded"),
            );
            thread.needs_resume.set(true);
            let facts = json!({
                "version": self.agent_version(),
                "listed": thread.tools_listed.get(),
                "dropped": thread.tools_dropped.get(),
                "bridge": thread.tools.trace(self, thread.tools_sent_at.get()).await,
            });
            self.warn("An ACP agent ran a message without OpenBot's tools.", facts);
        }
        if turn.data.is_null("providerError")
            && !turn.stopped()
            && !turn.data.flag("answerOptional")
            && normal
        {
            let failure = self
                .hook("textToolCallFailure", json!([turn.data.string("text")]))
                .await?;
            if let Some(failure) = failure.as_str() {
                turn.data.set("failureCause", "empty_answer");
                turn.data.set("providerError", failure);
            }
        }
        let error = turn
            .data
            .text("providerError")
            .filter(|text| !text.is_empty());
        if turn.stopped() || stop_reason(response) == "cancelled" {
            self.complete_turn(thread, turn, "interrupted", None).await;
        } else if normal && error.is_none() {
            self.complete_turn(thread, turn, "completed", None).await;
        } else {
            let reason = error.or_else(|| shown_reason(response));
            self.complete_turn(
                thread,
                turn,
                "failed",
                reason.map(|reason| Fault::new("text", reason)),
            )
            .await;
        }
        if turn.data.flag("signInLost") {
            self.end_client(self.t_label("error.provider.acpSignInLost"))
                .await;
        }
        Ok(())
    }
    async fn fail_empty_answer(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
    ) -> Outcome<bool> {
        let facts = turn
            .data
            .pick(&["reasoned", "answered", "showedPlanOrCompaction"]);
        let failure = self
            .hook("emptyAnswerFailure", json!([facts, self.label()]))
            .await?;
        let Some(failure) = failure.as_str().map(str::to_owned) else {
            return Ok(false);
        };
        if self.option("savedSignInCheck.refusedAfterEmptyAnswer") {
            let refusal = self
                .ask_option(
                    "savedSignInCheck.refusedAfterEmptyAnswer",
                    json!([thread.model()]),
                    None,
                )
                .await?;
            if !thread.open(turn) {
                return Ok(true);
            }
            if turn.stopped() {
                return Ok(false);
            }
            if let Some(refusal) = refusal.as_str() {
                self.warn(
                    "An ACP agent's server refused its saved sign-in.",
                    json!({ "refusal": refusal }),
                );
                turn.data.set("failureCause", "authentication");
                let message = self.sign_in_fault().message;
                self.fail_turn(thread, turn, message.clone()).await;
                if refusal != "turn" {
                    self.live.signed_in.set(false);
                    self.end_client(message).await;
                }
                return Ok(true);
            }
        }
        if turn.stopped() {
            return Ok(false);
        }
        turn.data.set("failureCause", "empty_answer");
        self.fail_turn(thread, turn, failure).await;
        Ok(true)
    }
    async fn cause_of(&self, text: &str) -> String {
        let answer = self
            .link
            .call("classify", json!({ "text": text }))
            .await
            .unwrap_or(Value::Null);
        owned_text(&answer, "cause").unwrap_or_else(|| "unknown".to_owned())
    }
    async fn harness_cause(&self, text: &str, reached_model: bool) -> Outcome<String> {
        let cause = self.cause_of(text).await;
        if cause != "unknown" {
            return Ok(cause);
        }
        let fallback = self
            .hook("sdkHarness.fallbackCause", json!([text, reached_model]))
            .await?;
        Ok(fallback.as_str().map_or(cause, str::to_owned))
    }
    async fn read_harness_failure(&self, thread: &Rc<Thread>, turn: &Rc<Turn>) -> Outcome<()> {
        let data = &turn.data;
        let text = data.string("text");
        if data.is_null("sdkFailureAt") && !data.is_null("textToolCallAt") {
            let call = utf16_from(&text, data.number("textToolCallAt") as usize);
            if self.has("sdkHarness.textToolCall.whole")
                && self.matches("sdkHarness.textToolCall.whole", &call)
            {
                if !data.flag("answerOptional") {
                    data.set("failureCause", "empty_answer");
                    data.set("providerError", self.t_label("error.provider.acpNoAnswer"));
                }
                return Ok(());
            }
        }
        let notices = data.string("retryNotices");
        if !notices.is_empty() {
            if data.is_null("sdkFailureAt") {
                data.set("sdkFailureAt", utf16_len(&text));
            }
            data.set("text", format!("{text}{notices}"));
            data.set("retryNotices", "");
        }
        let text = data.string("text");
        let failure_at = if !data.is_null("sdkFailureAt") {
            data.number("sdkFailureAt") as usize
        } else if self.matches("sdkHarness.answerIsFailure", &text) {
            0
        } else {
            return Ok(());
        };
        let failure = js_trim(&utf16_from(&text, failure_at)).to_owned();
        let answer = if failure.is_empty() {
            js_trim(&text).to_owned()
        } else {
            failure.clone()
        };
        let argv = json!({ "$argv": true });
        let logged = self
            .hook("sdkHarness.loggedFailure", json!([answer, argv, thread.id]))
            .await?;
        let logged = logged
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        if let Some(logged) = &logged {
            self.say(logged.clone());
        }
        let was_logged = logged.is_some();
        let detail = logged.unwrap_or(answer);
        data.set(
            "text",
            if failure.is_empty() {
                String::new()
            } else {
                utf16_until(&text, failure_at)
            },
        );
        let shown = data.flag("receivedOutput") || data.flag("answerOptional");
        if shown
            && self.has("sdkHarness.emptyOutputFailure")
            && self.matches("sdkHarness.emptyOutputFailure", &detail)
        {
            return Ok(());
        }
        let link = self
            .hook("sdkHarness.accountLink", json!([detail, argv, thread.id]))
            .await?;
        let verifies = !link.is_null()
            || (self.has("sdkHarness.accountVerification")
                && self.matches("sdkHarness.accountVerification", &detail));
        data.set("accountLink", link);
        data.set("accountVerification", verifies);
        let reached = failure_at > 0 || data.flag("reasoned") || data.count("toolNames") > 0;
        let cause = if verifies {
            "authentication".to_owned()
        } else {
            self.harness_cause(&detail, reached).await?
        };
        data.set("failureCause", cause);
        let load_failure = self.server_load_failure(thread, &detail).await?;
        let limited = match &load_failure {
            Some(_) => None,
            None => self
                .ask_option("savedKeyLimitMessage", json!([detail]), None)
                .await?
                .as_str()
                .map(str::to_owned),
        };
        let message = match load_failure.clone().or(limited) {
            Some(message) => message,
            None => self
                .hook("sdkHarness.turnFailure", json!([detail]))
                .await?
                .as_str()
                .unwrap_or("")
                .to_owned(),
        };
        if !was_logged && load_failure.is_none() && !message.contains(&detail) {
            self.say(format!("{} turn failed: {detail}", self.label()));
        }
        data.set("providerError", message);
        data.set(
            "sessionLost",
            self.has("sdkHarness.sessionLost") && self.matches("sdkHarness.sessionLost", &detail),
        );
        Ok(())
    }
    async fn report_usage(&self, thread: &Thread, turn: &Turn, response: &Value) -> Outcome<()> {
        let usage = if self.has("promptUsage") {
            self.hook("promptUsage", json!([response])).await?
        } else {
            response.get("usage").cloned().unwrap_or(Value::Null)
        };
        if usage.is_null() {
            return Ok(());
        }
        let mut params =
            json!({ "threadId": thread.id, "turnId": turn.id, "promptId": uuid(), "usage": usage });
        let cost = turn.reported_cost.borrow().clone();
        if !cost.is_null() {
            params["cost"] = cost;
        }
        self.notify("openbot/usage", params);
        Ok(())
    }
    fn running_commands(&self, turn: &Turn) -> String {
        let failed = !turn.data.is_null("providerError")
            || !turn.data.is_null("sdkFailureAt")
            || (self.has("sdkHarness.answerIsFailure")
                && self.matches("sdkHarness.answerIsFailure", &turn.data.string("text")));
        if !self.has("wakesAfterPromptEnds")
            || !self.steers_by_prompt()
            || turn.stopped()
            || turn.quiet_no_update.get()
            || failed
        {
            return String::new();
        }
        let running: Vec<String> = turn
            .items()
            .iter()
            .filter(|item| item["toolKind"] == "execute" && item["status"] == "in_progress")
            .filter(|item| {
                item.get("arguments")
                    .and_then(|input| input.get("IsDaemon"))
                    != Some(&Value::Bool(true))
            })
            .map(|item| owned_text(item, "id").unwrap_or_default())
            .collect();
        running.join("\n")
    }
    pub async fn steer_session(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        message: Option<String>,
        blocks: Vec<Value>,
    ) -> Outcome<()> {
        turn.mark_steer(message.as_deref(), Some(false));
        let steered = turn.data.get("steeredReplyId");
        *turn.sent_steer.borrow_mut() = Some((message.clone(), self.open_reply(turn)));
        let agent = thread.transport().unwrap_or_else(|| self.main().clone());
        let steer = json!([{ "$agent": true }, { "sessionId": thread.id, "messageId": message, "blocks": blocks }]);
        let answer = self.ask_option("steer", steer, Some(&agent)).await;
        let waits = turn.sent_steer.borrow().is_some();
        if let Err(fault) = answer {
            turn.sent_steer.borrow_mut().take();
            turn.mark_steer(message.as_deref(), None);
            turn.data.set("steeredReplyId", steered);
            return Err(fault);
        }
        if waits && !thread.open(turn) {
            return Err(self.steer_changed());
        }
        self.take_steer(turn);
        Ok(())
    }
    pub fn take_steer(&self, turn: &Turn) {
        let Some((message, reply)) = turn.sent_steer.borrow_mut().take() else {
            return;
        };
        if reply.is_some() && reply == self.open_reply(turn) {
            turn.data.set("steeredReplyId", reply);
        }
        turn.mark_steer(message.as_deref(), Some(true));
    }
    fn open_reply(&self, turn: &Turn) -> Option<String> {
        let leading = turn.data.get("leading");
        let part = |name: &str| text_of(&leading, name).unwrap_or("").to_owned();
        let input = json!({
            "hidden": part("moved") + &part("held"),
            "hiddenId": leading["messageId"],
            "text": turn.data.get("text"),
            "textId": turn.data.get("textMessageId"),
        });
        crate::client::logic("openReplyMessageId", input)
            .as_str()
            .map(str::to_owned)
    }
    fn steer_changed(&self) -> Fault {
        Fault::text(self.t("error.backend.steerTurnChanged", json!({})))
    }
    pub async fn steer_by_prompt(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        blocks: Vec<Value>,
    ) -> Outcome<()> {
        if !thread.open(turn) || turn.stopped() || turn.waits_on_user() {
            return Err(self.steer_changed());
        }
        let open = turn.last_prompt.borrow().clone();
        let reply = Settled::new();
        turn.steer_replies.borrow_mut().push_back(reply.clone());
        let (client, held, running, inside) =
            (self.clone(), thread.clone(), turn.clone(), reply.clone());
        self.fork(async move { inside.done(client.prompt(&held, &running, &blocks).await) });
        tokio::task::yield_now().await;
        let Some(open) = open.filter(|open| self.has("steerByPromptSince") && !open.fired()) else {
            return Ok(());
        };
        let first = tokio::select! {
            biased;
            answer = reply.wait() => Some(answer),
            _ = open.wait() => {
                if thread.open(turn) {
                    self.close_reply_before_steer(thread, turn).await;
                }
                return Ok(());
            }
            _ = sleep_ms(STEER_REFUSAL_MS) => None,
        };
        let Some(Err(fault)) = first else {
            return Ok(());
        };
        turn.steer_replies
            .borrow_mut()
            .retain(|held| !held.same(&reply));
        *turn.last_prompt.borrow_mut() = Some(open);
        self.warn(
            "An ACP agent refused a steer prompt. The message waits in the queue.",
            json!({ "cause": failure_text(&fault) }),
        );
        Err(self.steer_changed())
    }
    async fn prompt(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        blocks: &[Value],
    ) -> Outcome<Value> {
        let answered = Signal::default();
        *turn.last_prompt.borrow_mut() = Some(answered.clone());
        let _answered = FireOnDrop(answered);
        let request = json!({ "sessionId": thread.id, "prompt": blocks });
        let answer = self
            .connection_of(thread)?
            .begin("session/prompt", request)?;
        thread.open_prompts.set(thread.open_prompts.get() + 1);
        let (waiting, held) = (answer.clone(), thread.clone());
        spawn_local(async move {
            waiting.wait().await.ok();
            held.open_prompts.set(held.open_prompts.get() - 1);
        });
        answer.wait().await
    }
    async fn send_prompt(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        blocks: &[Value],
        params: &Value,
    ) -> Outcome<Value> {
        if !self.has("promptOpenForBackgroundTasks") || !self.resumes() {
            return self.prompt(thread, turn, blocks).await;
        }
        let limit = self.setting("firstUpdateMs").unwrap_or(FIRST_UPDATE_MS);
        let mut attempt = 1;
        loop {
            turn.data.set("answered", false);
            if turn.answer.borrow().fired() {
                *turn.answer.borrow_mut() = Signal::default();
            }
            let outcome = tokio::select! {
                biased;
                answer = self.prompt(thread, turn, blocks) => Sent::Answer(answer),
                _ = async {
                    sleep_ms(limit).await;
                    if turn.data.flag("answered") || turn.stopped() {
                        std::future::pending::<()>().await;
                    }
                } => Sent::Silent,
            };
            if let Sent::Answer(answer) = outcome {
                return answer;
            }
            self.warn(
                "An ACP agent sent nothing for a prompt.",
                json!({ "attempt": attempt, "silentMs": limit }),
            );
            self.cancel_session(thread);
            let resumed = if attempt == 1 {
                let restore = thread.restore.borrow().clone();
                self.timed(
                    "session/resume",
                    self.resume_with_settings(thread, restore, params),
                )
                .await
            } else {
                Err(Fault::text(
                    "The prompt got no update after it was sent again.",
                ))
            };
            if !thread.open(turn) || turn.stopped() {
                return cancelled_reply();
            }
            if let Err(fault) = resumed {
                if fault.is("timeout") {
                    let (client, held) = (self.clone(), thread.clone());
                    self.fork(async move {
                        client.end_if_unresponsive(Some(held)).await;
                    });
                }
                self.warn(
                    "OpenBot ended a turn whose prompt got no update.",
                    json!({ "reason": failure_text(&fault) }),
                );
                thread.needs_resume.set(true);
                turn.data.set("failureCause", "stalled");
                turn.data.set("stoppedByOpenBot", true);
                turn.data.set("needsFreshSession", true);
                let provider = self.served_by(thread).await;
                return Err(Fault::new(
                    "text",
                    self.t("error.agent.turnStalled", json!({ "provider": provider })),
                ));
            }
            turn.last_activity.set(now_ms());
            attempt += 1;
        }
    }
    pub fn cancel_session(&self, thread: &Thread) {
        if let Ok(connection) = self.connection_of(thread) {
            let _ = connection.notify("session/cancel", json!({ "sessionId": thread.id }));
        }
    }
    async fn resume_with_settings(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        restore: Value,
        params: &Value,
    ) -> Outcome<()> {
        let model = thread.model();
        let resumed_at = now_ms();
        let request = merged(json!({ "sessionId": thread.id }), restore.clone());
        let restored = self
            .restore_session(thread.transport(), request, "resume")
            .await?;
        if !thread.tools_listed.get() {
            thread.tools_listed.set(
                self.lists_tools(&thread.tools, resumed_at, now_ms() - resumed_at)
                    .await,
            );
        }
        *thread.restore.borrow_mut() = restore;
        let listed = owned_text(&self.session_models(&restored), "currentModelId");
        {
            let mut settings: std::cell::RefMut<Settings> = thread.settings.borrow_mut();
            if let Some(options) = restored
                .get("configOptions")
                .filter(|options| options.is_array())
            {
                settings.options = options.clone();
            }
            if listed.is_some() {
                settings.model = listed;
            }
        }
        self.apply_config(
            &thread.id,
            &thread.settings,
            thread.transport(),
            model.as_deref(),
            None,
            false,
        )
        .await?;
        self.apply_turn_settings(thread, params, false).await?;
        self.show_settings(thread);
        Ok(())
    }
    async fn send_after_stale_session(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        blocks: &[Value],
        params: &Value,
        sent_at: &mut f64,
    ) -> Outcome<Value> {
        self.warn("An ACP agent refused a prompt because its session changed on disk. OpenBot opens it again.", json!({}));
        if let Ok(connection) = self.connection_of(thread) {
            let _ = self
                .timed(
                    "session/close",
                    connection.request("session/close", json!({ "sessionId": thread.id })),
                )
                .await;
        }
        let restore = thread.restore.borrow().clone();
        let reopened = self
            .timed(
                "session/resume",
                self.resume_with_settings(thread, restore, params),
            )
            .await;
        if !thread.runs(turn) || turn.stopped() {
            return cancelled_reply();
        }
        match reopened {
            Ok(()) => {
                *sent_at = now_ms();
                match self.send_prompt(thread, turn, blocks, params).await {
                    Err(fault) if self.error_is("staleSession", &fault).await => {}
                    answer => return answer,
                }
            }
            Err(fault) => {
                thread.needs_resume.set(true);
                self.warn(
                    "OpenBot could not open again a session that changed on disk.",
                    json!({ "reason": failure_text(&fault) }),
                );
            }
        }
        let provider = self.served_by(thread).await;
        Err(Fault::new(
            "text",
            self.t(
                "error.provider.acpSessionStale",
                json!({ "provider": provider }),
            ),
        ))
    }
    async fn leave_out_failed_server(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        response: &Value,
        params: &Value,
    ) -> Outcome<bool> {
        let data = &turn.data;
        let whole_failure = !data.is_null("sdkFailureAt") && data.number("sdkFailureAt") == 0.0;
        let applies = self.has("sdkHarness")
            && thread.open(turn)
            && !turn.stopped()
            && ended(response)
            && whole_failure
            && !data.flag("thoughtStarted")
            && data.count("toolItems") == 0
            && self.resumes();
        if !applies {
            return Ok(false);
        }
        let Some((server, detail, started)) = self
            .failed_server(thread, turn, &data.string("text"))
            .await?
        else {
            return Ok(false);
        };
        {
            let mut left_out = thread.left_out.borrow_mut();
            left_out.retain(|(held, _)| *held != server);
            left_out.push((server.clone(), turn.id.clone()));
        }
        self.report_drop(&thread.cwd, text_of(&server, "name").unwrap_or(""), &detail);
        let stale = thread.transport().filter(|_| started);
        if let Some(stale) = &stale {
            let agent: Rc<Agent> = self.start_session_agent().await?;
            self.forget_agent(&agent);
            *thread.transport.borrow_mut() = Some(agent);
            stale.stop().await;
        }
        let mut restore = thread.restore.borrow().clone();
        restore["mcpServers"] = json!(
            thread
                .restored_servers()
                .into_iter()
                .filter(|held| *held != server)
                .collect::<Vec<_>>()
        );
        if let Err(fault) = self.resume_with_settings(thread, restore, params).await {
            if stale.is_some() {
                thread.needs_resume.set(true);
            }
            return Err(fault);
        }
        data.merge(json!({
            "text": "", "sdkFailureAt": null, "textToolCallAt": null, "receivedOutput": false, "textMessageId": null,
            "textMessageStart": 0, "leading": fresh_leading(), "steeredReplyId": null, "messageChunks": 0, "lastChunkAt": null,
        }));
        Ok(true)
    }
    async fn failed_server(
        &self,
        thread: &Thread,
        turn: &Turn,
        text: &str,
    ) -> Outcome<Option<(Value, String, bool)>> {
        let given: Vec<Value> = thread
            .restored_servers()
            .into_iter()
            .filter(|server| !thread.tools.holds(server))
            .collect();
        let mut refusable = given.clone();
        refusable.extend(
            thread
                .left_out
                .borrow()
                .iter()
                .filter(|(_, id)| *id != turn.id)
                .map(|(server, _)| server.clone()),
        );
        let failure = self
            .hook("sdkHarness.mcpLoadFailure", json!([text]))
            .await?;
        let refused = if failure.is_null() && !refusable.is_empty() {
            self.hook(
                "sdkHarness.refusedMcpTools",
                json!([text, { "$argv": true }, thread.id]),
            )
            .await?
        } else {
            Value::Null
        };
        let names = |servers: &[Value]| {
            servers
                .iter()
                .map(|server| server["name"].clone())
                .collect::<Vec<_>>()
        };
        let input = json!({
            "givenNames": names(&given),
            "refusableNames": names(&refusable),
            "ownNames": self.own_servers(&thread.cwd).await?,
            "failure": failure,
            "refusedTools": refused,
        });
        let plan = turn_logic("mcpLoadFailurePlan", input);
        let find = |servers: &[Value]| {
            servers
                .iter()
                .find(|server| server["name"] == plan["name"])
                .cloned()
        };
        Ok(match text_of(&plan, "kind") {
            Some("failed") => find(&given).map(|server| {
                let reason = text_of(&plan, "reason").unwrap_or("");
                (
                    server,
                    self.t(
                        "error.backend.mcpServerFailedToStart",
                        json!({ "reason": reason }),
                    ),
                    false,
                )
            }),
            Some("schema") => find(&refusable).map(|server| {
                let tool = text_of(&plan, "shown").unwrap_or("");
                (
                    server,
                    self.t(
                        "error.backend.mcpToolSchemaRefused",
                        json!({ "tool": tool }),
                    ),
                    true,
                )
            }),
            _ => None,
        })
    }
    pub async fn endpoint(&self, thread: &Thread) -> Value {
        self.ask_option("customEndpoint", json!([thread.model()]), None)
            .await
            .unwrap_or(Value::Null)
    }
    pub async fn served_by(&self, thread: &Thread) -> String {
        owned_text(&self.endpoint(thread).await, "name").unwrap_or_else(|| self.label())
    }
    pub async fn abandon_turn(
        self: &Rc<Self>,
        thread: &Rc<Thread>,
        turn: &Rc<Turn>,
        status: &'static str,
        error: Option<String>,
    ) {
        if !thread.open(turn) {
            return;
        }
        if self.resumes() || self.loads() {
            thread.needs_resume.set(true);
            thread.abandoned_turn.set(true);
        }
        turn.abandoned.set(true);
        let task = turn.task.borrow().clone();
        if let Some(task) = task {
            task.interrupt().await;
        }
        self.complete_turn(
            thread,
            turn,
            status,
            error.map(|text| Fault::new("text", text)),
        )
        .await;
    }
    pub fn stop_repeating(self: &Rc<Self>, thread: &Rc<Thread>, turn: &Rc<Turn>, reason: &str) {
        if reason.is_empty() || turn.stopped() || turn.data.flag("stoppedByOpenBot") {
            return;
        }
        turn.data.set("failureCause", "turn_limit");
        turn.data.set("stoppedByOpenBot", true);
        let (client, held, running, key) = (
            self.clone(),
            thread.clone(),
            turn.clone(),
            reason.to_owned(),
        );
        self.fork(async move {
            client.cancel_session(&held);
            let provider = client.served_by(&held).await;
            let message = client.t(&key, json!({ "provider": provider }));
            client
                .abandon_turn(&held, &running, "failed", Some(message))
                .await;
        });
    }
    async fn watch_stall(self: &Rc<Self>, thread: &Rc<Thread>, turn: &Rc<Turn>) {
        let agent_limit = self
            .setting("turnStallMs")
            .or_else(|| self.limit("turnStallMs"))
            .unwrap_or(crate::client::TURN_STALL_MS);
        let grace = if self.has("modelRetryUpdate") {
            RETRY_GRACE
        } else {
            1.0
        };
        let mut answered_at: f64 = 0.0;
        while thread.open(turn) && !turn.stopped() {
            let limit =
                number_of(&self.endpoint(thread).await, "stallMs").unwrap_or(agent_limit) * grace;
            if self.has("promptOpenForBackgroundTasks") {
                let silent = now_ms() - turn.last_activity.get().max(answered_at);
                if silent < limit {
                    sleep_ms(limit - silent).await;
                    continue;
                }
                if self.end_if_unresponsive(Some(thread.clone())).await {
                    return;
                }
                answered_at = now_ms();
                if self.end_silent_turn(thread, turn).await {
                    return;
                }
                continue;
            }
            let silent = now_ms() - turn.last_activity.get();
            let silence_limit = self.silence_limit(turn, limit);
            if silent < silence_limit {
                sleep_ms((silence_limit - silent).min(limit)).await;
                continue;
            }
            self.say(format!(
                "{} sent nothing for {silent} ms; ending turn {}.",
                self.label(),
                turn.id
            ));
            let failure = self.stall_failure(thread, turn).await;
            turn.data.set("stallCancel", "waiting");
            self.cancel_session(thread);
            let task = turn.task.borrow().clone();
            if let Some(task) = task {
                within(limit.min(CANCEL_WAIT_MS), task.done.wait()).await;
            }
            if !thread.open(turn) || turn.stopped() {
                return;
            }
            turn.data.set("failureCause", "stalled");
            turn.data.set("stoppedByOpenBot", true);
            self.abandon_turn(thread, turn, "failed", Some(failure))
                .await;
        }
    }
    async fn stall_failure(&self, thread: &Thread, turn: &Turn) -> String {
        if let Some(step) = turn.items().last() {
            let shown = self
                .link
                .call("progressText", json!({ "item": step }))
                .await
                .unwrap_or(Value::Null);
            if let Some(detail) = shown.as_str().filter(|text| !text.is_empty()) {
                return self.t("error.agent.stepStalled", json!({ "detail": detail }));
            }
        }
        self.t(
            "error.agent.turnStalled",
            json!({ "provider": self.served_by(thread).await }),
        )
    }
    fn silence_limit(&self, turn: &Turn, limit: f64) -> f64 {
        if turn.waits_on_user() {
            return NOTHING_OPEN;
        }
        if turn.compacting.get() {
            return limit.max(COMPACTING_STALL_MS);
        }
        if turn.data.count("toolItems") == 0 {
            return limit;
        }
        match self
            .limit("openToolStallMs")
            .filter(|_| turn.data.number("openbotToolCalls") == 0.0)
        {
            Some(open_tool) => limit.max(open_tool),
            None => NOTHING_OPEN,
        }
    }
    async fn end_silent_turn(self: &Rc<Self>, thread: &Rc<Thread>, turn: &Rc<Turn>) -> bool {
        let Some(limit) = self.limit("silentTurnLimitMs") else {
            return false;
        };
        let silent = now_ms() - turn.last_activity.get();
        if turn.data.flag("awaitingCommands")
            || silent < self.silence_limit(turn, limit)
            || !thread.open(turn)
            || turn.stopped()
        {
            return false;
        }
        let argv = json!({ "$argv": true });
        let logged = self
            .hook(
                "sdkHarness.silentFailure",
                json!([argv, thread.id, turn.started_at]),
            )
            .await
            .unwrap_or(Value::Null);
        let logged = logged
            .as_str()
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        self.say(format!(
            "{} sent nothing for {silent} ms; ending turn {}.",
            self.label(),
            turn.id
        ));
        let mut cause = "stalled".to_owned();
        let mut failure = None;
        if let Some(logged) = &logged {
            self.say(logged.clone());
            let reached = turn.data.count("text") > 0
                || turn.data.flag("reasoned")
                || turn.data.count("toolNames") > 0;
            cause = self
                .harness_cause(logged, reached)
                .await
                .unwrap_or_else(|_| "unknown".to_owned());
            failure = self
                .hook("sdkHarness.turnFailure", json!([logged]))
                .await
                .ok()
                .and_then(|text| text.as_str().map(str::to_owned));
        }
        turn.data.set("failureCause", cause);
        turn.data.set("stoppedByOpenBot", true);
        let failure = match failure {
            Some(failure) => failure,
            None => self.stall_failure(thread, turn).await,
        };
        self.cancel_session(thread);
        self.abandon_turn(thread, turn, "failed", Some(failure))
            .await;
        true
    }
    pub async fn end_if_unresponsive(self: &Rc<Self>, thread: Option<Rc<Thread>>) -> bool {
        let agent = thread
            .as_ref()
            .and_then(|thread| thread.transport())
            .unwrap_or_else(|| self.main().clone());
        if !self.has("promptOpenForBackgroundTasks") || self.live.probing.get() || !agent.running()
        {
            return false;
        }
        self.live.probing.set(true);
        let probe = async {
            let connection = agent.require()?;
            let cwd = self.discovery_cwd().await?;
            self.timed(
                "session/list",
                connection.request("session/list", json!({ "cwd": cwd })),
            )
            .await
        };
        let hung = probe.await.is_err_and(|fault| fault.is("timeout"));
        self.live.probing.set(false);
        if !hung || !agent.running() {
            return false;
        }
        self.say(format!(
            "{} did not answer session/list in time.",
            self.label()
        ));
        let message = self.t_label("error.provider.acpUnresponsive");
        if let Some(thread) = thread.filter(|_| !agent.main) {
            if let Some(turn) = thread.turn() {
                turn.data.set("failureCause", "timeout");
                self.abandon_turn(&thread, &turn, "failed", Some(message))
                    .await;
            }
            thread.needs_resume.set(true);
            agent.stop().await;
            return true;
        }
        self.end_client(message).await;
        true
    }
    pub fn start_wake_turn(self: &Rc<Self>, thread: &Rc<Thread>, wake: &Rc<Wake>) {
        wake.left.set(wake.left.get() - 1.0);
        let turn = self.begin_turn(
            thread,
            &uuid(),
            &TurnStart {
                unprompted: false,
                answer_optional: true,
                wake: true,
            },
        );
        let note = self.note(if wake.commands.is_empty() {
            "selfWake"
        } else {
            "wake"
        });
        self.run_turn(thread, &turn, vec![note], json!({}));
    }
    pub fn follow_own_reply(self: &Rc<Self>, thread: &Rc<Thread>) -> Rc<Turn> {
        let turn = self.begin_turn(
            thread,
            &uuid(),
            &TurnStart {
                unprompted: false,
                answer_optional: true,
                wake: true,
            },
        );
        turn.before_wake_echo.borrow_mut().take();
        turn.data.set("awaitingCommands", true);
        let (client, held, running) = (self.clone(), thread.clone(), turn.clone());
        let task = self.fork(async move {
            let wake = client.await_session_change(&held, &running).await;
            running.data.set("awaitingCommands", false);
            if !held.open(&running) || running.stopped() {
                return;
            }
            if wake == "changed" {
                client
                    .consume_prompt(&held, &running, vec![client.note("wake")], &json!({}))
                    .await;
                return;
            }
            loop {
                let steer = running.steer_replies.borrow_mut().pop_front();
                let Some(steer) = steer else { break };
                let _ = steer.wait().await;
            }
            client
                .complete_turn(&held, &running, "completed", None)
                .await;
        });
        *turn.task.borrow_mut() = Some(Rc::new(task));
        self.watch_turn(thread, &turn);
        turn
    }
}
