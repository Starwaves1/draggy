//! One VM per project: started ahead of the first command, shared by every run in that project, stopped once idle.
//! Generic over the backend, so each OS only supplies how its VM is configured.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use tokio::sync::{Mutex as Turn, OnceCell, OwnedMutexGuard};

use super::proxy::ProxyGate;
use super::{ExecOutput, ExecRequest, Sandbox, SandboxError, VmConfig};
use crate::spawn::{CancelToken, CaptureLimits};

/// How long a VM with nothing running stays up.
pub const IDLE_STOP: Duration = Duration::from_secs(5 * 60);
/// How long a boot waits for the project's previous VM to stop, since both cannot have its disk open.
const STOP_WAIT: Duration = Duration::from_secs(60);

struct Slot<B> {
    network: bool,
    proxy_gate: ProxyGate,
    vm: OnceCell<Running<B>>,
    busy: AtomicUsize,
    last_used: Mutex<Instant>,
    /// The runs in it by number, so a reset can cancel them.
    runs: Mutex<HashMap<usize, CancelToken>>,
}

/// A VM and, for a backend with one VM per project, the project's turn, held from before its boot until after its
/// stop, so a project never has two VMs on its disk at once.
struct Running<B> {
    vm: B,
    turn: Option<OwnedMutexGuard<()>>,
}

/// A start or a run listed in its slot while it lasts, so a reset can cancel it.
struct Run<'a, B> {
    slot: &'a Slot<B>,
    number: usize,
}

impl<'a, B> Run<'a, B> {
    fn new(slot: &'a Slot<B>, cancel: &CancelToken) -> Self {
        let number = NEXT_RUN.fetch_add(1, Ordering::Relaxed);
        lock(&slot.runs).insert(number, cancel.clone());
        Self { slot, number }
    }
}

impl<B> Drop for Run<'_, B> {
    fn drop(&mut self) {
        lock(&self.slot.runs).remove(&self.number);
    }
}

/// Keeps the slot counted as busy while a start or a run holds it, so an idle stop leaves it alone.
struct Busy<B> {
    slot: Arc<Slot<B>>,
}

impl<B> Drop for Busy<B> {
    fn drop(&mut self) {
        if let Ok(mut last) = self.slot.last_used.lock() {
            *last = Instant::now();
        }
        self.slot.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct Pool<B: Sandbox> {
    config: Box<dyn Fn(VmConfig) -> B::Config + Send + Sync>,
    idle: Duration,
    stop_wait: Duration,
    slots: Mutex<HashMap<PathBuf, Arc<Slot<B>>>>,
    turns: Mutex<HashMap<PathBuf, Arc<Turn<()>>>>,
}

impl<B> Pool<B>
where
    B: Sandbox + Send + Sync + 'static,
    B::Config: Send,
{
    /// `config` turns the project and the network choice into what the backend boots with.
    pub fn new(
        idle: Duration,
        config: impl Fn(VmConfig) -> B::Config + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            config: Box::new(config),
            idle,
            stop_wait: STOP_WAIT,
            slots: Mutex::new(HashMap::new()),
            turns: Mutex::new(HashMap::new()),
        })
    }

    /// Stops idle VMs until the pool is dropped. Needs a Tokio runtime.
    pub fn watch_idle(self: &Arc<Self>) {
        let pool: Weak<Self> = Arc::downgrade(self);
        let tick = (self.idle / 5).clamp(Duration::from_millis(20), Duration::from_secs(30));
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(tick).await;
                let Some(pool) = pool.upgrade() else { return };
                pool.stop_idle().await;
            }
        });
    }

    /// Takes the project's slot for a start or a run. A slot booted with the other network setting is retired.
    fn take(&self, project: &Path, network: bool) -> Busy<B> {
        let mut slots = self
            .slots
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if slots
            .get(project)
            .is_some_and(|slot| slot.network != network)
            && let Some(old) = slots.remove(project)
        {
            tokio::spawn(stop_when_free(old));
        }
        let slot = slots
            .entry(project.to_path_buf())
            .or_insert_with(|| {
                Arc::new(Slot {
                    network,
                    proxy_gate: ProxyGate::deny_all(),
                    vm: OnceCell::new(),
                    busy: AtomicUsize::new(0),
                    last_used: Mutex::new(Instant::now()),
                    runs: Mutex::new(HashMap::new()),
                })
            })
            .clone();
        slot.busy.fetch_add(1, Ordering::SeqCst);
        Busy { slot }
    }

    fn turn(&self, project: &Path) -> Arc<Turn<()>> {
        let mut turns = self
            .turns
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        turns.entry(project.to_path_buf()).or_default().clone()
    }

    /// Boots the slot's VM once. With one VM per project, the one the project had before, retired or idle, must have
    /// stopped first. None when `cancel` came first; the boot is dropped then, which kills a launcher it started.
    async fn vm<'a>(
        &self,
        busy: &'a Busy<B>,
        project: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<&'a B>, SandboxError> {
        let boot = busy.slot.vm.get_or_try_init(|| async {
            let turn = if B::ONE_PER_PROJECT {
                let turn = self.turn(project).lock_owned();
                Some(
                    tokio::time::timeout(self.stop_wait, turn)
                        .await
                        .map_err(|_| self.not_stopped())?,
                )
            } else {
                None
            };
            let config = (self.config)(VmConfig {
                project: project.to_path_buf(),
                network: busy.slot.network,
                proxy_gate: (!busy.slot.network).then(|| busy.slot.proxy_gate.clone()),
                vcpus: vcpus(),
                ram_mib: RAM_MIB,
            });
            tracing::info!(target: "tools.vm", network = busy.slot.network, "vm starting");
            let vm = B::start(config).await?;
            Ok(Running { vm, turn })
        });
        tokio::select! {
            running = boot => running.map(|running| Some(&running.vm)),
            () = cancel.cancelled() => Ok(None),
        }
    }

    fn not_stopped(&self) -> SandboxError {
        SandboxError::Boot(format!(
            "the project's previous VM has not stopped after {} s; a command started in it may still be running",
            self.stop_wait.as_secs()
        ))
    }

    /// Starts the project's VM if it is not running, so the first command does not wait for the boot.
    pub async fn prepare(&self, project: &Path, network: bool) -> Result<(), SandboxError> {
        let busy = self.take(project, network);
        let cancel = CancelToken::new();
        let _run = Run::new(&busy.slot, &cancel);
        self.vm(&busy, project, &cancel).await.map(|_| ())
    }

    /// Runs one command in the project's VM, starting it first when needed.
    pub async fn exec(
        &self,
        project: &Path,
        network: bool,
        request: &ExecRequest,
        cancel: &CancelToken,
        limits: CaptureLimits,
    ) -> Result<ExecOutput, SandboxError> {
        self.exec_retried(project, network, None, request, cancel, limits)
            .await
    }

    /// Runs one host-controlled command in the project's VM while opening the VM's proxy gate
    /// strictly to `hosts` (HTTP GET/HEAD only, no CONNECT) for the duration of the command.
    pub async fn exec_scoped_hosts(
        &self,
        project: &Path,
        network: bool,
        hosts: &[&str],
        request: &ExecRequest,
        cancel: &CancelToken,
        limits: CaptureLimits,
    ) -> Result<ExecOutput, SandboxError> {
        self.exec_retried(project, network, Some(hosts), request, cancel, limits)
            .await
    }

    async fn exec_retried(
        &self,
        project: &Path,
        network: bool,
        scoped_hosts: Option<&[&str]>,
        request: &ExecRequest,
        cancel: &CancelToken,
        limits: CaptureLimits,
    ) -> Result<ExecOutput, SandboxError> {
        // A VM that is gone ran nothing, so the run goes once to a new one.
        match self
            .exec_once(project, network, scoped_hosts, request, cancel, limits)
            .await
        {
            Err(SandboxError::Gone(_)) => {
                self.exec_once(project, network, scoped_hosts, request, cancel, limits)
                    .await
            }
            result => result,
        }
    }

    async fn exec_once(
        &self,
        project: &Path,
        network: bool,
        scoped_hosts: Option<&[&str]>,
        request: &ExecRequest,
        cancel: &CancelToken,
        limits: CaptureLimits,
    ) -> Result<ExecOutput, SandboxError> {
        let busy = self.take(project, network);
        let _run = Run::new(&busy.slot, cancel);
        let _lease = scoped_hosts.map(|hosts| busy.slot.proxy_gate.allow_hosts(hosts));
        let result = match self.vm(&busy, project, cancel).await {
            Ok(Some(vm)) => vm.exec(request, cancel, limits).await,
            Ok(None) => Ok(ExecOutput {
                exit: None,
                cancelled: true,
                stdout: Default::default(),
                stderr: Default::default(),
            }),
            Err(error) => Err(error),
        };
        if let Err(SandboxError::Agent(_) | SandboxError::Gone(_)) = &result {
            self.retire(project, &busy.slot);
        }
        result
    }

    /// Drops a slot whose VM died, so the next run boots a new one instead of failing the same way.
    fn retire(&self, project: &Path, dead: &Arc<Slot<B>>) {
        let mut slots = self
            .slots
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if slots
            .get(project)
            .is_some_and(|slot| Arc::ptr_eq(slot, dead))
            && let Some(old) = slots.remove(project)
        {
            tracing::warn!(target: "tools.vm", "vm unreachable, retired");
            tokio::spawn(stop_when_free(old));
        }
    }

    /// Cancels the project's runs and stops its VM. With one VM per project, none boots for the project until the
    /// returned turn drops, so its disk can be deleted meanwhile.
    pub async fn stopped(&self, project: &Path) -> Result<OwnedMutexGuard<()>, SandboxError> {
        let slot = lock(&self.slots).remove(project);
        // Polled first, so the turn comes to this call before any run that starts after the stop.
        let turn = self.turn(project).lock_owned();
        let stop = async {
            if let Some(slot) = slot {
                for cancel in lock(&slot.runs).values() {
                    cancel.cancel();
                }
                stop_when_free(slot).await;
            }
        };
        tokio::time::timeout(self.stop_wait, async { tokio::join!(turn, stop).0 })
            .await
            .map_err(|_| self.not_stopped())
    }

    /// The projects with a VM running, for tests and diagnostics.
    pub fn running(&self) -> Vec<PathBuf> {
        let slots = self
            .slots
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        slots
            .iter()
            .filter(|(_, slot)| slot.vm.initialized())
            .map(|(project, _)| project.clone())
            .collect()
    }

    /// Stops every VM with nothing running that has been idle for the pool's limit.
    pub async fn stop_idle(&self) {
        let idle: Vec<Arc<Slot<B>>> = {
            let mut slots = self
                .slots
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            let expired: Vec<PathBuf> = slots
                .iter()
                .filter(|(_, slot)| {
                    slot.busy.load(Ordering::SeqCst) == 0
                        && slot
                            .last_used
                            .lock()
                            .is_ok_and(|last| last.elapsed() >= self.idle)
                })
                .map(|(project, _)| project.clone())
                .collect();
            expired
                .iter()
                .filter_map(|project| slots.remove(project))
                .collect()
        };
        for slot in idle {
            tracing::info!(target: "tools.vm", "vm stopped after idling");
            stop_when_free(slot).await;
        }
    }

    /// Stops every VM, for app exit.
    pub async fn stop_all(&self) {
        let all: Vec<Arc<Slot<B>>> = {
            let mut slots = self
                .slots
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            slots.drain().map(|(_, slot)| slot).collect()
        };
        for slot in all {
            stop_when_free(slot).await;
        }
    }
}

const RAM_MIB: u32 = 2048;

static NEXT_RUN: AtomicUsize = AtomicUsize::new(0);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// Up to four cores, leaving the rest to the app and the model.
fn vcpus() -> u8 {
    std::thread::available_parallelism()
        .map(|cores| cores.get().min(4) as u8)
        .unwrap_or(1)
}

/// Waits for runs still holding a retired slot, then stops its VM.
async fn stop_when_free<B: Sandbox>(mut slot: Arc<Slot<B>>) {
    loop {
        match Arc::try_unwrap(slot) {
            Ok(owned) => {
                if let Some(Running { vm, turn }) = owned.vm.into_inner() {
                    vm.stop().await;
                    drop(turn);
                }
                return;
            }
            Err(shared) => {
                slot = shared;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::wire;

    #[derive(Default)]
    struct Log {
        starts: AtomicUsize,
        stops: AtomicUsize,
        networks: Mutex<Vec<bool>>,
        alive: AtomicUsize,
        overlapped: std::sync::atomic::AtomicBool,
        /// Makes every stop hang, as a VM whose process never ends.
        stuck: std::sync::atomic::AtomicBool,
        /// Makes every boot hang, as a guest that never answers.
        slow_boot: std::sync::atomic::AtomicBool,
    }

    /// Answers every run at once, or after a cancel when the command is `hang`.
    struct Fake {
        log: Arc<Log>,
    }

    impl Sandbox for Fake {
        type Config = (Arc<Log>, bool);
        const ONE_PER_PROJECT: bool = true;

        async fn start((log, network): Self::Config) -> Result<Self, SandboxError> {
            log.starts.fetch_add(1, Ordering::SeqCst);
            log.networks.lock().expect("log").push(network);
            if log.alive.fetch_add(1, Ordering::SeqCst) > 0 {
                log.overlapped.store(true, Ordering::SeqCst);
            }
            if log.slow_boot.load(Ordering::SeqCst) {
                log.alive.fetch_sub(1, Ordering::SeqCst);
                std::future::pending::<()>().await;
            }
            Ok(Self { log })
        }

        async fn exec(
            &self,
            request: &ExecRequest,
            cancel: &CancelToken,
            _: CaptureLimits,
        ) -> Result<ExecOutput, SandboxError> {
            // Gone on the first VM only, as after WSL forgot it.
            if request.command == "gone" && self.log.starts.load(Ordering::SeqCst) == 1 {
                return Err(SandboxError::Gone("not found".into()));
            }
            if request.command == "unreachable" {
                return Err(SandboxError::Agent(
                    std::io::ErrorKind::ConnectionRefused.into(),
                ));
            }
            let cancelled = request.command == "hang";
            if cancelled {
                cancel.cancelled().await;
            }
            Ok(ExecOutput {
                exit: (!cancelled).then_some(wire::Exit {
                    code: Some(0),
                    signal: None,
                }),
                cancelled,
                stdout: Default::default(),
                stderr: Default::default(),
            })
        }

        /// Slow, as a VM's process takes time to end, so a boot that does not wait for it overlaps.
        async fn stop(self) {
            if self.log.stuck.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            self.log.alive.fetch_sub(1, Ordering::SeqCst);
            self.log.stops.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// The same backend for one whose VMs share no disk, such as a WSL container.
    struct Apart(Fake);

    impl Sandbox for Apart {
        type Config = (Arc<Log>, bool);

        async fn start(config: Self::Config) -> Result<Self, SandboxError> {
            Fake::start(config).await.map(Apart)
        }

        async fn exec(
            &self,
            request: &ExecRequest,
            cancel: &CancelToken,
            limits: CaptureLimits,
        ) -> Result<ExecOutput, SandboxError> {
            self.0.exec(request, cancel, limits).await
        }

        async fn stop(self) {
            self.0.stop().await;
        }
    }

    fn pool(idle: Duration) -> (Arc<Pool<Fake>>, Arc<Log>) {
        waiting(idle, STOP_WAIT)
    }

    /// A pool whose boots wait `stop_wait` for the project's previous VM to stop.
    fn waiting(idle: Duration, stop_wait: Duration) -> (Arc<Pool<Fake>>, Arc<Log>) {
        let log = Arc::new(Log::default());
        let config_log = log.clone();
        let pool = Arc::new(Pool {
            config: Box::new(move |vm: VmConfig| (config_log.clone(), vm.network)),
            idle,
            stop_wait,
            slots: Mutex::new(HashMap::new()),
            turns: Mutex::new(HashMap::new()),
        });
        (pool, log)
    }

    fn run(command: &str) -> ExecRequest {
        ExecRequest {
            command: command.into(),
            ..ExecRequest::default()
        }
    }

    #[tokio::test]
    async fn one_vm_serves_every_run_in_a_project() {
        let (pool, log) = pool(IDLE_STOP);
        let project = Path::new("/p");
        pool.prepare(project, false).await.expect("starts");
        for _ in 0..3 {
            pool.exec(
                project,
                false,
                &run("true"),
                &CancelToken::new(),
                CaptureLimits::unbounded(),
            )
            .await
            .expect("runs");
        }
        pool.exec(
            Path::new("/q"),
            false,
            &run("true"),
            &CancelToken::new(),
            CaptureLimits::unbounded(),
        )
        .await
        .expect("runs");
        assert_eq!(log.starts.load(Ordering::SeqCst), 2);
        let mut running = pool.running();
        running.sort();
        assert_eq!(running, [PathBuf::from("/p"), PathBuf::from("/q")]);
    }

    #[tokio::test]
    async fn an_idle_vm_stops_and_the_next_run_starts_a_new_one() {
        let (pool, log) = pool(Duration::from_millis(100));
        pool.watch_idle();
        let project = Path::new("/p");
        pool.exec(
            project,
            false,
            &run("true"),
            &CancelToken::new(),
            CaptureLimits::unbounded(),
        )
        .await
        .expect("runs");
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(log.stops.load(Ordering::SeqCst), 1, "stopped once idle");
        assert!(pool.running().is_empty());
        pool.exec(
            project,
            false,
            &run("true"),
            &CancelToken::new(),
            CaptureLimits::unbounded(),
        )
        .await
        .expect("runs");
        assert_eq!(log.starts.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_running_command_keeps_its_vm_past_the_idle_limit() {
        let (pool, log) = pool(Duration::from_millis(50));
        pool.watch_idle();
        let cancel = CancelToken::new();
        let later = cancel.clone();
        let run_pool = pool.clone();
        let running = tokio::spawn(async move {
            run_pool
                .exec(
                    Path::new("/p"),
                    false,
                    &run("hang"),
                    &cancel,
                    CaptureLimits::unbounded(),
                )
                .await
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(log.stops.load(Ordering::SeqCst), 0, "busy VMs are not idle");
        assert_eq!(
            pool.running(),
            [PathBuf::from("/p")],
            "and stay the project's VM"
        );
        later.cancel();
        let output = running.await.expect("joins").expect("ends");
        assert!(output.cancelled);
    }

    #[tokio::test]
    async fn changing_the_network_setting_boots_a_new_vm() {
        let (pool, log) = pool(IDLE_STOP);
        let project = Path::new("/p");
        pool.prepare(project, false).await.expect("starts");
        pool.exec(
            project,
            true,
            &run("true"),
            &CancelToken::new(),
            CaptureLimits::unbounded(),
        )
        .await
        .expect("runs");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(*log.networks.lock().expect("log"), [false, true]);
        assert_eq!(log.stops.load(Ordering::SeqCst), 1, "the old VM is stopped");
        assert!(
            !log.overlapped.load(Ordering::SeqCst),
            "the new VM booted only after the old one stopped"
        );
    }

    #[tokio::test]
    async fn a_new_vm_waits_for_the_old_ones_last_run_then_boots() {
        let (pool, log) = pool(IDLE_STOP);
        let project = Path::new("/p");
        let cancel = CancelToken::new();
        let old_run = cancel.clone();
        let run_pool = pool.clone();
        let running = tokio::spawn(async move {
            run_pool
                .exec(
                    Path::new("/p"),
                    false,
                    &run("hang"),
                    &old_run,
                    CaptureLimits::unbounded(),
                )
                .await
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        let next_pool = pool.clone();
        let next = tokio::spawn(async move { next_pool.prepare(Path::new("/p"), true).await });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(
            log.starts.load(Ordering::SeqCst),
            1,
            "no boot while the old VM runs a command"
        );
        cancel.cancel();
        running.await.expect("joins").expect("ends");
        next.await
            .expect("joins")
            .expect("boots once the old VM is gone");
        assert_eq!(log.starts.load(Ordering::SeqCst), 2);
        assert_eq!(log.stops.load(Ordering::SeqCst), 1);
        assert!(!log.overlapped.load(Ordering::SeqCst));
        assert_eq!(pool.running(), [PathBuf::from(project)]);
    }

    #[tokio::test]
    async fn a_boot_gives_up_when_the_old_vm_never_stops() {
        let (pool, log) = waiting(IDLE_STOP, Duration::from_millis(300));
        let project = Path::new("/p");
        pool.prepare(project, false).await.expect("starts");
        log.stuck.store(true, Ordering::SeqCst);
        let started = Instant::now();
        let error = tokio::time::timeout(Duration::from_secs(5), pool.prepare(project, true))
            .await
            .expect("the wait has a limit")
            .expect_err("gives up");
        let waited = started.elapsed();
        assert!(
            waited >= Duration::from_millis(300) && waited < Duration::from_secs(3),
            "{waited:?}"
        );
        assert!(
            matches!(&error, SandboxError::Boot(reason) if reason.contains("previous VM has not stopped after")),
            "{error}"
        );
        assert_eq!(
            log.starts.load(Ordering::SeqCst),
            1,
            "no second VM on its disk"
        );
    }

    /// Runs `command` in `project` and cancels it after `after`, as Stop or a command's time limit does.
    async fn cancelled_after(
        pool: &Arc<Pool<Fake>>,
        project: &'static str,
        network: bool,
        after: Duration,
    ) -> Result<ExecOutput, SandboxError> {
        let cancel = CancelToken::new();
        let timer = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(after).await;
            timer.cancel();
        });
        pool.exec(
            Path::new(project),
            network,
            &run("true"),
            &cancel,
            CaptureLimits::unbounded(),
        )
        .await
    }

    #[tokio::test]
    async fn runs_waiting_for_the_old_vm_end_when_cancelled() {
        let (pool, log) = waiting(IDLE_STOP, Duration::from_secs(30));
        pool.prepare(Path::new("/p"), false).await.expect("starts");
        log.stuck.store(true, Ordering::SeqCst);
        let started = Instant::now();
        // Three at once on the other network setting: each waits for the old VM, which never stops.
        let waits: Vec<_> = (0..3)
            .map(|_| {
                let pool = pool.clone();
                tokio::spawn(async move {
                    cancelled_after(&pool, "/p", true, Duration::from_millis(200)).await
                })
            })
            .collect();
        for wait in waits {
            assert!(wait.await.expect("joins").expect("not an error").cancelled);
        }
        let waited = started.elapsed();
        assert!(waited < Duration::from_secs(3), "{waited:?}");
        assert_eq!(log.starts.load(Ordering::SeqCst), 1, "no second VM");
    }

    #[tokio::test]
    async fn a_boot_that_hangs_ends_when_its_run_is_cancelled() {
        let (pool, log) = pool(IDLE_STOP);
        log.slow_boot.store(true, Ordering::SeqCst);
        let output = tokio::time::timeout(
            Duration::from_secs(3),
            cancelled_after(&pool, "/p", false, Duration::from_millis(200)),
        )
        .await
        .expect("the cancel ends the wait")
        .expect("not an error");
        assert!(output.cancelled && output.exit.is_none());
        log.slow_boot.store(false, Ordering::SeqCst);
        pool.prepare(Path::new("/p"), false)
            .await
            .expect("the next run boots");
        assert_eq!(log.starts.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_backend_whose_vms_share_no_disk_boots_without_waiting() {
        let log = Arc::new(Log::default());
        let config_log = log.clone();
        let pool: Arc<Pool<Apart>> = Pool::new(IDLE_STOP, move |vm: VmConfig| {
            (config_log.clone(), vm.network)
        });
        let project = Path::new("/p");
        pool.prepare(project, false).await.expect("starts");
        log.stuck.store(true, Ordering::SeqCst);
        tokio::time::timeout(Duration::from_secs(2), pool.prepare(project, true))
            .await
            .expect("does not wait for the old VM")
            .expect("starts");
        assert_eq!(log.starts.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_run_during_an_idle_stop_boots_after_the_stop_ends() {
        let (pool, log) = pool(Duration::ZERO);
        let project = Path::new("/p");
        pool.prepare(project, false).await.expect("starts");
        let stopping = pool.clone();
        let idle = tokio::spawn(async move { stopping.stop_idle().await });
        tokio::time::sleep(Duration::from_millis(10)).await;
        pool.exec(
            project,
            false,
            &run("true"),
            &CancelToken::new(),
            CaptureLimits::unbounded(),
        )
        .await
        .expect("runs");
        idle.await.expect("joins");
        assert_eq!(log.starts.load(Ordering::SeqCst), 2);
        assert!(!log.overlapped.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_reset_cancels_runs_stops_the_vm_and_holds_off_the_next_boot() {
        let (pool, log) = pool(IDLE_STOP);
        let project = Path::new("/p");
        let run_pool = pool.clone();
        let running = tokio::spawn(async move {
            run_pool
                .exec(
                    Path::new("/p"),
                    false,
                    &run("hang"),
                    &CancelToken::new(),
                    CaptureLimits::unbounded(),
                )
                .await
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        let turn = tokio::time::timeout(Duration::from_secs(2), pool.stopped(project))
            .await
            .expect("the run is cancelled, so the stop does not wait for it")
            .expect("stopped");
        let output = running.await.expect("joins").expect("ends");
        assert!(output.cancelled, "the run was cancelled");
        assert_eq!(log.stops.load(Ordering::SeqCst), 1, "the VM stopped");
        assert!(pool.running().is_empty());

        let next_pool = pool.clone();
        let next = tokio::spawn(async move { next_pool.prepare(Path::new("/p"), false).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            log.starts.load(Ordering::SeqCst),
            1,
            "no boot while reset holds the turn"
        );
        drop(turn);
        next.await.expect("joins").expect("starts");
        assert_eq!(log.starts.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_reset_during_a_boot_ends_the_boot() {
        let (pool, log) = pool(IDLE_STOP);
        log.slow_boot.store(true, Ordering::SeqCst);
        let boot_pool = pool.clone();
        let booting = tokio::spawn(async move { boot_pool.prepare(Path::new("/p"), false).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let turn = tokio::time::timeout(Duration::from_secs(3), pool.stopped(Path::new("/p")))
            .await
            .expect("the boot is given up, so the reset does not wait for it")
            .expect("stopped");
        booting.await.expect("joins").expect("the prepare ends");
        drop(turn);
    }

    #[tokio::test]
    async fn an_unreachable_vm_is_replaced_on_the_next_run() {
        let (pool, log) = pool(IDLE_STOP);
        let project = Path::new("/p");
        let error = pool
            .exec(
                project,
                false,
                &run("unreachable"),
                &CancelToken::new(),
                CaptureLimits::unbounded(),
            )
            .await
            .expect_err("the failed run reports it");
        assert!(matches!(error, SandboxError::Agent(_)), "{error}");
        pool.exec(
            project,
            false,
            &run("true"),
            &CancelToken::new(),
            CaptureLimits::unbounded(),
        )
        .await
        .expect("runs");
        assert_eq!(log.starts.load(Ordering::SeqCst), 2, "a new VM booted");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            log.stops.load(Ordering::SeqCst),
            1,
            "the dead one is stopped"
        );
        assert!(
            !log.overlapped.load(Ordering::SeqCst),
            "before the new one booted"
        );
    }

    #[tokio::test]
    async fn a_run_in_a_vm_that_is_gone_goes_once_to_a_new_one() {
        let (pool, log) = pool(IDLE_STOP);
        let project = Path::new("/p");
        let output = pool
            .exec(
                project,
                false,
                &run("gone"),
                &CancelToken::new(),
                CaptureLimits::unbounded(),
            )
            .await
            .expect("runs in the new VM");
        assert_eq!(output.exit.and_then(|exit| exit.code), Some(0));
        assert_eq!(log.starts.load(Ordering::SeqCst), 2, "a new VM booted");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            log.stops.load(Ordering::SeqCst),
            1,
            "the gone one is stopped"
        );
    }
}
