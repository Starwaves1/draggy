//! A project's kept layer: `<data>/sandbox/projects/<key>/` holds `project.json` and `layer.ext4`. The guest boots the
//! image read-only and runs commands in the image with the layer on top, so only what commands changed is kept. On macOS,
//! whose guest has no overlayfs, `layer.ext4` is instead an APFS clone of the image that the guest boots writable.

use std::fs::{File, TryLockError};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::SandboxError;

/// A layer whose project folder sweeps have found missing for this long, counted from the first time, is deleted.
pub const ORPHAN_AFTER: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// The size the guest sees. The host file holds only the blocks the guest wrote.
#[cfg(target_os = "linux")]
const LAYER_KIB: u64 = 8 << 20;

const META: &str = "project.json";
const LAYER: &str = "layer.ext4";
/// When a sweep first found the project folder missing, in seconds since the Unix epoch.
const MISSING: &str = "missing-since";
/// Beside the project folders while no notice has said that a new image started every project over.
const IMAGE_CHANGED: &str = "image-changed";
const MISSING_META: &str = "missing, so the layer beside it is kept; delete its folder to start this project's sandbox over";
const NEWER: &str =
    "this project's sandbox was made by a newer version of Draggy; update Draggy to use it here";

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Meta {
    /// The project folder the layer belongs to.
    pub path: String,
    /// The image file the layer was made on.
    pub image: String,
    /// The Debian snapshot that image was built from, which orders images.
    pub snapshot: String,
    /// Seconds since the Unix epoch.
    pub created: u64,
}

/// The image layers are made on now.
#[derive(Clone, Debug)]
pub struct Image {
    pub file: String,
    pub snapshot: String,
}

#[derive(Debug, PartialEq)]
enum Age {
    Current,
    /// Made on an earlier image, so the layer starts over.
    Older,
    /// Made by a newer Draggy beside this one, so it is neither used nor deleted here.
    Newer,
}

fn age(meta: &Meta, image: &Image) -> Age {
    match meta.snapshot.cmp(&image.snapshot) {
        std::cmp::Ordering::Less => Age::Older,
        std::cmp::Ordering::Greater => Age::Newer,
        std::cmp::Ordering::Equal if meta.image == image.file => Age::Current,
        std::cmp::Ordering::Equal => Age::Older,
    }
}

/// The first 16 hex digits of the SHA-256 of the project's canonical path.
pub fn key(project: &Path) -> String {
    let canonical = project
        .canonicalize()
        .unwrap_or_else(|_| project.to_path_buf());
    let digest = Sha256::digest(canonical.as_os_str().as_encoded_bytes());
    hex::encode(&digest[..8])
}

/// How a project's disk starts out.
#[derive(Clone, Copy, Debug)]
enum Fresh<'a> {
    /// An empty layer made with this `mke2fs`.
    #[cfg(target_os = "linux")]
    Layer(&'a Path),
    /// A clone of this image file.
    Clone(&'a Path),
}

/// One project's folder under `projects`, and its lock file beside it, which outlives the folder.
#[derive(Clone, Debug)]
pub struct ProjectLayer {
    projects: PathBuf,
    key: String,
}

impl ProjectLayer {
    pub fn new(projects: &Path, project: &Path) -> Self {
        Self {
            projects: projects.to_path_buf(),
            key: key(project),
        }
    }

    fn folder(&self) -> PathBuf {
        self.projects.join(&self.key)
    }

    pub fn layer(&self) -> PathBuf {
        self.folder().join(LAYER)
    }

    /// None only when there is no `project.json`. Any other failure is an error, never a reason to start over.
    pub fn meta(&self) -> io::Result<Option<Meta>> {
        match std::fs::read(self.folder().join(META)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
            Ok(text) => serde_json::from_slice(&text)
                .map(Some)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
        }
    }

    /// The layer's allocated bytes, not its apparent size, or None before the first boot.
    pub fn size(&self) -> Option<u64> {
        use std::os::unix::fs::MetadataExt;
        let layer = std::fs::metadata(self.layer()).ok()?;
        Some(layer.blocks() * 512)
    }

    /// The layer for `project` on `image`: made on first use, or anew when it was made on an older image. The
    /// project's lock is held meanwhile, so two processes never make or delete it at once.
    #[cfg(target_os = "linux")]
    pub async fn prepare(
        &self,
        image: &Image,
        project: &Path,
        mke2fs: &Path,
    ) -> Result<PathBuf, SandboxError> {
        self.prepare_from(image, project, Fresh::Layer(mke2fs))
            .await
    }

    /// `prepare` for a disk that starts as a clone of the image file at `base`, as on macOS.
    pub async fn prepare_clone(
        &self,
        image: &Image,
        project: &Path,
        base: &Path,
    ) -> Result<PathBuf, SandboxError> {
        self.prepare_from(image, project, Fresh::Clone(base)).await
    }

    async fn prepare_from(
        &self,
        image: &Image,
        project: &Path,
        fresh: Fresh<'_>,
    ) -> Result<PathBuf, SandboxError> {
        let boot = |error: io::Error| SandboxError::Boot(error.to_string());
        let _held = self.hold().await.map_err(boot)?;
        let layer = self.layer();
        // Nothing is lost by starting over only when there is no layer.
        let kept = !matches!(layer.try_exists(), Ok(false));
        let unreadable = |error: &dyn std::fmt::Display| {
            let path = self.folder().join(META);
            SandboxError::Boot(format!("{}: {error}", path.display()))
        };
        let meta = match self.meta() {
            Ok(meta) => meta,
            Err(_) if !kept => None,
            Err(error) => return Err(unreadable(&error)),
        };
        match meta.map(|meta| age(&meta, image)) {
            Some(Age::Current) if layer.is_file() => {
                // In use, so not missing: a later sweep that finds the folder gone counts from then.
                let _ = std::fs::remove_file(self.folder().join(MISSING));
                return Ok(layer);
            }
            Some(Age::Newer) => return Err(SandboxError::Boot(NEWER.into())),
            None if kept => return Err(unreadable(&MISSING_META)),
            _ => {}
        }
        self.remove().map_err(|error| match error.kind() {
            io::ErrorKind::ResourceBusy => SandboxError::InUse,
            _ => boot(error),
        })?;
        self.make(image, project, fresh).await.map_err(boot)?;
        Ok(layer)
    }

    /// Writes `project.json`, then makes the layer under another name and gives it its own only once it is on disk,
    /// so a power loss never leaves a half-made layer under that name.
    async fn make(&self, image: &Image, project: &Path, fresh: Fresh<'_>) -> io::Result<()> {
        let folder = self.folder();
        std::fs::create_dir_all(&folder)?;
        let canonical = project
            .canonicalize()
            .unwrap_or_else(|_| project.to_path_buf());
        let meta = Meta {
            path: canonical.to_string_lossy().into_owned(),
            image: image.file.clone(),
            snapshot: image.snapshot.clone(),
            created: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
        };
        let part = folder.join(format!("{META}.part"));
        std::fs::write(&part, serde_json::to_vec_pretty(&meta)?)?;
        File::open(&part)?.sync_all()?;
        std::fs::rename(&part, folder.join(META))?;
        let part = folder.join(format!("{LAYER}.part"));
        match fresh {
            #[cfg(target_os = "linux")]
            Fresh::Layer(mke2fs) => format(mke2fs, &part).await?,
            Fresh::Clone(base) => clone(base, &part).await?,
        }
        File::open(&part)?.sync_all()?;
        std::fs::rename(&part, self.layer())?;
        File::open(&folder)?.sync_all()
    }

    async fn hold(&self) -> io::Result<Held> {
        let file = self.lock_file()?;
        tokio::task::spawn_blocking(move || file.lock().map(|()| Held(file)))
            .await
            .map_err(io::Error::other)?
    }

    fn lock_file(&self) -> io::Result<File> {
        std::fs::create_dir_all(&self.projects)?;
        File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.projects.join(format!("{}.lock", self.key)))
    }

    /// Deletes the layer and `project.json`. Refused while a VM, maybe of another Draggy process, has the layer
    /// open, or while another process makes it.
    pub fn delete(&self) -> io::Result<()> {
        let file = self.lock_file()?;
        match file.try_lock() {
            Ok(()) => {
                let _held = Held(file);
                self.remove()
            }
            Err(TryLockError::WouldBlock) => Err(io::ErrorKind::ResourceBusy.into()),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// `delete` for a caller that holds the project's lock.
    fn remove(&self) -> io::Result<()> {
        let _vm = match File::options().read(true).write(true).open(self.layer()) {
            Ok(file) => match file.try_lock() {
                Ok(()) => Some(Held(file)),
                Err(TryLockError::WouldBlock) => return Err(io::ErrorKind::ResourceBusy.into()),
                Err(TryLockError::Error(error)) => return Err(error),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        match std::fs::remove_dir_all(self.folder()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// How long sweeps have found the project folder missing. A folder that is there, or that cannot be checked, such
    /// as one on a share that is down, is not missing and starts the count over.
    fn missing_for(&self, meta: &Meta, now: SystemTime) -> Duration {
        let marker = self.folder().join(MISSING);
        if !matches!(Path::new(&meta.path).try_exists(), Ok(false)) {
            let _ = std::fs::remove_file(&marker);
            return Duration::ZERO;
        }
        let now_secs = now
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let since = std::fs::read_to_string(&marker)
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok());
        match since {
            Some(since) => Duration::from_secs(now_secs.saturating_sub(since)),
            None => {
                let _ = std::fs::write(&marker, now_secs.to_string());
                Duration::ZERO
            }
        }
    }
}

/// A lock released when dropped, not only when its file closes: a child another thread forks meanwhile holds a copy
/// of the descriptor until it runs its program.
struct Held(File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Clones `base` to `path`, readable by this user only. std's copy clones on APFS, so it takes no space until the guest
/// writes. Nothing is left on failure.
pub(super) async fn clone(base: &Path, path: &Path) -> io::Result<()> {
    // A file in the way would make the clone fail and std fall back to a full copy.
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let (from, to) = (base.to_path_buf(), path.to_path_buf());
    let made = tokio::task::spawn_blocking(move || std::fs::copy(&from, &to))
        .await
        .map_err(io::Error::other)
        .and_then(|copied| copied)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", base.display())))
        .and_then(|_| std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)));
    if made.is_err() {
        let _ = std::fs::remove_file(path);
    }
    made
}

/// Makes an empty ext4 layer at `path` with the host's `mke2fs`, readable by this user only. Nothing is left on
/// failure.
#[cfg(target_os = "linux")]
pub(super) async fn format(mke2fs: &Path, path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let size = format!("{LAYER_KIB}k");
    // The image's ext4 features but orphan_file, which mke2fs before 1.47 lacks; never the host's mke2fs.conf.
    let features = "none,has_journal,ext_attr,resize_inode,dir_index,filetype,extent,64bit,flex_bg,sparse_super,\
                    large_file,huge_file,dir_nlink,extra_isize,metadata_csum,metadata_csum_seed";
    let made = super::linux::run_tool(
        mke2fs,
        &[
            "-q".as_ref(),
            "-F".as_ref(),
            "-t".as_ref(),
            "ext4".as_ref(),
            "-O".as_ref(),
            features.as_ref(),
            "-b".as_ref(),
            "4096".as_ref(),
            "-I".as_ref(),
            "256".as_ref(),
            "-m".as_ref(),
            "0".as_ref(),
            // The guest's root owns the layer, and the host writes only metadata now, so the file stays small.
            "-E".as_ref(),
            "lazy_itable_init=1,lazy_journal_init=1,root_owner=0:0".as_ref(),
            path.as_os_str(),
            size.as_ref(),
        ],
    )
    .await
    .map_err(io::Error::other)
    .and_then(|()| std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)));
    if made.is_err() {
        let _ = std::fs::remove_file(path);
    }
    made
}

/// Deletes the layers made on an image older than `image`, and those whose project folder has been missing for
/// `ORPHAN_AFTER`. A layer whose `project.json` cannot be read is kept. Leaves a mark for `take_image_notice` when the
/// image changed.
pub fn sweep(projects: &Path, image: &Image, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(projects) else {
        return;
    };
    let mut image_changed = false;
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let layer = ProjectLayer {
            projects: projects.to_path_buf(),
            key: entry.file_name().to_string_lossy().into_owned(),
        };
        let Ok(Some(meta)) = layer.meta() else {
            continue;
        };
        let stale = match age(&meta, image) {
            Age::Older => true,
            Age::Newer => false,
            Age::Current => layer.missing_for(&meta, now) >= ORPHAN_AFTER,
        };
        if stale && layer.delete().is_ok() {
            let older = age(&meta, image) == Age::Older;
            tracing::info!(target: "tools.vm", older, "project layer deleted");
            image_changed |= older;
        }
    }
    if image_changed {
        let _ = std::fs::write(projects.join(IMAGE_CHANGED), "");
    }
}

/// True once after a sweep deleted layers because the image changed, for the one notice that says so.
pub fn take_image_notice(projects: &Path) -> bool {
    std::fs::remove_file(projects.join(IMAGE_CHANGED)).is_ok()
}

#[cfg(test)]
mod clone_tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    fn image(snapshot: &str) -> Image {
        Image {
            file: format!("image-{snapshot}.ext4"),
            snapshot: snapshot.into(),
        }
    }

    #[tokio::test]
    async fn a_cloned_disk_is_kept_until_the_image_changes() {
        let dir = tempfile::tempdir().expect("temp dir");
        let project = dir.path().join("project");
        std::fs::create_dir(&project).expect("mkdir");
        let (old, new) = (dir.path().join("old.ext4"), dir.path().join("new.ext4"));
        std::fs::write(&old, "old image").expect("writes");
        std::fs::write(&new, "new image").expect("writes");
        let kept = ProjectLayer::new(&dir.path().join("projects"), &project);
        let first = image("20261130T000000Z");

        let disk = kept
            .prepare_clone(&first, &project, &old)
            .await
            .expect("cloned");
        assert_eq!(std::fs::read_to_string(&disk).expect("reads"), "old image");
        assert_eq!(
            std::fs::metadata(&disk).expect("stat").mode() & 0o777,
            0o600
        );
        std::fs::write(&disk, "installed").expect("the guest writes");
        let again = kept
            .prepare_clone(&first, &project, &old)
            .await
            .expect("kept");
        assert_eq!(std::fs::read_to_string(&again).expect("reads"), "installed");

        let later = kept
            .prepare_clone(&image("20261201T000000Z"), &project, &new)
            .await
            .expect("cloned anew");
        assert_eq!(std::fs::read_to_string(&later).expect("reads"), "new image");
        assert_eq!(
            kept.meta().expect("ok").expect("meta").snapshot,
            "20261201T000000Z"
        );
    }

    #[tokio::test]
    async fn a_clone_that_fails_leaves_nothing_and_a_locked_disk_is_not_deleted() {
        let dir = tempfile::tempdir().expect("temp dir");
        let project = dir.path().join("project");
        std::fs::create_dir(&project).expect("mkdir");
        let kept = ProjectLayer::new(&dir.path().join("projects"), &project);
        let first = image("20261130T000000Z");
        let missing = dir.path().join("no-such-image.ext4");
        let error = kept
            .prepare_clone(&first, &project, &missing)
            .await
            .expect_err("no image");
        assert!(error.to_string().contains("no-such-image"), "{error}");
        assert!(!kept.layer().exists());

        let base = dir.path().join("base.ext4");
        std::fs::write(&base, "image").expect("writes");
        kept.prepare_clone(&first, &project, &base)
            .await
            .expect("cloned");
        // The launcher holds this lock while its VM runs.
        let vm = File::options()
            .read(true)
            .write(true)
            .open(kept.layer())
            .expect("opens");
        vm.try_lock().expect("locks");
        let busy = kept.delete().expect_err("in use");
        assert_eq!(busy.kind(), io::ErrorKind::ResourceBusy);
        vm.unlock().expect("unlocks");
        kept.delete().expect("deleted");
        assert!(!kept.layer().exists());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    struct World {
        dir: tempfile::TempDir,
        projects: PathBuf,
        project: PathBuf,
        image: Image,
        mke2fs: PathBuf,
    }

    /// A project folder, and an `mke2fs` that writes `layer` into its file after `delay` and logs each call.
    fn world(delay: &str) -> World {
        let dir = tempfile::tempdir().expect("temp dir");
        let project = dir.path().join("project");
        std::fs::create_dir(&project).expect("mkdir");
        let mke2fs = dir.path().join("mke2fs");
        let log = dir.path().join("mke2fs.log");
        crate::spawn::write_program(
            &mke2fs,
            &format!(
                "#!/bin/sh\nfor arg; do file=$last; last=$arg; done\nsleep {delay}\nprintf layer > \"$file\"\necho \"$file\" >> '{}'\n",
                log.display()
            ),
        );
        World {
            projects: dir.path().join("projects"),
            project,
            image: Image {
                file: "image-20261130.ext4".into(),
                snapshot: "20261130T000000Z".into(),
            },
            mke2fs,
            dir,
        }
    }

    impl World {
        fn layer(&self) -> ProjectLayer {
            ProjectLayer::new(&self.projects, &self.project)
        }

        async fn prepare(&self) -> Result<PathBuf, SandboxError> {
            self.layer()
                .prepare(&self.image, &self.project, &self.mke2fs)
                .await
        }

        fn formats(&self) -> usize {
            std::fs::read_to_string(self.dir.path().join("mke2fs.log"))
                .map_or(0, |log| log.lines().count())
        }

        fn image(&self, snapshot: &str) -> Image {
            Image {
                file: format!("image-{snapshot}.ext4"),
                snapshot: snapshot.into(),
            }
        }
    }

    fn day(days: u64) -> SystemTime {
        SystemTime::now() + Duration::from_secs(days * 24 * 60 * 60)
    }

    #[tokio::test]
    async fn the_first_boot_makes_the_layer_and_later_boots_keep_it() {
        let world = world("0");
        let layer = world.layer();
        assert_eq!(layer.size(), None, "no layer before the first boot");
        let path = world.prepare().await.expect("made");
        assert_eq!(path, world.projects.join(key(&world.project)).join(LAYER));
        let mode = std::fs::metadata(&path).expect("made").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let meta = layer.meta().expect("readable").expect("project.json");
        assert_eq!(meta.snapshot, "20261130T000000Z");
        assert_eq!(
            Path::new(&meta.path),
            world.project.canonicalize().expect("canonical")
        );
        std::fs::write(&path, "installed").expect("the guest writes");
        world.prepare().await.expect("booted again");
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), "installed");
        assert_eq!(world.formats(), 1);
    }

    #[test]
    fn each_project_has_its_own_key() {
        let world = world("0");
        let other = world.project.with_file_name("other");
        std::fs::create_dir(&other).expect("mkdir");
        assert_eq!(key(&world.project).len(), 16);
        assert_ne!(key(&world.project), key(&other));
        assert_eq!(key(&world.project), key(&world.project.join(".")));
    }

    #[tokio::test]
    async fn two_processes_on_a_first_boot_share_one_layer() {
        let world = world("0.3");
        let (first, second) = tokio::join!(world.prepare(), world.prepare());
        assert_eq!(first.expect("first"), second.expect("second"));
        assert_eq!(world.formats(), 1, "the second waits and finds it made");
    }

    #[tokio::test]
    async fn a_failed_format_leaves_nothing_and_a_half_made_layer_is_never_used() {
        let world = world("0");
        let folder = world.projects.join(key(&world.project));
        crate::spawn::write_program(
            &world.mke2fs,
            "#!/bin/sh\nfor arg; do file=$last; last=$arg; done\nprintf half > \"$file\"\nexit 1\n",
        );
        world.prepare().await.expect_err("mke2fs failed");
        assert!(!folder.join(format!("{LAYER}.part")).exists());
        assert!(!folder.join(LAYER).exists());

        // As a power loss mid-format leaves it.
        let world = world_with_part();
        let path = world.prepare().await.expect("made anew");
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), "layer");
        assert!(!path.with_file_name(format!("{LAYER}.part")).exists());
    }

    fn world_with_part() -> World {
        let world = world("0");
        let folder = world.projects.join(key(&world.project));
        std::fs::create_dir_all(&folder).expect("mkdir");
        std::fs::write(folder.join(format!("{LAYER}.part")), "half").expect("writes");
        world
    }

    #[tokio::test]
    async fn an_unreadable_project_json_stops_the_boot_and_keeps_the_layer() {
        let world = world("0");
        let path = world.prepare().await.expect("made");
        let meta = world.projects.join(key(&world.project)).join(META);
        std::fs::write(&meta, "{ damaged").expect("damaged");
        let error = world.prepare().await.expect_err("refused");
        assert!(error.to_string().contains(META), "{error}");
        std::fs::remove_file(&meta).expect("rm");
        std::fs::create_dir(&meta).expect("a read error other than a missing file");
        world.prepare().await.expect_err("refused");
        sweep(&world.projects, &world.image("20991231T000000Z"), day(0));
        assert!(path.exists(), "neither a boot nor a sweep deletes it");

        std::fs::remove_dir(&meta).expect("rmdir");
        std::fs::remove_file(&path).expect("no layer");
        std::fs::write(&meta, "{ damaged").expect("damaged");
        world
            .prepare()
            .await
            .expect("nothing to lose, so made anew");
    }

    #[tokio::test]
    async fn an_older_image_starts_over_once_and_a_newer_layer_is_left_alone() {
        let world = world("0");
        let path = world.prepare().await.expect("made");
        std::fs::write(&path, "installed").expect("the guest writes");

        sweep(&world.projects, &world.image, SystemTime::now());
        assert!(path.exists(), "the same image keeps the layer");
        assert!(!take_image_notice(&world.projects));

        // An older Draggy beside a newer one: neither deletes the other's layers.
        let older = world.image("20261101T000000Z");
        sweep(&world.projects, &older, SystemTime::now());
        assert!(path.exists());
        let error = world
            .layer()
            .prepare(&older, &world.project, &world.mke2fs)
            .await
            .expect_err("refused");
        assert!(error.to_string().contains("newer version"), "{error}");
        assert!(path.exists());

        let newer = world.image("20261231T000000Z");
        sweep(&world.projects, &newer, SystemTime::now());
        assert!(!path.exists() && world.layer().meta().expect("ok").is_none());
        assert!(take_image_notice(&world.projects), "said once");
        assert!(!take_image_notice(&world.projects));

        world.prepare().await.expect("made");
        std::fs::write(&path, "installed").expect("the guest writes");
        world
            .layer()
            .prepare(&newer, &world.project, &world.mke2fs)
            .await
            .expect("made anew");
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), "layer");
    }

    #[tokio::test]
    async fn a_missing_folder_counts_from_when_a_sweep_first_saw_it_missing() {
        let world = world("0");
        let path = world.prepare().await.expect("made");
        let image = world.image.clone();
        std::fs::remove_dir(&world.project).expect("folder moved away");

        // Last used long ago, but only now seen missing, as an unplugged drive.
        sweep(&world.projects, &image, day(0));
        sweep(&world.projects, &image, day(29));
        assert!(path.exists(), "missing for 29 days");

        std::fs::create_dir(&world.project).expect("back");
        sweep(&world.projects, &image, day(30));
        std::fs::remove_dir(&world.project).expect("gone again");
        sweep(&world.projects, &image, day(31));
        sweep(&world.projects, &image, day(60));
        assert!(path.exists(), "the count started over at day 31");
        sweep(&world.projects, &image, day(61));
        assert!(!path.exists() && world.layer().meta().expect("ok").is_none());
        assert!(!take_image_notice(&world.projects), "not an image change");
    }

    #[tokio::test]
    async fn a_layer_used_while_its_folder_was_counted_missing_starts_the_count_over() {
        let world = world("0");
        let path = world.prepare().await.expect("made");
        let image = world.image.clone();
        std::fs::remove_dir(&world.project).expect("drive unplugged");
        sweep(&world.projects, &image, day(0));
        // Plugged in again and used, with no sweep in between, as in one long app session.
        std::fs::create_dir(&world.project).expect("plugged in");
        world.prepare().await.expect("used");
        std::fs::remove_dir(&world.project).expect("unplugged again");
        sweep(&world.projects, &image, day(31));
        assert!(path.exists(), "used on day 0, so not missing for 30 days");
        sweep(&world.projects, &image, day(62));
        assert!(
            !path.exists(),
            "missing for 31 days since the count started over"
        );
    }

    #[tokio::test]
    async fn a_layer_without_its_project_json_is_kept_and_stops_the_boot() {
        let world = world("0");
        let path = world.prepare().await.expect("made");
        std::fs::write(&path, "installed").expect("the guest writes");
        std::fs::remove_file(world.projects.join(key(&world.project)).join(META)).expect("rm");
        let error = world.prepare().await.expect_err("refused");
        assert!(error.to_string().contains(META), "{error}");
        sweep(&world.projects, &world.image, day(90));
        assert_eq!(std::fs::read_to_string(&path).expect("kept"), "installed");
    }

    #[tokio::test]
    async fn a_folder_that_cannot_be_checked_is_not_missing() {
        let world = world("0");
        // A loop stands in for a share that is down: looking fails with an error, not with "not found".
        let looped = world.dir.path().join("loop");
        std::os::unix::fs::symlink(&looped, &looped).expect("symlink");
        let project = looped.join("project");
        let layer = ProjectLayer::new(&world.projects, &project);
        let path = layer
            .prepare(&world.image, &project, &world.mke2fs)
            .await
            .expect("made");
        sweep(&world.projects, &world.image, day(0));
        sweep(&world.projects, &world.image, day(90));
        assert!(path.exists());
    }

    #[tokio::test]
    async fn a_layer_a_vm_holds_is_not_deleted() {
        let world = world("0");
        let path = world.prepare().await.expect("made");
        let vm = File::options()
            .read(true)
            .write(true)
            .open(&path)
            .expect("opens");
        vm.try_lock().expect("the launcher's lock");
        let error = world.layer().delete().expect_err("refused");
        assert_eq!(error.kind(), io::ErrorKind::ResourceBusy);
        sweep(
            &world.projects,
            &world.image("20991231T000000Z"),
            SystemTime::now(),
        );
        assert!(path.exists());
        // Unlocked, not only closed: a child forked by a test beside may still hold a copy of the descriptor.
        vm.unlock().expect("unlocks");
        world.layer().delete().expect("deleted once the VM is gone");
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn the_layers_features_are_pinned_not_taken_from_the_host() {
        let world = world("0");
        crate::spawn::write_program(
            &world.mke2fs,
            "#!/bin/sh\nfor arg; do file=$last; last=$arg; done\necho \"$*\" > \"$file\"\n",
        );
        let path = world.dir.path().join("layer.ext4");
        format(&world.mke2fs, &path).await.expect("made");
        let args = std::fs::read_to_string(&path).expect("the arguments");
        assert!(
            args.contains("-O none,has_journal,") && args.contains("-b 4096 -I 256"),
            "{args}"
        );
    }

    #[tokio::test]
    async fn the_size_counts_allocated_blocks() {
        let world = world("0");
        let path = world.prepare().await.expect("made");
        File::options()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_len(1 << 30))
            .expect("sparse");
        let size = world.layer().size().expect("a size");
        assert!(size < 1 << 20, "{size} bytes for a sparse 1 GiB layer");
    }
}
