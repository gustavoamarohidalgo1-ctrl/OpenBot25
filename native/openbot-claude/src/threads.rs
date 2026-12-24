use crate::engine::{Host, NOT_RUNNING, Recovery, Runtime, State, state, turn_context};
use crate::files::{self, HomeSetup};
use crate::launch::{self, SdkServers};
use crate::logic::{self, PlanState, Subagents, helper, helper_document, initial_state, pure};
use crate::messages;
use crate::process::Cli;
use crate::turns;
use crate::wire::{self, Failure, flag, now_ms, record, required, strings, text};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::timeout;

const DROP_CHECK: Duration = Duration::from_secs(10);
const SETTLE_CHECKS: usize = 100;
const WRITE_TOOLS: &str = "Write|Edit|MultiEdit|NotebookEdit";

impl State {
    fn choose_sign_in_key(&mut self) {
        if self.account_read || self.host.optional("fallbackApiKey").is_none() {
            return;
        }
        if let Some(status) = self.sign_ins.get(&self.host.sign_in_key()) {
            self.on_api_key = !flag(status, "loggedIn");
        }
    }

    pub fn turn_effort(&self, model: Option<&str>, effort: Option<&str>) -> Option<String> {
        let asked = effort.filter(|effort| !effort.is_empty())?;
        let known = ["low", "medium", "high", "xhigh", "max"]
            .into_iter()
            .find(|level| *level == asked)
            .unwrap_or("high");
        let capability = model
            .filter(|model| !model.is_empty())
            .and_then(|model| self.capabilities.get(model));
        match capability {
            None => Some(known.to_string()),
            Some(Value::Object(levels)) => {
                if strings(levels.get("supported"))
                    .iter()
                    .any(|level| level == known)
                {
                    Some(known.to_string())
                } else {
                    levels
                        .get("defaultEffort")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                }
            }
            Some(_) => None,
        }
    }

    pub fn sdk_model(&self, model: &str) -> String {
        if let Some(known) = self.sdk_values.get(model) {
            return known.clone();
        }
        if self.listed_models.contains(model) {
            return model.to_string();
        }
        helper(
            "normalizeModel",
            json!({ "model": model, "defaultModel": self.setting("defaultModel") }),
        )
        .ok()
        .and_then(|known| known.as_str().map(str::to_string))
        .unwrap_or_else(|| model.to_string())
    }
}

struct Opening {
    open_id: String,
    files: Vec<PathBuf>,
    kept: bool,
}

impl Opening {
    fn keep(mut self) -> String {
        self.kept = true;
        self.open_id.clone()
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        if self.kept {
            return;
        }
        for file in &self.files {
            files::remove(file);
        }
        wire::notify("openbot/claude/closed", json!({ "openId": self.open_id }));
    }
}

struct Setup {
    settings: Value,
    first_party_api: bool,
    custom_api_host: Value,
}

struct SettingsInput<'a> {
    host: &'a Host,
    config: &'a Value,
    sources: &'a Value,
    user_setup: bool,
    stored: Value,
    sign_in: &'a Value,
    environment: &'a Map<String, Value>,
    skills: &'a Value,
}

fn settings_plan(input: SettingsInput<'_>) -> Result<Setup, Failure> {
    let alternatives = logic::catalog_list("claudeAlternativeApi");
    let plan = if flag(input.config, "profileGeneration") {
        pure(
            "profileStart",
            json!({
                "signInSettings": input.sign_in,
                "cliEnvironment": input.environment,
                "variables": alternatives,
            }),
        )?
    } else {
        let cwd = Path::new(text(input.config, "cwd").unwrap_or_default());
        let sources = strings(Some(input.sources));
        let project: Vec<Value> = [
            ("project", "settings.json"),
            ("local", "settings.local.json"),
        ]
        .into_iter()
        .filter(|(source, _)| sources.iter().any(|given| given == source))
        .map(|(_, file)| files::read_settings(&cwd.join(".claude").join(file)))
        .collect();
        let mut user = record(Some(&input.stored));
        if !input.user_setup {
            user.insert(
                "env".to_string(),
                input
                    .sign_in
                    .get("env")
                    .filter(|env| !env.is_null())
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            );
        }
        helper(
            "flagSettingsPlan",
            json!({
                "userSettings": user,
                "projectSettings": project,
                "sources": input.sources,
                "processEnvironment": input.environment,
                "excludedInstructionFiles": input.config["excludedInstructionFiles"],
                "ownSkills": input.skills,
                "alternativeApiVariables": alternatives,
                "unfitSkills": logic::catalog_list("claudeDisabledSkills"),
                "nameOnlySkills": logic::catalog_list("claudeNameOnlySkills"),
                "home": input.host.text("homeDirectory"),
                "windows": cfg!(windows),
                "cwd": input.config["cwd"],
            }),
        )?
    };
    Ok(Setup {
        first_party_api: flag(&plan, "firstPartyApi"),
        custom_api_host: plan["customApiHost"].clone(),
        settings: plan.get("settings").cloned().unwrap_or_else(|| json!({})),
    })
}

fn home_setup(host: &Host, config_directory: &Path) -> Result<Option<HomeSetup>, Failure> {
    let Some(home) = host.optional("homeSetupDirectory").map(Path::new) else {
        return Ok(None);
    };
    if home.components().eq(config_directory.components()) {
        return Ok(None);
    }
    files::read_home_setup(home).map(Some)
}

fn skill_folders(config: &Value, sources: &Value, config_directory: &Path) -> Vec<PathBuf> {
    let sources = strings(Some(sources));
    let cwd = Path::new(text(config, "cwd").unwrap_or_default());
    [
        ("user", config_directory.join("skills")),
        ("project", cwd.join(".claude").join("skills")),
    ]
    .into_iter()
    .filter(|(source, _)| sources.iter().any(|given| given == source))
    .map(|(_, folder)| folder)
    .collect()
}

pub async fn start_thread(
    thread_id: &str,
    config: Value,
    resume: bool,
    drop: Option<Value>,
) -> Result<(), Failure> {
    let (host, on_api_key, effort) = {
        let mut state = state();
        if resume && state.missing.contains(thread_id) {
            return Err(Failure::thread("missingSession", thread_id));
        }
        state.choose_sign_in_key();
        let effort = state.turn_effort(text(&config, "model"), text(&config, "effort"));
        (state.host.clone(), state.on_api_key, effort)
    };
    let profile = flag(&config, "profileGeneration");
    let workspace_only = flag(&config, "workspaceOnly");
    let user_setup = !profile && host.user_setup();
    let config_directory = host.config_directory();
    let sources = helper_document(
        "settingSources",
        json!({
            "profileGeneration": profile,
            "userSetup": user_setup,
            "workspaceOnly": workspace_only,
        }),
    )?;
    let open_id = wire::random_uuid();
    let mut opening = Opening {
        open_id: open_id.clone(),
        files: Vec::new(),
        kept: false,
    };
    let opened = wire::ask(
        thread_id,
        json!({
            "kind": "open",
            "openId": open_id,
            "config": config,
            "userSetup": user_setup,
            "skillFolders": skill_folders(&config, &sources, &config_directory),
        }),
    )
    .await?;
    files::clear_needs_auth_marks(&config_directory, &strings(opened.get("needsAuthNames")));
    let stored = files::read_settings(&config_directory.join("settings.json"));
    let provider = host.provider_environment(false);
    let base_url = provider
        .get("ANTHROPIC_BASE_URL")
        .and_then(Value::as_str)
        .is_some_and(|url| !url.is_empty());
    let sign_in = if user_setup {
        json!({})
    } else {
        files::sign_in_part(&stored, base_url)?
    };
    let home = if user_setup {
        home_setup(&host, &config_directory)?
    } else {
        None
    };
    let mut environment = record(host.fields.get("cliEnvironment"));
    if let Some(path) = text(&opened, "launchPath").filter(|path| !path.is_empty()) {
        environment.insert("PATH".to_string(), json!(path));
    }
    environment.extend(host.provider_environment(on_api_key));
    let setup = settings_plan(SettingsInput {
        host: &host,
        config: &config,
        sources: &sources,
        user_setup,
        stored,
        sign_in: &sign_in,
        environment: &environment,
        skills: &opened["skillNames"],
    })?;
    let sandbox = opened["sandbox"].clone();
    let plan = helper(
        "startThreadSettingsPlan",
        json!({
            "signInSettings": sign_in,
            "openBotSettings": setup.settings,
            "nodeOptions": provider.get("NODE_OPTIONS"),
            "sandbox": sandbox,
        }),
    )?;
    let hooks = home.as_ref().map_or(Value::Null, |home| home.hooks.clone());
    let state_directory = host.state_directory();
    let mut write = |folder: &str, value: Value, warning: &str| -> Option<PathBuf> {
        match files::write_scratch(state_directory.as_deref()?, folder, thread_id, &value) {
            Ok(file) => {
                opening.files.push(file.clone());
                Some(file)
            }
            Err(error) => {
                wire::warn(warning, json!({ "error": error.to_string() }));
                None
            }
        }
    };
    let settings_file = if record(Some(&sign_in)).is_empty() && hooks.is_null() {
        None
    } else {
        let mut settings = record(plan.get("fileSettings"));
        if !hooks.is_null() {
            settings.insert("hooks".to_string(), hooks);
        }
        write(
            "claude-settings",
            Value::Object(settings),
            "Claude starts without the sign-in settings and hooks of its settings file.",
        )
    };
    let servers = opened.get("servers").filter(|servers| servers.is_object());
    let names: Vec<String> = record(servers).keys().cloned().collect();
    let mcp_config_file = if names.is_empty() {
        None
    } else {
        write(
            "claude-mcp",
            json!({ "mcpServers": servers }),
            "Claude gets its MCP servers on the command line.",
        )
    };
    let planned = {
        let state = state();
        helper(
            "startThreadOptions",
            json!({
                "threadId": thread_id,
                "config": config,
                "resume": resume,
                "drop": drop,
                "appliedEffort": effort,
                "sdkModel": text(&config, "model")
                    .filter(|model| !model.is_empty())
                    .map(|model| state.sdk_model(model)),
                "userSetup": user_setup,
                "cliEnvironment": environment,
                "settingsFile": settings_file.as_ref().map(|file| file.to_string_lossy()),
                "flagSettings": plan["flagSettings"],
                "sandbox": sandbox,
                "skillPlugin": opened["skillPlugin"],
                "homeSkillPlugin": opened["homeSkillPlugin"],
                "homePlugins": home.map(|home| home.plugins).unwrap_or_default(),
                "promptSnapshotFlag": opened["promptSnapshotFlag"],
                "claudeServers": servers,
                "mcpConfigFile": mcp_config_file.as_ref().map(|file| file.to_string_lossy()),
                "handoffPresent": servers.is_some(),
            }),
        )?
    };
    let mut options = record(planned.get("options"));
    options.insert("canUseTool".to_string(), json!(true));
    let hook_matchers = workspace_only.then(|| {
        options.insert(
            "managedSettings".to_string(),
            json!({ "allowManagedHooksOnly": true }),
        );
        json!({
            "PreToolUse": [{ "matcher": WRITE_TOOLS, "hookCallbackIds": ["hook_0"] }],
        })
    });
    let sdk = SdkServers {
        names: if servers.is_some() {
            vec!["openbot", "openbot_browser"]
        } else {
            Vec::new()
        },
    };
    let launched = launch::launch(
        host.text("executable"),
        &options,
        &record(planned.get("mcpServers")),
        &sdk,
    )?;
    let initialize = launch::initialize(&options, hook_matchers.as_ref(), &sdk);
    let persists = flag(&config, "persistSession");
    wait_closed(thread_id).await;
    let (key, cli) = {
        let mut state = state();
        if !state.running {
            return Err(Failure::plain(NOT_RUNNING));
        }
        let key = state.next_key();
        let plan = PlanState::new()?;
        let id = thread_id.to_string();
        let cli = Cli::launch(&launched, initialize, move |event| {
            messages::receive(key, &id, event);
        });
        let mut fields = initial_state("claudeThread");
        fields.insert("resumedUsage".to_string(), json!(resume));
        let prompt_ids = if resume {
            state
                .taken_prompts
                .get(thread_id)
                .cloned()
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if persists {
            state
                .taken_prompts
                .insert(thread_id.to_string(), prompt_ids.clone());
        }
        let subagents = Subagents::new(state.setting("subagentStepLimit"));
        let runtime = Runtime {
            id: thread_id.to_string(),
            config,
            first_party_api: setup.first_party_api,
            custom_api_host: setup.custom_api_host,
            usage_counter_id: wire::random_uuid(),
            fields,
            request_usage: Map::new(),
            context_request: 0,
            applied_effort: effort,
            applied_fast_mode: None,
            cli: cli.clone(),
            turn: None,
            idle_timer: None,
            idle_since: 0,
            plan,
            subagents,
            background_tasks: 0,
            background_roster: json!([]),
            unreported_tasks: json!([]),
            awaits_result_turn: false,
            task_turns: IndexMap::new(),
            ended_task_turns: Vec::new(),
            ended_task_reports: Vec::new(),
            last_output: now_ms(),
            prompt_ids,
            unread_steers: IndexMap::new(),
            stream_id: None,
            thinking_blocks: HashMap::new(),
            mcp_config_file: mcp_config_file.clone(),
            settings_file,
            open_id: opening.keep(),
            refused_turn: None,
            verifying_drop: drop.is_some(),
            recovery: (!names.is_empty()).then(|| Recovery {
                servers: names.clone(),
                ..Recovery::default()
            }),
            controls: HashMap::new(),
        };
        state.add(key, runtime);
        state.report_state(thread_id);
        (key, cli)
    };
    if let Some(file) = mcp_config_file {
        let cli = cli.clone();
        tokio::spawn(async move {
            let _ = cli.initialized().await;
            files::remove(&file);
        });
    }
    tokio::spawn(turns::watch_stall(key, thread_id.to_string()));
    if !resume && !persists && !names.is_empty() {
        turns::connect_servers(key, &cli, &names).await;
    }
    Ok(())
}

async fn wait_closed(thread_id: &str) {
    let closing = state().closing.get(thread_id).cloned();
    if let Some(mut closing) = closing {
        let _ = closing.wait_for(|ended| *ended).await;
    }
}

pub async fn close_thread(key: u64, thread_id: &str) {
    state().close(key);
    wait_closed(thread_id).await;
}

async fn start_dropping(thread_id: &str, config: &Value, drop: Value) -> Result<bool, Failure> {
    start_thread(thread_id, config.clone(), true, Some(drop)).await?;
    let current = {
        let state = state();
        state
            .key_of(thread_id)
            .and_then(|key| Some((key, state.runtimes.get(&key)?.cli.clone())))
    };
    let Some((key, cli)) = current else {
        return Ok(false);
    };
    let error = match timeout(DROP_CHECK, cli.initialized()).await {
        Ok(Ok(_)) => {
            if let Some(runtime) = state().runtimes.get_mut(&key) {
                runtime.verifying_drop = false;
            }
            return Ok(true);
        }
        Ok(Err(failure)) => failure.message_text(),
        Err(elapsed) => elapsed.to_string(),
    };
    wire::warn(
        "Claude kept a refused message in its session.",
        json!({ "threadId": thread_id, "error": error }),
    );
    close_thread(key, thread_id).await;
    Ok(false)
}

fn turn_drop(thread_id: &str) -> Option<Value> {
    let mut state = state();
    if let Some(drop) = state.drops.get(thread_id) {
        return Some(drop.clone());
    }
    let drop = files::read_turn_drop(&state.host.state_directory()?, thread_id)?;
    state.drops.insert(thread_id.to_string(), drop.clone());
    Some(drop)
}

pub fn forget_turn_drop(thread_id: &str) {
    let mut state = state();
    if state.drops.remove(thread_id).is_some()
        && let Some(directory) = state.host.state_directory()
    {
        files::remove_turn_drop(&directory, thread_id);
    }
}

async fn reopen(thread_id: &str, config: Value) -> Result<(), Failure> {
    if let Some(drop) = turn_drop(thread_id) {
        if start_dropping(thread_id, &config, drop).await? {
            return Ok(());
        }
        forget_turn_drop(thread_id);
    }
    start_thread(thread_id, config, true, None).await
}

async fn opening(thread_id: &str) -> Option<Result<(), Failure>> {
    let mut opening = state().openings.get(thread_id).cloned()?;
    opening
        .wait_for(Option::is_some)
        .await
        .ok()
        .and_then(|outcome| outcome.clone())
        .or(Some(Ok(())))
}

async fn open_alone(thread_id: &str, config: Value) -> Result<(), Failure> {
    let (done, waiting) = watch::channel(None);
    state().openings.insert(thread_id.to_string(), waiting);
    let outcome = reopen(thread_id, config).await;
    done.send_replace(Some(outcome.clone()));
    state().openings.remove(thread_id);
    outcome
}

pub async fn wake(thread_id: &str) -> Result<(), Failure> {
    let config = {
        let state = state();
        if !state.is_released(thread_id) {
            return Ok(());
        }
        state.released.get(thread_id).cloned().unwrap_or_default()
    };
    if let Some(outcome) = opening(thread_id).await {
        return outcome;
    }
    open_alone(thread_id, config).await
}

fn config_key(config: &Value, with_model: bool) -> Result<Value, Failure> {
    let mut compared = record(Some(config));
    compared.shift_remove("writeAreas");
    helper(
        "threadConfigKey",
        json!({ "config": compared, "withModel": with_model }),
    )
}

enum Resumed {
    Kept,
    Restart(u64),
    Open,
}

fn resume_step(thread_id: &str, config: &Value) -> Result<Resumed, Failure> {
    let mut state = state();
    let Some(key) = state.key_of(thread_id) else {
        return Ok(Resumed::Open);
    };
    let Some(runtime) = state.runtimes.get_mut(&key) else {
        return Ok(Resumed::Open);
    };
    let same = config_key(&runtime.config, true)? == config_key(config, true)?;
    if !same && runtime.turn.is_some() {
        return Err(Failure::localized(
            "failed",
            "error.provider.claudeTurnActive",
            json!({}),
        ));
    }
    if same || config_key(&runtime.config, false)? == config_key(config, false)? {
        runtime.config["writeAreas"] = config["writeAreas"].clone();
        return Ok(Resumed::Kept);
    }
    state.restarts += 1;
    wire::log(
        "info",
        "Restarting a Claude query.",
        json!({ "reason": "configuration-change", "count": state.restarts }),
    );
    Ok(Resumed::Restart(key))
}

fn thread_config(params: &Value) -> Result<Value, Failure> {
    let request = json!({
        "params": params,
        "cwd": required(params, "cwd")?,
        "computerUse": params["computerUse"] != false,
        "agentId": text(params, "openbotAgentId"),
    });
    helper_document("stateThreadConfig", request)
}

pub async fn resume(params: &Value) -> Result<Value, Failure> {
    let thread_id = required(params, "threadId")?;
    let config = thread_config(params)?;
    let known = helper("isUuid", json!({ "value": thread_id }))? == Value::Bool(true);
    if !known || state().missing.contains(thread_id) {
        return Err(Failure::thread("missingSession", thread_id));
    }
    let alone = state()
        .resumes
        .entry(thread_id.to_string())
        .or_default()
        .clone();
    let _alone = alone.lock().await;
    loop {
        opening(thread_id).await;
        match resume_step(thread_id, &config)? {
            Resumed::Kept => break,
            Resumed::Restart(key) => close_thread(key, thread_id).await,
            Resumed::Open => {
                if state().openings.contains_key(thread_id) {
                    continue;
                }
                open_alone(thread_id, config.clone()).await?;
                break;
            }
        }
    }
    Ok(json!({ "thread": { "id": thread_id } }))
}

pub async fn start(params: &Value) -> Result<Value, Failure> {
    let thread_id = wire::random_uuid();
    start_thread(&thread_id, thread_config(params)?, false, None).await?;
    Ok(json!({ "thread": { "id": thread_id } }))
}

pub async fn release(params: &Value) -> Result<Value, Failure> {
    let thread_id = required(params, "threadId")?;
    let key = {
        let mut state = state();
        state.released.remove(thread_id);
        state.lost.remove(thread_id);
        state.sandboxless.remove(thread_id);
        if !flag(params, "keepContext") {
            turn_context("forget", thread_id);
            state.taken_prompts.remove(thread_id);
        }
        state.key_of(thread_id)
    };
    if let Some(key) = key {
        close_thread(key, thread_id).await;
    }
    Ok(Value::Null)
}

fn transcript_parent(host: &Arc<Host>, thread_id: &str, cwd: &Value, uuid: &str) -> Option<String> {
    let provider = host.provider_environment(false);
    let environment = record(host.fields.get("cliEnvironment"));
    let transcript = logic::transcript_path(json!({
        "t": thread_id,
        "c": cwd,
        "d": provider.get("CLAUDE_CONFIG_DIR"),
        "n": provider.get("CLAUDE_CODE_PROJECT_DIR_NAME"),
        "h": host.text("homeDirectory"),
        "ce": environment.get("CLAUDE_CONFIG_DIR"),
        "pe": environment.get("CLAUDE_CODE_PROJECT_DIR_NAME"),
    }))
    .ok()??;
    files::transcript_parent(Path::new(&transcript), uuid)
}

pub async fn revert(params: &Value) -> Result<Value, Failure> {
    let thread_id = required(params, "threadId")?;
    let turn_id = required(params, "beforeTurnId")?;
    let key = state().require(thread_id)?;
    for _ in 0..SETTLE_CHECKS {
        let active = state().turn_mut(key).is_some_and(|turn| turn.id == turn_id);
        if !active {
            break;
        }
        tokio::task::yield_now().await;
    }
    let (host, cwd, prompt) = {
        let mut state = state();
        let prompt = state.runtimes.get(&key).and_then(|runtime| {
            let refused = runtime.refused_turn.as_ref()?;
            (refused.turn_id == turn_id && runtime.turn.is_none() && runtime.persists())
                .then(|| (refused.prompt_uuid.clone(), runtime.config["cwd"].clone()))
        });
        let Some((prompt, cwd)) = prompt else {
            return Err(Failure::plain("Claude has no refused message to drop."));
        };
        if state
            .runtimes
            .get(&key)
            .is_some_and(Runtime::holds_background_work)
        {
            return Err(Failure::plain(
                "Claude keeps the refused message while background work runs.",
            ));
        }
        state.release(key);
        (state.host.clone(), cwd, prompt)
    };
    wait_closed(thread_id).await;
    let parent = transcript_parent(&host, thread_id, &cwd, &prompt);
    if let Some(parent) = &parent {
        let drop = json!({ "resumeSessionAt": parent, "resumeDropsTurn": prompt });
        if let Some(directory) = host.state_directory() {
            files::save_turn_drop(&directory, thread_id, &drop);
        }
        state().drops.insert(thread_id.to_string(), drop);
    }
    wake(thread_id).await?;
    if !state().drops.contains_key(thread_id) {
        return Err(Failure::plain(if parent.is_none() {
            "Claude has no earlier entry for the refused message."
        } else {
            "Claude did not accept the drop of the refused message."
        }));
    }
    turn_context("resend", thread_id);
    Ok(json!({}))
}
