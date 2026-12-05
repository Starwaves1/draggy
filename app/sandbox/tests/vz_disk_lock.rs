//! Runs the launcher binary against a project disk another process holds, as a second VM on a kept disk would.
#![cfg(target_os = "macos")]

use std::fs::File;
use std::path::Path;
use std::process::Output;

/// `draggy-sandbox --vz` with the image read-only and `layer` as the project's disk.
fn launch(dir: &Path, layer: &Path) -> Output {
    let file = dir.join("file");
    std::fs::write(&file, "").expect("writes");
    let spec = serde_json::json!({
        "kernel": file,
        "initramfs": file,
        "root_disk": file,
        "root_read_only": true,
        "layer": layer,
        "vcpus": 1,
        "ram_mib": 512,
        "project": dir,
        "agent_dir": dir,
        "socket": dir.join("agent.sock"),
        "port": 1100,
        "proxy": null,
    });
    std::process::Command::new(env!("CARGO_BIN_EXE_draggy-sandbox"))
        .args(["--vz", &spec.to_string()])
        .output()
        .expect("runs the launcher")
}

#[test]
fn a_second_launcher_on_a_held_project_disk_exits_in_use() {
    let dir = std::env::temp_dir().join(format!("draggy-vz-lock-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let layer = dir.join("layer.ext4");
    std::fs::write(&layer, "").expect("writes");

    let held = File::open(&layer).expect("opens");
    held.try_lock().expect("the first VM's lock");
    let refused = launch(&dir, &layer);
    held.unlock().expect("unlocks");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(refused.status.code(), Some(75), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("another VM has"),
        "{refused:?}"
    );
}
