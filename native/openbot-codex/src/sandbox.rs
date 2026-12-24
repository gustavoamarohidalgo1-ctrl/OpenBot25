use crate::diagnostics::linux_sandbox_failure;
use crate::process::Launch;
use crate::schema::TurnKey;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::time;

const PROBE_WAIT: Duration = Duration::from_secs(10);
const OUTPUT_LIMIT: u64 = 64 * 1024;

pub enum Probe {
    Unknown,
    Running(Vec<TurnKey>),
    Working,
    Failing,
}

pub async fn probe(launch: &Launch, folder: &str) -> Probe {
    let Ok(Some(output)) = time::timeout(PROBE_WAIT, run(launch, folder)).await else {
        return Probe::Unknown;
    };
    match linux_sandbox_failure(&output) {
        Some(line) => {
            eprintln!(
                "The Codex command sandbox does not work here: {}",
                line.trim()
            );
            Probe::Failing
        }
        None => Probe::Working,
    }
}

async fn run(launch: &Launch, folder: &str) -> Option<String> {
    let args = ["sandbox", "--", "/bin/true"].map(str::to_owned);
    let mut child = launch
        .command(&args)
        .env_clear()
        .envs(launch.environment.iter().rev())
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut stderr = child.stderr.take()?;
    let mut output = Vec::new();
    let _ = (&mut stderr)
        .take(OUTPUT_LIMIT)
        .read_to_end(&mut output)
        .await;
    let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
    child.wait().await.ok()?;
    Some(String::from_utf8_lossy(&output).into_owned())
}
