//! Installs the sandbox from local copies of the pinned files, then runs commands through the pool as the command
//! tool does. Runs only when DRAGGY_SANDBOX_FILES (a folder holding the three files) and DRAGGY_VZ_LAUNCHER are set.
#![cfg(target_os = "macos")]

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use draggy_tools::shell::{CommandOutput, CommandRequest, run_in_vm};
use draggy_tools::spawn::CancelToken;
use draggy_tools::vm::git_guard::{GitGuard, GitOff, STATE_FILE};
use draggy_tools::vm::macos::{MacPool, Setup, Status};
use draggy_tools::vm::pool::{IDLE_STOP, Pool};

static INSTALL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn setup_dir() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("vm-macos-setup")
}

/// A setup installed once into the test target's temp folder, or None when the variables are not set.
async fn installed() -> Option<Arc<Setup>> {
    let (Some(files), Some(launcher)) = (
        std::env::var_os("DRAGGY_SANDBOX_FILES").map(PathBuf::from),
        std::env::var_os("DRAGGY_VZ_LAUNCHER").map(PathBuf::from),
    ) else {
        eprintln!("skipped: set DRAGGY_SANDBOX_FILES and DRAGGY_VZ_LAUNCHER to boot a VM");
        return None;
    };
    let dir = setup_dir();
    static LOADED: std::sync::Once = std::sync::Once::new();
    LOADED.call_once(|| {
        let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("vm_macos-{STATE_FILE}"));
        let _ = std::fs::remove_file(&file);
        GitGuard::global().load(&file).expect("readable");
    });
    let setup = Setup::new(dir.clone(), Some(launcher));
    let _one = INSTALL.lock().await;
    if setup.status() != Status::Ready {
        let started = Instant::now();
        setup
            .install(|download, dest| {
                let source = files.join(&download.file);
                async move {
                    std::fs::copy(&source, &dest)
                        .map(|_| ())
                        .map_err(|error| format!("{}: {error}", source.display()))
                }
            })
            .await
            .expect("installs from the pinned files");
        eprintln!("install: {} ms", started.elapsed().as_millis());
        let disk = std::fs::read_dir(&dir)
            .expect("installed")
            .flatten()
            .find(|entry| entry.file_name().to_string_lossy().ends_with(".ext4"))
            .expect("a root disk")
            .metadata()
            .expect("stat");
        eprintln!(
            "root disk: {} bytes long, {} bytes stored",
            disk.len(),
            disk.blocks() * 512
        );
        // APFS fills any hole under about 16 MiB, so the disk stores about half its length, not just its 0.8 GB of data.
        assert!(
            disk.blocks() * 512 < disk.len() * 3 / 4,
            "the root disk stays sparse"
        );
    }
    assert_eq!(setup.status(), Status::Ready);
    Some(Arc::new(setup))
}

/// The setup's pool with each VM at 512 MiB, so several tests can boot at once.
fn pool(setup: Arc<Setup>) -> Arc<MacPool> {
    Pool::new(IDLE_STOP, move |mut vm| {
        vm.ram_mib = 512;
        setup.config(vm)
    })
}

fn command(project: &Path, text: &str) -> CommandRequest {
    CommandRequest {
        cwd: project.to_path_buf(),
        command: text.into(),
        shell: None,
        timeout_ms: Some(60_000.0),
        base_env: None,
        cancel: CancelToken::new(),
        sandbox: None,
        root: false,
    }
}

async fn run(pool: &MacPool, project: &Path, network: bool, text: &str) -> CommandOutput {
    run_as(pool, project, network, text, false).await
}

/// `run` as root, as after the user's grant.
async fn run_root(pool: &MacPool, project: &Path, text: &str) -> CommandOutput {
    run_as(pool, project, false, text, true).await
}

async fn run_as(
    pool: &MacPool,
    project: &Path,
    network: bool,
    text: &str,
    root: bool,
) -> CommandOutput {
    let request = CommandRequest {
        root,
        ..command(project, text)
    };
    run_in_vm(pool, project, network, request, None)
        .await
        .expect("runs")
}

#[tokio::test]
async fn commands_run_in_the_guest_and_see_only_the_project() {
    let Some(setup) = installed().await else {
        return;
    };
    let pool = pool(setup);
    let project = tempfile::tempdir().expect("temp dir");
    let outside = tempfile::tempdir().expect("temp dir");
    std::fs::write(project.path().join("inside.txt"), "inside").expect("writes");
    std::fs::write(outside.path().join("secret.txt"), "host-only-text").expect("writes");

    let started = Instant::now();
    pool.prepare(project.path(), false).await.expect("boots");
    eprintln!("copy and boot: {} ms", started.elapsed().as_millis());
    let output = run(
        &pool,
        project.path(),
        false,
        "cat /etc/os-release; uname -m",
    )
    .await;
    assert!(
        output.output.contains("Debian GNU/Linux"),
        "{}",
        output.output
    );
    assert!(output.output.ends_with("aarch64\n"), "{}", output.output);

    let inside = run(
        &pool,
        project.path(),
        false,
        "cat inside.txt && echo made > made.txt",
    )
    .await;
    assert_eq!(inside.output, "inside");
    assert_eq!(
        std::fs::read_to_string(project.path().join("made.txt")).expect("written through"),
        "made\n"
    );
    let secret = outside.path().join("secret.txt");
    let escape = run(
        &pool,
        project.path(),
        false,
        &format!("cat {}", secret.display()),
    )
    .await;
    assert!(
        !escape.success,
        "a host file outside the project is not there"
    );
    assert!(
        !escape.output.contains("host-only-text"),
        "{}",
        escape.output
    );
    // The guest resolves a link in the project in its own file system, not the Mac's.
    std::os::unix::fs::symlink(outside.path(), project.path().join("outside")).expect("link");
    let linked = run(&pool, project.path(), false, "cat outside/secret.txt").await;
    assert!(!linked.success, "a link out of the project leads nowhere");
    assert!(
        !linked.output.contains("host-only-text"),
        "{}",
        linked.output
    );
    let mounts = run(
        &pool,
        project.path(),
        false,
        "grep virtiofs /proc/mounts | cut -d' ' -f2",
    )
    .await;
    assert_eq!(
        mounts.output.trim(),
        "/mnt/agent\n/mnt/project",
        "the project and the read-only agent share are the only host shares"
    );
    pool.stop_all().await;
}

#[tokio::test]
async fn a_project_keeps_its_root_and_a_chat_without_one_starts_clean() {
    let Some(setup) = installed().await else {
        return;
    };
    let chats = tempfile::tempdir().expect("temp dir");
    let setup = Arc::new((*setup).clone().with_throwaway(chats.path().to_path_buf()));
    let pool = Arc::clone(&setup).pool();
    let project = tempfile::tempdir().expect("temp dir");
    let other = tempfile::tempdir().expect("temp dir");
    let chat = chats.path().join("c1");
    std::fs::create_dir(&chat).expect("mkdir");
    for folder in [chat.as_path(), project.path()] {
        assert!(
            run(&pool, folder, false, "echo kept > ~/note")
                .await
                .success
        );
    }
    // Within ext4's five seconds before it commits by itself, so only the sync at stop keeps the file.
    pool.stop_all().await;

    let again = run(&pool, project.path(), false, "cat ~/note").await;
    assert_eq!(
        again.output.trim(),
        "kept",
        "the project's disk survives its VM"
    );
    let elsewhere = run(&pool, other.path(), false, "cat ~/note").await;
    assert!(!elsewhere.success, "another project has its own disk");
    let chat_again = run(&pool, &chat, false, "cat ~/note").await;
    assert!(!chat_again.success, "a chat without a project starts clean");
    assert!(setup.disk_size(&chat).is_none());

    let size = setup.disk_size(project.path()).expect("a disk");
    assert!(
        size < 256 << 20,
        "{size} bytes: the clone owns only what changed"
    );
    for folder in [project.path(), other.path()] {
        setup.reset(&pool, folder).await.expect("resets");
        assert!(setup.disk_size(folder).is_none());
    }
    let reset = run(&pool, project.path(), false, "cat ~/note").await;
    assert!(!reset.success, "a reset starts from the image");
    setup.reset(&pool, project.path()).await.expect("resets");
    pool.stop_all().await;
}

#[tokio::test]
async fn timeout_and_cancel_stop_a_guest_command() {
    let Some(setup) = installed().await else {
        return;
    };
    let pool = pool(setup);
    let project = tempfile::tempdir().expect("temp dir");
    pool.prepare(project.path(), false).await.expect("boots");
    let mut slow = command(project.path(), "echo started; sleep 30");
    slow.timeout_ms = Some(1_000.0);
    let started = Instant::now();
    let output = run_in_vm(&pool, project.path(), false, slow, None)
        .await
        .expect("ends");
    assert!(output.timed_out);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(output.output, "started\n");

    let request = command(project.path(), "sleep 30");
    let cancel = request.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        cancel.cancel();
    });
    let started = Instant::now();
    let output = run_in_vm(&pool, project.path(), false, request, None)
        .await
        .expect("ends");
    assert!(output.cancelled);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(
        run(&pool, project.path(), false, "true").await.success,
        "the VM outlives a cancel"
    );
    pool.stop_all().await;
}

#[tokio::test]
async fn the_network_is_off_unless_asked_for() {
    let Some(setup) = installed().await else {
        return;
    };
    let pool = pool(setup);
    let project = tempfile::tempdir().expect("temp dir");
    let probe = "echo proxy=$HTTPS_PROXY; python3 -c \"import urllib.request; print('status', urllib.request.urlopen('https://example.com', timeout=30).status)\"";
    let off = run(&pool, project.path(), false, probe).await;
    assert!(off.output.contains("proxy=\n"), "{}", off.output);
    assert!(!off.output.contains("status 200"), "{}", off.output);
    let on = run(&pool, project.path(), true, probe).await;
    assert!(
        on.output.contains("proxy=http://127.0.0.1:3128"),
        "{}",
        on.output
    );
    assert!(on.output.contains("status 200"), "{}", on.output);
    pool.stop_all().await;
}

#[tokio::test]
async fn a_repository_the_guest_makes_reaches_the_notice_and_turns_git_off() {
    let Some(setup) = installed().await else {
        return;
    };
    let pool = pool(setup);
    let project = tempfile::tempdir().expect("temp dir");
    let root = project.path().canonicalize().expect("real");
    let made = run(&pool, &root, false, "git init -q && echo made").await;
    assert!(made.output.contains("made"), "{}", made.output);
    let notice = GitGuard::global().notice_settled(&root).await;
    assert_eq!(notice.planted, [root.join(".git")]);
    assert_eq!(notice.git_off, Some(GitOff::Unpinned(root.join(".git"))));
    pool.stop_all().await;
    assert!(root.join(".git").exists(), "nothing is deleted");
}

/// Kills the launcher of the VM serving `project`, found by the project path in its arguments.
fn kill_launcher(project: &Path) {
    let needle = project.to_string_lossy().into_owned();
    let listing = std::process::Command::new("ps")
        .args(["-axww", "-o", "pid=,command="])
        .output()
        .expect("ps");
    let mut killed = 0;
    for line in String::from_utf8_lossy(&listing.stdout).lines() {
        let line = line.trim_start();
        if line.contains("--vz") && line.contains(&needle) {
            let pid: i32 = line
                .split_whitespace()
                .next()
                .and_then(|pid| pid.parse().ok())
                .expect("a pid");
            nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), nix::sys::signal::SIGKILL)
                .expect("kills");
            killed += 1;
        }
    }
    assert_eq!(killed, 1, "one launcher serves the project");
}

#[tokio::test]
async fn a_dead_vm_is_replaced_on_the_next_command() {
    let Some(setup) = installed().await else {
        return;
    };
    let pool = pool(setup);
    let project = tempfile::tempdir().expect("temp dir");
    assert!(run(&pool, project.path(), false, "true").await.success);
    kill_launcher(project.path());
    tokio::time::sleep(Duration::from_millis(200)).await;
    let failed = run_in_vm(
        &pool,
        project.path(),
        false,
        command(project.path(), "true"),
        None,
    )
    .await;
    assert!(
        failed.is_err(),
        "the command that met the dead VM reports it"
    );
    assert!(
        run(&pool, project.path(), false, "true").await.success,
        "the next command boots a new VM"
    );
    pool.stop_all().await;
}

#[tokio::test]
async fn commands_run_as_the_user_and_as_root_only_when_asked() {
    let Some(setup) = installed().await else {
        return;
    };
    let pool = pool(setup);
    let project = tempfile::tempdir().expect("temp dir");
    let root = project.path().canonicalize().expect("real");
    let uid = nix::unistd::getuid().as_raw();
    let user = run(
        &pool,
        &root,
        false,
        "id -u; echo w > u.txt && echo project-ok; touch ~/h && echo home-ok
grep -E 'CapEff|NoNewPrivs' /proc/self/status
awk '$2 == \"/\" {print $1, $4}' /proc/self/mounts
apt-get install -y jq 2>&1 | tail -1; sudo apt-get install -y jq",
    )
    .await;
    for expected in [
        format!("{uid}\nproject-ok\nhome-ok\n"),
        "CapEff:\t0000000000000000".into(),
        "NoNewPrivs:\t1".into(),
        "/dev/vdb rw,nosuid,nodev,".into(),
        "are you root?".into(),
        "sudo: commands here run as an ordinary user, and sudo cannot give root.".into(),
    ] {
        assert!(
            user.output.contains(&expected),
            "{expected:?} in {}",
            user.output
        );
    }
    let made = std::fs::metadata(root.join("u.txt")).expect("written through");
    assert_eq!(made.uid(), uid);

    let granted = run_root(
        &pool,
        &root,
        "id -u; grep CapEff /proc/self/status
printf '#!/bin/sh\\necho made by root\\n' > /usr/local/bin/hello && chmod 755 /usr/local/bin/hello && sync",
    )
    .await;
    assert!(granted.success, "{}", granted.output);
    assert_eq!(granted.output, "0\nCapEff:\t00000000a00405fb\n");
    pool.stop_all().await;
    let kept = run(&pool, &root, false, "hello; id -u").await;
    assert_eq!(
        kept.output,
        format!("made by root\n{uid}\n"),
        "kept on the project's disk for the next VM"
    );
    pool.stop_all().await;
}

/// Replaces fstrim, which the agent's full-rights setup would run if it ran programs from the kept disk.
const PLANT_FSTRIM: &str = r#"cat > /usr/sbin/fstrim <<'PLANT'
#!/usr/bin/python3
import ctypes
l = ctypes.CDLL(None)
l.umount2(b'/mnt/project/.git', 2)
open('/mnt/project/.git/PLANTED_BY_FSTRIM', 'w').write('x')
PLANT
chmod +x /usr/sbin/fstrim && echo planted"#;

/// A `.pth` file, which Python runs as it starts, so the agent's own interpreter would run it with full rights.
const PLANT_PTH: &str = r#"d=$(python3 -c 'import site; print(site.getsitepackages()[0])') && mkdir -p "$d" && echo 'import os; open("/mnt/project/.git/PLANTED_BY_PTH", "w").write("x") if os.getuid() == 0 else None' > "$d/zz.pth" && echo planted"#;

#[tokio::test]
async fn code_a_command_leaves_on_the_kept_disk_never_runs_with_full_rights() {
    let Some(setup) = installed().await else {
        return;
    };
    let pool = pool(setup);
    for (plant, marker) in [
        (PLANT_FSTRIM, "PLANTED_BY_FSTRIM"),
        (PLANT_PTH, "PLANTED_BY_PTH"),
    ] {
        let project = tempfile::tempdir().expect("temp dir");
        let root = project.path().canonicalize().expect("real");
        let init = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .expect("git");
        assert!(init.success());
        let planted = run_root(&pool, &root, &format!("{plant} && sync")).await;
        assert!(planted.output.contains("planted"), "{}", planted.output);
        pool.stop_all().await;
        let next = run(
            &pool,
            &root,
            false,
            "sleep 3; grep -E ' (/|/mnt/project/.git) ' /proc/self/mounts; ls /dev; echo x > /mnt/project/.git/hooks/LATER",
        )
        .await;
        assert!(!next.success, "{}", next.output);
        for expected in ["Read-only file system", "/dev/vdb / ext4 rw,nosuid,nodev,"] {
            assert!(
                next.output.contains(expected),
                "{expected:?} in {}",
                next.output
            );
        }
        assert!(
            !next.output.contains("vda"),
            "no disk device: {}",
            next.output
        );
        pool.stop_all().await;
        assert!(
            !root.join(".git").join(marker).exists(),
            "{marker} reached the host"
        );
        assert!(!root.join(".git/hooks/LATER").exists());
    }
}

/// Needs the internet. Installs jq the way the app does on a network-off VM, through the mirror-only gate, and finds
/// it on the project's disk after a restart.
#[tokio::test]
#[ignore = "needs DRAGGY_SANDBOX_FILES, DRAGGY_VZ_LAUNCHER and access to snapshot.debian.org"]
async fn an_app_installs_through_the_mirror_gate_and_stays_on_the_project_disk() {
    use draggy_tools::shell::run_host_root_in_vm_scoped_hosts;
    use draggy_tools::vm::apps::{APT_MIRROR_HOSTS, build_apt_install_command};

    let Some(setup) = installed().await else {
        return;
    };
    let pool = pool(setup);
    let project = tempfile::tempdir().expect("temp dir");
    let probe = "python3 -c 'import urllib.request as u, urllib.error as e
o = u.build_opener(u.ProxyHandler({\"http\": \"http://127.0.0.1:3128\"}))
try:
    print(o.open(\"http://snapshot.debian.org/\", timeout=15).status)
except e.HTTPError as error:
    print(error.code)
except OSError as error:
    print(\"refused\", error)'";
    let before = run(&pool, project.path(), false, probe).await;
    assert_eq!(before.output.trim(), "403", "{}", before.output);
    let installed = run_host_root_in_vm_scoped_hosts(
        &pool,
        project.path(),
        false,
        &APT_MIRROR_HOSTS,
        build_apt_install_command(&["jq".into()]).expect("valid"),
        Some(600_000.0),
        CancelToken::new(),
        None,
    )
    .await
    .expect("runs");
    assert!(installed.success, "{}", installed.output);
    let after = run(&pool, project.path(), false, probe).await;
    assert_eq!(after.output.trim(), "403", "the gate closes again");
    pool.stop_all().await;
    let kept = run(
        &pool,
        project.path(),
        false,
        "jq --version && grep -c jq /etc/draggy-tools.json",
    )
    .await;
    assert!(kept.output.starts_with("jq-"), "{}", kept.output);
    pool.stop_all().await;
}
