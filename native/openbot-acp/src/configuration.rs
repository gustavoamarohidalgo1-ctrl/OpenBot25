use crate::agent::{Agent, Connection};
use crate::base::*;
use crate::client::{Client, native};
use crate::session::Settings;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

const EFFORT_PROBE_MS: f64 = 5000.0;
const PROBE_STEP_MS: f64 = 1000.0;
const PROBE_MARGIN_MS: f64 = 250.0;
const START_RETRY_MS: f64 = 1000.0;
const METHOD_NOT_FOUND: i64 = -32601;
const UNAVAILABLE: &str = "Native operation is unavailable.";

pub struct Configuration {
    instance: Value,
    conflict_retries: u64,
    conflict_delay: f64,
    probe_lock: Rc<tokio::sync::Mutex<()>>,
}

fn flow(op: &str, input: Value) -> Value {
    native("acpConfigurationFlow", op, input)
}

impl Configuration {
    pub fn new(flavor: &Value) -> Self {
        let created = flow(
            "create",
            json!({
                "ec": flavor.get("effortCategories").cloned().unwrap_or_else(|| json!(["thought_level"])),
                "pw": flag_of(flavor, "processWideModel"),
                "sc": flag_of(flavor, "setsConfigOnlyOnChange"),
                "mc": flavor.get("modelConfigId").cloned().unwrap_or(Value::Null),
                "mn": flavor.get("modelNotOffered").is_some_and(|hook| !hook.is_null()),
            }),
        );
        Configuration {
            instance: created["i"].clone(),
            conflict_retries: created["t"].as_u64().unwrap_or(0),
            conflict_delay: created["d"].as_f64().unwrap_or(0.0),
            probe_lock: Rc::default(),
        }
    }
    fn run(&self, op: &str, input: Value) -> Value {
        flow(op, merged(json!({ "i": self.instance }), input))
    }
    pub fn take_probe(&self) -> Option<String> {
        self.run("probeTake", json!({})).as_str().map(str::to_owned)
    }
    pub fn session_settings(&self, options: &Value) -> Value {
        self.run("sessionSettings", json!({ "o": options }))
    }
}

type Held = RefCell<Settings>;

impl Client {
    pub fn session_models(&self, response: &Value) -> Value {
        let options = response
            .get("configOptions")
            .filter(|options| options.is_array())
            .cloned()
            .unwrap_or_else(|| json!([]));
        flow(
            "sessionModels",
            json!({ "r": { "models": response.get("models") }, "o": options, "c": ["thought_level"], "opt": null }),
        )
    }
    pub async fn probe_models(self: &Rc<Self>, timeout: Option<f64>) -> Outcome<Vec<Value>> {
        let limit = timeout.unwrap_or_else(|| self.request_timeout());
        let connection = self.main().require()?;
        let deadline = now_ms() + limit - PROBE_MARGIN_MS;
        let answer = Settled::new();
        let (client, inside) = (self.clone(), answer.clone());
        self.fork(async move {
            let keeps = client.keeps_probe();
            let lock = client.configuration.probe_lock.clone();
            let _permit = if keeps { Some(lock.lock().await) } else { None };
            inside.done(client.probe_session(&connection, deadline, keeps).await);
        });
        match within(limit, answer.wait()).await {
            Some(models) => models,
            None => {
                let seconds = js_round(limit / 1000.0).to_string();
                Err(Fault::timeout(self.t(
                    "error.provider.acpModelsTimedOut",
                    json!({ "provider": self.label(), "seconds": seconds }),
                )))
            }
        }
    }
    fn keeps_probe(&self) -> bool {
        self.has("closeKeepsSession") && self.resumes()
    }
    async fn probe_session(
        self: &Rc<Self>,
        connection: &Rc<Connection>,
        deadline: f64,
        keeps: bool,
    ) -> Outcome<Vec<Value>> {
        let setup = self.open_probe(connection, deadline, keeps).await?;
        let session = owned_text(&setup, "sessionId").unwrap_or_default();
        let models = self
            .probe_efforts(connection, &setup, &session, deadline)
            .await;
        if keeps {
            let stale = self
                .configuration
                .run("probeSet", json!({ "c": connection.id, "s": session }));
            if let Some(stale) = stale.as_str() {
                self.discard_session(stale);
            }
        } else {
            let (client, connection) = (self.clone(), connection.clone());
            let delay = self.limit("probeCloseDelayMs").unwrap_or(0.0);
            self.fork(async move {
                if delay > 0.0 {
                    sleep_ms(delay).await;
                }
                client.remove_probe(&connection, &session).await;
            });
        }
        models
    }
    async fn remove_probe(&self, connection: &Connection, session: &str) {
        let params = json!({ "sessionId": session });
        if self.deletes()
            && connection
                .request("session/delete", params.clone())
                .await
                .is_ok()
        {
            return;
        }
        if !self.deletes() {
            self.discard_session(session);
        }
        let _ = connection.request("session/close", params).await;
    }
    async fn open_probe(
        &self,
        connection: &Connection,
        deadline: f64,
        keeps: bool,
    ) -> Outcome<Value> {
        let cwd = self.discovery_cwd().await?;
        let kept = self
            .configuration
            .run("probeKept", json!({ "c": connection.id }));
        if let Some(kept) = kept.as_str().filter(|_| keeps) {
            self.configuration.take_probe();
            let resumed = connection
                .request_record(
                    "session/resume",
                    json!({ "sessionId": kept, "cwd": cwd, "mcpServers": [] }),
                )
                .await;
            if let Ok(setup) = resumed {
                let setup = merged(setup, json!({ "sessionId": kept }));
                if !array_of(&self.session_models(&setup), "models").is_empty() {
                    return Ok(setup);
                }
            }
            self.discard_session(kept);
        }
        let mut longest: f64 = 0.0;
        loop {
            let begun = now_ms();
            let fault = match connection
                .request_record("session/new", json!({ "cwd": cwd, "mcpServers": [] }))
                .await
            {
                Ok(setup) => return Ok(setup),
                Err(fault) => fault,
            };
            let now = now_ms();
            longest = longest.max(now - begun);
            if !self.error_is("stillStarting", &fault).await
                || now + longest + START_RETRY_MS >= deadline
            {
                return Err(fault);
            }
            sleep_ms(START_RETRY_MS).await;
        }
    }
    async fn set_probe_option(
        &self,
        connection: &Connection,
        session: &str,
        id: &Value,
        value: &Value,
        until: f64,
    ) -> Value {
        let left = until - now_ms();
        if left <= 0.0 {
            return Value::Null;
        }
        let params = json!({ "sessionId": session, "configId": id, "value": value });
        match within(
            left,
            connection.request("session/set_config_option", params),
        )
        .await
        {
            Some(Ok(answer)) => answer.get("configOptions").cloned().unwrap_or(Value::Null),
            _ => Value::Null,
        }
    }
    async fn probe_efforts(
        &self,
        connection: &Connection,
        setup: &Value,
        session: &str,
        deadline: f64,
    ) -> Outcome<Vec<Value>> {
        let plan = self
            .configuration
            .run("probeBegin", json!({ "c": connection.id, "p": setup }));
        if plan.is_null() {
            return Err(Fault::text(UNAVAILABLE));
        }
        if plan["m"] == "s" {
            return Ok(array_of(&plan, "ms"));
        }
        let stop_at = (now_ms() + EFFORT_PROBE_MS).min(deadline - PROBE_STEP_MS);
        let begun = now_ms();
        let ids = array_of(&plan, "ids");
        for id in &ids {
            let options = self
                .set_probe_option(
                    connection,
                    session,
                    &plan["oi"],
                    id,
                    stop_at.min(now_ms() + PROBE_STEP_MS),
                )
                .await;
            self.configuration.run("probeStep", json!({ "r": options }));
        }
        let done = self.configuration.run("probeFinish", json!({}));
        if flag_of(&done, "n") {
            self.set_probe_option(
                connection,
                session,
                &plan["oi"],
                &done["on"],
                deadline.min(now_ms() + PROBE_STEP_MS),
            )
            .await;
        }
        let facts = json!({
            "provider": self.provider(), "models": ids.len(), "probed": done["a"], "withoutEffort": done["w"], "durationMs": now_ms() - begun,
        });
        self.link.log(
            "info",
            "An agent reported the reasoning efforts of its models.",
            facts,
        );
        Ok(array_of(&done, "ms"))
    }
    fn settings_connection(&self, agent: &Option<Rc<Agent>>) -> Outcome<Rc<Connection>> {
        agent.as_ref().unwrap_or_else(|| self.main()).require()
    }
    fn not_offered(&self, model: &str) -> Fault {
        self.warn(
            "An agent session does not offer the model of the turn.",
            json!({ "model": model }),
        );
        let models = self.live.models.borrow();
        let name = models
            .iter()
            .find(|held| held["id"] == model)
            .and_then(|held| text_of(held, "name"))
            .unwrap_or(model);
        let names = json!({ "provider": self.label(), "model": name });
        Fault::new(
            "modelNotOffered",
            self.t("error.provider.acpModelNotOffered", names.clone()),
        )
        .with(names)
    }
    async fn configure(
        &self,
        agent: &Option<Rc<Agent>>,
        method: &str,
        params: Value,
    ) -> Outcome<Value> {
        let send = async {
            let mut attempt = 0;
            loop {
                let answer = async {
                    self.settings_connection(agent)?
                        .request_record(method, params.clone())
                        .await
                };
                let fault = match answer.await {
                    Ok(answer) => return Ok(answer),
                    Err(fault) => fault,
                };
                if !self.error_is("configConflict", &fault).await {
                    return Err(fault);
                }
                if attempt >= self.configuration.conflict_retries {
                    return Err(Fault::new(
                        "settingsConflict",
                        self.t_label("error.provider.acpSettingsConflict"),
                    ));
                }
                attempt += 1;
                sleep_ms(self.configuration.conflict_delay).await;
            }
        };
        match within(self.request_timeout(), send).await {
            Some(answer) => answer,
            None => {
                self.warn(
                    "An agent did not answer a configuration request in time.",
                    json!({ "method": method }),
                );
                Err(Fault::timeout(
                    self.t_label("error.provider.acpSettingsTimedOut"),
                ))
            }
        }
    }
    async fn set_option(
        &self,
        session: &str,
        held: &Held,
        agent: &Option<Rc<Agent>>,
        id: &str,
        value: &Value,
    ) -> Outcome<Value> {
        let mut params = json!({ "sessionId": session, "configId": id, "value": value });
        if value.is_boolean() {
            params["type"] = json!("boolean");
        }
        match self
            .configure(agent, "session/set_config_option", params)
            .await
        {
            Ok(answer) => Ok(answer.get("configOptions").cloned().unwrap_or(Value::Null)),
            Err(fault) if fault.is_rpc() && self.error_is("configSetUnsaved", &fault).await => {
                self.warn(
                    "An agent changed a session setting but did not save it as its default.",
                    json!({ "configId": id }),
                );
                Ok(flow(
                    "withCurrentValue",
                    json!({ "o": held.borrow().options, "c": id, "v": value }),
                ))
            }
            Err(fault) => Err(fault),
        }
    }
    async fn set_model(
        &self,
        session: &str,
        agent: &Option<Rc<Agent>>,
        model: &str,
    ) -> Outcome<()> {
        let fault = match self
            .configure(
                agent,
                "session/set_model",
                json!({ "sessionId": session, "modelId": model }),
            )
            .await
        {
            Ok(_) => return Ok(()),
            Err(fault) => fault,
        };
        if fault.is_rpc() && self.error_is("listedModelRefused", &fault).await {
            return Err(self.not_offered(model));
        }
        if !(fault.is_rpc() && self.error_is("modelSetUnsaved", &fault).await) {
            return Err(fault);
        }
        self.warn(
            "An agent changed the session model but did not save it as its default.",
            json!({}),
        );
        Ok(())
    }
    pub async fn set_config(
        &self,
        session: &str,
        held: &Held,
        agent: Option<Rc<Agent>>,
        id: &str,
        value: Value,
    ) -> Outcome<Value> {
        let options = held.borrow().options.clone();
        let check = self
            .configuration
            .run("setPrepare", json!({ "o": options, "c": id, "v": value }));
        if let Some(problem) = text_of(&check, "e") {
            let key = if problem == "u" {
                "error.provider.sessionSettingUnavailable"
            } else {
                "error.provider.sessionSettingInvalid"
            };
            return Err(Fault::text(self.t(key, json!({}))));
        }
        let changed = self.set_option(session, held, &agent, id, &value).await?;
        held.borrow_mut().options = changed;
        let snapshot = self.configuration.session_settings(&held.borrow().options);
        Ok(snapshot)
    }
    pub async fn apply_config(
        &self,
        session: &str,
        held: &Held,
        agent: Option<Rc<Agent>>,
        model: Option<&str>,
        effort: Option<&str>,
        require_model: bool,
    ) -> Outcome<()> {
        let take = |state: &Value| {
            if state.is_null() {
                return;
            }
            let mut settings = held.borrow_mut();
            settings.options = state["co"].clone();
            settings.model = owned_text(state, "cm");
            if let Some(overrides) = state.get("uo") {
                settings.overrides = overrides.clone();
            }
        };
        let begin = {
            let settings = held.borrow();
            let state = json!({ "id": session, "co": settings.options, "cm": settings.model, "uo": settings.overrides });
            json!({ "t": state, "m": model, "e": effort, "ms": *self.live.models.borrow(), "rq": require_model })
        };
        let mut step = self.configuration.run("applyBegin", begin);
        let flow_id = step["f"].clone();
        let answer = loop {
            take(&step["s"]);
            match text_of(&step, "o") {
                Some("d") => break Ok(()),
                Some("e") => {
                    break Err(
                        match text_of(&step["e"], "m").filter(|_| step["e"]["k"] == "m") {
                            Some(model) => self.not_offered(model),
                            None => Fault::text(UNAVAILABLE),
                        },
                    );
                }
                Some(_) => {}
                None => break Err(Fault::text(UNAVAILABLE)),
            }
            match self
                .apply_step(session, held, &agent, &flow_id, &step["c"])
                .await
            {
                Ok(result) => {
                    step = self
                        .configuration
                        .run("applyResult", merged(json!({ "f": flow_id }), result))
                }
                Err(fault) => break Err(fault),
            }
        };
        take(&self.configuration.run("applyDrop", json!({ "f": flow_id }))["s"]);
        answer
    }
    async fn apply_step(
        &self,
        session: &str,
        held: &Held,
        agent: &Option<Rc<Agent>>,
        flow_id: &Value,
        step: &Value,
    ) -> Outcome<Value> {
        let field = |name: &str| text_of(step, name).unwrap_or("");
        match field("k") {
            "c" => Ok(json!({ "k": "c", "c": self.settings_connection(agent)?.id })),
            "m" => self
                .set_model(session, agent, field("v"))
                .await
                .map(|()| json!({ "k": "d" })),
            "mm" => {
                let params = json!({ "sessionId": session, "modelId": step["mi"], "_meta": { "reasoningEffort": step["re"] } });
                self.configure(agent, "session/set_model", params)
                    .await
                    .map(|_| json!({ "k": "d" }))
            }
            "t" => {
                let params =
                    json!({ "sessionId": session, "configId": step["ci"], "value": step["v"] });
                let answer = self
                    .configure(agent, "session/set_config_option", params)
                    .await?;
                Ok(json!({ "k": "t", "co": answer.get("configOptions") }))
            }
            "s" => match self
                .set_option(session, held, agent, field("ci"), &step["v"])
                .await
            {
                Ok(options) => Ok(json!({ "k": "s", "co": options })),
                Err(fault)
                    if !flag_of(step, "op")
                        && fault.is_rpc()
                        && fault.code == Some(METHOD_NOT_FOUND) =>
                {
                    Ok(json!({ "k": "s", "co": null }))
                }
                Err(fault) => Err(fault),
            },
            _ => self.apply_model(session, held, agent, flow_id, step).await,
        }
    }
    async fn apply_model(
        &self,
        session: &str,
        held: &Held,
        agent: &Option<Rc<Agent>>,
        flow_id: &Value,
        step: &Value,
    ) -> Outcome<Value> {
        let tell = |event: &str, more: Value| {
            self.configuration.run(
                "applyEvent",
                merged(json!({ "f": flow_id, "e": event }), more),
            );
        };
        let option = text_of(step, "oi").unwrap_or("");
        let answer = match self
            .set_option(session, held, agent, option, &step["se"])
            .await
        {
            Err(fault) if fault.is_rpc() => {
                let refused = (flag_of(step, "nl")
                    && self.error_is("modelNotOffered", &fault).await)
                    || (step["ca"] == "model" && self.error_is("listedModelRefused", &fault).await);
                Err(if refused {
                    self.not_offered(text_of(step, "v").unwrap_or(""))
                } else {
                    fault
                })
            }
            answer => answer,
        };
        if flag_of(step, "pw") {
            match &answer {
                Ok(_) => tell("ps", json!({})),
                Err(fault) if fault.is("timeout") => tell("pt", json!({})),
                Err(_) => {}
            }
            tell("pe", json!({}));
        } else if flag_of(step, "cf") {
            tell("se", json!({ "c": option, "o": answer.is_ok() }));
        }
        Ok(json!({ "k": "f", "co": answer? }))
    }
    pub async fn apply_turn_settings(
        &self,
        thread: &crate::session::Thread,
        params: &Value,
        require_model: bool,
    ) -> Outcome<()> {
        let (model, effort) = (text_of(params, "model"), text_of(params, "effort"));
        self.apply_config(
            &thread.id,
            &thread.settings,
            thread.transport(),
            model,
            effort,
            require_model,
        )
        .await?;
        for (id, value) in record_of(params, "sessionSettings").unwrap_or_default() {
            if !value.is_boolean() && !value.is_string() {
                return Err(Fault::text(
                    self.t("error.provider.sessionSettingInvalid", json!({})),
                ));
            }
            let settings = self
                .configuration
                .session_settings(&thread.settings.borrow().options);
            let options = array_of(&settings, "options");
            let Some(option) = options.iter().find(|option| option["id"] == id.as_str()) else {
                continue;
            };
            let available = match text_of(option, "type") {
                Some("boolean") => value.is_boolean(),
                Some("select") => {
                    value.is_string()
                        && array_of(option, "options")
                            .iter()
                            .any(|choice| choice["value"] == value)
                }
                _ => false,
            };
            if available && option["currentValue"] != value {
                self.set_config(&thread.id, &thread.settings, thread.transport(), &id, value)
                    .await?;
            }
        }
        Ok(())
    }
}
