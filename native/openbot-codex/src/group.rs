#[cfg(unix)]
mod system {
    use std::time::Duration;
    use tokio::time;

    const CHECK_INTERVAL: Duration = Duration::from_millis(25);
    const TERMINATE_WAIT: Duration = Duration::from_secs(2);

    fn signal(leader: Option<u32>, signal: i32) -> bool {
        leader.is_some_and(|leader| unsafe { libc::kill(-(leader as i32), signal) } == 0)
    }

    pub async fn terminate(leader: Option<u32>) {
        signal(leader, libc::SIGTERM);
    }

    pub async fn kill(leader: Option<u32>) {
        signal(leader, libc::SIGKILL);
    }

    pub async fn end_remaining(leader: Option<u32>) {
        if !signal(leader, libc::SIGTERM) {
            return;
        }
        let empty = async {
            while signal(leader, 0) {
                time::sleep(CHECK_INTERVAL).await;
            }
        };
        if time::timeout(TERMINATE_WAIT, empty).await.is_err() {
            signal(leader, libc::SIGKILL);
        }
    }
}

#[cfg(windows)]
mod system {
    use std::process::Stdio;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub async fn terminate(leader: Option<u32>) {
        let Some(leader) = leader else { return };
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
        let _ = tokio::process::Command::new(format!("{root}\\System32\\taskkill.exe"))
            .args(["/PID", &leader.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
    }

    pub async fn kill(leader: Option<u32>) {
        terminate(leader).await;
    }

    pub async fn end_remaining(_: Option<u32>) {}
}

pub use system::{end_remaining, kill, terminate};
