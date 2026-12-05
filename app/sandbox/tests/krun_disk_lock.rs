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
    let asked = std::time::Instant::now();
    let refused = launch(&dir, &disk);
    assert_eq!(refused.status.code(), Some(75), "{refused:?}");
    // The holder is alive, so there is nothing to wait for.
    assert!(
        asked.elapsed() < std::time::Duration::from_secs(1),
        "{:?}",
        asked.elapsed()
    );
    assert!(String::from_utf8_lossy(&refused.stderr).contains("another VM has the root disk open"));

    // Unlocked, not only closed: a child the other test forks meanwhile holds a copy of the descriptor until it
    // runs its program, and the holder named in /proc/locks is this live process.
    held.unlock().expect("unlocks");
    let free = launch(&dir, &disk);
    assert_eq!(free.status.code(), Some(65), "{free:?}");
    assert!(
        String::from_utf8_lossy(&free.stderr).contains("libkrunfw.so.5"),
        "past the lock, it fails on the missing libkrun: {free:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_killed_holder_does_not_refuse_the_next_launcher() {
    let dir = std::env::temp_dir().join(format!("draggy-launcher-killed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let disk = dir.join("disk.ext4");
    std::fs::write(&disk, "").expect("writes");
    // flock(1) holds the lock itself and, with -o, gives `sleep` no copy, as a VM's launcher holds it.
    let mut holder = std::process::Command::new("flock")
        .args([
            "-o".as_ref(),
            disk.as_os_str(),
            "sleep".as_ref(),
            "10".as_ref(),
        ])
        // The `sleep` outlives the kill; without its own output it does not hold the test's pipes open.
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("flock");
    let probe = File::open(&disk).expect("opens");
    while probe.try_lock().is_ok() {
        probe.unlock().expect("unlocks");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    holder.kill().expect("kills");
    let next = launch(&dir, &disk);
    let _ = holder.wait();
    assert_eq!(next.status.code(), Some(65), "{next:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
