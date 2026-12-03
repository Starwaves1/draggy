//! A project's kept root disk: `<data>/sandbox/projects/<key>/` holds `project.json` and `disk.ext4`, so what a
//! project's commands install outside the project folder survives from one VM to the next.

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::SandboxError;

/// A disk whose project folder is gone is deleted once it has also gone unused this long. A missing folder alone
/// could be an unplugged drive.
pub const ORPHAN_AFTER: Duration = Duration::from_secs(30 * 24 * 60 * 60);

const META: &str = "project.json";
const DISK: &str = "disk.ext4";

static NEXT_PART: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Meta {
    /// The project folder the disk belongs to.
    pub path: String,
    /// The image file the disk was copied from. Another pinned image means a fresh disk.
    pub image: String,
    /// Seconds since the Unix epoch.
    pub created: u64,
}

/// One project's folder under `projects`.
#[derive(Clone, Debug)]
pub struct ProjectDisk {
    folder: PathBuf,
}

/// The first 16 hex digits of the SHA-256 of the project's canonical path.
pub fn key(project: &Path) -> String {
    let canonical = project
        .canonicalize()
        .unwrap_or_else(|_| project.to_path_buf());
    let digest = Sha256::digest(canonical.as_os_str().as_encoded_bytes());
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl ProjectDisk {
    pub fn new(projects: &Path, project: &Path) -> Self {
        Self {
            folder: projects.join(key(project)),
        }
    }

    pub fn disk(&self) -> PathBuf {
        self.folder.join(DISK)
    }

    pub fn meta(&self) -> Option<Meta> {
        let text = std::fs::read(self.folder.join(META)).ok()?;
        serde_json::from_slice(&text).ok()
    }

    /// The disk's allocated bytes, not its apparent size, or None before the first boot.
    pub fn size(&self) -> Option<u64> {
        use std::os::unix::fs::MetadataExt;
        let disk = std::fs::metadata(self.disk()).ok()?;
        Some(disk.blocks() * 512)
    }

    /// The disk for `project` from `image`, copied on first use or when it came from another image. Marks it used.
    pub async fn prepare(&self, image: &Path, project: &Path) -> Result<PathBuf, SandboxError> {
        let boot = |error: io::Error| SandboxError::Boot(error.to_string());
        let name = file_name(image);
        let disk = self.disk();
        let current = self.meta().is_some_and(|meta| meta.image == name) && disk.is_file();
        if !current {
            self.delete().map_err(|error| match error.kind() {
                io::ErrorKind::ResourceBusy => SandboxError::InUse,
                _ => boot(error),
            })?;
            std::fs::create_dir_all(&self.folder).map_err(boot)?;
            let canonical = project
                .canonicalize()
                .unwrap_or_else(|_| project.to_path_buf());
            let meta = Meta {
                path: canonical.to_string_lossy().into_owned(),
                image: name,
                created: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs()),
            };
            let text = serde_json::to_vec_pretty(&meta)
                .map_err(|error| SandboxError::Boot(error.to_string()))?;
            let part = self.folder.join(format!(
                "{}-{}.part",
                crate::spawn::current_pid(),
                NEXT_PART.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::write(&part, text).map_err(boot)?;
            std::fs::rename(&part, self.folder.join(META)).map_err(boot)?;
            // Copied under its own name, so a copy cut short is never booted and a second process copying too
            // cannot replace a disk the first one already boots.
            super::linux::copy_disk(image, &part)
                .await
                .map_err(SandboxError::Boot)?;
            let published = std::fs::hard_link(&part, &disk);
            let _ = std::fs::remove_file(&part);
            match published {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                    return Err(boot(error));
                }
                _ => {}
            }
        }
        File::options()
            .write(true)
            .open(&disk)
            .and_then(|file| file.set_modified(SystemTime::now()))
            .map_err(boot)?;
        Ok(disk)
    }

    /// Deletes the disk and `project.json`. Refused while a VM, maybe of another Draggy process, has the disk open.
    pub fn delete(&self) -> io::Result<()> {
        let _held = match File::open(self.disk()) {
            Ok(file) => match file.try_lock() {
                Ok(()) => Some(file),
                Err(TryLockError::WouldBlock) => return Err(io::ErrorKind::ResourceBusy.into()),
                Err(TryLockError::Error(error)) => return Err(error),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        match std::fs::remove_dir_all(&self.folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// When a VM last booted or wrote the disk, or when its folder last changed if a copy never finished.
    fn last_used(&self) -> Option<SystemTime> {
        std::fs::metadata(self.disk())
            .or_else(|_| std::fs::metadata(&self.folder))
            .ok()?
            .modified()
            .ok()
    }
}

fn file_name(image: &Path) -> String {
    image
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Deletes the disks made from an image other than `image`, and those whose project folder is missing and that
/// have gone unused for `ORPHAN_AFTER` before `now`. Returns whether a disk went because the image changed.
pub fn sweep(projects: &Path, image: &Path, now: SystemTime) -> bool {
    let Ok(entries) = std::fs::read_dir(projects) else {
        return false;
    };
    let name = file_name(image);
    let mut fresh = false;
    for entry in entries.flatten() {
        let disk = ProjectDisk {
            folder: entry.path(),
        };
        let Some(meta) = disk.meta() else { continue };
        let stale = meta.image != name;
        let orphan = !Path::new(&meta.path).exists()
            && disk
                .last_used()
                .and_then(|used| now.duration_since(used).ok())
                .is_some_and(|unused| unused >= ORPHAN_AFTER);
        if (stale || orphan) && disk.delete().is_ok() {
            tracing::info!(target: "tools.vm", stale, "project disk deleted");
            fresh |= stale;
        }
    }
    fresh
}

#[cfg(test)]
mod tests {
    use super::*;

    struct World {
        _dir: tempfile::TempDir,
        projects: PathBuf,
        project: PathBuf,
        image: PathBuf,
    }

    /// A project folder and a one-line image named like a pinned one.
    fn world() -> World {
        let dir = tempfile::tempdir().expect("temp dir");
        let project = dir.path().join("project");
        std::fs::create_dir(&project).expect("mkdir");
        let image = dir.path().join("image-1.ext4");
        std::fs::write(&image, "image 1").expect("writes");
        World {
            projects: dir.path().join("projects"),
            project,
            image,
            _dir: dir,
        }
    }

    fn age(disk: &ProjectDisk, by: Duration) {
        File::options()
            .write(true)
            .open(disk.disk())
            .and_then(|file| file.set_modified(SystemTime::now() - by))
            .expect("ages");
    }

    #[tokio::test]
    async fn the_first_boot_copies_the_image_and_later_boots_keep_the_disk() {
        let world = world();
        let disk = ProjectDisk::new(&world.projects, &world.project);
        assert_eq!(disk.size(), None, "no disk before the first boot");
        let path = disk
            .prepare(&world.image, &world.project)
            .await
            .expect("made");
        assert_eq!(path, world.projects.join(key(&world.project)).join(DISK));
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), "image 1");
        let meta = disk.meta().expect("project.json");
        assert_eq!(meta.image, "image-1.ext4");
        assert_eq!(
            Path::new(&meta.path),
            world.project.canonicalize().expect("canonical")
        );
        std::fs::write(&path, "installed").expect("the guest writes");
        disk.prepare(&world.image, &world.project)
            .await
            .expect("booted again");
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), "installed");
    }

    #[test]
    fn each_project_has_its_own_key() {
        let world = world();
        let other = world.project.with_file_name("other");
        std::fs::create_dir(&other).expect("mkdir");
        assert_eq!(key(&world.project).len(), 16);
        assert_ne!(key(&world.project), key(&other));
        assert_eq!(key(&world.project), key(&world.project.join(".")));
    }

    #[tokio::test]
    async fn a_disk_from_another_image_starts_fresh() {
        let world = world();
        let disk = ProjectDisk::new(&world.projects, &world.project);
        let path = disk
            .prepare(&world.image, &world.project)
            .await
            .expect("made");
        std::fs::write(&path, "installed").expect("the guest writes");
        let newer = world.image.with_file_name("image-2.ext4");
        std::fs::write(&newer, "image 2").expect("writes");

        assert!(!sweep(&world.projects, &world.image, SystemTime::now()));
        assert!(path.exists(), "the same image keeps the disk");
        assert!(sweep(&world.projects, &newer, SystemTime::now()));
        assert!(!path.exists() && disk.meta().is_none());

        disk.prepare(&world.image, &world.project)
            .await
            .expect("made");
        std::fs::write(&path, "installed").expect("the guest writes");
        disk.prepare(&newer, &world.project).await.expect("made");
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), "image 2");
        assert_eq!(disk.meta().expect("meta").image, "image-2.ext4");
    }

    #[tokio::test]
    async fn an_orphan_goes_only_when_its_folder_is_missing_and_it_is_unused() {
        let world = world();
        let disk = ProjectDisk::new(&world.projects, &world.project);
        disk.prepare(&world.image, &world.project)
            .await
            .expect("made");
        let old = ORPHAN_AFTER + Duration::from_secs(60);

        age(&disk, old);
        sweep(&world.projects, &world.image, SystemTime::now());
        assert!(disk.disk().exists(), "the folder is still there");

        std::fs::remove_dir(&world.project).expect("folder moved away");
        age(&disk, ORPHAN_AFTER - Duration::from_secs(60));
        sweep(&world.projects, &world.image, SystemTime::now());
        assert!(
            disk.disk().exists(),
            "used recently, maybe an unplugged drive"
        );

        age(&disk, old);
        assert!(
            !sweep(&world.projects, &world.image, SystemTime::now()),
            "an orphan is not an image change"
        );
        assert!(!disk.disk().exists() && disk.meta().is_none());
    }

    #[tokio::test]
    async fn a_disk_a_vm_holds_is_not_deleted() {
        let world = world();
        let disk = ProjectDisk::new(&world.projects, &world.project);
        let path = disk
            .prepare(&world.image, &world.project)
            .await
            .expect("made");
        let vm = File::open(&path).expect("opens");
        vm.try_lock().expect("the launcher's lock");
        let error = disk.delete().expect_err("refused");
        assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
        let newer = world.image.with_file_name("image-2.ext4");
        assert!(!sweep(&world.projects, &newer, SystemTime::now()));
        assert!(path.exists());
        // Unlocked, not only closed: a child forked by a test beside may still hold a copy of the descriptor.
        vm.unlock().expect("unlocks");
        disk.delete().expect("deleted once the VM is gone");
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn the_size_counts_allocated_blocks() {
        let world = world();
        let disk = ProjectDisk::new(&world.projects, &world.project);
        let path = disk
            .prepare(&world.image, &world.project)
            .await
            .expect("made");
        File::options()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_len(1 << 30))
            .expect("sparse");
        let size = disk.size().expect("a size");
        assert!(size < 1 << 20, "{size} bytes for a sparse 1 GiB disk");
    }
}
