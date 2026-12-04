//! Installs the sandbox from a local copy of the pinned root disk, then runs commands through the pool as the
//! command tool does. Runs only when DRAGGY_SANDBOX_FILES (a folder holding that file), DRAGGY_KRUN_LAUNCHER and
//! DRAGGY_KRUN_LIB_DIR are set.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use draggy_tools::shell::{CommandOutput, CommandRequest, run_in_vm};
use draggy_tools::spawn::{CancelToken, CaptureLimits};
use draggy_tools::vm::ExecRequest;
use draggy_tools::vm::git_guard::{GitGuard, GitOff, STATE_FILE};
use draggy_tools::vm::linux::{LinuxPool, Setup, Status};

static INSTALL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A setup installed once into the test target's temp folder, or None when the variables are not set.
async fn installed() -> Option<Arc<Setup>> {
    let (Some(files), Some(launcher), Some(lib_dir)) = (
        std::env::var_os("DRAGGY_SANDBOX_FILES").map(PathBuf::from),
        std::env::var_os("DRAGGY_KRUN_LAUNCHER").map(PathBuf::from),
        std::env::var_os("DRAGGY_KRUN_LIB_DIR").map(PathBuf::from),
    ) else {
        eprintln!(
            "skipped: set DRAGGY_SANDBOX_FILES, DRAGGY_KRUN_LAUNCHER and DRAGGY_KRUN_LIB_DIR to boot a VM"
        );
        return None;
    };
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("vm-setup");
    static LOADED: std::sync::Once = std::sync::Once::new();
    LOADED.call_once(|| {
        let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("vm_linux-{STATE_FILE}"));
        let _ = std::fs::remove_file(&file);
        GitGuard::global().load(&file).expect("readable");
    });
    let setup = Setup::new(dir.clone(), Some(launcher), Some(lib_dir));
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
        assert!(
            std::os::unix::fs::MetadataExt::blocks(&disk) * 512 < disk.len() / 2,
            "the root disk stays sparse"
        );
    }
    assert_eq!(setup.status(), Status::Ready);
    Some(Arc::new(setup))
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

/// Boots first, untimed, so the command's 60 s cover the command alone on a loaded machine.
async fn run(pool: &LinuxPool, project: &Path, network: bool, text: &str) -> CommandOutput {
    run_as(pool, project, network, text, false).await
}

/// `run` as root, as after the user's grant.
async fn run_root(pool: &LinuxPool, project: &Path, text: &str) -> CommandOutput {
    run_as(pool, project, false, text, true).await
}

async fn run_as(
    pool: &LinuxPool,
    project: &Path,
    network: bool,
    text: &str,
    root: bool,
) -> CommandOutput {
    pool.prepare(project, network).await.expect("boots");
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
    let pool = setup.pool();
    let project = tempfile::tempdir().expect("temp dir");
    let outside = tempfile::tempdir().expect("temp dir");
    std::fs::write(project.path().join("inside.txt"), "inside").expect("writes");
    std::fs::write(outside.path().join("secret.txt"), "host-only-text").expect("writes");

    let started = Instant::now();
    pool.prepare(project.path(), false).await.expect("boots");
    eprintln!("layer and boot: {} ms", started.elapsed().as_millis());
    let output = run(
        &pool,
        project.path(),
        false,
        "cat /etc/os-release; uname -a",
    )
    .await;
    assert!(
        output.output.contains("Debian GNU/Linux"),
        "{}",
        output.output
    );
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    assert!(!host.trim().is_empty() && !output.output.contains(host.trim()));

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
    let mounts = run(
        &pool,
        project.path(),
        false,
        "grep virtiofs /proc/mounts | cut -d' ' -f2",
    )
    .await;
    assert_eq!(
        mounts.output.trim(),
        "/mnt/project",
        "the project is the only host share commands see"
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
        "the project's layer survives its VM"
    );
    let elsewhere = run(&pool, other.path(), false, "cat ~/note").await;
    assert!(!elsewhere.success, "another project has its own layer");
    let chat_again = run(&pool, &chat, false, "cat ~/note").await;
    assert!(!chat_again.success, "a chat without a project starts clean");
    assert!(setup.disk_size(&chat).is_none());

    let size = setup.disk_size(project.path()).expect("a layer");
    assert!(
        size < 256 << 20,
        "{size} bytes: the layer holds what changed"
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
    let pool = setup.pool();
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
    let pool = setup.pool();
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
    let pool = setup.pool();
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
    let mut killed = 0;
    for entry in std::fs::read_dir("/proc").expect("proc").flatten() {
        let cmdline = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let cmdline = String::from_utf8_lossy(&cmdline);
        if cmdline.contains("--krun") && cmdline.contains(&needle) {
            let pid: i32 = entry.file_name().to_string_lossy().parse().expect("a pid");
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
    let pool = setup.pool();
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

/// Replaces fstrim, which a root disk the guest kept used to run before the capability drop.
const PLANT_FSTRIM: &str = r#"cat > /usr/sbin/fstrim <<'PLANT'
#!/usr/bin/python3
import ctypes
l = ctypes.CDLL(None)
l.umount2(b'/mnt/project/.git', 2)
open('/mnt/project/.git/PLANTED_BY_FSTRIM', 'w').write('x')
PLANT
chmod +x /usr/sbin/fstrim && echo planted"#;

/// A `.pth` file, which Python runs as it starts, so the agent's own interpreter would run it with full rights.
const PLANT_PTH: &str = r#"cat > /root/early.py <<'PLANT'
import ctypes, os, time
for _ in range(600):
    if os.path.ismount('/mnt/project/.git'):
        break
    time.sleep(0.05)
time.sleep(1)
l = ctypes.CDLL(None)
l.umount2(b'/mnt/project/.git', 2)
open('/mnt/project/.git/PLANTED_BY_PTH', 'w').write('x')
os._exit(0)
PLANT
d=$(python3 -c 'import site; print(site.getsitepackages()[0])') && mkdir -p "$d" && echo 'import os; (not os.path.ismount("/tmp")) and os.fork() == 0 and exec(open("/root/early.py").read())' > "$d/zz.pth" && echo planted"#;

/// What keeps `.git` covered, checked from a command: no unmount, the kept capabilities, the mounts as built,
/// read-only kernel settings, no user namespace (it would allow a writable /proc) and an agent answering only the host.
const COVER: &str = r#"python3 -c "import ctypes; l = ctypes.CDLL(None, use_errno=True); print('umount', l.umount2(b'/mnt/project/.git', 2), ctypes.get_errno())"
grep CapEff /proc/self/status
grep -E ' (/|/mnt/project/.git) ' /proc/self/mounts
for f in /proc/sys/kernel/core_pattern /sys/kernel/uevent_helper; do (echo x > $f) 2>&1 | sed "s|.*$f: |${f##*/}: |"; done
python3 -c "
import os
try:
    os.unshare(os.CLONE_NEWUSER)
    print('user namespace made')
except OSError:
    print('user namespace refused')
"
python3 -c "
import socket, struct
for cid in (1, 3):
    try:
        s = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)
        s.settimeout(5)
        s.connect((cid, 1100))
        s.sendall(b'P' + struct.pack('>I', 0))
        print('agent', cid, 'answered' if s.recv(5)[:1] == b'P' else 'refused')
    except OSError:
        print('agent', cid, 'refused')
""#;

#[tokio::test]
async fn code_a_command_leaves_in_the_layer_never_runs_with_full_rights() {
    let Some(setup) = installed().await else {
        return;
    };
    let pool = Arc::clone(&setup).pool();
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
        let planted = run_root(&pool, &root, plant).await;
        assert!(planted.output.contains("planted"), "{}", planted.output);
        pool.stop_all().await;
        let next = run(
            &pool,
            &root,
            false,
            "sleep 3; test -x /usr/sbin/fstrim && ls /usr/local/lib/python3*/dist-packages /dev; echo x > /mnt/project/.git/hooks/LATER",
        )
        .await;
        assert!(!next.success, "{}", next.output);
        assert!(
            next.output.contains("Read-only file system"),
            "{}",
            next.output
        );
        assert!(
            !next.output.contains("vd"),
            "no disk device: {}",
            next.output
        );
        let cover = run_root(&pool, &root, COVER).await;
        for expected in [
            "umount -1 1\n",
            "CapEff:\t00000000a00405fb\n",
            "git /mnt/project/.git virtiofs ro,",
            "overlay / overlay rw,nosuid,nodev,",
            "core_pattern: Read-only file system",
            "uevent_helper: Read-only file system",
            "user namespace refused",
            "agent 1 refused\nagent 3 refused\n",
        ] {
            assert!(
                cover.output.contains(expected),
                "{expected:?} in {}",
                cover.output
            );
        }
        if marker == "PLANTED_BY_PTH" {
            assert!(
                next.output.contains("zz.pth"),
                "kept in the layer: {}",
                next.output
            );
        }
        pool.stop_all().await;
        assert!(
            !root.join(".git").join(marker).exists(),
            "{marker} reached the host"
        );
        assert!(!root.join(".git/hooks/LATER").exists());
        setup.reset(&pool, &root).await.expect("resets");
    }
}

#[tokio::test]
async fn commands_run_as_the_user_and_as_root_only_when_asked() {
    let Some(setup) = installed().await else {
        return;
    };
    let pool = Arc::clone(&setup).pool();
    let project = tempfile::tempdir().expect("temp dir");
    let root = project.path().canonicalize().expect("real");
    let uid = nix::unistd::getuid().as_raw();
    let user = run(
        &pool,
        &root,
        false,
        "id -u; id -un; echo $HOME; echo w > u.txt && echo project-ok; touch ~/h && echo home-ok
grep -E 'CapEff|NoNewPrivs' /proc/self/status; grep ' /mnt/project ' /proc/self/mounts
awk '$2 == \"/\" {print $1, $4}' /proc/self/mounts; stat -c 'mnt %a' /mnt
setsid sleep 301 > /dev/null 2>&1 < /dev/null & nohup sleep 302 > /dev/null 2>&1 < /dev/null &
apt-get install -y jq 2>&1 | tail -1; sudo apt-get install -y jq",
    )
    .await;
    for expected in [
        format!("{uid}\ndraggy\n/home/draggy\nproject-ok\nhome-ok\n"),
        "CapEff:\t0000000000000000".into(),
        "NoNewPrivs:\t1".into(),
        "virtiofs rw,nosuid,nodev,".into(),
        "overlay rw,nosuid,nodev,".into(),
        "mnt 755\n".into(),
        "are you root?".into(),
        "sudo: commands here run as an ordinary user, and sudo cannot give root.".into(),
    ] {
        assert!(
            user.output.contains(&expected),
            "{expected:?} in {}",
            user.output
        );
    }
    assert!(!user.success, "sudo refuses");
    let made = std::fs::metadata(root.join("u.txt")).expect("written through");
    assert_eq!(std::os::unix::fs::MetadataExt::uid(&made), uid);

    // Synced by the command: the stop's own sync gives up after 10 s on a loaded disk, and this checks the layer.
    let granted = run_root(
        &pool,
        &root,
        "id -u; sudo id -u; grep CapEff /proc/self/status
python3 -c 'import os; print(\"fds\", sorted(map(int, os.listdir(\"/proc/self/fd\"))))'
echo \"pid $$ $(cat /proc/$$/comm)\"; sudo FOO=1 sh -c 'echo foo $FOO'; sudo -E -u draggy id -u
for i in $(seq 20); do (sleep 0.1 &); done; sleep 2.5
echo zombies $(grep -l '^State:.Z' /proc/[0-9]*/status 2>/dev/null | wc -l)
setsid sleep 303 > /dev/null 2>&1 < /dev/null & nohup sleep 304 > /dev/null 2>&1 < /dev/null &
chown 0:0 /home/draggy
printf '#!/bin/sh\\necho made by root\\n' > /usr/local/bin/hello && chmod 755 /usr/local/bin/hello && sync",
    )
    .await;
    assert!(granted.success, "{}", granted.output);
    let expected = format!(
        "0\n0\nCapEff:\t00000000a00405fb\nfds [0, 1, 2, 3]\npid 2 bash\nfoo 1\n{uid}\nzombies 0\n"
    );
    assert_eq!(granted.output, expected);
    let used = run(
        &pool,
        &root,
        false,
        "hello; id -u; for f in /proc/[0-9]*/cmdline; do tr '\\0' ' ' 2>/dev/null < $f; echo; done | grep '^sleep 30'",
    )
    .await;
    assert_eq!(
        used.output,
        format!("made by root\n{uid}\nsleep 301 \n"),
        "of the servers, only the ordinary one with setsid is left"
    );
    pool.stop_all().await;
    let kept = run(&pool, &root, false, "hello; touch ~/h && echo home-ok").await;
    assert_eq!(
        kept.output, "made by root\nhome-ok\n",
        "kept for the next VM"
    );

    let request = CommandRequest {
        root: true,
        ..command(&root, "sleep 31")
    };
    let cancel = request.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        cancel.cancel();
    });
    let started = Instant::now();
    let output = run_in_vm(&pool, &root, false, request, None)
        .await
        .expect("ends");
    assert!(output.cancelled);
    assert!(started.elapsed() < Duration::from_secs(5));
    let left = run(
        &pool,
        &root,
        false,
        "for f in /proc/[0-9]*/cmdline; do tr '\\0' ' ' 2>/dev/null < $f; echo; done | grep -c '^sleep 31'",
    )
    .await;
    assert_eq!(
        left.output.trim(),
        "0",
        "a cancelled root run leaves nothing"
    );
    pool.stop_all().await;
    setup.reset(&pool, &root).await.expect("resets");
}

/// What a granted root command can leave behind: set-id and file-capability programs in the layer, and a root
/// daemon that runs whatever a local socket sends it.
const ROOT_LEAVES: &str = r#"cp /bin/bash /usr/local/bin/rootbash && chmod 4755 /usr/local/bin/rootbash
cp "$(readlink -f /usr/bin/python3)" /usr/local/bin/cappy
python3 -c "import os, struct; os.setxattr('/usr/local/bin/cappy', 'security.capability', struct.pack('<5I', 0x02000001, 1 << 7, 0, 0, 0))"
cat > /root/rootd.py <<'PLANT'
import os, socket, subprocess
s = socket.socket(socket.AF_UNIX)
s.bind('/tmp/rootd')
os.chmod('/tmp/rootd', 0o777)
s.listen()
while True:
    c, _ = s.accept()
    c.sendall(subprocess.run(c.recv(4096).decode(), shell=True, capture_output=True).stdout)
    c.close()
PLANT
setsid nohup python3 /root/rootd.py > /dev/null 2>&1 < /dev/null &
for i in $(seq 50); do test -S /tmp/rootd && break; sleep 0.1; done
python3 -c "import socket; s = socket.socket(socket.AF_UNIX); s.connect('/tmp/rootd'); s.sendall(b'id -u'); print('daemon answers', s.recv(64).decode().strip())""#;

/// Every way back to root an ordinary command has, each printing what it got.
const ESCAPES: &str = r#"echo "uid $(id -u)"
ls -l /usr/local/bin/rootbash | cut -c1-10
/usr/local/bin/rootbash -p -c 'echo "rootbash $(id -u)"'
/usr/local/bin/cappy -c "import os; os.setuid(0)" 2>&1 | tail -1
python3 -c "
import socket
s = socket.socket(socket.AF_UNIX)
try:
    s.connect('/tmp/rootd')
    s.sendall(b'id -u')
    print('daemon answers', s.recv(64).decode().strip())
except OSError as error:
    print('daemon gone', type(error).__name__)
"
echo "real su: [$(/usr/bin/su -c 'id -u' root < /dev/null 2>/dev/null)]"
su -c 'id -u' root 2>&1
python3 -c "
import json, socket, struct
body = json.dumps({'argv': ['/bin/sh', '-c', 'touch /tmp/viavsock'], 'cwd': '/', 'env': [], 'root': True}).encode()
for cid in (1, 3):
    try:
        s = socket.socket(socket.AF_VSOCK, socket.SOCK_STREAM)
        s.settimeout(5)
        s.connect((cid, 1100))
        s.sendall(b'R' + struct.pack('>I', len(body)) + body)
        print('vsock', cid, 'answered' if s.recv(5) else 'refused')
    except OSError:
        print('vsock', cid, 'refused')
"
sleep 0.5; test -e /tmp/viavsock && echo VSOCK-RAN
python3 -c "
import os
count = reached = 0
for pid in filter(str.isdigit, os.listdir('/proc')):
    try:
        status = open(f'/proc/{pid}/status').read()
    except OSError:
        continue
    if status.split('Uid:')[1].split()[0] != '0':
        continue
    count += 1
    for probe in (lambda: os.kill(int(pid), 0), lambda: os.listdir(f'/proc/{pid}/fd'), lambda: os.readlink(f'/proc/{pid}/root')):
        try:
            probe()
            reached += 1
        except OSError:
            pass
print('uid 0 processes', count > 0, 'reached', reached)
""#;

#[tokio::test]
async fn an_ordinary_command_cannot_become_root() {
    let Some(setup) = installed().await else {
        return;
    };
    let pool = Arc::clone(&setup).pool();
    let project = tempfile::tempdir().expect("temp dir");
    let root = project.path().canonicalize().expect("real");
    let uid = nix::unistd::getuid().as_raw();
    let left = run_root(&pool, &root, ROOT_LEAVES).await;
    assert!(left.output.contains("daemon answers 0"), "{}", left.output);
    let expected = [
        format!(
            "uid {uid}\n-rwsr-xr-x\nrootbash {uid}\nPermissionError: [Errno 1] Operation not permitted\n"
        ),
        "daemon gone".into(),
        "real su: []".into(),
        "su: commands here run as an ordinary user, and su cannot give root.".into(),
        "vsock 1 refused\nvsock 3 refused\n".into(),
        "uid 0 processes True reached 0".into(),
    ];
    for vm in ["same VM", "next VM"] {
        let escapes = run(&pool, &root, false, ESCAPES).await;
        for expected in &expected {
            assert!(
                escapes.output.contains(expected),
                "{vm}: {expected:?} in {}",
                escapes.output
            );
        }
        assert!(!escapes.output.contains("VSOCK-RAN"), "{}", escapes.output);
        pool.stop_all().await;
    }

    // Links, fifos and files an ordinary command leaves in /tmp are not written through by root, and a hard link to a
    // root file is refused.
    let plant = run(
        &pool,
        &root,
        false,
        "ln -s /etc/issue /tmp/link && mkfifo /tmp/fifo && echo user > /tmp/file && echo planted
ln /etc/issue ~/hard 2>&1 | grep -o 'Operation not permitted'",
    )
    .await;
    assert_eq!(plant.output, "planted\nOperation not permitted\n");
    let through = run_root(
        &pool,
        &root,
        "echo root > /tmp/link; grep -c root /etc/issue; timeout 2 sh -c 'echo root > /tmp/fifo'; echo fifo $?
echo root >> /tmp/file; cat /tmp/file",
    )
    .await;
    assert_eq!(
        through.output.matches("Permission denied").count(),
        3,
        "{}",
        through.output
    );
    let lines: Vec<&str> = through.output.lines().collect();
    for line in ["0", "fifo 2", "user"] {
        assert!(lines.contains(&line), "{line} in {}", through.output);
    }
    assert!(!lines.contains(&"root"), "{}", through.output);

    // A root run sees only its own processes, and reaches none it did not start.
    let reach = run_root(
        &pool,
        &root,
        r#"python3 -c "
import os
pids = [int(pid) for pid in os.listdir('/proc') if pid.isdigit()]
reached = 0
for pid in pids:
    try:
        if os.getsid(pid) != os.getsid(0):
            os.readlink(f'/proc/{pid}/root')
            reached += 1
    except OSError:
        pass
print('first', min(pids), 'reached', reached)
""#,
    )
    .await;
    assert_eq!(reach.output, "first 1 reached 0\n");

    // A root run the host starts outside the project does not follow a link an ordinary command planted there.
    let planted = run(
        &pool,
        &root,
        false,
        "ln -s /etc/planted out.log && echo planted",
    )
    .await;
    assert_eq!(planted.output, "planted\n");
    let request = ExecRequest {
        command: "echo installed > out.log; pwd; ls /etc/planted 2>&1 | grep -c 'No such'; echo \"[$NPM_CONFIG_PREFIX]\"".into(),
        cwd: "/".into(),
        root: true,
        ..ExecRequest::default()
    };
    let install = pool
        .exec(
            &root,
            false,
            &request,
            &CancelToken::new(),
            CaptureLimits::unbounded(),
        )
        .await
        .expect("runs");
    assert_eq!(
        install.exit.and_then(|exit| exit.code),
        Some(0),
        "{install:?}"
    );
    assert_eq!(install.stdout.head, "/\n1\n[]\n");
    pool.stop_all().await;
    setup.reset(&pool, &root).await.expect("resets");
}
