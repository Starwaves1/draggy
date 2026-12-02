//! The macOS backend: a VM booted by Apple's Virtualization framework. The framework needs an entitlement, so the
//! launcher (`draggy-sandbox --vz`, app/sandbox) runs it as a child and core holds no unsafe code.

use std::fs::{DirBuilder, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::net::UnixStream;
use tokio::task::JoinHandle;

use super::{ExecOutput, ExecRequest, Sandbox, SandboxError, VmConfig, guest_request, wire};
use crate::spawn::{self, CancelToken, CaptureLimits, Child};

const AGENT: &str = include_str!("agent.py");
const AGENT_PORT: u32 = 1100;
const BOOT_TIMEOUT: Duration = Duration::from_secs(20);
/// Enough of the VM's console to explain a failed boot.
const LOG_TAIL: usize = 4096;
/// How long a failed start waits for the launcher's output pipes to close.
const LOG_WAIT: Duration = Duration::from_secs(2);
/// Names a start tries before giving up, when someone else keeps taking them.
const DIR_TRIES: u32 = 1000;

static NEXT_VM: AtomicU32 = AtomicU32::new(0);

/// Where the pieces come from. Nothing ships them yet, so the caller names each one. With the network on, the guest
/// reaches the internet, the LAN and host services bound to all interfaces; only the host's loopback is out of reach.
#[derive(Clone, Debug)]
pub struct VzConfig {
    pub vm: VmConfig,
    /// The `draggy-sandbox` launcher, signed with app/sandbox/vz.entitlements.
    pub launcher: PathBuf,
    /// An arm64 Linux kernel `Image`.
    pub kernel: PathBuf,
    /// The initramfs whose `/init` mounts the root disk and runs the agent.
    pub initramfs: PathBuf,
    /// The sandbox image as an ext4 file. A writable disk must not be shared by two VMs at once.
    pub root_disk: PathBuf,
    /// A writable disk keeps whatever a run leaves on it for every VM that boots it later, so it is per-project state.
    /// A disk that has been booted writable does not attach read-only again, because no VM unmounts it cleanly.
    pub root_read_only: bool,
}

pub struct VzSandbox {
    child: Child,
    dir: PathBuf,
    socket: PathBuf,
}

impl Sandbox for VzSandbox {
    type Config = VzConfig;

    async fn start(config: VzConfig) -> Result<Self, SandboxError> {
        let boot = |error: io::Error| SandboxError::Boot(error.to_string());
        let dir = make_dir().map_err(boot)?;
        let agent_dir = dir.join("agent");
        let socket = dir.join("agent.sock");
        let log = Arc::new(Mutex::new(String::new()));
        let spec = serde_json::json!({
            "kernel": config.kernel,
            "initramfs": config.initramfs,
            "root_disk": config.root_disk,
            "root_read_only": config.root_read_only,
            "vcpus": config.vm.vcpus,
            "ram_mib": config.vm.ram_mib,
            "project": config.vm.project,
            "agent_dir": agent_dir,
            "socket": socket,
            "port": AGENT_PORT,
            "net": config.vm.network,
        })
        .to_string();
        let mut child = match spawn_launcher(&config.launcher, &spec) {
            Ok(child) => child,
            Err(error) => {
                let _ = std::fs::remove_dir_all(&dir);
                return Err(boot(error));
            }
        };
        let drains = drain(&mut child, &log);
        let mut vm = Self { child, dir, socket };
        let started = Instant::now();
        while started.elapsed() < BOOT_TIMEOUT {
            if let Ok(Some(status)) = vm.child.try_wait() {
                // The launcher can exit before its last words are read, so the pipes must close first.
                let tail = tail(drains, &log).await;
                return Err(SandboxError::Boot(format!(
                    "the VM exited with {status}: {tail}"
                )));
            }
            if vm.ping().await.is_ok() {
                return Ok(vm);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        vm.stop().await;
        let tail = tail(drains, &log).await;
        Err(SandboxError::Boot(format!(
            "the guest agent did not answer: {tail}"
        )))
    }

    async fn exec(
        &self,
        request: &ExecRequest,
        cancel: &CancelToken,
        limits: CaptureLimits,
    ) -> Result<ExecOutput, SandboxError> {
        let output = request.output.as_ref();
        let request = guest_request(request)?;
        let stream = UnixStream::connect(&self.socket)
            .await
            .map_err(SandboxError::Agent)?;
        wire::run(stream, &request, output, cancel, limits).await
    }

    async fn stop(mut self) {
        // The framework's VM process ends with the launcher, a few seconds later when the network is on.
        if let Some(pid) = self.child.id() {
            spawn::kill_tree(pid, false).await;
        }
        let _ = self.child.wait().await;
    }
}

impl VzSandbox {
    async fn ping(&self) -> io::Result<()> {
        // The launcher accepts before the guest listens, so only an answer proves the agent is up.
        let mut stream = UnixStream::connect(&self.socket).await?;
        tokio::time::timeout(Duration::from_millis(500), wire::ping(&mut stream))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
    }

    /// The launcher's pid, for tests that check nothing outlives a stop.
    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }
}

impl Drop for VzSandbox {
    fn drop(&mut self) {
        // The child kills itself on drop; only the share folder and socket are left to remove.
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A new folder only this user can open, holding the agent. A name that exists is skipped, never reused, because
/// whoever can write the temp folder may have made it.
fn make_dir() -> io::Result<PathBuf> {
    for _ in 0..DIR_TRIES {
        let dir = std::env::temp_dir().join(format!(
            "draggy-vm-{}-{}",
            spawn::current_pid(),
            NEXT_VM.fetch_add(1, Ordering::Relaxed)
        ));
        match DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
        let agent = || -> io::Result<()> {
            std::fs::set_permissions(&dir, Permissions::from_mode(0o700))?;
            std::fs::create_dir(dir.join("agent"))?;
            // The guest's /init sets up DNS when the network is on, so only the agent is shared.
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dir.join("agent").join("agent.py"))?
                .write_all(AGENT.as_bytes())
        };
        return match agent() {
            Ok(()) => Ok(dir),
            Err(error) => {
                let _ = std::fs::remove_dir_all(&dir);
                Err(error)
            }
        };
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "every name for the VM's temp folder is taken",
    ))
}

fn spawn_launcher(program: &Path, spec: &str) -> io::Result<Child> {
    let child = spawn::hidden_command(program, &["--vz", spec], |_| {}).spawn()?;
    spawn::adopt(child.id());
    Ok(child)
}

/// Output must be drained, or a full pipe stalls the process.
fn drain(child: &mut Child, log: &Arc<Mutex<String>>) -> Vec<JoinHandle<()>> {
    let mut drains = Vec::new();
    if let Some(pipe) = child.stdout.take() {
        drains.push(tokio::spawn(keep_tail(pipe, log.clone())));
    }
    if let Some(pipe) = child.stderr.take() {
        drains.push(tokio::spawn(keep_tail(pipe, log.clone())));
    }
    drains
}

/// The console tail once both pipes have closed, or after LOG_WAIT if something else still holds them.
async fn tail(drains: Vec<JoinHandle<()>>, log: &Mutex<String>) -> String {
    let _ = tokio::time::timeout(LOG_WAIT, async {
        for drain in drains {
            let _ = drain.await;
        }
    })
    .await;
    log.lock().map(|text| text.clone()).unwrap_or_default()
}

async fn keep_tail<R: AsyncRead + Unpin>(mut pipe: R, log: Arc<Mutex<String>>) {
    let mut buffer = vec![0u8; 8192];
    while let Ok(count) = pipe.read(&mut buffer).await {
        if count == 0 {
            break;
        }
        if let Ok(mut text) = log.lock() {
            text.push_str(&String::from_utf8_lossy(&buffer[..count]));
            if text.len() > LOG_TAIL {
                let mut cut = text.len() - LOG_TAIL;
                while !text.is_char_boundary(cut) {
                    cut += 1;
                }
                text.drain(..cut);
            }
        }
    }
}
