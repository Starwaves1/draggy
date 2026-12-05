//! A start dropped while `wslc run` works, as by Stop or a command's time limit, leaves no container. Its own test
//! binary, so the containers named after this process are only this test's. Runs only when DRAGGY_WSLC_IMAGE is set.
#![cfg(windows)]

use std::time::{Duration, Instant};

use draggy_tools::spawn;
use draggy_tools::vm::wslc::{WslcConfig, WslcSandbox};
use draggy_tools::vm::{Sandbox, VmConfig};

/// Whether `wslc list` shows a container this process named.
async fn ours_listed() -> bool {
    let output = spawn::exec_hidden("wslc", &["list", "--all", "--format", "json"], |_| {})
        .await
        .expect("wslc runs");
    String::from_utf8_lossy(&output.stdout).contains(&format!("draggy-{}-", spawn::current_pid()))
}

#[tokio::test]
async fn a_start_dropped_midway_leaves_no_container() {
    let Some(image) = std::env::var_os("DRAGGY_WSLC_IMAGE") else {
        eprintln!(
            "skipped: set DRAGGY_WSLC_IMAGE to the imported sandbox image to start a container"
        );
        return;
    };
    let project = tempfile::tempdir().expect("temp dir");
    let config = WslcConfig {
        vm: VmConfig {
            project: project.path().to_path_buf(),
            network: false,
            proxy_gate: None,
            vcpus: 1,
            ram_mib: 512,
        },
        image: image.to_string_lossy().into_owned(),
    };
    let mut start = Box::pin(WslcSandbox::start(config));
    // Dropped as soon as the container shows, which is while `wslc run` still works.
    let seen = async {
        while !ours_listed().await {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::select! {
        started = &mut start => panic!("the start ended before the container showed: {}", started.is_ok()),
        () = seen => {}
    }
    drop(start);
    let dropped = Instant::now();
    while ours_listed().await {
        assert!(
            dropped.elapsed() < Duration::from_secs(60),
            "the container is still there"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
