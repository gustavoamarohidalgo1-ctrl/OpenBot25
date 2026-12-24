use crate::engine::{Host, NOT_RUNNING, State, state};
use crate::files;
use crate::launch::{self, SdkServers};
use crate::logic::{helper, pure};
use crate::process::{Cli, Launch, command_for};
use crate::wire::{self, Failure, flag, notify, now_ms, text};
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::time::timeout;

const SHORTEST_ACCOUNT_LIMIT: u64 = 20_000;
const LARGEST_STATUS: u64 = 64 * 1024;

struct StatusRun {
    stdout: String,
    failure: Option<Failure>,
}

async fn collect(output: Option<impl AsyncReadExt + Unpin>) -> String {
    let mut bytes = Vec::new();
    if let Some(output) = output {
        let _ = output.take(LARGEST_STATUS).read_to_end(&mut bytes).await;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

async fn run_status(host: &Host, on_api_key: bool, limit: Duration) -> Result<StatusRun, Failure> {
    let environment: Vec<(String, String)> = host
        .cli_environment(on_api_key)
        .into_iter()
        .filter_map(|(name, value)| Some((name, value.as_str()?.to_string())))
        .collect();
    let args = ["auth", "status", "--json"].map(str::to_string);
    let (command, args, verbatim) =
        launch::spawn_target(host.text("executable"), &args, &environment)?;
    let status = Launch {
        command,
        args,
        verbatim,
        cwd: String::new(),
        env: environment,
    };
    let Launch { command, args, .. } = &status;
    let mut child = match command_for(&status).stdin(Stdio::null()).spawn() {
        Ok(child) => child,
        Err(error) => {
            return Ok(StatusRun {
                stdout: String::new(),
                failure: Some(Failure::plain(format!("spawn {command} failed: {error}"))),
            });
        }
    };
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let finished = timeout(limit, async {
        tokio::join!(collect(stdout), collect(stderr), child.wait())
    })
    .await;
    let Ok((stdout, stderr, status)) = finished else {
        return Err(Failure::text("timeout", "account/read"));
    };
    let failure = (!status.is_ok_and(|status| status.success())).then(|| {
        Failure::plain(format!(
            "Command failed: {command} {}\n{stderr}",
            args.join(" ")
        ))
    });
    Ok(StatusRun { stdout, failure })
}

fn keep_sign_in(host: &Host, status: &Value) {
    let key = host.sign_in_key();
    notify(
        "openbot/claude/auth",
        json!({ "key": key, "status": status }),
    );
    state().sign_ins.insert(key, status.clone());
}

async fn sign_in_status(host: &Host, on_api_key: bool, limit: Duration) -> Result<Value, Failure> {
    let run = run_status(host, on_api_key, limit).await?;
    let parsed = pure("parseAuthStatus", json!({ "stdout": run.stdout }))?;
    let signed_out = parsed.get("loggedIn") == Some(&Value::Bool(false));
    if parsed.is_object() && (run.failure.is_none() || signed_out) {
        if !on_api_key {
            keep_sign_in(host, &parsed);
        }
        return Ok(parsed);
    }
    if let Some(failure) = run.failure {
        return Err(failure);
    }
    wire::warn(
        "Claude exited signed in with an unreadable sign-in status.",
        json!({ "outputLength": run.stdout.encode_utf16().count() }),
    );
    let known = if on_api_key {
        None
    } else {
        state().sign_ins.get(&host.sign_in_key()).cloned()
    };
    Ok(known
        .filter(|status| flag(status, "loggedIn"))
        .unwrap_or_else(|| json!({ "loggedIn": true })))
}

fn bills_own_key(host: &Host, status: &Value) -> bool {
    let gate = helper("billsOwnApiKeyGate", json!({ "status": status }));
    if gate.ok() != Some(Value::Bool(true)) {
        return false;
    }
    let filled = |value: Option<&Value>| {
        value
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty())
    };
    let environment = host.cli_environment(false);
    if filled(host.provider_environment(false).get("ANTHROPIC_API_KEY"))
        || filled(environment.get("ANTHROPIC_BASE_URL"))
    {
        return false;
    }
    let directory = environment
        .get("CLAUDE_CONFIG_DIR")
        .and_then(Value::as_str)
        .filter(|directory| !directory.is_empty())
        .map_or_else(
            || PathBuf::from(host.text("homeDirectory")).join(".claude"),
            PathBuf::from,
        );
    let settings = files::read_settings(&directory.join("settings.json"));
    !settings
        .get("env")
        .is_some_and(|env| filled(env.get("ANTHROPIC_BASE_URL")))
}

pub async fn read(params: &Value) -> Result<Value, Failure> {
    let host = state().host.clone();
    let asked = params["timeoutMs"].as_u64().unwrap_or_default();
    let limit = Duration::from_millis(asked.max(SHORTEST_ACCOUNT_LIMIT));
    let mut status = match params
        .get("storedSignIn")
        .filter(|status| status.is_object())
    {
        Some(stored) => {
            keep_sign_in(&host, stored);
            stored.clone()
        }
        None => sign_in_status(&host, false, limit).await?,
    };
    let uses_fallback = !flag(&status, "loggedIn") && host.optional("fallbackApiKey").is_some();
    if uses_fallback {
        status = sign_in_status(&host, true, limit).await?;
    }
    let signed_in = flag(&status, "loggedIn");
    let on_api_key = uses_fallback && signed_in;
    let cli_api_key = signed_in && !on_api_key && bills_own_key(&host, &status);
    {
        let mut state = state();
        state.on_api_key = on_api_key;
        state.cli_api_key = cli_api_key;
        state.account_read = true;
    }
    helper(
        "accountResponse",
        json!({ "status": status, "onApiKey": on_api_key, "cliApiKey": cli_api_key }),
    )
}

struct Probe {
    cli: Arc<Cli>,
    settings_file: Option<PathBuf>,
}

impl Probe {
    fn open() -> Result<Self, Failure> {
        let (host, on_api_key) = {
            let state = state();
            (state.host.clone(), state.on_api_key)
        };
        let user_setup = host.user_setup();
        let settings = if user_setup {
            json!({})
        } else {
            let base_url = host
                .provider_environment(false)
                .get("ANTHROPIC_BASE_URL")
                .and_then(Value::as_str)
                .is_some_and(|url| !url.is_empty());
            files::sign_in_settings(&host.config_directory(), base_url)?
        };
        let directory = host
            .state_directory()
            .filter(|_| settings.as_object().is_some_and(|kept| !kept.is_empty()));
        let settings_file = directory.and_then(|directory| {
            files::write_scratch(&directory, "claude-settings", "probe", &settings)
                .inspect_err(|error| {
                    wire::warn(
                        "Claude checks its models and usage without the sign-in settings.",
                        json!({ "error": error.to_string() }),
                    );
                })
                .ok()
        });
        let environment = pure(
            "clientLabels",
            json!({ "environment": host.cli_environment(on_api_key) }),
        )?;
        let mut options = Map::new();
        for (name, value) in [
            ("cwd", host.fields["cwd"].clone()),
            (
                "settingSources",
                if user_setup {
                    json!(["user", "project", "local"])
                } else {
                    json!([])
                },
            ),
            ("strictMcpConfig", json!(true)),
            ("persistSession", json!(false)),
            ("env", environment),
        ] {
            options.insert(name.to_string(), value);
        }
        if let Some(file) = &settings_file {
            options.insert("settings".to_string(), json!(file.to_string_lossy()));
        }
        let sdk = SdkServers { names: Vec::new() };
        let launched = launch::launch(host.text("executable"), &options, &Map::new(), &sdk)?;
        let initialize = launch::initialize(&options, None, &sdk);
        Ok(Self {
            cli: Cli::launch(&launched, initialize, drop),
            settings_file,
        })
    }

    async fn within<T>(
        &self,
        limit: Option<u64>,
        method: &str,
        work: impl Future<Output = Result<T, Failure>>,
    ) -> Result<T, Failure> {
        match limit {
            None => work.await,
            Some(limit) => timeout(Duration::from_millis(limit), work)
                .await
                .unwrap_or_else(|_| Err(Failure::text("timeout", method))),
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let cli = self.cli.clone();
        let settings_file = self.settings_file.take();
        tokio::spawn(async move {
            cli.close().await;
            if let Some(file) = settings_file {
                files::remove(&file);
            }
        });
    }
}

pub async fn models(params: &Value) -> Result<Value, Failure> {
    let probe = Probe::open()?;
    let started = probe
        .within(
            params["timeoutMs"].as_u64(),
            "model/list",
            probe.cli.initialized(),
        )
        .await?;
    let plan = helper(
        "listModelsPlan",
        json!({ "discovered": started.get("models").cloned().unwrap_or_else(|| json!([])) }),
    )?;
    let mut state = state();
    if !state.running {
        return Err(Failure::plain(NOT_RUNNING));
    }
    state.replace_models(&plan);
    let listed = wire::strings(plan.get("listed"));
    notify("openbot/claude/listed", json!({ "models": listed }));
    state.listed_models.extend(listed);
    Ok(json!({ "data": plan["models"] }))
}

pub async fn usage(params: &Value) -> Result<Value, Failure> {
    let probe = Probe::open()?;
    let usage = probe
        .within(
            params["timeoutMs"].as_u64(),
            "account/rateLimits/read",
            probe
                .cli
                .control(json!({ "subtype": "get_usage", "skip_behaviors": true })),
        )
        .await?;
    if flag(&usage, "rate_limits_available") && !usage["rate_limits"].is_object() {
        return Err(Failure::plain("Claude could not read the plan usage."));
    }
    let mut limits = helper(
        "claudeRateLimits",
        json!({ "value": usage, "model": text(params, "model"), "nowMs": now_ms() }),
    )?;
    let started = probe.cli.initialized().await.unwrap_or_default();
    let email = helper("signedInEmail", json!({ "value": started })).unwrap_or_default();
    if let (Some(fields), Some(email)) = (limits.as_object_mut(), email.as_str())
        && !email.is_empty()
    {
        fields.insert("signedInEmail".to_string(), json!(email));
    }
    Ok(limits)
}

pub fn seed(params: &Value) {
    let mut state = state();
    if let Some(sign_ins) = params.get("signIns").and_then(Value::as_object) {
        state.sign_ins.extend(
            sign_ins
                .iter()
                .map(|(key, status)| (key.clone(), status.clone())),
        );
    }
    state
        .listed_models
        .extend(wire::strings(params.get("listedModels")));
}

fn pairs(plan: &Value, name: &str) -> Vec<(String, Value)> {
    plan[name]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|pair| Some((pair.get(0)?.as_str()?.to_string(), pair.get(1)?.clone())))
        .collect()
}

impl State {
    pub fn replace_models(&mut self, plan: &Value) {
        self.capabilities = pairs(plan, "effortCapabilities").into_iter().collect();
        self.sdk_values = pairs(plan, "sdkValues")
            .into_iter()
            .filter_map(|(model, value)| Some((model, value.as_str()?.to_string())))
            .collect();
    }
}
