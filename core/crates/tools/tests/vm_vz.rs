//! Boots real VMs with Apple's Virtualization framework. Runs only when DRAGGY_VZ_LAUNCHER, DRAGGY_VZ_KERNEL,
//! DRAGGY_VZ_INITRAMFS and DRAGGY_VZ_ROOT_DISK are set; scripts/sandbox-image/README.md says how to get each.
#![cfg(target_os = "macos")]

use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use draggy_tools::spawn::{CancelToken, CaptureLimits, Stream};
use draggy_tools::vm::vz::{VzConfig, VzSandbox};
use draggy_tools::vm::{ExecOutput, ExecRequest, Sandbox, SandboxError, VmConfig};

/// Set only in the child process that the parent-death test starts and then kills.
const HOLD_PROJECT: &str = "DRAGGY_VZ_TEST_HOLD_PROJECT";
/// Set only in the child process that the planted-folder test starts in a temp folder of its own.
const PLANT_VICTIM: &str = "DRAGGY_VZ_TEST_PLANT_VICTIM";

fn config(project: &Path, network: bool) -> Option<VzConfig> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let (Some(launcher), Some(kernel), Some(initramfs), Some(root_disk)) = (
        var("DRAGGY_VZ_LAUNCHER"),
        var("DRAGGY_VZ_KERNEL"),
        var("DRAGGY_VZ_INITRAMFS"),
        var("DRAGGY_VZ_ROOT_DISK"),
    ) else {
        eprintln!(
            "skipped: set DRAGGY_VZ_LAUNCHER, DRAGGY_VZ_KERNEL, DRAGGY_VZ_INITRAMFS and DRAGGY_VZ_ROOT_DISK to boot a VM"
        );
        return None;
    };
    Some(VzConfig {
        vm: VmConfig {
            project: project.to_path_buf(),
            network,
            vcpus: 1,
            ram_mib: 512,
        },
        launcher,
        kernel,
        initramfs,
        root_disk,
        // Tests boot VMs in parallel from one image, so none may write it.
        root_read_only: true,
    })
}

async fn boot(project: &Path, network: bool) -> Option<VzSandbox> {
    let config = config(project, network)?;
    let started = Instant::now();
    let vm = VzSandbox::start(config).await.expect("the VM boots");
    eprintln!("boot to agent ready: {} ms", started.elapsed().as_millis());
    Some(vm)
}

async fn run(vm: &VzSandbox, command: &str, cwd: &str) -> ExecOutput {
    let request = ExecRequest {
        command: command.into(),
        cwd: cwd.into(),
        env: vec![("GREETING".into(), "hi".into())],
        ..ExecRequest::default()
    };
    vm.exec(&request, &CancelToken::new(), CaptureLimits::unbounded())
        .await
        .expect("the run completes")
}

fn code(output: &ExecOutput) -> Option<i32> {
    output.exit.and_then(|exit| exit.code)
}

/// The framework runs each VM in its own process, not a child of the launcher; it holds the project share open.
fn vm_process(project: &Path) -> Option<u32> {
    let output = Command::new("lsof")
        .args(["-t", "--"])
        .arg(project)
        .output()
        .expect("lsof runs");
    let pids: Vec<u32> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect();
    assert!(pids.len() <= 1, "more than one holder: {pids:?}");
    pids.first().copied()
}

/// A launcher script in `dir`: `body` runs in sh, and `exec "$REAL" "$@"` in it becomes the real launcher.
fn script_launcher(real: &Path, dir: &Path, body: &str) -> PathBuf {
    let script = dir.join("launcher.sh");
    let text = format!("#!/bin/sh\nREAL='{}'\n{body}\n", real.display());
    std::fs::write(&script, text).expect("writes the script");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    script
}

/// The socket a launcher serves, read from the spec on its command line.
fn launcher_socket(pid: u32) -> PathBuf {
    let output = Command::new("ps")
        .args(["-ww", "-o", "args=", "-p", &pid.to_string()])
        .output()
        .expect("ps runs");
    let args = String::from_utf8_lossy(&output.stdout);
    let (_, rest) = args
        .split_once("\"socket\":\"")
        .expect("the spec names a socket");
    PathBuf::from(rest.split('"').next().expect("closing quote"))
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path)
        .expect("exists")
        .permissions()
        .mode()
        & 0o777
}

/// A killed child stays a zombie until reaped, which counts as gone.
fn alive(pid: u32) -> bool {
    let output = Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .expect("ps runs");
    let state = String::from_utf8_lossy(&output.stdout);
    !state.trim().is_empty() && !state.trim_start().starts_with('Z')
}

/// A networked VM's process can take five seconds to exit after the launcher when several VMs run at once.
async fn assert_gone_soon(pids: &[u32], what: &str) {
    let started = Instant::now();
    while pids.iter().any(|&pid| alive(pid)) && started.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for &pid in pids {
        assert!(!alive(pid), "{pid} outlived {what}");
    }
}

#[tokio::test]
async fn returns_output_and_the_exit_code() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(vm) = boot(project.path(), false).await else {
        return;
    };
    let started = Instant::now();
    let output = run(&vm, "echo $GREETING; echo oops >&2; exit 7", "").await;
    eprintln!("exec round trip: {} ms", started.elapsed().as_millis());
    assert_eq!(code(&output), Some(7));
    assert_eq!(output.stdout.head, "hi\n");
    assert_eq!(output.stderr.head, "oops\n");
    vm.stop().await;
}

#[tokio::test]
async fn a_write_in_the_project_lands_on_the_host() {
    let project = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir(project.path().join("sub")).expect("sub folder");
    let Some(vm) = boot(project.path(), false).await else {
        return;
    };
    let output = run(&vm, "pwd; echo written > out.txt", "sub").await;
    assert_eq!(code(&output), Some(0), "{output:?}");
    assert_eq!(output.stdout.head, "/mnt/project/sub\n");
    let written = std::fs::read_to_string(project.path().join("sub/out.txt"))
        .expect("the file is on the host");
    assert_eq!(written, "written\n");
    vm.stop().await;
}

#[tokio::test]
async fn nothing_outside_the_project_is_visible() {
    let outer = tempfile::tempdir().expect("temp dir");
    let project = outer.path().join("project");
    std::fs::create_dir(&project).expect("project folder");
    let secret = outer.path().join("secret.txt");
    std::fs::write(&secret, "MARKER-OUTSIDE").expect("secret file");
    let Some(vm) = boot(&project, false).await else {
        return;
    };
    let command = format!(
        "cat ../secret.txt '{}' 2>/dev/null; grep -rls MARKER-OUTSIDE /mnt /tmp /root; true",
        secret.display()
    );
    let output = run(&vm, &command, "").await;
    assert!(output.stdout.head.is_empty(), "{output:?}");
    vm.stop().await;
}

/// Checks that a service on the host's 127.0.0.1 is reached neither at the guest's 127.0.0.1 nor at its gateway.
async fn assert_host_loopback_unreachable(vm: &VzSandbox) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a host loopback port");
    let port = listener.local_addr().expect("bound").port();
    // The image has no ip(8), so the gateway comes from the kernel's routing table.
    let connect = format!(
        "gw=$(python3 -c \"import socket,struct
for line in open('/proc/net/route').readlines()[1:]:
    f = line.split()
    if f[1] == '00000000': print(socket.inet_ntoa(struct.pack('<L', int(f[2], 16))))\"); for host in 127.0.0.1 $gw; do \
         python3 -c \"import socket,sys; socket.create_connection((sys.argv[1], {port}), 3)\" $host && echo reached $host; done; true"
    );
    let output = run(vm, &connect, "").await;
    assert!(
        !output.stdout.head.contains("reached"),
        "the guest reached a host loopback port: {output:?}"
    );
    listener.set_nonblocking(true).expect("non-blocking");
    assert!(
        listener.accept().is_err(),
        "the host saw a connection from the guest"
    );
}

#[tokio::test]
async fn network_off_reaches_neither_host_loopback_nor_dns() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(vm) = boot(project.path(), false).await else {
        return;
    };
    assert_host_loopback_unreachable(&vm).await;
    let dns = run(&vm, "getent hosts example.com", "").await;
    assert_ne!(code(&dns), Some(0), "DNS resolved: {dns:?}");
    vm.stop().await;
}

#[tokio::test]
async fn network_on_reaches_the_internet_but_not_host_loopback() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(vm) = boot(project.path(), true).await else {
        return;
    };
    let dns = run(&vm, "getent hosts example.com", "").await;
    assert_eq!(code(&dns), Some(0), "DNS failed: {dns:?}");
    let https = run(
        &vm,
        "python3 -c \"import socket; socket.create_connection(('example.com', 443), 5)\"",
        "",
    )
    .await;
    assert_eq!(code(&https), Some(0), "HTTPS connect failed: {https:?}");
    assert_host_loopback_unreachable(&vm).await;
    let pids = [
        vm.pid().expect("the launcher runs"),
        vm_process(project.path()).expect("the VM process runs"),
    ];
    vm.stop().await;
    assert_gone_soon(&pids, "stop").await;
}

#[tokio::test]
async fn cancel_ends_a_run_at_once_and_leaves_nothing() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(vm) = boot(project.path(), false).await else {
        return;
    };
    let cancel = CancelToken::new();
    let later = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        later.cancel();
    });
    let request = ExecRequest {
        command: "sleep 30".into(),
        ..ExecRequest::default()
    };
    let started = Instant::now();
    let output = vm
        .exec(&request, &cancel, CaptureLimits::unbounded())
        .await
        .expect("ends");
    assert!(output.cancelled);
    assert!(
        started.elapsed() < Duration::from_millis(1300),
        "took {:?}",
        started.elapsed()
    );
    // The agent kills the run's group when the host hangs up; give it a moment to reap.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let left = run(
        &vm,
        "cat /proc/[0-9]*/comm 2>/dev/null | grep -c '^sleep$'",
        "",
    )
    .await;
    assert_eq!(left.stdout.head.trim(), "0", "{left:?}");
    let pid = vm.pid().expect("the launcher runs");
    vm.stop().await;
    assert_gone_soon(&[pid], "stop").await;
}

#[tokio::test]
async fn long_commands_with_newlines_work() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(vm) = boot(project.path(), false).await else {
        return;
    };
    let text = "x".repeat(10_000);
    let command = format!("cat <<'EOF' | wc -c\n{text}\nEOF\necho second line");
    let output = run(&vm, &command, "").await;
    assert_eq!(code(&output), Some(0), "{output:?}");
    assert_eq!(output.stdout.head, "10001\nsecond line\n");
    vm.stop().await;
}

/// A dropped sandbox stands in for a cancelled task: neither the launcher nor the VM process may keep running.
#[tokio::test]
async fn dropping_a_networked_vm_leaves_no_vm_process() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(vm) = boot(project.path(), true).await else {
        return;
    };
    let pids = [
        vm.pid().expect("the launcher runs"),
        vm_process(project.path()).expect("the VM process runs"),
    ];
    drop(vm);
    assert_gone_soon(&pids, "the drop").await;
}

#[tokio::test]
async fn output_streams_in_order_before_the_run_ends() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(vm) = boot(project.path(), false).await else {
        return;
    };
    let (sender, mut chunks) = tokio::sync::mpsc::unbounded_channel();
    let request = ExecRequest {
        command: "for i in 1 2 3; do echo $i; sleep 0.3; done".into(),
        output: Some(sender),
        ..ExecRequest::default()
    };
    let started = Instant::now();
    let reader = tokio::spawn(async move {
        let mut seen = Vec::new();
        while let Some((stream, text)) = chunks.recv().await {
            assert_eq!(stream, Stream::Stdout);
            seen.push((started.elapsed(), text));
        }
        seen
    });
    let output = vm
        .exec(&request, &CancelToken::new(), CaptureLimits::unbounded())
        .await
        .expect("the run completes");
    let ended = started.elapsed();
    drop(request);
    let seen = reader.await.expect("joins");
    let text: String = seen.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(text, "1\n2\n3\n");
    assert_eq!(output.stdout.head, text);
    assert!(
        seen[0].0 + Duration::from_millis(500) < ended,
        "the first line came at {:?}, the run ended at {ended:?}",
        seen[0].0
    );
    vm.stop().await;
}

#[tokio::test]
async fn stop_leaves_neither_the_launcher_nor_the_vm_process() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(vm) = boot(project.path(), false).await else {
        return;
    };
    let pids = [
        vm.pid().expect("the launcher runs"),
        vm_process(project.path()).expect("the VM process runs"),
    ];
    vm.stop().await;
    assert_gone_soon(&pids, "stop").await;
}

#[tokio::test]
async fn the_launcher_exits_when_the_guest_stops() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(vm) = boot(project.path(), false).await else {
        return;
    };
    let pids = [
        vm.pid().expect("the launcher runs"),
        vm_process(project.path()).expect("the VM process runs"),
    ];
    // The shell's parent is the agent; /init powers the VM off when the agent exits.
    let request = ExecRequest {
        command: "kill -KILL $PPID".into(),
        ..ExecRequest::default()
    };
    let _ = vm
        .exec(&request, &CancelToken::new(), CaptureLimits::unbounded())
        .await;
    assert_gone_soon(&pids, "the guest").await;
    vm.stop().await;
}

/// Not a test of its own: the parent-death test runs this in a child process, then kills that process.
#[tokio::test]
async fn holds_a_vm_until_killed() {
    let Some(project) = std::env::var_os(HOLD_PROJECT).map(PathBuf::from) else {
        return;
    };
    let vm = boot(&project, false).await.expect("configured");
    println!("HOLDING {}", vm.pid().expect("the launcher runs"));
    tokio::time::sleep(Duration::from_secs(60)).await;
    vm.stop().await;
}

#[tokio::test]
async fn the_vm_ends_when_its_parent_dies() {
    let project = tempfile::tempdir().expect("temp dir");
    if config(project.path(), false).is_none() {
        return;
    }
    let mut parent = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "holds_a_vm_until_killed", "--nocapture"])
        .env(HOLD_PROJECT, project.path())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the parent starts");
    let mut lines = BufReader::new(parent.stdout.take().expect("stdout")).lines();
    let launcher: u32 = lines
        .find_map(|line| line.ok()?.strip_prefix("HOLDING ")?.parse().ok())
        .expect("the parent boots a VM");
    let pids = [
        launcher,
        vm_process(project.path()).expect("the VM process runs"),
    ];
    parent.kill().expect("killed");
    parent.wait().expect("reaped");
    assert_gone_soon(&pids, "its parent").await;
    // A killed parent never runs the sandbox's Drop, so its socket folder is left to remove here.
    let prefix = format!("draggy-vm-{}-", parent.id());
    for entry in std::fs::read_dir(std::env::temp_dir())
        .expect("temp dir")
        .flatten()
    {
        if entry.file_name().to_string_lossy().starts_with(&prefix) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[tokio::test]
async fn a_launcher_without_the_entitlement_says_so() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(mut config) = config(project.path(), false) else {
        return;
    };
    let unsigned = project.path().join("draggy-sandbox");
    std::fs::copy(&config.launcher, &unsigned).expect("copies the launcher");
    // An ad hoc signature with no entitlements replaces the one that carries it.
    let status = Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(&unsigned)
        .status()
        .expect("codesign runs");
    assert!(status.success());
    config.launcher = unsigned;
    let error = VzSandbox::start(config).await.err().expect("refused");
    assert!(
        matches!(&error, SandboxError::Boot(message) if message.contains("com.apple.security.virtualization")),
        "{error}"
    );
}

#[tokio::test]
async fn a_missing_kernel_is_named_in_the_boot_error() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(mut config) = config(project.path(), false) else {
        return;
    };
    config.kernel = project.path().join("no-such-Image");
    let error = VzSandbox::start(config).await.err().expect("refused");
    assert!(
        matches!(&error, SandboxError::Boot(message) if message.contains("kernel") && message.contains("No such file")),
        "{error}"
    );
}

/// Not a test of its own: the planted-folder test runs this in a child process with a temp folder of its own.
#[tokio::test]
async fn boots_past_a_planted_folder() {
    let Some(victim) = std::env::var_os(PLANT_VICTIM).map(PathBuf::from) else {
        return;
    };
    // What another user of a shared temp folder could leave under the name of this process's first VM.
    let planted = std::env::temp_dir().join(format!("draggy-vm-{}-0", std::process::id()));
    std::fs::create_dir_all(planted.join("agent")).expect("planted folder");
    std::os::unix::fs::symlink(&victim, planted.join("agent/agent.py")).expect("planted link");
    drop(UnixListener::bind(planted.join("agent.sock")).expect("stale socket"));
    let project = tempfile::tempdir().expect("temp dir");
    let vm = boot(project.path(), false).await.expect("configured");
    assert_eq!(run(&vm, "echo ran", "").await.stdout.head, "ran\n");
    let dir = launcher_socket(vm.pid().expect("the launcher runs"))
        .parent()
        .expect("a folder")
        .to_path_buf();
    assert_ne!(dir, planted);
    assert_eq!(mode(&dir), 0o700, "{}", dir.display());
    println!("BOOTED PAST {}", planted.display());
    vm.stop().await;
}

#[tokio::test]
async fn a_planted_temp_folder_is_skipped_and_never_written_through() {
    let temp = tempfile::tempdir().expect("temp dir");
    if config(temp.path(), false).is_none() {
        return;
    }
    let victim = temp.path().join("victim.txt");
    std::fs::write(&victim, "untouched").expect("victim file");
    let tmpdir = temp.path().join("tmp");
    std::fs::create_dir(&tmpdir).expect("temp folder");
    let child = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "boots_past_a_planted_folder", "--nocapture"])
        .env(PLANT_VICTIM, &victim)
        .env("TMPDIR", &tmpdir)
        .output()
        .expect("the child runs");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(
        child.status.success() && printed.contains("BOOTED PAST"),
        "{printed}"
    );
    assert_eq!(
        std::fs::read_to_string(&victim).expect("victim"),
        "untouched"
    );
}

#[tokio::test]
async fn the_socket_is_owner_only_whatever_the_umask() {
    let project = tempfile::tempdir().expect("temp dir");
    let scripts = tempfile::tempdir().expect("temp dir");
    let Some(mut config) = config(project.path(), false) else {
        return;
    };
    config.launcher = script_launcher(
        &config.launcher,
        scripts.path(),
        "umask 000\nexec \"$REAL\" \"$@\"",
    );
    let vm = VzSandbox::start(config).await.expect("the VM boots");
    let socket = launcher_socket(vm.pid().expect("the launcher runs"));
    assert_eq!(mode(&socket), 0o600, "{}", socket.display());
    vm.stop().await;
}

/// A launcher started from the GUI gets a soft limit of 256 descriptors, which caps it at 64 runs unless raised.
#[tokio::test]
async fn a_hundred_overlapping_runs_fit_under_a_gui_descriptor_limit() {
    let project = tempfile::tempdir().expect("temp dir");
    let scripts = tempfile::tempdir().expect("temp dir");
    let Some(mut config) = config(project.path(), false) else {
        return;
    };
    let body = "ulimit -S -n 256\nexec \"$REAL\" \"$@\"";
    config.launcher = script_launcher(&config.launcher, scripts.path(), body);
    let vm = Arc::new(VzSandbox::start(config).await.expect("the VM boots"));
    let cancel = CancelToken::new();
    let (sender, mut chunks) = tokio::sync::mpsc::unbounded_channel();
    let mut runs = tokio::task::JoinSet::new();
    // Each run starts once the one before it prints, so all 100 are running at the end.
    for started in 0..100 {
        let (vm, cancel) = (vm.clone(), cancel.clone());
        let request = ExecRequest {
            command: "echo up; sleep 120".into(),
            output: Some(sender.clone()),
            ..ExecRequest::default()
        };
        runs.spawn(async move { vm.exec(&request, &cancel, CaptureLimits::unbounded()).await });
        let up = tokio::time::timeout(Duration::from_secs(10), chunks.recv()).await;
        assert!(matches!(up, Ok(Some(_))), "{started} runs started");
    }
    assert_eq!(run(&vm, "echo alive", "").await.stdout.head, "alive\n");
    cancel.cancel();
    while let Some(ended) = runs.join_next().await {
        assert!(ended.expect("joins").expect("ends").cancelled);
    }
    Arc::into_inner(vm).expect("every run ended").stop().await;
}

/// Stands in for a launcher that exits before core has read what it wrote: the words arrive after the exit.
#[tokio::test]
async fn a_boot_error_keeps_what_the_launcher_wrote_last() {
    let scripts = tempfile::tempdir().expect("temp dir");
    let Some(mut config) = config(scripts.path(), false) else {
        return;
    };
    let body = "(sleep 0.5; echo 'sandbox: the last words' >&2) &\nexit 65";
    config.launcher = script_launcher(&config.launcher, scripts.path(), body);
    let error = VzSandbox::start(config).await.err().expect("refused");
    assert!(
        matches!(&error, SandboxError::Boot(message) if message.contains("the last words")),
        "{error}"
    );
}

#[tokio::test]
async fn a_guest_that_never_answers_reports_the_console_tail() {
    let scripts = tempfile::tempdir().expect("temp dir");
    let Some(mut config) = config(scripts.path(), false) else {
        return;
    };
    let body = "echo 'sandbox: stuck before the agent' >&2\nexec sleep 60";
    config.launcher = script_launcher(&config.launcher, scripts.path(), body);
    let error = VzSandbox::start(config).await.err().expect("refused");
    let SandboxError::Boot(message) = &error else {
        panic!("{error}");
    };
    assert!(
        message.contains("did not answer") && message.contains("stuck before the agent"),
        "{message}"
    );
}

/// The kernel restarts the guest at once (panic=-1) and the launcher ends, so no run is left waiting on the old one.
#[tokio::test]
async fn a_guest_kernel_panic_ends_the_vm_and_its_runs() {
    let project = tempfile::tempdir().expect("temp dir");
    let Some(vm) = boot(project.path(), false).await else {
        return;
    };
    let pids = [
        vm.pid().expect("the launcher runs"),
        vm_process(project.path()).expect("the VM process runs"),
    ];
    let request = ExecRequest {
        command: "echo c > /proc/sysrq-trigger".into(),
        ..ExecRequest::default()
    };
    let panicked = tokio::time::timeout(
        Duration::from_secs(10),
        vm.exec(&request, &CancelToken::new(), CaptureLimits::unbounded()),
    )
    .await;
    assert!(
        matches!(panicked, Ok(Err(_))),
        "the run did not fail: {panicked:?}"
    );
    assert_gone_soon(&pids, "the panic").await;
    let after = ExecRequest {
        command: "true".into(),
        ..ExecRequest::default()
    };
    let later = tokio::time::timeout(
        Duration::from_secs(5),
        vm.exec(&after, &CancelToken::new(), CaptureLimits::unbounded()),
    )
    .await;
    assert!(matches!(later, Ok(Err(_))), "a later run: {later:?}");
    vm.stop().await;
}
