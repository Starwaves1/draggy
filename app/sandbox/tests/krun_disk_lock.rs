//! Runs the launcher binary against a root disk another process holds, as a second VM on a kept disk would.
#![cfg(target_os = "linux")]

use std::fs::File;
use std::path::Path;
use std::process::Output;

/// `draggy-sandbox --krun` with a spec whose libkrun folder is empty, so a launcher that gets the disk fails next.
fn launch(dir: &Path, disk: &Path) -> Output {
    let spec = serde_json::json!({
        "lib_dir": dir,
        "root_disk": disk,
        "root_read_only": false,
        "vcpus": 1,
        "ram_mib": 512,
        "project": dir,
        "agent_dir": dir,
        "socket": dir.join("agent.sock"),
        "port": 1100,
        "parent": std::process::id(),
        "proxy": null,
        "exec": "/usr/bin/python3",
        "args": [],
        "env": [],
    });
    std::process::Command::new(env!("CARGO_BIN_EXE_draggy-sandbox"))
        .args(["--krun", &spec.to_string()])
        .output()
        .expect("runs the launcher")
}

#[test]
fn a_second_launcher_on_a_held_disk_exits_in_use() {
    let dir = std::env::temp_dir().join(format!("draggy-launcher-lock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let disk = dir.join("disk.ext4");
    std::fs::write(&disk, "").expect("writes");

    let held = File::open(&disk).expect("opens");
    held.try_lock().expect("the first VM's lock");
    let refused = launch(&dir, &disk);
    assert_eq!(refused.status.code(), Some(75), "{refused:?}");
    assert!(String::from_utf8_lossy(&refused.stderr).contains("another VM has the root disk open"));

    drop(held);
    let free = launch(&dir, &disk);
    assert_eq!(free.status.code(), Some(65), "{free:?}");
    assert!(
        String::from_utf8_lossy(&free.stderr).contains("libkrunfw.so.5"),
        "past the lock, it fails on the missing libkrun: {free:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_launcher_waits_briefly_for_a_vm_that_is_being_killed() {
    let dir = std::env::temp_dir().join(format!("draggy-launcher-wait-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let disk = dir.join("disk.ext4");
    std::fs::write(&disk, "").expect("writes");

    let held = File::open(&disk).expect("opens");
    held.try_lock().expect("the killed VM's lock");
    // The kernel drops a killed process's lock as it exits, a moment after the kill.
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        held.unlock().expect("unlocks");
    });
    let next = launch(&dir, &disk);
    release.join().expect("joins");
    assert_eq!(next.status.code(), Some(65), "{next:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
