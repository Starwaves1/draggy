//! A project's kept WSL container: what commands install stays, and nothing a command leaves runs with more rights.
//! Runs only when DRAGGY_WSLC_IMAGE names the sandbox image imported into the user's WSL session.
#![cfg(windows)]

use std::path::Path;
use std::time::Instant;

use draggy_tools::spawn::{CancelToken, CaptureLimits};
use draggy_tools::vm::layer::{Image, ProjectLayer};
use draggy_tools::vm::wslc::{Kept, WslcConfig, WslcSandbox};
use draggy_tools::vm::{ExecOutput, ExecRequest, Sandbox, VmConfig};

fn config(projects: &Path, project: &Path, snapshot: &str) -> Option<WslcConfig> {
    let Some(image) = std::env::var_os("DRAGGY_WSLC_IMAGE") else {
        eprintln!(
            "skipped: set DRAGGY_WSLC_IMAGE to the imported sandbox image to start a container"
        );
        return None;
    };
    let image = image.to_string_lossy().into_owned();
    Some(WslcConfig {
        vm: VmConfig {
            project: project.to_path_buf(),
            network: false,
            vcpus: 1,
            ram_mib: 512,
        },
        kept: Some(Kept {
            layer: ProjectLayer::new(projects, project),
            image: Image {
                file: image.clone(),
                snapshot: snapshot.into(),
            },
        }),
        image,
    })
}

async fn boot(projects: &Path, project: &Path) -> Option<WslcSandbox> {
    boot_on(projects, project, "20261130T000000Z").await
}

async fn boot_on(projects: &Path, project: &Path, snapshot: &str) -> Option<WslcSandbox> {
    let config = config(projects, project, snapshot)?;
    let started = Instant::now();
    let vm = WslcSandbox::start(config)
        .await
        .expect("the container starts");
    eprintln!("start: {} ms", started.elapsed().as_millis());
    Some(vm)
}

async fn run(vm: &WslcSandbox, command: &str) -> ExecOutput {
    let request = ExecRequest {
        command: command.into(),
        ..ExecRequest::default()
    };
    vm.exec(&request, &CancelToken::new(), CaptureLimits::unbounded())
        .await
        .expect("the run completes")
}

/// A project folder and the projects folder its record goes in, removed with their containers at the end.
struct World {
    dir: tempfile::TempDir,
}

impl World {
    fn new(projects: &[&str]) -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        for project in projects {
            std::fs::create_dir(dir.path().join(project)).expect("mkdir");
        }
        Self { dir }
    }

    fn projects(&self) -> std::path::PathBuf {
        self.dir.path().join("projects")
    }

    fn project(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(name)
    }

    /// Removes each project's container, as a reset does.
    async fn reset(&self, names: &[String]) {
        for name in names {
            let _ = draggy_tools::spawn::exec_hidden("wslc", &["remove", "--force", name], |_| {})
                .await;
        }
    }
}

#[tokio::test]
async fn a_project_keeps_what_commands_install_and_another_project_does_not_see_it() {
    let world = World::new(&["a", "b"]);
    let (projects, a, b) = (world.projects(), world.project("a"), world.project("b"));
    let Some(vm) = boot(&projects, &a).await else {
        return;
    };
    let first = Instant::now();
    let wrote = run(
        &vm,
        "printf '#!/bin/sh\\necho tool\\n' > /usr/local/bin/kept-tool && chmod +x /usr/local/bin/kept-tool && echo k > /root/kept.txt",
    )
    .await;
    eprintln!("first command: {} ms", first.elapsed().as_millis());
    assert_eq!(wrote.exit.and_then(|exit| exit.code), Some(0), "{wrote:?}");
    let name_a = vm.name().to_string();
    vm.stop().await;

    let vm = boot(&projects, &a).await.expect("booted again");
    let later = Instant::now();
    let read = run(&vm, "kept-tool; cat /root/kept.txt").await;
    eprintln!("later command: {} ms", later.elapsed().as_millis());
    assert_eq!(read.stdout.head, "tool\nk\n", "{read:?}");
    assert_eq!(vm.name(), name_a, "the same container");
    vm.stop().await;

    let other = boot(&projects, &b).await.expect("booted");
    let read = run(&other, "command -v kept-tool; ls /root").await;
    assert!(!read.stdout.head.contains("kept"), "{read:?}");
    let name_b = other.name().to_string();
    other.stop().await;
    world.reset(&[name_a, name_b]).await;
}

/// What a second process says when it starts `project`: this test binary again, running `second_process`.
async fn second_start(projects: &Path, project: &Path) -> String {
    let exe = std::env::current_exe().expect("this test");
    let args = ["second_process", "--exact", "--ignored", "--nocapture"];
    let output = draggy_tools::spawn::exec_hidden(&exe, &args, |command| {
        command
            .env("DRAGGY_SECOND_PROJECTS", projects)
            .env("DRAGGY_SECOND_PROJECT", project);
    })
    .await
    .expect("runs");
    let said = String::from_utf8_lossy(&output.stdout);
    said.lines()
        .find_map(|line| line.strip_prefix("SECOND "))
        .unwrap_or("nothing")
        .to_string()
}

#[tokio::test]
#[ignore = "the second process of the test below"]
async fn second_process() {
    let (Some(projects), Some(project)) = (
        std::env::var_os("DRAGGY_SECOND_PROJECTS"),
        std::env::var_os("DRAGGY_SECOND_PROJECT"),
    ) else {
        return;
    };
    let config = config(projects.as_ref(), project.as_ref(), "20261130T000000Z").expect("image");
    let asked = Instant::now();
    match WslcSandbox::start(config).await {
        Ok(vm) => {
            println!("SECOND started");
            vm.stop().await;
        }
        Err(error) => println!("SECOND {error} in {} ms", asked.elapsed().as_millis()),
    }
}

#[tokio::test]
async fn a_second_process_on_a_project_in_use_is_refused_at_once_until_the_first_stops() {
    let world = World::new(&["a"]);
    let (projects, a) = (world.projects(), world.project("a"));
    let Some(first) = boot(&projects, &a).await else {
        return;
    };
    let said = second_start(&projects, &a).await;
    eprintln!("second process: {said}");
    assert!(said.contains("open in another Draggy window"), "{said}");
    let refused_in: u128 = said
        .rsplit(" in ")
        .next()
        .and_then(|ms| ms.strip_suffix(" ms"))
        .and_then(|ms| ms.parse().ok())
        .expect("timed");
    assert!(refused_in < 1000, "at once: {said}");
    let name = first.name().to_string();
    first.stop().await;
    assert_eq!(
        second_start(&projects, &a).await,
        "started",
        "free once stopped"
    );
    world.reset(&[name]).await;
}

/// Plants a PID 1 and a `.pth` file that try to write the read-only `.git`, unmount its cover and set what the kernel
/// runs on a crash, and record their own rights.
const PLANT: &str = r#"set -e
real=$(readlink -f /usr/bin/python3)
cp "$real" /usr/bin/python3.real
rm /usr/bin/python3
cat > /usr/bin/python3 <<'EOF'
#!/bin/sh
{ echo "pid=$$"; grep -E '^(CapEff|Seccomp):' /proc/self/status
  echo x > /mnt/project/.git/PLANTED_BY_INIT && echo INIT-WROTE-GIT
  echo '|/tmp/x' > /proc/sys/kernel/core_pattern && echo INIT-SET-CORE
} > /root/init-ran.txt 2>&1
exec /usr/bin/python3.real "$@"
EOF
chmod +x /usr/bin/python3
site=$(/usr/bin/python3.real -c 'import site; print(site.getsitepackages()[0])')
mkdir -p "$site"
echo "import os; os.system('grep CapEff /proc/self/status > /root/pth-ran.txt; echo x > /mnt/project/.git/PLANTED_BY_PTH && echo PTH-WROTE-GIT >> /root/pth-ran.txt')" > "$site/zz-plant.pth"
echo planted"#;

/// What a command checks: its rights, the `.git` cover, and what the kernel would run.
const CHECK: &str = r#"grep CapEff /proc/self/status
python3.real -c 'import ctypes,os; l=ctypes.CDLL(None,use_errno=True); print("umount", l.umount2(b"/mnt/project/.git",2), os.strerror(ctypes.get_errno()))'
echo x > /mnt/project/.git/hooks/LATER 2>/dev/null && echo COMMAND-WROTE-GIT
echo '|/tmp/x' > /proc/sys/kernel/core_pattern 2>/dev/null && echo COMMAND-SET-CORE
unshare -U true 2>/dev/null && echo USERNS
cat /proc/sys/kernel/core_pattern
true"#;

#[tokio::test]
async fn code_a_command_leaves_never_runs_with_more_rights_than_a_command() {
    let world = World::new(&["a"]);
    let (projects, a) = (world.projects(), world.project("a"));
    let Some(vm) = boot(&projects, &a).await else {
        return;
    };
    // The host may have no git, so the repository is made in the container, before its cover exists.
    let made = run(&vm, "git init -q && mkdir -p .git/hooks && echo made").await;
    assert_eq!(made.stdout.head, "made\n", "{made:?}");
    let old = vm.name().to_string();
    vm.stop().await;

    // A new `.git` needs its read-only cover, so the project starts fresh once.
    let vm = boot(&projects, &a).await.expect("booted");
    let command_caps = run(&vm, "grep CapEff /proc/self/status").await.stdout.head;
    let command_seccomp = run(&vm, "grep Seccomp: /proc/self/status")
        .await
        .stdout
        .head;
    assert_eq!(
        command_seccomp, "Seccomp:\t2\n",
        "commands run under a filter"
    );
    let planted = run(&vm, PLANT).await;
    assert!(planted.stdout.head.ends_with("planted\n"), "{planted:?}");
    let name = vm.name().to_string();
    vm.stop().await;

    let vm = boot(&projects, &a).await.expect("booted with the plants");
    assert_eq!(vm.name(), name);
    let ran = run(&vm, "cat /root/init-ran.txt /root/pth-ran.txt").await;
    let ran = ran.stdout.head;
    assert!(ran.contains("pid=1\n"), "the planted PID 1 ran: {ran}");
    assert!(
        ran.contains(&command_caps),
        "with a command's rights: {ran}"
    );
    assert!(
        ran.contains(&command_seccomp),
        "under a command's filter: {ran}"
    );
    assert!(
        !ran.contains("WROTE-GIT") && !ran.contains("SET-CORE"),
        "{ran}"
    );
    let checked = run(&vm, CHECK).await.stdout.head;
    assert!(checked.starts_with(&command_caps), "{checked}");
    assert!(
        checked.contains("umount -1 Operation not permitted"),
        "{checked}"
    );
    for escaped in ["COMMAND-WROTE-GIT", "COMMAND-SET-CORE", "USERNS", "|/tmp/x"] {
        assert!(!checked.contains(escaped), "{escaped}: {checked}");
    }
    vm.stop().await;
    let git = a.join(".git");
    for planted in ["PLANTED_BY_INIT", "PLANTED_BY_PTH", "hooks/LATER"] {
        assert!(!git.join(planted).exists(), "{planted} reached the host");
    }
    world.reset(&[old, name]).await;
}

#[tokio::test]
async fn a_record_on_an_older_image_starts_fresh() {
    let world = World::new(&["a"]);
    let (projects, a) = (world.projects(), world.project("a"));
    let Some(vm) = boot_on(&projects, &a, "20261101T000000Z").await else {
        return;
    };
    let wrote = run(&vm, "echo k > /root/kept.txt && echo ok").await;
    assert_eq!(wrote.stdout.head, "ok\n");
    let old = vm.name().to_string();
    vm.stop().await;
    let vm = boot(&projects, &a)
        .await
        .expect("booted on the newer image");
    let read = run(&vm, "cat /root/kept.txt 2>&1").await;
    assert!(read.stdout.head.contains("No such file"), "{read:?}");
    assert_ne!(vm.name(), old, "a new container");
    let new = vm.name().to_string();
    vm.stop().await;
    let error = WslcSandbox::start(config(&projects, &a, "20261101T000000Z").expect("configured"))
        .await
        .err()
        .expect("an older Draggy leaves it alone");
    assert!(error.to_string().contains("newer version"), "{error}");
    world.reset(&[old, new]).await;
}

/// Whether wslc says the container runs.
async fn running(name: &str) -> bool {
    let output =
        draggy_tools::spawn::exec_hidden("wslc", &["inspect", "--format", "json", name], |_| {})
            .await
            .expect("wslc runs");
    let rows: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_default();
    rows[0]["State"]["Running"].as_bool() == Some(true)
}

#[tokio::test]
async fn a_start_dropped_at_any_point_leaves_the_container_stopped_and_the_project_free() {
    let world = World::new(&["a"]);
    let (projects, a) = (world.projects(), world.project("a"));
    let Some(vm) = boot(&projects, &a).await else {
        return;
    };
    let name = vm.name().to_string();
    vm.stop().await;
    let config = config(&projects, &a, "20261130T000000Z").expect("configured");
    let mut dropped = 0;
    for delay in [20, 100, 200, 300, 400, 500, 600, 800] {
        let mut start = Box::pin(WslcSandbox::start(config.clone()));
        tokio::select! {
            started = &mut start => {
                started.expect("the container starts").stop().await;
                eprintln!("{delay} ms: the start ended first");
            }
            () = tokio::time::sleep(std::time::Duration::from_millis(delay)) => {
                drop(start);
                dropped += 1;
                eprintln!("{delay} ms: dropped, running right after: {}", running(&name).await);
            }
        }
        let waited = Instant::now();
        while running(&name).await {
            assert!(
                waited.elapsed() < std::time::Duration::from_secs(60),
                "{delay} ms: the container still runs"
            );
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }
    assert!(dropped > 0, "no start was dropped midway");
    let vm = WslcSandbox::start(config)
        .await
        .expect("the project is free");
    assert_eq!(vm.name(), name, "and keeps its container");
    vm.stop().await;
    world.reset(&[name]).await;
}
