//! Process-tree lifecycle helpers for cancellable agent/runtime commands.
//!
//! `kill_on_drop` only targets the direct child. Agent commands routinely
//! launch shells, MCP servers and exporters, so every cancellable root gets a
//! dedicated process group and a drop guard that also terminates descendants.

use tokio::process::{Child, Command};
use tokio::time::{timeout, Duration};

pub(crate) fn isolate(command: &mut Command) {
    command.kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
}

#[derive(Debug)]
pub(crate) struct ProcessTreeGuard {
    pid: Option<u32>,
}

impl ProcessTreeGuard {
    pub(crate) fn for_child(child: &Child) -> Self {
        Self { pid: child.id() }
    }

    pub(crate) fn disarm(&mut self) {
        self.pid = None;
    }

    pub(crate) async fn terminate(&mut self, child: &mut Child) {
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            signal_group(pid, libc::SIGTERM);
            let root_exited = matches!(
                timeout(Duration::from_millis(750), child.wait()).await,
                Ok(Ok(_))
            );
            // The root can exit before descendants. Address the group once
            // more so exporters, shells and MCP children cannot survive it.
            signal_group(pid, libc::SIGKILL);
            if !root_exited {
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
            self.disarm();
            return;
        }

        let _ = child.kill().await;
        let _ = child.wait().await;
        self.disarm();
    }
}

impl Drop for ProcessTreeGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            // Drop is the cancellation path: it cannot await a grace period.
            signal_group(pid, libc::SIGKILL);
        }
    }
}

#[cfg(unix)]
fn signal_group(pid: u32, signal: libc::c_int) {
    // Negative pid targets only the isolated group created by `isolate`.
    let _ = unsafe { libc::kill(-(pid as i32), signal) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, BufReader};

    #[test]
    fn guard_can_be_disarmed_after_normal_exit() {
        let mut guard = ProcessTreeGuard { pid: Some(42) };
        guard.disarm();
        assert!(guard.pid.is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn isolated_child_owns_a_process_group_and_is_reaped() {
        let mut command = Command::new("sh");
        command
            .args(["-c", "ps -o pgid= -p $$; exec sleep 30"])
            .stdout(std::process::Stdio::piped());
        isolate(&mut command);
        let mut child = command.spawn().expect("spawn isolated child");
        let pid = child.id().expect("child pid");
        let stdout = child.stdout.take().expect("stdout");
        let mut lines = BufReader::new(stdout).lines();
        let reported_group = lines
            .next_line()
            .await
            .expect("read pid")
            .expect("pid line")
            .trim()
            .parse::<u32>()
            .expect("numeric pid");
        assert_eq!(reported_group, pid);

        let mut guard = ProcessTreeGuard::for_child(&child);
        guard.terminate(&mut child).await;
        assert!(child.try_wait().expect("wait state").is_some());
    }
}
