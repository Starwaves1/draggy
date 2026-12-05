//! Sandbox disk accounting, retention limits, and safe cleanup.
//! Uses real allocated blocks (`st_blocks`) on Unix so sparse ext4 images show true disk usage rather than logical caps.
//! Follows D1: never deletes active project data or the last bootable image on a guess.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::setup::{
    LOW_DISK_BLOCK_BYTES, LOW_DISK_WARN_BYTES, SandboxTier, free_bytes, tier_from_filename,
};

const POLICY_FILE: &str = "storage-policy.json";
const GB: u64 = 1_000_000_000;
const DEFAULT_RETENTION_DAYS: u32 = 30;
const DEFAULT_BUDGET_BYTES: u64 = 20 * GB;
/// Partial downloads older than an hour are treated as abandoned leftovers.
const STALE_PART_MS: u64 = 60 * 60 * 1000;
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// User-configured storage limits for sandbox images, project disks, and old temporary files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoragePolicy {
    /// Days after which orphaned/missing project disks and old temporary files expire. `None` keeps them indefinitely.
    pub retention_days: Option<u32>,
    /// Advisory total sandbox storage budget in bytes (`None` = unlimited). Exceeding it warns and surfaces cleanup.
    pub budget_bytes: Option<u64>,
}

impl Default for StoragePolicy {
    fn default() -> Self {
        Self {
            retention_days: Some(DEFAULT_RETENTION_DAYS),
            budget_bytes: Some(DEFAULT_BUDGET_BYTES),
        }
    }
}

impl StoragePolicy {
    /// Clamps values to safe supported ranges so malformed JSON cannot create invalid limits.
    pub fn sanitized(self) -> Self {
        let retention_days = self.retention_days.map(|days| days.clamp(1, 3650));
        let budget_bytes = self.budget_bytes.map(|bytes| bytes.max(GB));
        Self {
            retention_days,
            budget_bytes,
        }
    }
}

/// One unpacked base sandbox image stored on disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredImage {
    pub file: String,
    pub tier: SandboxTier,
    pub disk_bytes: u64,
    pub logical_bytes: u64,
    pub active: bool,
    pub removable: bool,
}

/// One per-project kept sandbox disk under `<sandbox>/projects/<key>/`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDisk {
    pub key: String,
    pub project_path: Option<String>,
    pub disk_bytes: u64,
    pub logical_bytes: u64,
    pub last_used_ms: u64,
    pub inactive_days: u32,
    pub missing_project: bool,
    pub expired: bool,
}

/// Complete disk usage breakdown shown in Settings -> Storage and `draggy sandbox storage`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageReport {
    pub host_free_bytes: u64,
    pub low_disk_warn: bool,
    pub low_disk_block: bool,
    pub base_images: Vec<StoredImage>,
    pub project_disks: Vec<ProjectDisk>,
    pub temp_bytes: u64,
    pub total_sandbox_bytes: u64,
    pub budget_bytes: Option<u64>,
    pub over_budget: bool,
    pub reclaimable_bytes: u64,
    pub policy: StoragePolicy,
}

/// Summary of what `sweep_expired` removed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PruneOutcome {
    pub freed_bytes: u64,
    pub removed_temp_files: u32,
    pub removed_images: u32,
    pub removed_project_disks: u32,
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Loads `storage-policy.json` from `sandbox_root`, falling back to defaults when missing or unreadable.
pub fn load_policy(sandbox_root: &Path) -> StoragePolicy {
    let Ok(text) = std::fs::read_to_string(sandbox_root.join(POLICY_FILE)) else {
        return StoragePolicy::default();
    };
    serde_json::from_str::<StoragePolicy>(&text)
        .map(StoragePolicy::sanitized)
        .unwrap_or_default()
}

/// Saves `policy` atomically under `sandbox_root`.
pub fn save_policy(sandbox_root: &Path, policy: StoragePolicy) -> Result<StoragePolicy, String> {
    let clean = policy.sanitized();
    std::fs::create_dir_all(sandbox_root).map_err(|error| error.to_string())?;
    let body = serde_json::to_string_pretty(&clean).map_err(|error| error.to_string())?;
    let tmp = sandbox_root.join(format!("{POLICY_FILE}.tmp"));
    let target = sandbox_root.join(POLICY_FILE);
    std::fs::write(&tmp, body).map_err(|error| error.to_string())?;
    std::fs::rename(&tmp, &target).map_err(|error| {
        let _ = std::fs::remove_file(&tmp);
        error.to_string()
    })?;
    Ok(clean)
}

/// Actual bytes allocated on disk for one file (sparse-aware on Unix via `st_blocks * 512`).
pub fn file_disk_bytes(path: &Path) -> u64 {
    let Ok(meta) = std::fs::metadata(path) else {
        return 0;
    };
    metadata_disk_bytes(&meta)
}

#[cfg(unix)]
fn metadata_disk_bytes(meta: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.blocks().saturating_mul(512)
}

#[cfg(not(unix))]
fn metadata_disk_bytes(meta: &std::fs::Metadata) -> u64 {
    meta.len()
}

/// The bytes a VM's disk holds alone, when the platform counts them apart from its blocks: an APFS clone shares the
/// image's blocks, which its block count includes. None means its blocks are its own.
pub type OwnBytes<'a> = &'a dyn Fn(&Path) -> Option<u64>;

fn clone_disk_bytes(path: &Path, meta: &std::fs::Metadata, own: OwnBytes) -> u64 {
    own(path).unwrap_or_else(|| metadata_disk_bytes(meta))
}

fn dir_disk_bytes(dir: &Path, own: OwnBytes) -> (u64, u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut disk = 0u64;
    let mut logical = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            let (d, l) = dir_disk_bytes(&path, own);
            disk = disk.saturating_add(d);
            logical = logical.saturating_add(l);
        } else if meta.is_file() {
            disk = disk.saturating_add(clone_disk_bytes(&path, &meta, own));
            logical = logical.saturating_add(meta.len());
        }
    }
    (disk, logical)
}

fn modified_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |dur| u64::try_from(dur.as_millis()).unwrap_or(u64::MAX))
}

fn is_temp_entry(name: &str) -> bool {
    name.ends_with(".part") || name == "root.unpacking" || name.ends_with(".tmp")
}

fn is_dead_run_copy(name: &str) -> bool {
    let pid = name.split('-').next().unwrap_or_default();
    if pid.is_empty() || !pid.chars().all(|ch| ch.is_ascii_digit()) {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        !Path::new("/proc").join(pid).exists()
    }
    #[cfg(target_os = "macos")]
    {
        pid.parse().is_ok_and(|pid| {
            nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None)
                == Err(nix::errno::Errno::ESRCH)
        })
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        false
    }
}

fn vm_dir(sandbox_root: &Path) -> PathBuf {
    sandbox_root.join("vm")
}

fn wsl_dir(sandbox_root: &Path) -> PathBuf {
    sandbox_root.join("wsl")
}

/// Kept per-project layers live in `<data>/sandbox/projects/<key>/` (see `layer.rs`).
fn projects_dir(sandbox_root: &Path) -> PathBuf {
    sandbox_root.join("projects")
}

#[derive(Deserialize)]
struct LayerMetaPath {
    path: String,
}

fn read_project_path(dir: &Path) -> Option<String> {
    if let Ok(bytes) = std::fs::read(dir.join("project.json"))
        && let Ok(meta) = serde_json::from_slice::<LayerMetaPath>(&bytes)
    {
        let trimmed = meta.path.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    std::fs::read_to_string(dir.join("project.txt"))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

fn project_layer_file(dir: &Path) -> Option<PathBuf> {
    let layer = dir.join("layer.ext4");
    if layer.is_file() {
        return Some(layer);
    }
    let legacy = dir.join("root.ext4");
    if legacy.is_file() {
        return Some(legacy);
    }
    None
}

/// Acquires the same non-blocking locks `layer.rs` uses (`<key>.lock` and `layer.ext4`) so storage cleanup
/// never removes or resets a layer while a VM or another Draggy process is using it.
struct LayerLocks {
    project_lock: Option<std::fs::File>,
    layer_lock: Option<std::fs::File>,
}

impl LayerLocks {
    /// Releases the inner `layer.ext4` handle before deleting `layer.ext4` or its parent directory while keeping
    /// `<key>.lock` (outside the deleted directory) held. Required on Windows so `RemoveFile`/`RemoveDirectory`
    /// never fails with sharing violation or `ERROR_DIR_NOT_EMPTY`.
    fn release_layer_handle(&mut self) {
        if let Some(file) = self.layer_lock.take() {
            let _ = file.unlock();
        }
    }
}

impl Drop for LayerLocks {
    fn drop(&mut self) {
        if let Some(file) = self.layer_lock.take() {
            let _ = file.unlock();
        }
        if let Some(file) = self.project_lock.take() {
            let _ = file.unlock();
        }
    }
}

fn try_lock_project_layer(projects: &Path, key: &str) -> Result<LayerLocks, String> {
    let busy = "This project's sandbox is currently in use.";
    let lock_path = projects.join(format!("{key}.lock"));
    let project_lock = match std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
    {
        Ok(file) => match file.try_lock() {
            Ok(()) => Some(file),
            Err(std::fs::TryLockError::WouldBlock) => return Err(busy.to_owned()),
            Err(std::fs::TryLockError::Error(error)) => return Err(error.to_string()),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.to_string()),
    };
    let layer_path = projects.join(key).join("layer.ext4");
    let layer_lock = match std::fs::File::options()
        .read(true)
        .write(true)
        .open(&layer_path)
    {
        Ok(file) => match file.try_lock() {
            Ok(()) => Some(file),
            Err(std::fs::TryLockError::WouldBlock) => {
                if let Some(lock) = project_lock {
                    let _ = lock.unlock();
                }
                return Err(busy.to_owned());
            }
            Err(std::fs::TryLockError::Error(error)) => {
                if let Some(lock) = project_lock {
                    let _ = lock.unlock();
                }
                return Err(error.to_string());
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            if let Some(lock) = project_lock {
                let _ = lock.unlock();
            }
            return Err(error.to_string());
        }
    };
    Ok(LayerLocks {
        project_lock,
        layer_lock,
    })
}

/// Strict allowlist for project disk directory keys: ASCII letters, digits, `_`, `-` only.
/// Blocks Windows drive prefixes (`C:`, `C:foo`), path separators, and `..`.
fn validate_project_key(key: &str) -> Result<(), String> {
    if key.is_empty()
        || key.len() > 64
        || !key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        return Err("Invalid project sandbox key.".to_owned());
    }
    Ok(())
}

/// Strict allowlist for sandbox base image file names under `vm/`.
fn validate_image_filename(file: &str) -> Result<(), String> {
    if file.len() > 140
        || !file.starts_with("draggy-sandbox-")
        || !file.ends_with(".ext4")
        || file.contains("..")
        || !file.chars().all(|ch| {
            ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '_' | '-')
        })
    {
        return Err("Only sandbox base images can be removed here.".to_owned());
    }
    Ok(())
}

/// D1-safe missing-project check: only reports missing when `try_exists()` unambiguously says `Ok(false)`
/// AND the parent directory is reachable (`Ok(true)`), so an unmounted drive or permission error is never
/// guessed as deleted.
fn project_is_genuinely_missing(folder: &str) -> bool {
    let path = Path::new(folder);
    let Some(parent) = path.parent() else {
        return false;
    };
    matches!(parent.try_exists(), Ok(true)) && matches!(path.try_exists(), Ok(false))
}

/// Inspects `sandbox_root` (e.g. `<data_dir>/sandbox`) and builds a real-block `StorageReport`.
pub fn inspect(
    sandbox_root: &Path,
    active_image_file: Option<&str>,
    now: u64,
    own: OwnBytes,
) -> StorageReport {
    let policy = load_policy(sandbox_root);
    let host_free_bytes = free_bytes(sandbox_root).unwrap_or(0);
    let mut base_images = Vec::new();
    let mut project_disks = Vec::new();
    let mut temp_bytes = 0u64;
    let mut reclaimable_bytes = 0u64;

    let vm = vm_dir(sandbox_root);
    // Only treat other base images as removable/reclaimable when the active image actually exists on disk (B2).
    let active_on_disk = active_image_file.is_some_and(|active| vm.join(active).is_file());
    if let Ok(entries) = std::fs::read_dir(&vm) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if let Ok(meta) = std::fs::symlink_metadata(&path) {
                if meta.is_file() && name.starts_with("draggy-sandbox-") && name.ends_with(".ext4")
                {
                    let disk_bytes = metadata_disk_bytes(&meta);
                    let logical_bytes = meta.len();
                    let active = active_image_file.is_some_and(|active| active == name);
                    let removable = !active && active_on_disk;
                    if removable {
                        reclaimable_bytes = reclaimable_bytes.saturating_add(disk_bytes);
                    }
                    base_images.push(StoredImage {
                        tier: tier_from_filename(&name),
                        file: name,
                        disk_bytes,
                        logical_bytes,
                        active,
                        removable,
                    });
                } else if meta.is_file() && is_temp_entry(&name) {
                    let bytes = metadata_disk_bytes(&meta);
                    temp_bytes = temp_bytes.saturating_add(bytes);
                    if now.saturating_sub(modified_ms(&path)) >= STALE_PART_MS {
                        reclaimable_bytes = reclaimable_bytes.saturating_add(bytes);
                    }
                }
            }
        }
    }

    // Count dead/active throwaway copies in `vm/run/`.
    if let Ok(entries) = std::fs::read_dir(vm.join("run")) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Ok(meta) = std::fs::symlink_metadata(entry.path())
                && meta.is_file()
            {
                let bytes = clone_disk_bytes(&entry.path(), &meta, own);
                temp_bytes = temp_bytes.saturating_add(bytes);
                if is_dead_run_copy(&name) {
                    reclaimable_bytes = reclaimable_bytes.saturating_add(bytes);
                }
            }
        }
    }

    // Count stale download artifacts under `wsl/`.
    if let Ok(entries) = std::fs::read_dir(wsl_dir(sandbox_root)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if let Ok(meta) = std::fs::symlink_metadata(&path)
                && meta.is_file()
                && (is_temp_entry(&name) || name.ends_with(".tar.zst"))
            {
                let bytes = metadata_disk_bytes(&meta);
                temp_bytes = temp_bytes.saturating_add(bytes);
                if now.saturating_sub(modified_ms(&path)) >= STALE_PART_MS {
                    reclaimable_bytes = reclaimable_bytes.saturating_add(bytes);
                }
            }
        }
    }

    // Inspect per-project kept layers under `<sandbox>/projects/<key>/`.
    if let Ok(entries) = std::fs::read_dir(projects_dir(sandbox_root)) {
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_dir() {
                continue;
            }
            let path = entry.path();
            let key = entry.file_name().to_string_lossy().into_owned();
            let (disk_bytes, logical_bytes) = dir_disk_bytes(&path, own);
            let project_path = read_project_path(&path);
            let missing_project = project_path
                .as_deref()
                .is_some_and(project_is_genuinely_missing);
            let last_used_ms = project_layer_file(&path)
                .map(|file| modified_ms(&file))
                .unwrap_or_else(|| modified_ms(&path));
            let inactive_days =
                u32::try_from(now.saturating_sub(last_used_ms) / DAY_MS).unwrap_or(u32::MAX);
            let expired = missing_project
                && policy
                    .retention_days
                    .is_some_and(|days| inactive_days >= days);
            if expired {
                reclaimable_bytes = reclaimable_bytes.saturating_add(disk_bytes);
            }
            project_disks.push(ProjectDisk {
                key,
                project_path,
                disk_bytes,
                logical_bytes,
                last_used_ms,
                inactive_days,
                missing_project,
                expired,
            });
        }
    }

    base_images.sort_by(|a, b| b.active.cmp(&a.active).then_with(|| a.file.cmp(&b.file)));
    project_disks.sort_by(|a, b| {
        b.disk_bytes
            .cmp(&a.disk_bytes)
            .then_with(|| a.key.cmp(&b.key))
    });

    let images_total: u64 = base_images.iter().map(|img| img.disk_bytes).sum();
    let projects_total: u64 = project_disks.iter().map(|disk| disk.disk_bytes).sum();
    let total_sandbox_bytes = images_total
        .saturating_add(projects_total)
        .saturating_add(temp_bytes);
    let over_budget = policy
        .budget_bytes
        .is_some_and(|budget| total_sandbox_bytes > budget);

    StorageReport {
        host_free_bytes,
        low_disk_warn: host_free_bytes > 0 && host_free_bytes < LOW_DISK_WARN_BYTES,
        low_disk_block: host_free_bytes > 0 && host_free_bytes < LOW_DISK_BLOCK_BYTES,
        base_images,
        project_disks,
        temp_bytes,
        total_sandbox_bytes,
        budget_bytes: policy.budget_bytes,
        over_budget,
        reclaimable_bytes,
        policy,
    }
}

/// Removes only provably disposable or expired items:
/// 1. Dead-PID throwaway run copies in `vm/run/`.
/// 2. Stale partial downloads (`.part`, `root.unpacking`, `.tar.zst`) older than 1 hour.
/// 3. Superseded unused base images (only when `active_image_file` actually exists on disk).
/// 4. Orphaned project disks whose project folder is genuinely missing AND whose age >= `policy.retention_days`.
///
/// Never removes an existing project's kept disk or the last bootable image on a guess (D1).
pub fn sweep_expired(
    sandbox_root: &Path,
    active_image_file: Option<&str>,
    policy: &StoragePolicy,
    now: u64,
    own: OwnBytes,
) -> PruneOutcome {
    let mut outcome = PruneOutcome::default();
    let vm = vm_dir(sandbox_root);

    // 1. Dead-PID run copies.
    if let Ok(entries) = std::fs::read_dir(vm.join("run")) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if is_dead_run_copy(&name)
                && let Ok(meta) = std::fs::metadata(&path)
            {
                let bytes = clone_disk_bytes(&path, &meta, own);
                if std::fs::remove_file(&path).is_ok() {
                    outcome.freed_bytes = outcome.freed_bytes.saturating_add(bytes);
                    outcome.removed_temp_files += 1;
                }
            }
        }
    }

    // 2. Stale temp files in `vm/` and `wsl/`, plus superseded base images in `vm/`.
    let active_on_disk = active_image_file.is_some_and(|active| vm.join(active).is_file());
    for dir in [&vm, &wsl_dir(sandbox_root)] {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            if dir == &vm
                && active_on_disk
                && name.starts_with("draggy-sandbox-")
                && name.ends_with(".ext4")
                && active_image_file.is_some_and(|active| active != name)
            {
                let bytes = metadata_disk_bytes(&meta);
                if std::fs::remove_file(&path).is_ok() {
                    outcome.freed_bytes = outcome.freed_bytes.saturating_add(bytes);
                    outcome.removed_images += 1;
                }
            } else if (is_temp_entry(&name) || (dir != &vm && name.ends_with(".tar.zst")))
                && now.saturating_sub(modified_ms(&path)) >= STALE_PART_MS
            {
                let bytes = metadata_disk_bytes(&meta);
                if std::fs::remove_file(&path).is_ok() {
                    outcome.freed_bytes = outcome.freed_bytes.saturating_add(bytes);
                    outcome.removed_temp_files += 1;
                }
            }
        }
    }

    // 3. Expired orphaned project layers (skipping any layer locked by a running VM).
    let projects = projects_dir(sandbox_root);
    if let Some(retention_days) = policy.retention_days
        && let Ok(entries) = std::fs::read_dir(&projects)
    {
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if !kind.is_dir() {
                continue;
            }
            let path = entry.path();
            let key = entry.file_name().to_string_lossy().into_owned();
            let Some(project_path) = read_project_path(&path) else {
                // Unknown owner: follow D1 and do not delete on a guess.
                continue;
            };
            if !project_is_genuinely_missing(&project_path) {
                continue;
            }
            let last_used = project_layer_file(&path)
                .map(|file| modified_ms(&file))
                .unwrap_or_else(|| modified_ms(&path));
            let inactive_days =
                u32::try_from(now.saturating_sub(last_used) / DAY_MS).unwrap_or(u32::MAX);
            if inactive_days >= retention_days {
                let Ok(mut locks) = try_lock_project_layer(&projects, &key) else {
                    continue;
                };
                let (bytes, _) = dir_disk_bytes(&path, own);
                locks.release_layer_handle();
                if std::fs::remove_dir_all(&path).is_ok() {
                    outcome.freed_bytes = outcome.freed_bytes.saturating_add(bytes);
                    outcome.removed_project_disks += 1;
                }
            }
        }
    }

    outcome
}

/// Removes one unused base image by exact file name. Refuses to delete the active image, the last bootable image, or invalid paths.
pub fn remove_base_image(
    sandbox_root: &Path,
    file: &str,
    active_image_file: Option<&str>,
) -> Result<u64, String> {
    validate_image_filename(file)?;
    if active_image_file.is_some_and(|active| active == file) {
        return Err("Cannot remove the active sandbox image.".to_owned());
    }
    let vm = vm_dir(sandbox_root);
    if active_image_file.is_none_or(|active| !vm.join(active).is_file()) {
        return Err("Cannot remove the only bootable sandbox image on disk.".to_owned());
    }
    let path = vm.join(file);
    if !path.is_file() {
        return Err(format!("Sandbox image {file} was not found."));
    }
    let bytes = file_disk_bytes(&path);
    std::fs::remove_file(&path).map_err(|error| error.to_string())?;
    Ok(bytes)
}

/// Reads the project folder recorded in `projects/<key>/project.json` (or legacy `project.txt`), if any.
pub fn project_disk_path(sandbox_root: &Path, key: &str) -> Result<Option<PathBuf>, String> {
    validate_project_key(key)?;
    let dir = projects_dir(sandbox_root).join(key);
    Ok(read_project_path(&dir).map(PathBuf::from))
}

/// Resets one project's kept sandbox layer by removing its layer folder (refused while locked by a running VM).
/// Files in the host project folder stay untouched.
pub fn reset_project_disk(sandbox_root: &Path, key: &str, own: OwnBytes) -> Result<u64, String> {
    validate_project_key(key)?;
    let projects = projects_dir(sandbox_root);
    let dir = projects.join(key);
    if !std::fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir()) {
        return Err("Project sandbox disk was not found.".to_owned());
    }
    let mut locks = try_lock_project_layer(&projects, key)?;
    let bytes = if let Some(layer) = project_layer_file(&dir) {
        let size = own(&layer).unwrap_or_else(|| file_disk_bytes(&layer));
        locks.release_layer_handle();
        std::fs::remove_file(&layer).map_err(|error| error.to_string())?;
        size
    } else {
        0
    };
    Ok(bytes)
}

/// Deletes an entire project sandbox metadata directory (used for missing/removed projects).
/// Refused while locked by a running VM.
pub fn delete_project_disk(sandbox_root: &Path, key: &str, own: OwnBytes) -> Result<u64, String> {
    validate_project_key(key)?;
    let projects = projects_dir(sandbox_root);
    let dir = projects.join(key);
    if !std::fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir()) {
        return Err("Project sandbox disk was not found.".to_owned());
    }
    let mut locks = try_lock_project_layer(&projects, key)?;
    let (bytes, _) = dir_disk_bytes(&dir, own);
    locks.release_layer_handle();
    std::fs::remove_dir_all(&dir).map_err(|error| error.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_defaults_and_sanitization() {
        let dir = tempfile::tempdir().expect("temp dir");
        let default = load_policy(dir.path());
        assert_eq!(default.retention_days, Some(30));
        assert_eq!(default.budget_bytes, Some(20 * GB));

        let saved = save_policy(
            dir.path(),
            StoragePolicy {
                retention_days: Some(0),
                budget_bytes: Some(123),
            },
        )
        .expect("saves");
        assert_eq!(saved.retention_days, Some(1));
        assert_eq!(saved.budget_bytes, Some(GB));
        assert_eq!(load_policy(dir.path()), saved);
    }

    #[test]
    fn sweep_keeps_existing_projects_unmounted_parents_locked_layers_and_last_bootable_image() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("sandbox");
        let vm = root.join("vm");
        let projects = root.join("projects");
        std::fs::create_dir_all(&vm).expect("mkdir");
        let existing_project = dir.path().join("real-project");
        std::fs::create_dir_all(&existing_project).expect("mkdir");
        let write_meta = |key: &str, path: &Path| {
            std::fs::create_dir_all(projects.join(key)).expect("mkdir");
            let meta = serde_json::json!({
                "path": path.to_string_lossy(),
                "image": "draggy-sandbox-trixie-20261130-amd64.ext4",
                "snapshot": "20261130T000000Z",
                "created": 1
            });
            std::fs::write(
                projects.join(key).join("project.json"),
                serde_json::to_vec(&meta).expect("json"),
            )
            .expect("write");
            std::fs::write(projects.join(key).join("layer.ext4"), vec![1u8; 4096]).expect("write");
        };

        write_meta("active-proj", &existing_project);
        // Parent exists (`dir.path()`), folder itself is gone -> genuinely missing.
        write_meta("gone-proj", &dir.path().join("does-not-exist"));
        // Also missing, but locked by a running VM -> MUST NOT be swept or reset!
        write_meta("locked-proj", &dir.path().join("does-not-exist-locked"));
        let locked_file = std::fs::File::options()
            .read(true)
            .write(true)
            .open(projects.join("locked-proj/layer.ext4"))
            .expect("open");
        locked_file.try_lock().expect("lock");
        // Parent volume itself does not exist -> treated as unmounted, NEVER deleted on a guess (D1).
        write_meta(
            "unmounted-proj",
            &dir.path().join("unmounted-drive/project"),
        );

        let active_name = "draggy-sandbox-trixie-20261130-amd64.ext4";
        let old_name = "draggy-sandbox-standard-trixie-20261101-amd64.ext4";
        std::fs::write(vm.join(active_name), vec![3u8; 4096]).expect("write");
        std::fs::write(vm.join(old_name), vec![4u8; 4096]).expect("write");

        let future = now_ms() + 45 * DAY_MS;

        // If active_image_file is NOT on disk, sweep must NOT delete any existing bootable image (B2).
        let keep_bootable = sweep_expired(
            &root,
            Some("draggy-sandbox-full-trixie-20261201-amd64.ext4"),
            &StoragePolicy::default(),
            future,
            &|_| None,
        );
        assert_eq!(keep_bootable.removed_images, 0);
        assert!(vm.join(active_name).is_file());
        assert!(vm.join(old_name).is_file());

        // Locked layer refuses reset/delete.
        assert!(reset_project_disk(&root, "locked-proj", &|_| None).is_err());
        assert!(delete_project_disk(&root, "locked-proj", &|_| None).is_err());

        let report = inspect(&root, Some(active_name), future, &|_| None);
        assert_eq!(report.base_images.len(), 2);
        assert!(
            report
                .project_disks
                .iter()
                .any(|d| d.key == "active-proj" && !d.missing_project)
        );
        assert!(
            report
                .project_disks
                .iter()
                .any(|d| d.key == "unmounted-proj" && !d.missing_project)
        );

        let pruned = sweep_expired(
            &root,
            Some(active_name),
            &StoragePolicy::default(),
            future,
            &|_| None,
        );
        assert_eq!(pruned.removed_images, 1);
        assert!(projects.join("active-proj/layer.ext4").is_file());
        assert!(projects.join("unmounted-proj/layer.ext4").is_file());
        assert!(projects.join("locked-proj/layer.ext4").is_file());
        assert!(!projects.join("gone-proj").exists());
        assert!(vm.join(active_name).is_file());
        drop(locked_file);
    }

    #[test]
    fn a_clone_counts_only_the_bytes_it_owns() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("sandbox");
        let project = root.join("projects/p1");
        std::fs::create_dir_all(&project).expect("mkdir");
        std::fs::create_dir_all(root.join("vm/run")).expect("mkdir");
        let layer = project.join("layer.ext4");
        std::fs::write(&layer, vec![1u8; 1 << 20]).expect("write");
        std::fs::write(root.join("vm/run/1-0.ext4"), vec![1u8; 1 << 20]).expect("write");
        let own = |path: &Path| {
            path.extension()
                .is_some_and(|ext| ext == "ext4")
                .then_some(7)
        };
        let report = inspect(&root, None, now_ms(), &own);
        assert_eq!(report.project_disks[0].disk_bytes, 7);
        assert_eq!(report.temp_bytes, 7);
        let blocks = inspect(&root, None, now_ms(), &|_| None);
        assert!(blocks.project_disks[0].disk_bytes >= 1 << 20);
        assert_eq!(reset_project_disk(&root, "p1", &own), Ok(7));
    }

    #[test]
    fn validators_refuse_active_windows_drive_prefixes_and_traversal() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("sandbox");
        let vm = root.join("vm");
        std::fs::create_dir_all(&vm).expect("mkdir");
        let active = "draggy-sandbox-trixie-20261130-amd64.ext4";
        std::fs::write(vm.join(active), vec![1u8; 4096]).expect("write");

        assert!(remove_base_image(&root, active, Some(active)).is_err());
        assert!(remove_base_image(&root, "../secret", Some(active)).is_err());
        assert!(remove_base_image(&root, "C:draggy-sandbox-x.ext4", Some(active)).is_err());
        assert!(remove_base_image(&root, "other.txt", Some(active)).is_err());

        for bad_key in ["", ".", "..", "C:", "C:foo", "a/b", r"a\b", "proj.1"] {
            assert!(
                reset_project_disk(&root, bad_key, &|_| None).is_err(),
                "{bad_key:?}"
            );
            assert!(
                delete_project_disk(&root, bad_key, &|_| None).is_err(),
                "{bad_key:?}"
            );
        }
    }
}
