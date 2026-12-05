//! The model's commands in a sandbox: one per project from core's pool, a libkrun VM on Linux, a Virtualization
//! framework VM on an Apple silicon Mac and a WSL container on Windows, set up only after the user agrees.

use std::path::Path;

use draggy_tools::vm::git_guard::{GitGuard, GitOff, Notice};
use serde_json::{Value, json};

mod host {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, LazyLock, Mutex, OnceLock};
    use std::time::Duration;

    use draggy_tools::shell::{CommandRequest, run_host_root_in_vm_scoped_hosts, run_in_vm};
    use draggy_tools::spawn::CancelToken;
    use draggy_tools::vm::apps::{
        APT_MIRROR_HOSTS, AppInstallKind, AppInstallScope, CURATED_PACKS,
        build_apt_install_command, resolve_request,
    };
    #[cfg(target_os = "linux")]
    use draggy_tools::vm::linux::{LinuxPool as HostPool, Setup};
    #[cfg(target_os = "macos")]
    use draggy_tools::vm::macos::{MacPool as HostPool, Setup};
    use draggy_tools::vm::setup::{
        Download, ImageKind, LOW_DISK_BLOCK_BYTES, LOW_DISK_WARN_BYTES, SandboxTier, Status,
        all_tiers, check_free_space, free_bytes, pinned_for_tier, save_selected_tier,
    };
    use draggy_tools::vm::storage::{
        StoragePolicy, delete_project_disk, inspect as inspect_storage, load_policy, now_ms,
        project_disk_path, remove_base_image, reset_project_disk, save_policy, sweep_expired,
    };
    #[cfg(windows)]
    use draggy_tools::vm::windows::{Setup, WindowsPool as HostPool};
    use serde_json::{Value, json};

    /// One command for the project's VM, as `commands:run` hands it over.
    pub struct VmRun {
        pub run_id: String,
        pub root: PathBuf,
        pub command: String,
        pub shell: Option<String>,
        pub timeout: Option<f64>,
        pub network: bool,
        pub on_output: Arc<dyn Fn(&str) + Send + Sync>,
    }

    pub struct VmAppInstall {
        pub run_id: String,
        pub root: PathBuf,
        pub network: bool,
        pub kind: AppInstallKind,
        pub targets: Vec<String>,
        pub scope: AppInstallScope,
        pub on_output: Arc<dyn Fn(&str) + Send + Sync>,
    }

    #[cfg(not(windows))]
    const LAUNCHER: &str = "draggy-sandbox";
    /// A download that sends nothing for this long is given up.
    const STALL: Duration = Duration::from_secs(30);
    /// WSL's own install downloads its package, so it gets as long as the image import.
    #[cfg(windows)]
    const WSL_STEP: Duration = Duration::from_secs(30 * 60);
    /// Told to the model when no VM can run its command, so it asks the user instead.
    const NOT_READY: &str = "The sandbox VM is not set up on this computer, so the command was not run. Ask with request_outside_sandbox to run it with the user's approval.";
    /// For a sandbox that is set up but failed or did not answer, which Draggy checks again.
    const NOT_ANSWERING: &str = "The sandbox is not working, so the command was not run. Draggy checks it again in the background. Ask with request_outside_sandbox to run it with the user's approval.";

    struct Vms {
        setup: Arc<Setup>,
        pool: Arc<HostPool>,
    }

    static VMS: OnceLock<Vms> = OnceLock::new();
    static RUNS: LazyLock<Mutex<HashMap<String, CancelToken>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    /// Made on first use, inside the async runtime the idle watch needs.
    fn vms(data_dir: &Path, resource_dir: Option<&Path>) -> &'static Vms {
        VMS.get_or_init(|| {
            #[cfg(target_os = "linux")]
            let setup = {
                let launcher = super::super::launch::find_launcher(resource_dir, LAUNCHER);
                let lib_dir = resource_dir.map(|dir| dir.join("sandbox").join("krun"));
                // Chats without a project, in the storage's chats folder, get a throwaway layer.
                let setup = Setup::new(data_dir.join("sandbox").join("vm"), launcher, lib_dir)
                    .with_throwaway(data_dir.join("chats"));
                setup.sweep_runs();
                // A new image leaves a mark for the chat's one notice, which the CLI also takes.
                setup.sweep_projects();
                Arc::new(setup)
            };
            #[cfg(target_os = "macos")]
            let setup = {
                let launcher = super::super::launch::find_launcher(resource_dir, LAUNCHER);
                // Chats without a project get a throwaway disk, as on Linux.
                let setup = Setup::new(data_dir.join("sandbox").join("vm"), launcher)
                    .with_throwaway(data_dir.join("chats"));
                setup.sweep_runs();
                setup.sweep_projects();
                Arc::new(setup)
            };
            #[cfg(windows)]
            let setup = {
                let _ = resource_dir;
                let setup = Arc::new(Setup::new(data_dir.join("sandbox").join("wsl")));
                // Containers a crashed run left behind; the first boot does not wait for it.
                let sweeping = Arc::clone(&setup);
                tokio::spawn(async move { sweeping.sweep_runs().await });
                setup
            };
            let pool = Arc::clone(&setup).pool();
            pool.watch_idle();
            Vms { setup, pool }
        })
    }

    /// Linux and macOS look at files; Windows asks WSL once per run of the app.
    async fn current(setup: &Setup) -> Status {
        #[cfg(not(windows))]
        return setup.status();
        #[cfg(windows)]
        return setup.status().await;
    }

    /// For a command: on Windows the last answer, so WSL that hangs refuses at once; the renderer and the button check again.
    async fn last(setup: &Setup) -> Status {
        #[cfg(not(windows))]
        return setup.status();
        #[cfg(windows)]
        return setup.last().await;
    }

    /// The status, selected/installed tier metadata, disk headroom, and on Windows `resume`. `fresh` asks WSL again at
    /// once, for the notice's button. An Intel Mac answers `macos`.
    pub async fn status(data_dir: &Path, resource_dir: Option<&Path>, fresh: bool) -> Value {
        let setup = &vms(data_dir, resource_dir).setup;
        #[cfg(windows)]
        if fresh {
            setup.forget();
        }
        #[cfg(not(windows))]
        let _ = fresh;
        let status = current(setup).await;
        // No guest kernel is pinned for Intel Macs, so their commands keep asking first and running on the Mac.
        #[cfg(target_os = "macos")]
        if let Status::Unavailable {
            reason: draggy_tools::vm::setup::Unavailable::Arch,
        } = status
        {
            return json!({ "state": "macos" });
        }
        let mut status = serde_json::to_value(status)
            .unwrap_or_else(|error| json!({ "state": "failed", "error": error.to_string() }));
        #[cfg(not(windows))]
        let (kind, installed_tier) = (ImageKind::Disk, setup.installed_tier());
        #[cfg(windows)]
        let (kind, installed_tier) = (ImageKind::Tarball, setup.installed_tier().await);
        status["tier"] = json!(installed_tier);
        status["selectedTier"] = json!(setup.tier());
        status["tiers"] = json!(all_tiers(kind));
        status["packs"] = json!(CURATED_PACKS);
        let sandbox_dir = data_dir.join("sandbox");
        if let Some(free) = free_bytes(&sandbox_dir) {
            status["hostFreeBytes"] = json!(free);
            status["lowDiskWarn"] = json!(free < LOW_DISK_WARN_BYTES);
            status["lowDiskBlock"] = json!(free < LOW_DISK_BLOCK_BYTES);
        }
        #[cfg(windows)]
        if setup.resume_pending() {
            status["resume"] = json!(true);
        }
        status
    }

    /// Windows: the installer's WSL step, behind the UAC prompt. The renderer calls it only after the user agreed.
    pub async fn install_wsl(data_dir: &Path, resource_dir: Option<&Path>) -> Value {
        #[cfg(windows)]
        let result = {
            use draggy_tools::vm::windows::WslSetupError;
            let setup = &vms(data_dir, resource_dir).setup;
            let elevate = |wsl: PathBuf, args: &'static str| async move {
                super::super::elevate::run_program(&wsl, args, WSL_STEP).await
            };
            match setup.install_wsl_with(elevate).await {
                Err(WslSetupError::Declined) => {
                    return json!({ "success": false, "declined": true });
                }
                Err(WslSetupError::Offline(error)) => {
                    return json!({ "success": false, "offline": true, "error": error });
                }
                other => other.map_err(|error| error.to_string()),
            }
        };
        #[cfg(not(windows))]
        let result: Result<(), String> = {
            let _ = (data_dir, resource_dir);
            Err("WSL is only for Windows.".into())
        };
        match result {
            Ok(()) => json!({ "success": true }),
            Err(error) => json!({ "success": false, "error": error }),
        }
    }

    pub async fn install(
        data_dir: &Path,
        resource_dir: Option<&Path>,
        tier: Option<SandboxTier>,
    ) -> Value {
        let vms = vms(data_dir, resource_dir);
        let outcome = match tier {
            Some(chosen) => vms.setup.install_tier(chosen, fetch).await,
            None => vms.setup.install(fetch).await,
        };
        match outcome {
            Ok(()) => {
                if tier.is_some() {
                    // Stop running VMs so active projects boot the new tier image on their next command.
                    vms.pool.stop_all().await;
                    #[cfg(not(windows))]
                    vms.setup.sweep_projects();
                }
                json!({ "success": true, "tier": vms.setup.tier() })
            }
            Err(error) => json!({ "success": false, "error": error }),
        }
    }

    pub fn set_tier(data_dir: &Path, tier: SandboxTier) -> Value {
        #[cfg(not(windows))]
        let kind = ImageKind::Disk;
        #[cfg(windows)]
        let kind = ImageKind::Tarball;
        if draggy_tools::vm::setup::pinned_for_tier(tier, kind).is_none() {
            return json!({
                "success": false,
                "error": format!("The {} sandbox image is not published yet.", tier.as_str()),
            });
        }
        match save_selected_tier(&data_dir.join("sandbox"), tier) {
            Ok(()) => json!({ "success": true, "tier": tier }),
            Err(error) => json!({ "success": false, "error": error }),
        }
    }

    /// What a Mac's disk owns apart from the blocks its APFS clones share; elsewhere a disk's blocks are its own.
    fn own_bytes(setup: &Setup, file: &Path) -> Option<u64> {
        #[cfg(target_os = "macos")]
        return setup.own_bytes(file);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (setup, file);
            None
        }
    }

    pub fn storage_report(data_dir: &Path, resource_dir: Option<&Path>) -> Value {
        let setup = &vms(data_dir, resource_dir).setup;
        let active = setup.active_image_file();
        let report = inspect_storage(
            &data_dir.join("sandbox"),
            active.as_deref(),
            now_ms(),
            &|file| own_bytes(setup, file),
        );
        serde_json::to_value(report).unwrap_or_else(|_| json!({}))
    }

    pub fn set_storage_policy(
        data_dir: &Path,
        resource_dir: Option<&Path>,
        policy: StoragePolicy,
    ) -> Value {
        let sandbox_dir = data_dir.join("sandbox");
        match save_policy(&sandbox_dir, policy) {
            Ok(saved) => json!({
                "success": true,
                "policy": saved,
                "report": storage_report(data_dir, resource_dir),
            }),
            Err(error) => json!({ "success": false, "error": error }),
        }
    }

    pub fn prune(data_dir: &Path, resource_dir: Option<&Path>) -> Value {
        let setup = &vms(data_dir, resource_dir).setup;
        let sandbox_dir = data_dir.join("sandbox");
        let active = setup.active_image_file();
        let policy = load_policy(&sandbox_dir);
        let outcome = sweep_expired(
            &sandbox_dir,
            active.as_deref(),
            &policy,
            now_ms(),
            &|file| own_bytes(setup, file),
        );
        json!({
            "success": true,
            "outcome": outcome,
            "report": storage_report(data_dir, resource_dir),
        })
    }

    pub fn remove_image(data_dir: &Path, resource_dir: Option<&Path>, file: &str) -> Value {
        let setup = &vms(data_dir, resource_dir).setup;
        let active = setup.active_image_file();
        match remove_base_image(&data_dir.join("sandbox"), file, active.as_deref()) {
            Ok(freed) => json!({
                "success": true,
                "freedBytes": freed,
                "report": storage_report(data_dir, resource_dir),
            }),
            Err(error) => json!({ "success": false, "error": error }),
        }
    }

    pub async fn reset_disk(
        data_dir: &Path,
        resource_dir: Option<&Path>,
        key: &str,
        remove: bool,
    ) -> Value {
        let sandbox_dir = data_dir.join("sandbox");
        let project = match project_disk_path(&sandbox_dir, key) {
            Ok(path) => path,
            Err(error) => return json!({ "success": false, "error": error }),
        };
        let vms = vms(data_dir, resource_dir);
        let pool = &vms.pool;
        let _turn = if let Some(ref project) = project {
            match pool.stopped(project).await {
                Ok(guard) => Some(guard),
                Err(error) => return json!({ "success": false, "error": error.to_string() }),
            }
        } else {
            None
        };
        let _canon_turn = if let Some(ref project) = project
            && let Ok(canon) = std::fs::canonicalize(project)
            && canon != *project
        {
            match pool.stopped(&canon).await {
                Ok(guard) => Some(guard),
                Err(error) => return json!({ "success": false, "error": error.to_string() }),
            }
        } else {
            None
        };
        let own = |file: &Path| own_bytes(&vms.setup, file);
        let res = if remove {
            delete_project_disk(&sandbox_dir, key, &own)
        } else {
            reset_project_disk(&sandbox_dir, key, &own)
        };
        match res {
            Ok(freed) => json!({
                "success": true,
                "freedBytes": freed,
                "report": storage_report(data_dir, resource_dir),
            }),
            Err(error) => json!({ "success": false, "error": error }),
        }
    }

    pub async fn install_app(
        data_dir: &Path,
        resource_dir: Option<&Path>,
        req: VmAppInstall,
    ) -> Value {
        let vms = vms(data_dir, resource_dir);
        if current(&vms.setup).await != Status::Ready {
            return json!({
                "success": false,
                "status": "unavailable",
                "error": NOT_READY,
            });
        }
        let resolved = match resolve_request(req.kind, &req.targets) {
            Ok(res) => res,
            Err(error) => {
                return json!({ "success": false, "status": "failed", "error": error });
            }
        };
        let sandbox_dir = data_dir.join("sandbox");
        if let Err(error) = check_free_space(&sandbox_dir, 0) {
            return json!({ "success": false, "status": "insufficient_disk", "error": error });
        }
        let command = match build_apt_install_command(&resolved.packages) {
            Ok(cmd) => cmd,
            Err(error) => {
                return json!({ "success": false, "status": "failed", "error": error });
            }
        };

        let cancel = CancelToken::new();
        if let Ok(mut runs) = RUNS.lock() {
            runs.insert(req.run_id.clone(), cancel.clone());
        }
        let on_output = req.on_output;
        // Host-controlled root helper in `/` (outside `/mnt/project`) with scoped mirror lease.
        let result = run_host_root_in_vm_scoped_hosts(
            &vms.pool,
            &req.root,
            req.network,
            &APT_MIRROR_HOSTS,
            command,
            Some(600_000.0),
            cancel,
            Some(&|chunk: &str| on_output(chunk)),
        )
        .await;
        if let Ok(mut runs) = RUNS.lock() {
            runs.remove(&req.run_id);
        }
        let git_notice = super::git_notice(&req.root).await;
        match result {
            Ok(output) if output.success => {
                #[cfg(not(windows))]
                let kind = ImageKind::Disk;
                #[cfg(windows)]
                let kind = ImageKind::Tarball;
                let mut updated_default_tier: Option<SandboxTier> = None;
                if req.scope == AppInstallScope::Default
                    && let Some(target_tier) = resolved.implies_tier
                    && pinned_for_tier(target_tier, kind).is_some()
                    && target_tier > vms.setup.tier()
                    && vms
                        .setup
                        .stage_tier_default(target_tier, fetch)
                        .await
                        .is_ok()
                {
                    updated_default_tier = Some(target_tier);
                }
                json!({
                    "success": true,
                    "status": "installed",
                    "packages": resolved.packages,
                    "label": resolved.label,
                    "scope": req.scope,
                    "updatedDefaultTier": updated_default_tier,
                    "output": output.output,
                    "gitNotice": git_notice,
                })
            }
            Ok(output) => json!({
                "success": false,
                "status": "failed",
                "packages": resolved.packages,
                "label": resolved.label,
                "scope": req.scope,
                "updatedDefaultTier": Value::Null,
                "output": output.output,
                "error": format!("Package installation exited with code {:?}.", output.exit_code),
                "gitNotice": git_notice,
            }),
            Err(error) => json!({
                "success": false,
                "status": "failed",
                "packages": resolved.packages,
                "label": resolved.label,
                "scope": req.scope,
                "updatedDefaultTier": Value::Null,
                "error": error.to_string(),
                "gitNotice": git_notice,
            }),
        }
    }

    async fn fetch(download: Download, dest: PathBuf) -> Result<(), String> {
        fetch_within(download, dest, STALL).await
    }

    /// Fails when the server sends nothing for `stall` or more than the pinned size.
    async fn fetch_within(
        download: Download,
        dest: PathBuf,
        stall: Duration,
    ) -> Result<(), String> {
        use std::io::Write;

        let failed = |error: &dyn std::fmt::Display| format!("{}: {error}", download.url);
        let mut response = reqwest::Client::builder()
            .connect_timeout(stall)
            .read_timeout(stall)
            .build()
            .map_err(|error| failed(&error))?
            .get(&download.url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| failed(&error))?;
        let mut file = std::fs::File::create(&dest).map_err(|error| failed(&error))?;
        let mut received = 0u64;
        while let Some(chunk) = response.chunk().await.map_err(|error| failed(&error))? {
            received += chunk.len() as u64;
            if received > download.size {
                return Err(failed(&format!(
                    "sent more than the pinned {} bytes",
                    download.size
                )));
            }
            file.write_all(&chunk).map_err(|error| failed(&error))?;
        }
        Ok(())
    }

    pub async fn prepare(
        data_dir: &Path,
        resource_dir: Option<&Path>,
        root: &Path,
        network: bool,
    ) -> Value {
        let vms = vms(data_dir, resource_dir);
        if current(&vms.setup).await != Status::Ready {
            return json!({ "success": false });
        }
        match vms.pool.prepare(root, network).await {
            Ok(()) => json!({ "success": true }),
            Err(error) => json!({ "success": false, "error": error.to_string() }),
        }
    }

    pub async fn run(data_dir: &Path, resource_dir: Option<&Path>, run: VmRun) -> Value {
        let vms = vms(data_dir, resource_dir);
        let status = last(&vms.setup).await;
        if status != Status::Ready {
            return refusal(&status);
        }
        let cancel = CancelToken::new();
        if let Ok(mut runs) = RUNS.lock() {
            runs.insert(run.run_id.clone(), cancel.clone());
        }
        let request = CommandRequest {
            cwd: run.root.clone(),
            command: run.command,
            shell: run.shell,
            timeout_ms: run.timeout,
            base_env: None,
            cancel,
            sandbox: None,
            // Root for every command until the per-chat grant lands.
            root: true,
        };
        let on_output = run.on_output;
        let result = run_in_vm(
            &vms.pool,
            &run.root,
            run.network,
            request,
            Some(&|chunk: &str| on_output(chunk)),
        )
        .await;
        if let Ok(mut runs) = RUNS.lock() {
            runs.remove(&run.run_id);
        }
        let git_notice = super::git_notice(&run.root).await;
        match result {
            Ok(output) => json!({
                "success": output.success,
                "exitCode": output.exit_code,
                "signal": output.signal,
                "timedOut": output.timed_out,
                "cancelled": output.cancelled,
                "output": output.output,
                "truncated": output.truncated,
                "shell": output.shell,
                "durationMs": u64::try_from(output.duration.as_millis()).unwrap_or(u64::MAX),
                "gitNotice": git_notice,
            }),
            Err(error) => {
                json!({ "success": false, "error": error.to_string(), "gitNotice": git_notice })
            }
        }
    }

    /// Why a command was not run, for the model, with the status the renderer words it from for the user.
    fn refusal(status: &Status) -> Value {
        let error = match status {
            Status::Failed { .. } => NOT_ANSWERING,
            _ => NOT_READY,
        };
        json!({ "success": false, "error": error, "sandbox": status })
    }

    /// Stops a removed project's VM and deletes its kept layer. Windows containers are not kept per project yet.
    pub async fn forget(data_dir: &Path, resource_dir: Option<&Path>, root: &Path) {
        #[cfg(not(windows))]
        {
            let vms = vms(data_dir, resource_dir);
            if let Err(error) = vms.setup.reset(&vms.pool, root).await {
                tracing::warn!(target: "tools.vm", %error, "the removed project's sandbox layer was kept");
            }
        }
        #[cfg(windows)]
        let _ = (data_dir, resource_dir, root);
    }

    pub fn cancel(run_id: &str) -> bool {
        let token = RUNS.lock().ok().and_then(|mut runs| runs.remove(run_id));
        token.map(|token| token.cancel()).is_some()
    }

    /// Cancels every command and leaves the VMs running.
    pub fn cancel_all() {
        let runs: Vec<CancelToken> = RUNS
            .lock()
            .map(|mut runs| runs.drain().map(|(_, token)| token).collect())
            .unwrap_or_default();
        for token in runs {
            token.cancel();
        }
    }

    /// Cancels every command, since the pool waits for running ones, then stops every VM, so none outlives the app.
    pub async fn stop_all() {
        cancel_all();
        if let Some(vms) = VMS.get() {
            vms.pool.stop_all().await;
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::time::Instant;

        #[test]
        fn a_sandbox_that_did_not_answer_is_not_called_missing() {
            let failed = Status::Failed {
                error: r"C:\Program Files\WSL\wslc.exe did not answer in 90 s".into(),
            };
            let refused = refusal(&failed);
            assert_eq!(refused["error"], NOT_ANSWERING);
            assert_eq!(refused["sandbox"]["state"], "failed");
            let missing = refusal(&Status::Missing { bytes: 1 });
            assert_eq!(missing["error"], NOT_READY);
            assert_eq!(missing["sandbox"]["state"], "missing");
        }

        #[tokio::test]
        async fn stopping_cancels_every_vm_command() {
            let token = CancelToken::new();
            RUNS.lock()
                .expect("runs")
                .insert("run-1".into(), token.clone());
            stop_all().await;
            assert!(token.is_cancelled());
            assert!(RUNS.lock().expect("runs").is_empty());
        }

        /// Answers one request with `length` as Content-Length, then `body`, then holds the connection open.
        fn serve(length: usize, body: Vec<u8>) -> Download {
            let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
            let url = format!("http://{}/disk", listener.local_addr().expect("address"));
            std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().expect("accepts");
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request);
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
                std::thread::sleep(Duration::from_secs(5));
            });
            Download {
                url,
                snapshot: String::new(),
                file: "disk".into(),
                size: 100,
                sha256: String::new(),
            }
        }

        #[tokio::test]
        async fn a_stalled_download_fails() {
            let dir = tempfile::tempdir().expect("temp dir");
            let started = Instant::now();
            let error = fetch_within(
                serve(100, vec![1; 10]),
                dir.path().join("disk"),
                Duration::from_millis(300),
            )
            .await
            .expect_err("stalls");
            assert!(started.elapsed() < Duration::from_secs(3), "{error}");
        }

        #[tokio::test]
        async fn a_download_larger_than_its_pin_is_refused() {
            let dir = tempfile::tempdir().expect("temp dir");
            let error = fetch_within(
                serve(1000, vec![1; 1000]),
                dir.path().join("disk"),
                Duration::from_secs(5),
            )
            .await
            .expect_err("too much");
            assert!(error.contains("more than the pinned 100 bytes"), "{error}");
        }
    }
}

/// What a sandbox did to git in `root`, once the scans in flight end, whether or not its VM runs now.
pub async fn git_notice(root: &Path) -> Value {
    notice_json(GitGuard::global().notice_settled(root).await)
}

/// Paths a notice names; `more` counts the rest, since a guest can make thousands and every command result carries it.
const NAMED: usize = 5;

/// One `reason` per way git can be off, so the renderer words each its own way.
fn notice_json(notice: Notice) -> Value {
    let git_off = notice.git_off.and_then(|off| match off {
        GitOff::Unpinned(path) => Some(json!({ "reason": "unpinned", "path": path })),
        GitOff::Unreadable { file, error } => {
            Some(json!({ "reason": "unreadable", "file": file, "error": error }))
        }
        // Only git's own plan gives it; a notice never does.
        GitOff::NoRepo => None,
    });
    let total = notice.planted.len() + notice.changed.len();
    let planted: Vec<_> = notice.planted.into_iter().take(NAMED).collect();
    let changed: Vec<_> = notice
        .changed
        .into_iter()
        .take(NAMED - planted.len())
        .collect();
    let more = total - planted.len() - changed.len();
    json!({ "planted": planted, "changed": changed, "more": more, "gitOff": git_off })
}

/// Whether a sandbox can run commands here: `ready`, `missing` with the download size, `needsWsl`, `unavailable` with
/// the reason, `failed` with WSL's error, or `macos` on an Intel Mac, which has no sandbox. `fresh` asks WSL again at once.
pub async fn status(data_dir: &Path, resource_dir: Option<&Path>, fresh: bool) -> Value {
    host::status(data_dir, resource_dir, fresh).await
}

/// Downloads and sets up what is missing, or switches to `tier` when given. The renderer calls it only after the user
/// agreed, or to resume the setup the Draggy installer began before Windows restarted. It never runs an administrator
/// step.
pub async fn install(
    data_dir: &Path,
    resource_dir: Option<&Path>,
    tier: Option<draggy_tools::vm::setup::SandboxTier>,
) -> Value {
    host::install(data_dir, resource_dir, tier).await
}

/// Windows: installs or updates WSL as the Draggy installer does, behind the UAC prompt, only after the user agreed.
/// Answers `declined` when the user said No at the prompt, `offline` when Windows reported no internet.
pub async fn install_wsl(data_dir: &Path, resource_dir: Option<&Path>) -> Value {
    host::install_wsl(data_dir, resource_dir).await
}

/// Saves the chosen sandbox tier without triggering a download.
pub fn set_tier(data_dir: &Path, tier: draggy_tools::vm::setup::SandboxTier) -> Value {
    host::set_tier(data_dir, tier)
}

pub fn storage_report(data_dir: &Path, resource_dir: Option<&Path>) -> Value {
    host::storage_report(data_dir, resource_dir)
}

pub fn set_storage_policy(
    data_dir: &Path,
    resource_dir: Option<&Path>,
    policy: draggy_tools::vm::storage::StoragePolicy,
) -> Value {
    host::set_storage_policy(data_dir, resource_dir, policy)
}

pub fn prune(data_dir: &Path, resource_dir: Option<&Path>) -> Value {
    host::prune(data_dir, resource_dir)
}

pub fn remove_image(data_dir: &Path, resource_dir: Option<&Path>, file: &str) -> Value {
    host::remove_image(data_dir, resource_dir, file)
}

pub async fn reset_disk(
    data_dir: &Path,
    resource_dir: Option<&Path>,
    key: &str,
    remove: bool,
) -> Value {
    host::reset_disk(data_dir, resource_dir, key, remove).await
}

/// Boots the project's VM ahead of its first command.
pub async fn prepare(
    data_dir: &Path,
    resource_dir: Option<&Path>,
    root: &Path,
    network: bool,
) -> Value {
    host::prepare(data_dir, resource_dir, root, network).await
}

pub use host::{VmAppInstall, VmRun, cancel, cancel_all, forget, install_app, run, stop_all};

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn each_reason_git_is_off_has_its_own_case() {
        let notice = |git_off| Notice {
            planted: vec![PathBuf::from("/p/.git")],
            changed: Vec::new(),
            git_off: Some(git_off),
        };
        let unpinned = notice_json(notice(GitOff::Unpinned(PathBuf::from("/p/.git"))));
        assert_eq!(unpinned["planted"], json!(["/p/.git"]));
        assert_eq!(
            unpinned["gitOff"],
            json!({ "reason": "unpinned", "path": "/p/.git" })
        );
        let unreadable = GitOff::Unreadable {
            file: PathBuf::from("/d/sandbox-git.json"),
            error: "bad".into(),
        };
        assert_eq!(
            notice_json(notice(unreadable))["gitOff"],
            json!({ "reason": "unreadable", "file": "/d/sandbox-git.json", "error": "bad" })
        );
        assert_eq!(notice_json(Notice::default())["gitOff"], Value::Null);
    }

    #[test]
    fn a_notice_names_five_paths_and_counts_the_rest() {
        let paths = |name: &str, count: usize| {
            (0..count)
                .map(|n| PathBuf::from(format!("/p/{name}{n}/.git")))
                .collect()
        };
        let many = notice_json(Notice {
            planted: paths("planted", 3),
            changed: paths("changed", 2997),
            git_off: None,
        });
        assert_eq!(many["planted"].as_array().map(Vec::len), Some(3));
        assert_eq!(
            many["changed"],
            json!(["/p/changed0/.git", "/p/changed1/.git"])
        );
        assert_eq!(many["more"], 2995);
        assert_eq!(notice_json(Notice::default())["more"], 0);
    }
}
