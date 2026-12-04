//! The Windows backend: a WSL container from the sandbox image, driven by WSL's `wslc` CLI, one `wslc exec` per run.
//! It has no network device; network on adds `relay.py`, which carries guest 127.0.0.1:3128 to `proxy::serve`.
//! A project keeps its container, stopped between uses, so what commands installed stays; the image stays its
//! read-only base. Nothing in the container has more rights than a command: WSL's runtime makes the mounts outside it.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::git_guard::{self, GitShare};
use super::layer::{Held, Image, ProjectLayer};
use super::proxy::{self, Policy, SystemResolver};
use super::{
    ExecOutput, ExecRequest, GUEST_PROJECT, LiveStream, PROXY_ENV, Sandbox, SandboxError, VmConfig,
    decode_split, guest_request, mux, wire,
};
use crate::spawn::{self, CancelToken, Capture, CaptureLimits, Child, Stream};

/// Called by full path: a process started before WSL was installed still has the PATH from before.
#[cfg(not(test))]
static WSLC: LazyLock<PathBuf> = LazyLock::new(wslc_path);
/// Where the tests that start a sandbox put their fake.
#[cfg(test)]
static WSLC: LazyLock<PathBuf> = LazyLock::new(|| {
    std::env::temp_dir()
        .join(format!("draggy-fake-wslc-{}", std::process::id()))
        .join("wslc.exe")
});
/// Where a worktree's repository appears in the container.
const GUEST_GIT: &str = "/mnt/git";
/// Where the relay listens in the guest; commands use `http://127.0.0.1:3128` as their proxy.
pub const PROXY_PORT: u16 = 3128;
/// The pause before a relay that exited is started again, so a guest that keeps killing it cannot spin the host.
const RELAY_RESTART: Duration = Duration::from_secs(1);
const RELAY_READY: Duration = Duration::from_secs(30);
/// Marks every process of one run, so a cancel finds the run's children too.
const RUN_MARK: &str = "DRAGGY_RUN";
/// PID 1 reaps orphans, so a killed run leaves no zombies behind.
const INIT: &str =
    "import os,time\nwhile True:\n try: os.wait()\n except ChildProcessError: time.sleep(1)";
/// The command comes on stdin, which has no length limit unlike the Windows command line, and runs with no input.
const RUN: &str = r#"c=$(cat) && exec /bin/sh -c "$c" </dev/null"#;
/// Kills every process that carries the run's mark, again until none is left, because a dying shell may fork.
/// A command that clears its environment loses the mark, so it outlives cancel and dies at stop.
const KILL: &str = r#"while :; do n=0; for p in /proc/[0-9]*; do grep -qxz "DRAGGY_RUN=$1" "$p/environ" 2>/dev/null && kill -9 "${p#/proc/}" 2>/dev/null && n=1; done; [ $n = 0 ] && break; done"#;
/// Names a project's kept container; the rest is its project's key and when its record was made.
const KEPT_PREFIX: &str = "draggy-project-";
/// A hash of the settings a kept container was made with, so one made otherwise is made anew.
const SPEC_LABEL: &str = "draggy.spec";
/// How long a start waits for this process's own cleanup of the project's container, as after a dropped start.
const CLEANUP_WAIT: Duration = Duration::from_secs(60);

fn wslc_path() -> PathBuf {
    wsl_dir().join("wslc.exe")
}

/// %ProgramFiles%\WSL, where WSL 3 installs `wsl.exe` and `wslc.exe`.
pub fn wsl_dir() -> PathBuf {
    wsl_dir_in(std::env::var_os("ProgramFiles"))
}

fn wsl_dir_in(program_files: Option<std::ffi::OsString>) -> PathBuf {
    program_files
        .map_or_else(|| PathBuf::from(r"C:\Program Files"), PathBuf::from)
        .join("WSL")
}

/// How long one wslc call may take. Its first call after WSL's VM stopped boots it, 10 to 40 s on a busy machine.
pub const ANSWER: Duration = Duration::from_secs(90);
/// WSL's VM stops about 30 s after its last call, and a boot slowed by load then fails with one of these error codes.
const BOOT_FAILED: [&str; 2] = ["E_FAIL", "ERROR_TIMEOUT"];
/// Calls in all for one whose boot failed. On a test machine with every core busy, up to six boots in a row failed.
pub(super) const TRIES: u32 = 5;
/// Measured: a boot within 5 s of the last VM's stop worked 10 of 59 times, one 5 to 30 s later 30 of 52.
const RETRY_PAUSE: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 10 });

static NEXT_VM: AtomicU32 = AtomicU32::new(0);
/// WSL 3.0.5 fails some of several `wslc run` calls with bind mounts that start at once (E_UNEXPECTED).
static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Clone, Debug)]
pub struct WslcConfig {
    pub vm: VmConfig,
    /// The imported sandbox image, for example `draggy-sandbox:trixie`.
    pub image: String,
    /// The project's kept container, or None for one removed at stop, as for a chat without a project.
    pub kept: Option<Kept>,
}

/// Where a project's kept container is recorded, and the image it is made on now.
#[derive(Clone, Debug)]
pub struct Kept {
    pub layer: ProjectLayer,
    pub image: Image,
}

impl AsRef<VmConfig> for WslcConfig {
    fn as_ref(&self) -> &VmConfig {
        &self.vm
    }
}

pub struct WslcSandbox {
    name: String,
    runs: AtomicU32,
    stopped: bool,
    /// Keeps the relay running while the network is on.
    relay: Option<JoinHandle<()>>,
    relay_pid: Arc<AtomicU32>,
    /// Holds a worktree's pointer copy while the container has it mounted.
    _pointer: Option<HostDir>,
    /// A kept container's lock, held while it runs; None for a container removed at stop.
    kept: Option<Held>,
}

impl Sandbox for WslcSandbox {
    type Config = WslcConfig;
    const ONE_PER_PROJECT: bool = true;

    async fn start(config: WslcConfig) -> Result<Self, SandboxError> {
        let boot = |error: io::Error| SandboxError::Boot(error.to_string());
        let (name, kept, pointer_dir, new) = match &config.kept {
            Some(kept) => {
                let (name, held, new) = open_kept(kept, &config.vm.project).await?;
                (name, Some(held), kept.layer.folder().join("pointer"), new)
            }
            None => {
                let name = format!(
                    "draggy-{}-{}",
                    spawn::current_pid(),
                    NEXT_VM.fetch_add(1, Ordering::Relaxed)
                );
                let dir = std::env::temp_dir().join(&name);
                (name, None, dir, true)
            }
        };
        let git = git_guard::inspect(&config.vm.project).map_err(SandboxError::Boot)?;
        let pointer = match git.as_ref().and_then(|git| git.worktree.as_deref()) {
            Some(inner) => {
                let text = format!("gitdir: {}\n", guest_path(GUEST_GIT, inner));
                Some(HostDir::with_pointer(pointer_dir, &text).map_err(boot)?)
            }
            None => None,
        };
        let volumes = match &git {
            Some(git) => {
                let project = config.vm.project.canonicalize().map_err(boot)?;
                let pointer = pointer.as_ref().map(HostDir::pointer);
                git_volumes(git, &project, pointer.as_deref())?
            }
            None => Vec::new(),
        };
        // Until `Self` owns the name, a boot dropped by Stop or a time limit ends what wslc may have started.
        let mut started = RunGuard {
            args: Some(end_args(&name, kept.is_some())),
            held: kept,
            calls: None,
        };
        // A killed wslc still finishes its work in WSL, so the calls run on their own and the guard waits for them.
        let calls = if started.held.is_some() {
            let (args, name) = (create_args(&name, &config, &volumes)?, name.clone());
            tokio::spawn(async move {
                let _one_at_a_time = STARTING.lock().await;
                open_container(WSLC.as_path(), &name, &args).await
            })
        } else {
            let args = start_args(&name, &config, &volumes)?;
            tokio::spawn(async move {
                let _one_at_a_time = STARTING.lock().await;
                match call(WSLC.as_path(), &args, ANSWER).await {
                    Ok(output) if output.status.success() => Ok(false),
                    // A failed `wslc run` can still leave the container running; the guard removes it.
                    Ok(output) => Err(SandboxError::Boot(failure(&output.stderr))),
                    Err(error) => Err(SandboxError::Boot(error)),
                }
            })
        };
        let done = started.calls.insert(calls).await;
        // Taken before the result is looked at, so a failed start's guard never polls the ended task again.
        started.calls = None;
        let fresh = done.map_err(|error| SandboxError::Boot(error.to_string()))??;
        if let Some(kept) = config.kept.as_ref().filter(|_| fresh && !new) {
            kept.layer.mark_fresh();
        }
        started.args = None;
        let kept = started.held.take();
        let mut sandbox = Self {
            name,
            runs: AtomicU32::new(0),
            stopped: false,
            relay: None,
            relay_pid: Arc::new(AtomicU32::new(0)),
            _pointer: pointer,
            kept,
        };
        if config.vm.network {
            let relay = start_relay(&sandbox.name)
                .await
                .map_err(|error| SandboxError::Boot(format!("the network relay: {error}")))?;
            let (name, pid) = (sandbox.name.clone(), sandbox.relay_pid.clone());
            sandbox.relay = Some(tokio::spawn(keep_relay(relay, name, pid)));
        }
        Ok(sandbox)
    }

    async fn exec(
        &self,
        request: &ExecRequest,
        cancel: &CancelToken,
        limits: CaptureLimits,
    ) -> Result<ExecOutput, SandboxError> {
        let guest = with_proxy(guest_request(request)?, self.relay.is_some());
        let run = self.runs.fetch_add(1, Ordering::Relaxed).to_string();
        let args = exec_args(&self.name, &guest, &run);
        let mut child = spawn::spawn_hidden_with_input(WSLC.as_path(), &args, |_| {})
            .map_err(SandboxError::Agent)?;
        // Killing wslc leaves the run going in the container, so a dropped exec kills it there.
        let mut guard = RunGuard {
            args: Some(kill_args(&self.name, &run)),
            held: None,
            calls: None,
        };
        if let Some(mut stdin) = child.stdin.take() {
            let command = request.command.clone();
            tokio::spawn(async move {
                let _ = stdin.write_all(command.as_bytes()).await;
                let _ = stdin.shutdown().await;
            });
        }
        let (Some(mut stdout_pipe), Some(mut stderr_pipe)) =
            (child.stdout.take(), child.stderr.take())
        else {
            return Err(SandboxError::Agent(io::Error::other(
                "wslc has no output pipes",
            )));
        };
        let mut sink = Sink::new(limits, request.output.as_ref());
        let (mut stdout_open, mut stderr_open) = (true, true);
        let mut stdout_buffer = vec![0u8; 8192];
        let mut stderr_buffer = vec![0u8; 8192];
        let (mut stdout_cut, mut stderr_cut) = (Vec::new(), Vec::new());
        while stdout_open || stderr_open {
            tokio::select! {
                read = read_some(&mut stdout_pipe, &mut stdout_buffer, &mut stdout_cut), if stdout_open => match read {
                    Some(text) => sink.push(Stream::Stdout, &text),
                    None => stdout_open = false,
                },
                read = read_some(&mut stderr_pipe, &mut stderr_buffer, &mut stderr_cut), if stderr_open => match read {
                    Some(text) => sink.push(Stream::Stderr, &text),
                    None => stderr_open = false,
                },
                () = cancel.cancelled() => {
                    // A client nobody reads blocks the session, so the kill below would wait behind it forever.
                    let _ = child.kill().await;
                    if let Some(args) = guard.args.take() {
                        let _ = spawn::exec_hidden(WSLC.as_path(), &args, |_| {}).await;
                    }
                    return Ok(sink.finish(None));
                }
            }
        }
        let status = child.wait().await.map_err(SandboxError::Agent)?;
        guard.args = None;
        Ok(sink.finish(Some(exit_from(status.code()))))
    }

    async fn stop(mut self) {
        self.stopped = true;
        if let Some(relay) = self.relay.take() {
            relay.abort();
            let _ = relay.await;
        }
        let end = end_args(&self.name, self.kept.is_some());
        let _ = spawn::exec_hidden(WSLC.as_path(), &end, |_| {}).await;
    }
}

impl WslcSandbox {
    /// The container's name, for tests that check nothing outlives a stop.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The host process of the current relay, for tests that check stop ends it.
    pub fn relay_pid(&self) -> Option<u32> {
        Some(self.relay_pid.load(Ordering::Relaxed)).filter(|&pid| pid != 0)
    }
}

impl Drop for WslcSandbox {
    fn drop(&mut self) {
        if let Some(relay) = &self.relay {
            relay.abort();
        }
        // A dropped sandbox stands in for a cancelled task; the container is not our child, so end it by name.
        if !self.stopped {
            detach(
                end_args(&self.name, self.kept.is_some()),
                self.kept.take(),
                None,
            );
        }
    }
}

/// A folder of ours holding a worktree's pointer copy, removed when dropped.
struct HostDir(PathBuf);

impl HostDir {
    fn with_pointer(dir: PathBuf, pointer: &str) -> io::Result<Self> {
        let dir = Self(dir);
        std::fs::create_dir_all(&dir.0)?;
        std::fs::write(dir.pointer(), pointer)?;
        Ok(dir)
    }

    fn pointer(&self) -> PathBuf {
        self.0.join("git")
    }
}

impl Drop for HostDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs `wslc` with `args` unless disarmed: kills a run whose exec future was dropped, as by a timeout, or removes a
/// container whose start was dropped.
struct RunGuard {
    args: Option<Vec<String>>,
    /// A kept container's lock, let go only once the stop ended, so the next start never races it.
    held: Option<Held>,
    /// A dropped start's wslc calls, which end before `args` runs.
    calls: Option<JoinHandle<Result<bool, SandboxError>>>,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        if let Some(args) = self.args.take() {
            detach(args, self.held.take(), self.calls.take());
        }
    }
}

/// Takes `project`'s kept container for this process: its record is made or made anew as on Linux, and its lock is
/// taken before the project's lock is let go, so no other process can delete it meanwhile. InUse when another has it.
/// Also whether the record is new.
pub(super) async fn open_kept(
    kept: &Kept,
    project: &Path,
) -> Result<(String, Held, bool), SandboxError> {
    let new = AtomicBool::new(false);
    let mark = async |part: &Path| {
        new.store(true, Ordering::Relaxed);
        std::fs::write(part, "")?;
        // A new record never takes over a container that an earlier one made in the same second left behind.
        if let Ok(Some(meta)) = kept.layer.meta() {
            let name = kept_name(&kept.layer, meta.created);
            let _ = call(WSLC.as_path(), &remove_args(&name), ANSWER).await;
        }
        Ok(())
    };
    let (_, _project_lock) = kept.layer.prepare_with(&kept.image, project, mark).await?;
    let boot = |error: io::Error| SandboxError::Boot(error.to_string());
    let asked = std::time::Instant::now();
    let mut tried_again = false;
    let held = loop {
        match kept.layer.hold_layer() {
            Ok(Some(held)) => break held,
            Ok(None) => {
                return Err(SandboxError::Boot(
                    "the project's sandbox was not made".into(),
                ));
            }
            Err(error) if error.kind() != io::ErrorKind::ResourceBusy => return Err(boot(error)),
            // This process's own cleanup, as the stop of a dropped start, ends on its own.
            Err(_) if kept.layer.held_here() => {
                if asked.elapsed() > CLEANUP_WAIT {
                    return Err(SandboxError::Boot(STILL_STOPPING.into()));
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            // Ours lets go of the lock before it says so; once more tells that apart from another process.
            Err(_) if !tried_again => tried_again = true,
            Err(_) => return Err(SandboxError::InUse),
        }
    };
    let meta = kept.layer.meta().map_err(boot)?;
    let meta =
        meta.ok_or_else(|| SandboxError::Boot("the project's sandbox has no record".into()))?;
    Ok((
        kept_name(&kept.layer, meta.created),
        held,
        new.load(Ordering::Relaxed),
    ))
}

const STILL_STOPPING: &str =
    "this project's sandbox is still stopping after a cancelled start; try again in a moment";

/// A kept container's name: its data folder, its project's key, and when its record was made, so a container of a
/// record deleted by a reset or a new image is never taken for the new one's.
pub(super) fn kept_name(layer: &ProjectLayer, created: u64) -> String {
    let projects = layer.folder().parent().map(Path::to_path_buf);
    format!(
        "{}{}-{created}",
        owner_prefix(&projects.unwrap_or_default()),
        layer.key()
    )
}

/// The start of the names of the kept containers whose records are in `projects`, so a sweep of one data folder, as
/// a test's or another profile's, never takes another's for its own.
pub(super) fn owner_prefix(projects: &Path) -> String {
    use sha2::Digest;
    let projects = projects
        .canonicalize()
        .unwrap_or_else(|_| projects.to_path_buf());
    let hash = sha2::Sha256::digest(projects.to_string_lossy().as_bytes());
    format!("{KEPT_PREFIX}{}-", &hex::encode(hash)[..8])
}

/// The key and record time in the name of a kept container of the data folder `owner_prefix` names.
pub(super) fn parse_kept_name<'a>(name: &'a str, owner_prefix: &str) -> Option<(&'a str, u64)> {
    let (key, created) = name.strip_prefix(owner_prefix)?.rsplit_once('-')?;
    Some((key, created.parse().ok()?))
}

/// Makes the container with `create` unless one made with the same settings exists, then restarts it, which also ends
/// whatever a crashed owner left running in it. True when it was made, so what was kept in it is gone.
async fn open_container(wslc: &Path, name: &str, create: &[String]) -> Result<bool, SandboxError> {
    let run = async |args: &[&str]| match call(wslc, args, ANSWER).await {
        Ok(output) if output.status.success() => Ok(output),
        Ok(output) => Err(SandboxError::Boot(failure(&output.stderr))),
        Err(error) => Err(SandboxError::Boot(error)),
    };
    let inspected = call(wslc, &["inspect", "--format", "json", name], ANSWER)
        .await
        .map_err(SandboxError::Boot)?;
    // Only a list that WSL printed decides; a failed call never removes the container.
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&inspected.stdout)
        .map_err(|_| SandboxError::Boot(failure(&inspected.stderr)))?;
    let spec = create
        .iter()
        .find_map(|arg| arg.strip_prefix(&format!("{SPEC_LABEL}=")));
    let made = rows
        .first()
        .map(|row| row["Config"]["Labels"][SPEC_LABEL].as_str());
    let fresh = made != Some(spec);
    if fresh {
        if made.is_some() {
            tracing::info!(target: "tools.vm", "the project's container was made with other settings, so it starts fresh");
            run(&["remove", "--force", name]).await?;
        }
        let create: Vec<&str> = create.iter().map(String::as_str).collect();
        run(&create).await?;
    }
    run(&["restart", "-t", "0", name]).await?;
    Ok(fresh)
}

/// Starts the relay's `wslc exec` and waits for its READY frame. It carries no run mark, so cancel leaves it alone.
async fn start_relay(name: &str) -> io::Result<Child> {
    let mut child = spawn::spawn_hidden_with_input(WSLC.as_path(), &relay_args(name), |_| {})?;
    let ready = match child.stdout.as_mut() {
        Some(from) => tokio::time::timeout(RELAY_READY, mux::ready(from))
            .await
            .unwrap_or_else(|_| Err(io::Error::other("it did not start in time"))),
        None => Err(io::Error::other("wslc has no output pipe")),
    };
    if let Err(error) = ready {
        let _ = child.kill().await;
        let output = child.wait_with_output().await?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(
            format!("{error} {}", stderr.trim()).trim_end().to_string(),
        ));
    }
    Ok(child)
}

/// Serves connections until the sandbox stops, starting the relay again whenever it exits.
async fn keep_relay(mut child: Child, name: String, pid: Arc<AtomicU32>) {
    // One policy for the sandbox's life, since each holds a connection budget.
    let policy = Policy::default();
    loop {
        pid.store(child.id().unwrap_or(0), Ordering::Relaxed);
        if let (Some(from), Some(to)) = (child.stdout.take(), child.stdin.take()) {
            let _ = mux::carry(from, to, |stream| {
                let policy = policy.clone();
                async move { proxy::serve(stream, &SystemResolver, &policy).await }
            })
            .await;
        }
        let _ = child.kill().await;
        child = loop {
            tokio::time::sleep(RELAY_RESTART).await;
            if let Ok(child) = start_relay(&name).await {
                break child;
            }
        };
    }
}

/// Runs `program` to the end, or gives up after `limit`.
pub async fn run_within<S: AsRef<OsStr>>(
    program: &Path,
    args: &[S],
    limit: Duration,
) -> Result<spawn::Finished, String> {
    match tokio::time::timeout(limit, spawn::exec_hidden(program, args, |_| {})).await {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(error)) => Err(format!("{}: {error}", program.display())),
        Err(_) => Err(format!(
            "{} did not answer in {} s",
            program.display(),
            limit.as_secs()
        )),
    }
}

/// Runs `wslc` like `run_within`, again while WSL's VM failed to boot. Only for calls that are safe to repeat, since a
/// timeout is not tried again but a late failure could still have done part of its work.
pub async fn call<S: AsRef<OsStr>>(
    wslc: &Path,
    args: &[S],
    limit: Duration,
) -> Result<spawn::Finished, String> {
    let mut tries = 1;
    loop {
        let output = run_within(wslc, args, limit).await?;
        let failed_boot = [&output.stdout, &output.stderr]
            .iter()
            .any(|stream| boot_failed(&String::from_utf8_lossy(stream)));
        if output.status.success() || tries == TRIES || !failed_boot {
            return Ok(output);
        }
        tracing::info!(target: "tools.vm", tries, "WSL's VM did not boot, trying again");
        tokio::time::sleep(RETRY_PAUSE).await;
        tries += 1;
    }
}

/// Whether wslc said its VM failed to boot. WSL names the error by its code after localized words, so the code decides.
pub fn boot_failed(said: &str) -> bool {
    said.split_whitespace()
        .any(|word| BOOT_FAILED.contains(&word))
}

/// Runs wslc once `calls` ended and lets it finish on its own, for cleanup from `Drop`, which cannot wait. `held` goes
/// when it ends.
fn detach(
    args: Vec<String>,
    held: Option<Held>,
    calls: Option<JoinHandle<Result<bool, SandboxError>>>,
) {
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(async move {
            if let Some(calls) = calls {
                let _ = calls.await;
            }
            if let Ok(mut child) = spawn::spawn_hidden(WSLC.as_path(), &args, |_| {}) {
                let _ = child.wait().await;
            }
            drop(held);
        });
    }
}

/// Captures both streams and forwards each chunk to the caller as it arrives.
struct Sink<'a> {
    stdout: Capture,
    stderr: Capture,
    live: [LiveStream; 2],
    output: Option<&'a mpsc::Sender<(Stream, String)>>,
}

impl<'a> Sink<'a> {
    fn new(limits: CaptureLimits, output: Option<&'a mpsc::Sender<(Stream, String)>>) -> Self {
        Self {
            stdout: Capture::new(limits),
            stderr: Capture::new(limits),
            live: [
                LiveStream::new(Stream::Stdout),
                LiveStream::new(Stream::Stderr),
            ],
            output,
        }
    }

    fn push(&mut self, stream: Stream, text: &str) {
        if text.is_empty() {
            return;
        }
        let (capture, live) = match stream {
            Stream::Stdout => (&mut self.stdout, &mut self.live[0]),
            Stream::Stderr => (&mut self.stderr, &mut self.live[1]),
        };
        capture.push(text);
        if let Some(output) = self.output {
            live.send(output, text.to_string());
        }
    }

    fn finish(self, exit: Option<wire::Exit>) -> ExecOutput {
        ExecOutput {
            cancelled: exit.is_none(),
            exit,
            stdout: self.stdout.finish(),
            stderr: self.stderr.finish(),
        }
    }
}

/// Reads one chunk as text. `cut` holds a character the last read split, so only truly invalid bytes become U+FFFD.
async fn read_some<R: AsyncRead + Unpin>(
    pipe: &mut R,
    buffer: &mut [u8],
    cut: &mut Vec<u8>,
) -> Option<String> {
    match pipe.read(buffer).await {
        Ok(0) | Err(_) if cut.is_empty() => None,
        Ok(0) | Err(_) => Some(String::from_utf8_lossy(&std::mem::take(cut)).into_owned()),
        Ok(count) => Some(decode_split(cut, &buffer[..count])),
    }
}

/// Read-only volumes over the project's git folder, since git on the host runs hooks and commands named in it.
/// A worktree's `.git` file is covered by `pointer`, a copy aimed at the repository's place in the container, and a
/// repository inside the project also where it sits, or the project's volume would still write it.
fn git_volumes(
    git: &GitShare,
    project: &Path,
    pointer: Option<&Path>,
) -> Result<Vec<String>, SandboxError> {
    let folder = host_path(&git.folder)?;
    let folder = folder.as_str();
    let Some(pointer) = pointer else {
        return Ok(vec![format!("{folder}:{GUEST_PROJECT}/.git:ro")]);
    };
    let mut volumes = vec![
        format!("{folder}:{GUEST_GIT}:ro"),
        format!("{}:{GUEST_PROJECT}/.git:ro", host_path(pointer)?),
    ];
    if let Ok(inside) = Path::new(folder).strip_prefix(host_path(project)?) {
        volumes.push(format!("{folder}:{}:ro", guest_path(GUEST_PROJECT, inside)));
    }
    Ok(volumes)
}

/// A host path below `base` in the container, joined with `/` even when the host is Windows.
fn guest_path(base: &str, relative: &Path) -> String {
    relative.iter().fold(base.to_string(), |path, part| {
        format!("{path}/{}", part.to_string_lossy())
    })
}

/// A path as wslc takes it, which refuses the `\\?\` prefix of a canonical Windows path.
fn host_path(path: &Path) -> Result<String, SandboxError> {
    let text = path
        .to_str()
        .ok_or_else(|| SandboxError::Boot(format!("{} is not valid Unicode", path.display())))?;
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        return Ok(format!(r"\\{share}"));
    }
    Ok(text.strip_prefix(r"\\?\").unwrap_or(text).to_string())
}

/// A throwaway container, removed when it stops.
fn start_args(
    name: &str,
    config: &WslcConfig,
    git_volumes: &[String],
) -> Result<Vec<String>, SandboxError> {
    let mut args: Vec<String> = ["run", "--detach", "--rm", "--name", name]
        .map(String::from)
        .to_vec();
    args.extend(limits(config));
    args.extend(settings(config, git_volumes)?);
    Ok(args)
}

/// A kept container, labelled with a hash of its settings.
fn create_args(
    name: &str,
    config: &WslcConfig,
    git_volumes: &[String],
) -> Result<Vec<String>, SandboxError> {
    use sha2::Digest;
    let settings = settings(config, git_volumes)?;
    let spec = hex::encode(sha2::Sha256::digest(settings.join("\0").as_bytes()));
    let mut args: Vec<String> = ["create", "--name", name, "--label"]
        .map(String::from)
        .to_vec();
    args.push(format!("{SPEC_LABEL}={spec}"));
    args.extend(limits(config));
    args.extend(settings);
    Ok(args)
}

/// Out of the settings' hash: a machine whose core count changed keeps its containers with the limits they had.
fn limits(config: &WslcConfig) -> [String; 4] {
    [
        "--memory".into(),
        format!("{}m", config.vm.ram_mib),
        "--cpus".into(),
        config.vm.vcpus.to_string(),
    ]
}

/// Everything a container is made with but its name.
fn settings(config: &WslcConfig, git_volumes: &[String]) -> Result<Vec<String>, SandboxError> {
    // Canonical, as the record's key and the git volumes are, so one folder reached by two spellings is one container.
    let project = config.vm.project.canonicalize();
    let project = host_path(project.as_deref().unwrap_or(&config.vm.project))?;
    let mut args: Vec<String> = [
        "--network",
        "none",
        "--cap-drop",
        "NET_RAW",
        "--cap-drop",
        "MKNOD",
        "--volume",
        &format!("{project}:{GUEST_PROJECT}"),
    ]
    .map(String::from)
    .to_vec();
    for volume in git_volumes {
        args.extend(["--volume".into(), volume.clone()]);
    }
    args.extend(
        [
            "--entrypoint",
            "/usr/bin/python3",
            &config.image,
            "-c",
            INIT,
        ]
        .map(String::from),
    );
    Ok(args)
}

/// With the network on, every run gets the relay as its proxy, as libkrun's runs do.
fn with_proxy(mut request: wire::Request, network: bool) -> wire::Request {
    if network {
        // First, so a variable the run sets itself wins.
        let proxy = PROXY_ENV.map(|(name, value)| (name.to_string(), value.to_string()));
        request.env.splice(0..0, proxy);
    }
    request
}

fn exec_args(name: &str, request: &wire::Request, run: &str) -> Vec<String> {
    let mut args: Vec<String> = ["exec", "--interactive", "--workdir", &request.cwd]
        .map(String::from)
        .to_vec();
    for (key, value) in &request.env {
        args.push("--env".into());
        args.push(format!("{key}={value}"));
    }
    args.extend(["--env".into(), format!("{RUN_MARK}={run}")]);
    args.extend([name, "/bin/sh", "-c", RUN].map(String::from));
    args
}

fn relay_args(name: &str) -> Vec<String> {
    let mut args: Vec<String> = ["exec", "--interactive", name, "python3", "-c", mux::RELAY]
        .map(String::from)
        .to_vec();
    args.extend(mux::relay_args(PROXY_PORT));
    args
}

fn kill_args(name: &str, run: &str) -> Vec<String> {
    ["exec", name, "/bin/sh", "-c", KILL, "kill", run]
        .map(String::from)
        .to_vec()
}

fn remove_args(name: &str) -> Vec<String> {
    ["remove", "--force", name].map(String::from).to_vec()
}

/// Stops a kept container at once (its PID 1 ignores SIGTERM) and removes any other.
fn end_args(name: &str, kept: bool) -> Vec<String> {
    match kept {
        true => ["stop", "-t", "0", name].map(String::from).to_vec(),
        false => remove_args(name),
    }
}

/// Like a shell, wslc folds a fatal signal into exit code 128 + N.
fn exit_from(code: Option<i32>) -> wire::Exit {
    match code {
        Some(code @ 129..=192) => wire::Exit {
            code: None,
            signal: Some(code - 128),
        },
        code => wire::Exit { code, signal: None },
    }
}

/// wslc's own error text, for a start that failed before any container ran.
fn failure(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr).trim().to_string();
    if text.is_empty() {
        "wslc failed without a message".into()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn config(network: bool) -> WslcConfig {
        WslcConfig {
            vm: VmConfig {
                project: PathBuf::from(r"C:\Users\me\my project"),
                network,
                vcpus: 2,
                ram_mib: 1024,
            },
            image: "draggy-sandbox:trixie".into(),
            kept: None,
        }
    }

    fn after<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
        args.windows(2)
            .filter(|pair| pair[0] == flag)
            .map(|pair| pair[1].as_str())
            .collect()
    }

    /// A wslc that runs `body` and counts its calls in `calls`, as a shell script.
    #[cfg(unix)]
    fn fake_wslc(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("wslc.exe");
        let count = dir.join("calls");
        let script = format!(
            "#!/bin/sh\necho x >> '{}'\nn=$(wc -l < '{}')\n{body}\n",
            count.display(),
            count.display()
        );
        crate::spawn::write_program(&path, &script);
        path
    }

    #[cfg(unix)]
    fn calls(dir: &Path) -> usize {
        std::fs::read_to_string(dir.join("calls"))
            .unwrap_or_default()
            .lines()
            .count()
    }

    /// What WSL 3.0.5 printed when its VM's boot failed under load, from a test machine, in French.
    #[cfg(unix)]
    const FAILED_BOOT: &str =
        "echo 'Erreur non spécifiée' >&2; echo 'Code d’erreur : E_FAIL' >&2; exit 1";

    #[cfg(unix)]
    #[tokio::test]
    async fn a_call_whose_vm_failed_to_boot_is_tried_again_and_works() {
        let dir = tempfile::tempdir().expect("temp dir");
        let body = format!(r#"[ "$n" -eq 1 ] && {{ {FAILED_BOOT}; }}; echo listed"#);
        let wslc = fake_wslc(dir.path(), &body);
        let output = call(&wslc, &["image", "list"], ANSWER)
            .await
            .expect("answers");
        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout), "listed\n");
        assert_eq!(calls(dir.path()), 2);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_boot_that_timed_out_is_tried_again_too() {
        let dir = tempfile::tempdir().expect("temp dir");
        let body =
            r#"[ "$n" -eq 1 ] && { echo 'Error code: ERROR_TIMEOUT' >&2; exit 1; }; echo listed"#;
        let wslc = fake_wslc(dir.path(), body);
        let output = call(&wslc, &["image", "list"], ANSWER)
            .await
            .expect("answers");
        assert!(output.status.success());
        assert_eq!(calls(dir.path()), 2);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_vm_that_never_boots_ends_in_its_error_after_the_last_try() {
        let dir = tempfile::tempdir().expect("temp dir");
        let wslc = fake_wslc(dir.path(), FAILED_BOOT);
        let output = call(&wslc, &["image", "list"], ANSWER)
            .await
            .expect("answers");
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("E_FAIL"));
        assert_eq!(calls(dir.path()), TRIES as usize);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn any_other_failure_is_not_tried_again() {
        let dir = tempfile::tempdir().expect("temp dir");
        let wslc = fake_wslc(dir.path(), "echo 'Image introuvable. E_FAILED' >&2; exit 1");
        let output = call(&wslc, &["image", "inspect", "x"], ANSWER)
            .await
            .expect("answers");
        assert!(!output.status.success());
        assert_eq!(calls(dir.path()), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_wedged_wslc_ends_in_a_timeout_and_is_not_tried_again() {
        let dir = tempfile::tempdir().expect("temp dir");
        let wslc = fake_wslc(dir.path(), "exec sleep 30");
        let started = std::time::Instant::now();
        let error = call(&wslc, &["image", "list"], Duration::from_secs(1))
            .await
            .expect_err("times out");
        assert_eq!(error, format!("{} did not answer in 1 s", wslc.display()));
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(calls(dir.path()), 1);
    }

    #[test]
    fn wslc_is_called_by_its_full_path_in_program_files() {
        let dir = wsl_dir_in(Some(r"D:\Apps".into()));
        assert_eq!(dir, Path::new(r"D:\Apps").join("WSL"));
        assert_eq!(wslc_path(), wsl_dir().join("wslc.exe"));
    }

    #[test]
    fn no_container_gets_a_network_device() {
        for network in [false, true] {
            let args = start_args("box", &config(network), &[]).expect("args");
            assert_eq!(after(&args, "--network"), ["none"]);
        }
    }

    #[test]
    fn the_relay_runs_without_a_run_mark() {
        let args = relay_args("box");
        assert!(!args.iter().any(|arg| arg.contains(RUN_MARK)));
        assert_eq!(after(&args, "-c"), [mux::RELAY]);
        assert_eq!(args[6], PROXY_PORT.to_string());
    }

    #[test]
    fn only_the_project_is_mounted_and_the_container_is_removed_when_it_stops() {
        let args = start_args("box", &config(false), &[]).expect("args");
        assert_eq!(
            after(&args, "--volume"),
            [r"C:\Users\me\my project:/mnt/project"]
        );
        assert!(!args.iter().any(|arg| arg == "--mount" || arg == "-v"));
        assert!(args.iter().any(|arg| arg == "--rm"));
        assert_eq!(after(&args, "--memory"), ["1024m"]);
    }

    #[test]
    fn every_run_carries_its_mark_and_reads_the_command_from_stdin() {
        let request = wire::Request {
            argv: vec![],
            cwd: "/mnt/project/src".into(),
            env: vec![("A".into(), "1 2".into())],
        };
        let args = exec_args("box", &request, "7");
        assert_eq!(after(&args, "--workdir"), ["/mnt/project/src"]);
        assert_eq!(after(&args, "--env"), ["A=1 2", "DRAGGY_RUN=7"]);
        assert!(args.iter().any(|arg| arg == "--interactive"));
        assert_eq!(args.last().map(String::as_str), Some(RUN));
        assert_eq!(kill_args("box", "7")[5..], ["kill", "7"]);
        assert!(KILL.contains(&format!("{RUN_MARK}=$1")));
    }

    #[test]
    fn with_the_network_on_every_run_gets_the_relay_as_its_proxy() {
        let request = || wire::Request {
            argv: vec![],
            cwd: GUEST_PROJECT.into(),
            env: vec![("HTTP_PROXY".into(), "mine".into())],
        };
        assert_eq!(with_proxy(request(), false).env, request().env);
        let env = with_proxy(request(), true).env;
        assert_eq!(env.len(), PROXY_ENV.len() + 1);
        assert!(env.contains(&(
            "HTTPS_PROXY".into(),
            format!("http://127.0.0.1:{PROXY_PORT}")
        )));
        assert_eq!(env.last(), Some(&("HTTP_PROXY".into(), "mine".into())));
    }

    #[test]
    fn a_signal_is_unfolded_from_the_exit_code() {
        assert_eq!(
            exit_from(Some(137)),
            wire::Exit {
                code: None,
                signal: Some(9)
            }
        );
        assert_eq!(
            exit_from(Some(7)),
            wire::Exit {
                code: Some(7),
                signal: None
            }
        );
        assert_eq!(
            exit_from(Some(128)),
            wire::Exit {
                code: Some(128),
                signal: None
            }
        );
        assert_eq!(
            exit_from(None),
            wire::Exit {
                code: None,
                signal: None
            }
        );
    }

    #[test]
    fn both_networks_drop_raw_sockets_and_device_nodes() {
        for network in [false, true] {
            let args = start_args("box", &config(network), &[]).expect("args");
            assert_eq!(after(&args, "--cap-drop"), ["NET_RAW", "MKNOD"]);
        }
    }

    #[test]
    fn the_git_folder_is_covered_read_only_after_the_project() {
        let git = GitShare {
            folder: PathBuf::from(r"\\?\C:\Users\me\my project\.git"),
            worktree: None,
        };
        let volumes =
            git_volumes(&git, Path::new(r"C:\Users\me\my project"), None).expect("volumes");
        assert_eq!(
            volumes,
            [r"C:\Users\me\my project\.git:/mnt/project/.git:ro"]
        );
        let args = start_args("box", &config(false), &volumes).expect("args");
        assert_eq!(
            after(&args, "--volume"),
            [r"C:\Users\me\my project:/mnt/project", &volumes[0]]
        );
    }

    #[test]
    fn a_worktree_gets_its_repository_and_a_pointer_copy_read_only() {
        let git = GitShare {
            folder: PathBuf::from(r"C:\repo\.git"),
            worktree: Some(PathBuf::from("worktrees/wt")),
        };
        let pointer = Path::new(r"C:\Temp\draggy-1-0\git");
        assert_eq!(
            git_volumes(&git, Path::new(r"C:\wt"), Some(pointer)).expect("volumes"),
            [
                r"C:\repo\.git:/mnt/git:ro",
                r"C:\Temp\draggy-1-0\git:/mnt/project/.git:ro"
            ]
        );
        assert_eq!(
            guest_path(GUEST_GIT, Path::new("worktrees/wt")),
            "/mnt/git/worktrees/wt"
        );
    }

    #[test]
    fn a_kept_container_is_made_with_a_label_of_its_settings() {
        let args = create_args("draggy-project-k-1", &config(false), &[]).expect("args");
        assert_eq!(&args[..3], ["create", "--name", "draggy-project-k-1"]);
        assert!(!args.iter().any(|arg| arg == "--rm" || arg == "--detach"));
        let label = |args: &[String]| after(args, "--label").concat();
        let spec = label(&args);
        assert!(spec.starts_with("draggy.spec="), "{spec}");
        let renamed = create_args("draggy-project-k-2", &config(false), &[]).expect("args");
        assert_eq!(label(&renamed), spec, "the name is not a setting");
        let covered = ["C:\\p\\.git:/mnt/project/.git:ro".to_string()];
        let with_git = create_args("draggy-project-k-1", &config(false), &covered).expect("args");
        assert_ne!(
            label(&with_git),
            spec,
            "a new .git cover is a new container"
        );
        let mut newer = config(false);
        newer.image = "draggy-sandbox:newer".into();
        let newer = create_args("draggy-project-k-1", &newer, &[]).expect("args");
        assert_ne!(label(&newer), spec);
    }

    /// The calls a fake wslc got, with `inspect` printing `inspected`.
    #[cfg(unix)]
    async fn opened(inspected: &str) -> (Result<bool, SandboxError>, String) {
        let dir = tempfile::tempdir().expect("temp dir");
        let log = dir.path().join("log");
        let body = format!(
            "{{ printf '%s' \"$*\" | tr '\\n' ' '; echo; }} >> '{}'\n[ \"$1\" = inspect ] && {{ printf '%s' '{inspected}'; [ '{inspected}' = '[]' ] && exit 1; }}\nexit 0",
            log.display()
        );
        let wslc = fake_wslc(dir.path(), &body);
        let args = create_args("draggy-project-k-1", &config(false), &[]).expect("args");
        let result = open_container(&wslc, "draggy-project-k-1", &args).await;
        (result, std::fs::read_to_string(log).unwrap_or_default())
    }

    #[cfg(unix)]
    fn spec_label() -> String {
        let args = create_args("draggy-project-k-1", &config(false), &[]).expect("args");
        after(&args, "--label").concat()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_kept_container_is_made_once_then_restarted_at_each_start() {
        let (result, calls) = opened("[]").await;
        assert!(result.expect("made"), "made, so nothing was kept");
        let calls: Vec<&str> = calls.lines().collect();
        assert_eq!(calls.len(), 3, "{calls:?}");
        assert!(calls[0].starts_with("inspect"));
        assert!(calls[1].starts_with("create --name draggy-project-k-1"));
        // A restart also ends what a crashed owner left running.
        assert_eq!(calls[2], "restart -t 0 draggy-project-k-1");

        let (key, value) = spec_label()
            .split_once('=')
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .expect("label");
        let made = format!(r#"[{{"Config":{{"Labels":{{"{key}":"{value}"}}}}}}]"#);
        let (result, calls) = opened(&made).await;
        assert!(!result.expect("kept"), "what it holds is kept");
        let calls: Vec<&str> = calls.lines().collect();
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert_eq!(calls[1], "restart -t 0 draggy-project-k-1");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_container_made_with_other_settings_is_made_anew() {
        let made = r#"[{"Config":{"Labels":{"draggy.spec":"older"}}}]"#;
        let (result, calls) = opened(made).await;
        assert!(result.expect("made anew"), "said to start fresh");
        let calls: Vec<&str> = calls.lines().collect();
        assert_eq!(calls.len(), 4, "{calls:?}");
        assert_eq!(calls[1], "remove --force draggy-project-k-1");
        assert!(calls[2].starts_with("create --name draggy-project-k-1"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn an_inspect_that_failed_never_removes_the_container() {
        let (result, calls) = opened("Erreur non spécifiée").await;
        let error = result.expect_err("the boot fails");
        assert!(matches!(error, SandboxError::Boot(_)), "{error}");
        assert_eq!(calls.lines().count(), 1, "only the inspect: {calls}");
    }

    #[tokio::test]
    async fn another_processs_holder_is_refused_at_once_and_this_processs_own_is_waited_for() {
        let dir = tempfile::tempdir().expect("temp dir");
        let project = dir.path().join("project");
        std::fs::create_dir(&project).expect("mkdir");
        let kept = Kept {
            layer: ProjectLayer::new(&dir.path().join("projects"), &project),
            image: Image {
                file: "draggy-sandbox:trixie".into(),
                snapshot: "20261130T000000Z".into(),
            },
        };
        let (name, held, new) = open_kept(&kept, &project).await.expect("first");
        assert!(new, "a new record");
        assert!(name.starts_with("draggy-project-"), "{name}");
        drop(held);

        // Another process holds it: a file handle of its own, which this process never registered.
        let other = std::fs::File::options()
            .read(true)
            .write(true)
            .open(kept.layer.layer())
            .expect("opens");
        other.try_lock().expect("locks");
        let asked = std::time::Instant::now();
        let error = open_kept(&kept, &project).await.err().expect("refused");
        assert!(matches!(error, SandboxError::InUse), "{error}");
        assert!(asked.elapsed() < Duration::from_secs(1), "at once");
        drop(other);

        // This process's own holder, as a dropped start's stop, ends on its own and is waited for.
        let (_, held, new) = open_kept(&kept, &project).await.expect("free again");
        assert!(!new, "the same record");
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            drop(held);
        });
        let (again, _held, _) = open_kept(&kept, &project).await.expect("waited");
        assert_eq!(again, name, "the same container");
    }

    #[test]
    fn a_repository_inside_the_project_is_covered_where_it_sits_too() {
        let git = GitShare {
            folder: PathBuf::from("/project/store"),
            worktree: Some(PathBuf::new()),
        };
        let pointer = Path::new("/tmp/draggy-1-0/git");
        assert_eq!(
            git_volumes(&git, Path::new("/project"), Some(pointer)).expect("volumes"),
            [
                "/project/store:/mnt/git:ro",
                "/tmp/draggy-1-0/git:/mnt/project/.git:ro",
                "/project/store:/mnt/project/store:ro"
            ]
        );
    }

    /// The fake at `WSLC` for the tests that start a sandbox, one at a time: it logs its calls, prints `inspect` as
    /// `inspected` and fails a `run`.
    #[cfg(unix)]
    async fn fake_started(inspected: &str) -> tokio::sync::MutexGuard<'static, ()> {
        static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let one = ONE.lock().await;
        let dir = WSLC.parent().expect("folder");
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).expect("mkdir");
        std::fs::write(dir.join("inspected"), inspected).expect("writes");
        let script = format!(
            "#!/bin/sh\n{{ printf '%s' \"$*\" | tr '\\n' ' '; echo; }} >> '{log}'\n[ \"$1\" = run ] && {{ echo boom >&2; exit 1; }}\n[ \"$1\" = inspect ] && cat '{inspected}'\nexit 0",
            log = dir.join("log").display(),
            inspected = dir.join("inspected").display(),
        );
        crate::spawn::write_program(&WSLC, &script);
        one
    }

    #[cfg(unix)]
    fn fake_calls() -> String {
        std::fs::read_to_string(WSLC.with_file_name("log")).unwrap_or_default()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_start_still_removes_its_container() {
        let _one = fake_started("[]").await;
        let project = tempfile::tempdir().expect("temp dir");
        let mut config = config(false);
        config.vm.project = project.path().to_path_buf();
        let error = WslcSandbox::start(config)
            .await
            .err()
            .expect("the run fails");
        assert!(error.to_string().contains("boom"), "{error}");
        let waited = std::time::Instant::now();
        while !fake_calls().contains("remove --force") {
            assert!(
                waited.elapsed() < Duration::from_secs(5),
                "{}",
                fake_calls()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let _ = std::fs::remove_dir_all(WSLC.parent().expect("folder"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_kept_container_made_again_for_an_old_record_says_so_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let project = dir.path().join("project");
        std::fs::create_dir(&project).expect("mkdir");
        let mut config = config(false);
        config.vm.project = project.clone();
        config.kept = Some(Kept {
            layer: ProjectLayer::new(&dir.path().join("projects"), &project),
            image: Image {
                file: "draggy-sandbox:trixie".into(),
                snapshot: "20261130T000000Z".into(),
            },
        });
        let layer = || config.kept.as_ref().expect("kept").layer.clone();
        {
            // A new record: its container is new, so nothing was lost.
            let _one = fake_started("[]").await;
            WslcSandbox::start(config.clone())
                .await
                .expect("started")
                .stop()
                .await;
            assert!(!layer().take_fresh(), "a first start says nothing");
        }
        for (inspected, fresh) in [
            ("[]", true),
            (r#"[{"Config":{"Labels":{"draggy.spec":"older"}}}]"#, true),
        ] {
            let _one = fake_started(inspected).await;
            WslcSandbox::start(config.clone())
                .await
                .expect("started")
                .stop()
                .await;
            assert_eq!(layer().take_fresh(), fresh, "{inspected}");
            assert!(!layer().take_fresh(), "once");
        }
        let _ = std::fs::remove_dir_all(WSLC.parent().expect("folder"));
    }

    #[cfg(unix)]
    #[test]
    fn one_folder_by_another_spelling_or_core_count_is_the_same_container() {
        let dir = tempfile::tempdir().expect("temp dir");
        let real = dir.path().join("project");
        std::fs::create_dir(&real).expect("mkdir");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).expect("link");
        let label = |project: PathBuf, vcpus: u8| {
            let mut config = config(false);
            config.vm.project = project;
            config.vm.vcpus = vcpus;
            after(&create_args("n", &config, &[]).expect("args"), "--label").concat()
        };
        let spelled = [
            link,
            real.join("."),
            PathBuf::from(format!("{}/", real.display())),
        ];
        for other in spelled {
            assert_eq!(
                label(real.clone(), 2),
                label(other.clone(), 2),
                "{}",
                other.display()
            );
        }
        assert_eq!(label(real.clone(), 2), label(real, 4), "the core count");
    }
}
