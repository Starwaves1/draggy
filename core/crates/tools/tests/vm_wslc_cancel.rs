//! A start dropped while wslc works, as by Stop or a command's time limit, leaves no container. Its own test binary, so
//! the containers named after this process are only this test's. Runs only when DRAGGY_WSLC_IMAGE is set.
#![cfg(windows)]

use std::time::{Duration, Instant};

use draggy_tools::spawn;
use draggy_tools::vm::wslc::{WslcConfig, WslcSandbox};
use draggy_tools::vm::{Sandbox, VmConfig};

/// The containers this process named that `wslc list` shows.
async fn ours_listed() -> usize {
    let output = spawn::exec_hidden("wslc", &["list", "--all", "--format", "json"], |_| {})
        .await
        .expect("wslc runs");
    let ours = format!("draggy-{}-", spawn::current_pid());
    String::from_utf8_lossy(&output.stdout)
        .matches(&ours)
        .count()
}

#[tokio::test]
async fn a_start_dropped_at_any_point_leaves_no_container() {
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
            vcpus: 1,
            ram_mib: 512,
        },
        image: image.to_string_lossy().into_owned(),
        kept: None,
    };
    // A start takes 0.5 to 1.5 s, so these points fall before, during and after `wslc run` made the container.
    let mut dropped = 0;
    for delay in [50, 150, 250, 350, 450, 550, 650, 750, 900, 1100] {
        let mut start = Box::pin(WslcSandbox::start(config.clone()));
        tokio::select! {
            started = &mut start => {
                started.expect("the container starts").stop().await;
                eprintln!("{delay} ms: the start ended first");
            }
            () = tokio::time::sleep(Duration::from_millis(delay)) => {
                drop(start);
                dropped += 1;
                eprintln!("{delay} ms: dropped, {} of ours listed right after", ours_listed().await);
            }
        }
        let waited = Instant::now();
        while ours_listed().await > 0 {
            assert!(
                waited.elapsed() < Duration::from_secs(60),
                "{delay} ms: a container is still there"
            );
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
    assert!(dropped > 0, "no start was dropped midway");
    // A container wslc made after the removal ran would show up late.
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(
        ours_listed().await,
        0,
        "a container came back after its start was dropped"
    );
}
