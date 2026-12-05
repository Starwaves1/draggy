//! What a Linux VM needs on disk, how it gets there, and why one cannot start. libkrun ships with the program; the
//! guest's root disk is downloaded only when the user agrees, checked against the SHA-256 pinned in app/scripts.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use super::git_guard::Guarded;
use super::krun::{KrunConfig, KrunSandbox};
use super::layer::{self, Image, ProjectLayer};
use super::pool::{IDLE_STOP, Pool};
pub use super::setup::{Download, SandboxTier, Status, Unavailable};
use super::setup::{
    ImageKind, check_free_space, default_tier, fetch_checked, pinned, pinned_for_tier,
    save_selected_tier, saved_tier,
};
use super::{ExecOutput, ExecRequest, Sandbox, SandboxError, VmConfig};
use crate::spawn::{self, CancelToken, CaptureLimits};

static NEXT_LAYER: AtomicU32 = AtomicU32::new(0);

/// How long a stop waits for the guest to write its files to the disk.
const SYNC_WAIT: Duration = Duration::from_secs(10);

/// The sandbox's folder under the app data: the root disk and each throwaway VM's layer, with the projects' kept layers
/// beside it. `lib_dir` is the folder of the libkrun that ships with the program.
#[derive(Clone, Debug)]
pub struct Setup {
    dir: PathBuf,
    launcher: Option<PathBuf>,
    lib_dir: Option<PathBuf>,
    kvm: PathBuf,
    /// Where `zstd` and `mke2fs` are looked for: PATH and the sbin folders, which a user's PATH may lack, unless a test
    /// sets it.
    path: Option<std::ffi::OsString>,
    /// For tests: a file that stands in for the chosen tier's pinned root disk.
    pin: Option<Download>,
    /// Held by an install, and shared by clones: a second one, as after a page reload, waits and then finds the disk
    /// unpacked.
    installing: Arc<tokio::sync::Mutex<()>>,
    /// Folders under it, such as chats without a project, get a throwaway layer instead of a kept one.
    throwaway: Option<PathBuf>,
}

impl Setup {
    pub fn new(dir: PathBuf, launcher: Option<PathBuf>, lib_dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            launcher,
            lib_dir,
            kvm: PathBuf::from("/dev/kvm"),
            path: std::env::var_os("PATH").map(|path| {
                let mut path = path;
                path.push(":/usr/sbin:/sbin");
                path
            }),
            pin: None,
            installing: Arc::new(tokio::sync::Mutex::new(())),
            throwaway: None,
        }
    }

    /// VMs for folders under `dir` get a layer that is deleted at stop.
    pub fn with_throwaway(mut self, dir: PathBuf) -> Self {
        self.throwaway = Some(dir);
        self
    }

    /// For tests: another device stands in for /dev/kvm.
    pub fn with_kvm(mut self, kvm: PathBuf) -> Self {
        self.kvm = kvm;
        self
    }

    /// For tests: `zstd` and `mke2fs` are looked for in `path` only.
    pub fn with_path(mut self, path: std::ffi::OsString) -> Self {
        self.path = Some(path);
        self
    }

    fn tool(&self, name: &str) -> Option<PathBuf> {
        std::env::split_paths(self.path.as_ref()?)
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(|dir| dir.join(name))
            .find(|candidate| candidate.is_file())
    }

    fn sandbox_root(&self) -> &Path {
        self.dir.parent().unwrap_or(&self.dir)
    }

    /// Currently chosen preinstalled app tier.
    /// Existing Minimal-only installs without `tier.json` keep booting Minimal once Standard is pinned.
    pub fn tier(&self) -> SandboxTier {
        if let Some(saved) = saved_tier(self.sandbox_root()) {
            return saved;
        }
        if let Some(min) = pinned_for_tier(SandboxTier::Minimal, ImageKind::Disk)
            && self.root_image(&min).is_file()
        {
            return SandboxTier::Minimal;
        }
        default_tier(ImageKind::Disk)
    }

    /// Saves the chosen preinstalled app tier without touching the network.
    pub fn set_tier(&self, tier: SandboxTier) -> Result<(), String> {
        save_selected_tier(self.sandbox_root(), tier)
    }

    /// The root disk for this machine's architecture and selected tier, unless none is pinned for it.
    pub fn download(&self) -> Option<Download> {
        self.pin.clone().or_else(|| {
            pinned_for_tier(self.tier(), ImageKind::Disk).or_else(|| pinned(ImageKind::Disk))
        })
    }

    /// For tests: a file of their own stands in for the pinned root disk.
    pub fn with_download(mut self, download: Download) -> Self {
        self.pin = Some(download);
        self
    }

    /// File name of the active unpacked root image (e.g. `draggy-sandbox-trixie-...-amd64.ext4`).
    pub fn active_image_file(&self) -> Option<String> {
        self.download()
            .map(|image| image.file.trim_end_matches(".zst").to_owned())
    }

    /// Tier of the image actually installed on disk when ready, or `None` otherwise.
    pub fn installed_tier(&self) -> Option<SandboxTier> {
        let image = self.download()?;
        if self.root_image(&image).is_file() {
            Some(super::setup::tier_from_filename(&image.file))
        } else {
            None
        }
    }

    /// Named after the pinned file, so a new pin is a new download.
    fn root_image(&self, image: &Download) -> PathBuf {
        self.dir.join(image.file.trim_end_matches(".zst"))
    }

    /// The image layers are made on now.
    fn image(&self) -> Option<Image> {
        self.download().map(|download| Image {
            file: download.file.trim_end_matches(".zst").to_owned(),
            snapshot: download.snapshot,
        })
    }

    fn runs(&self) -> PathBuf {
        self.dir.join("run")
    }

    /// `<data>/sandbox/projects`, beside this backend's folder.
    fn projects(&self) -> PathBuf {
        self.dir.with_file_name("projects")
    }

    pub fn status(&self) -> Status {
        let Some(image) = self.download() else {
            return Status::Unavailable {
                reason: Unavailable::Arch,
            };
        };
        if !self.kvm.exists() {
            return Status::Unavailable {
                reason: Unavailable::NoKvm,
            };
        }
        if std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.kvm)
            .is_err()
        {
            return Status::Unavailable {
                reason: Unavailable::KvmDenied,
            };
        }
        if !self.launcher.as_ref().is_some_and(|path| path.is_file()) {
            return Status::Unavailable {
                reason: Unavailable::NoLauncher,
            };
        }
        if !self
            .lib_dir
            .as_ref()
            .is_some_and(|dir| dir.join("libkrun.so.1").is_file())
        {
            return Status::Unavailable {
                reason: Unavailable::NoLibkrun,
            };
        }
        if self.tool("mke2fs").is_none() {
            return Status::Unavailable {
                reason: Unavailable::NoMke2fs,
            };
        }
        if self.root_image(&image).is_file() {
            return Status::Ready;
        }
        if self.tool("zstd").is_none() {
            return Status::Unavailable {
                reason: Unavailable::NoZstd,
            };
        }
        Status::Missing { bytes: image.size }
    }

    /// Fetches the root disk with `fetch`, checks its SHA-256 against the pin, then unpacks it. Run it only after
    /// the user agreed to the download.
    pub async fn install<F, Fut>(&self, fetch: F) -> Result<(), String>
    where
        F: Fn(Download, PathBuf) -> Fut,
        Fut: Future<Output = Result<(), String>>,
    {
        let _one_at_a_time = self.installing.lock().await;
        let image = self
            .download()
            .ok_or("The sandbox does not run on this processor.")?;
        let root = self.root_image(&image);
        if root.is_file() {
            return Ok(());
        }
        let zstd = self.tool("zstd").ok_or("zstd is not installed.")?;
        check_free_space(&self.dir, image.size.saturating_mul(6))?;
        std::fs::create_dir_all(&self.dir).map_err(|error| error.to_string())?;
        let part = fetch_checked(&self.dir, &fetch, &image).await?;
        let unpacking = self.dir.join("root.unpacking");
        let _ = std::fs::remove_file(&unpacking);
        // zstd 1.5.7 writes every zero unless told otherwise; with --sparse the 8 GiB disk takes under 1 GB.
        let result = run_tool(
            &zstd,
            &[
                "-d".as_ref(),
                "-q".as_ref(),
                "--sparse".as_ref(),
                part.as_os_str(),
                "-o".as_ref(),
                unpacking.as_os_str(),
            ],
        )
        .await;
        let _ = std::fs::remove_file(&part);
        if let Err(error) = result {
            let _ = std::fs::remove_file(&unpacking);
            return Err(format!("The root disk could not be unpacked: {error}"));
        }
        std::fs::rename(&unpacking, &root).map_err(|error| error.to_string())?;
        tracing::info!(target: "tools.vm", "sandbox installed");
        Ok(())
    }

    /// Downloads and unpacks `tier`'s pinned image and saves `tier.json` only after the unpack succeeds.
    /// Sweeps project layers built on an earlier image so the next boot starts cleanly on the new tier.
    pub async fn install_tier<F, Fut>(&self, tier: SandboxTier, fetch: F) -> Result<(), String>
    where
        F: Fn(Download, PathBuf) -> Fut,
        Fut: Future<Output = Result<(), String>>,
    {
        self.stage_tier_default(tier, fetch).await?;
        self.sweep_projects();
        Ok(())
    }

    /// Downloads and unpacks `tier`'s pinned image (if missing) and updates `tier.json` without
    /// sweeping active project layers, so a running session is not disrupted mid-chat.
    pub async fn stage_tier_default<F, Fut>(
        &self,
        tier: SandboxTier,
        fetch: F,
    ) -> Result<(), String>
    where
        F: Fn(Download, PathBuf) -> Fut,
        Fut: Future<Output = Result<(), String>>,
    {
        let _one_at_a_time = self.installing.lock().await;
        let image = pinned_for_tier(tier, ImageKind::Disk).ok_or_else(|| {
            format!(
                "The {} sandbox image is not published yet. Install Minimal and add apps on demand.",
                tier.as_str()
            )
        })?;
        let root = self.root_image(&image);
        if root.is_file() {
            self.set_tier(tier)?;
            return Ok(());
        }
        let zstd = self.tool("zstd").ok_or("zstd is not installed.")?;
        check_free_space(&self.dir, image.size.saturating_mul(6))?;
        std::fs::create_dir_all(&self.dir).map_err(|error| error.to_string())?;
        let part = fetch_checked(&self.dir, &fetch, &image).await?;
        let unpacking = self.dir.join("root.unpacking");
        let _ = std::fs::remove_file(&unpacking);
        let result = run_tool(
            &zstd,
            &[
                "-d".as_ref(),
                "-q".as_ref(),
                "--sparse".as_ref(),
                part.as_os_str(),
                "-o".as_ref(),
                unpacking.as_os_str(),
            ],
        )
        .await;
        let _ = std::fs::remove_file(&part);
        if let Err(error) = result {
            let _ = std::fs::remove_file(&unpacking);
            return Err(format!("The root disk could not be unpacked: {error}"));
        }
        std::fs::rename(&unpacking, &root).map_err(|error| error.to_string())?;
        self.set_tier(tier)?;
        tracing::info!(target: "tools.vm", tier = tier.as_str(), "sandbox tier installed");
        Ok(())
    }

    /// Deletes throwaway layers left by VMs of a process that is gone, such as one that crashed.
    pub fn sweep_runs(&self) {
        let Ok(entries) = std::fs::read_dir(self.runs()) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let pid = name.split('-').next().unwrap_or_default();
            if !Path::new("/proc").join(pid).exists() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// Deletes the layers made on an older image and those of folders missing for `ORPHAN_AFTER`.
    pub fn sweep_projects(&self) {
        if let Some(image) = self.image() {
            layer::sweep(&self.projects(), &image, SystemTime::now());
        }
    }

    /// True once after a sweep started every project over for a new image, so one notice says so.
    pub fn take_image_notice(&self) -> bool {
        layer::take_image_notice(&self.projects())
    }

    /// The bytes `project`'s kept layer takes on the host, or None when it has none.
    pub fn disk_size(&self, project: &Path) -> Option<u64> {
        ProjectLayer::new(&self.projects(), project).size()
    }

    /// Cancels `project`'s runs, stops its VM and deletes its layer, so the next command starts from the image. For a
    /// removed project, and for Reset.
    pub async fn reset(&self, pool: &LinuxPool, project: &Path) -> Result<(), SandboxError> {
        let _turn = pool.stopped(project).await?;
        ProjectLayer::new(&self.projects(), project)
            .delete()
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::ResourceBusy => SandboxError::InUse,
                _ => SandboxError::Boot(error.to_string()),
            })
    }

    /// What a VM for `vm.project` boots with. Call it once `status` is Ready.
    pub fn config(&self, vm: VmConfig) -> LinuxConfig {
        let throwaway = self
            .throwaway
            .as_ref()
            .is_some_and(|dir| vm.project.starts_with(dir));
        let layer = if throwaway {
            Layer::Throwaway(self.runs())
        } else {
            Layer::Kept(ProjectLayer::new(&self.projects(), &vm.project))
        };
        LinuxConfig {
            krun: KrunConfig {
                vm,
                launcher: self.launcher.clone().unwrap_or_default(),
                lib_dir: self.lib_dir.clone().unwrap_or_default(),
                root_disk: self
                    .download()
                    .map(|image| self.root_image(&image))
                    .unwrap_or_default(),
                root_read_only: true,
                layer: None,
            },
            layer,
            image: self.image(),
            mke2fs: self.tool("mke2fs").unwrap_or_default(),
        }
    }

    /// A pool whose VMs boot from this setup and stop after five idle minutes, each with the `.git` checks around it.
    pub fn pool(self: Arc<Self>) -> Arc<LinuxPool> {
        Pool::new(IDLE_STOP, move |vm| self.config(vm))
    }
}

pub(super) async fn run_tool(program: &Path, args: &[&std::ffi::OsStr]) -> Result<(), String> {
    let output = spawn::exec_hidden(program, args, |_| {})
        .await
        .map_err(|error| format!("{}: {error}", program.display()))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "{} failed: {}",
        program.display(),
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

pub type LinuxPool = Pool<Guarded<LinuxVm>>;

#[derive(Clone, Debug)]
pub struct LinuxConfig {
    pub krun: KrunConfig,
    pub layer: Layer,
    pub image: Option<Image>,
    pub mke2fs: PathBuf,
}

/// Where the writable layer over the read-only image lives.
#[derive(Clone, Debug)]
pub enum Layer {
    /// A new one in this folder, deleted at stop.
    Throwaway(PathBuf),
    /// The project's kept layer, made at its first boot.
    Kept(ProjectLayer),
}

impl AsRef<VmConfig> for LinuxConfig {
    fn as_ref(&self) -> &VmConfig {
        &self.krun.vm
    }
}

/// A throwaway layer, deleted with the VM, so nothing the guest wrote outside the project survives.
struct Throwaway(PathBuf);

impl Drop for Throwaway {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A libkrun VM booted from the read-only image, with the project's kept layer or a throwaway one on top.
pub struct LinuxVm {
    vm: KrunSandbox,
    /// None for a kept layer.
    throwaway: Option<Throwaway>,
}

impl Sandbox for LinuxVm {
    type Config = LinuxConfig;
    const ONE_PER_PROJECT: bool = true;

    async fn start(mut config: LinuxConfig) -> Result<Self, SandboxError> {
        let boot = |error: std::io::Error| SandboxError::Boot(error.to_string());
        let throwaway = match &config.layer {
            Layer::Throwaway(runs) => {
                std::fs::create_dir_all(runs).map_err(boot)?;
                let layer = Throwaway(runs.join(format!(
                    "{}-{}.ext4",
                    spawn::current_pid(),
                    NEXT_LAYER.fetch_add(1, Ordering::Relaxed)
                )));
                layer::format(&config.mke2fs, &layer.0)
                    .await
                    .map_err(boot)?;
                config.krun.layer = Some(layer.0.clone());
                Some(layer)
            }
            Layer::Kept(kept) => {
                let image = config
                    .image
                    .as_ref()
                    .ok_or_else(|| SandboxError::Boot("no image is pinned".into()))?;
                let path = kept
                    .prepare(image, &config.krun.vm.project, &config.mke2fs)
                    .await?;
                config.krun.layer = Some(path);
                None
            }
        };
        let vm = KrunSandbox::start(config.krun).await?;
        Ok(Self { vm, throwaway })
    }

    async fn exec(
        &self,
        request: &ExecRequest,
        cancel: &CancelToken,
        limits: CaptureLimits,
    ) -> Result<ExecOutput, SandboxError> {
        self.vm.exec(request, cancel, limits).await
    }

    /// A kept layer is synced first, since the stop kills the VM; a guest that does not answer is killed anyway.
    async fn stop(self) {
        if self.throwaway.is_none() {
            let sync = ExecRequest {
                command: "sync".into(),
                ..ExecRequest::default()
            };
            let cancel = CancelToken::new();
            let run = self.vm.exec(&sync, &cancel, CaptureLimits::unbounded());
            if tokio::time::timeout(SYNC_WAIT, run).await.is_err() {
                tracing::warn!(target: "tools.vm", "sync before stop timed out");
            }
        }
        self.vm.stop().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A setup in `dir` whose launcher and libkrun exist when `installed`.
    fn setup(dir: &Path, installed: bool) -> Setup {
        let launcher_path = dir.join("draggy-sandbox");
        let lib_dir = dir.join("krun");
        if installed {
            std::fs::write(&launcher_path, "").expect("writes");
            std::fs::create_dir_all(&lib_dir).expect("mkdir");
            std::fs::write(lib_dir.join("libkrun.so.1"), "").expect("writes");
        }
        // /dev/null opens read-write for anyone, so it stands in for a usable /dev/kvm.
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).expect("mkdir");
        std::fs::write(bin.join("zstd"), "").expect("writes");
        crate::spawn::write_program(
            &bin.join("mke2fs"),
            "#!/bin/sh\nfor arg; do file=$last; last=$arg; done\nprintf layer > \"$file\"\n",
        );
        Setup::new(dir.join("vm"), Some(launcher_path), Some(lib_dir))
            .with_kvm(PathBuf::from("/dev/null"))
            .with_path(bin.into_os_string())
    }

    #[test]
    fn each_reason_a_vm_cannot_start_is_reported() {
        let dir = tempfile::tempdir().expect("temp dir");
        let missing_kvm = setup(dir.path(), true).with_kvm(dir.path().join("no-kvm"));
        assert_eq!(
            missing_kvm.status(),
            Status::Unavailable {
                reason: Unavailable::NoKvm
            }
        );
        let denied = dir.path().join("kvm");
        std::fs::write(&denied, "").expect("writes");
        std::fs::set_permissions(&denied, std::os::unix::fs::PermissionsExt::from_mode(0o400))
            .expect("chmod");
        assert_eq!(
            setup(dir.path(), true).with_kvm(denied).status(),
            Status::Unavailable {
                reason: Unavailable::KvmDenied
            }
        );
        let bare = tempfile::tempdir().expect("temp dir");
        assert_eq!(
            setup(bare.path(), false).status(),
            Status::Unavailable {
                reason: Unavailable::NoLauncher
            }
        );
        std::fs::write(bare.path().join("draggy-sandbox"), "").expect("writes");
        assert_eq!(
            setup(bare.path(), false).status(),
            Status::Unavailable {
                reason: Unavailable::NoLibkrun
            }
        );
        let image = setup(dir.path(), true).download().expect("pinned");
        assert_eq!(
            setup(dir.path(), true).status(),
            Status::Missing { bytes: image.size }
        );
        let no_mke2fs = dir.path().join("only-zstd");
        std::fs::create_dir_all(&no_mke2fs).expect("mkdir");
        std::fs::write(no_mke2fs.join("zstd"), "").expect("writes");
        assert_eq!(
            setup(dir.path(), true)
                .with_path(no_mke2fs.into_os_string())
                .status(),
            Status::Unavailable {
                reason: Unavailable::NoMke2fs
            }
        );
        let no_zstd = dir.path().join("only-mke2fs");
        std::fs::create_dir_all(&no_zstd).expect("mkdir");
        std::fs::write(no_zstd.join("mke2fs"), "").expect("writes");
        assert_eq!(
            setup(dir.path(), true)
                .with_path(no_zstd.into_os_string())
                .status(),
            Status::Unavailable {
                reason: Unavailable::NoZstd
            }
        );
    }

    #[tokio::test]
    async fn a_download_that_does_not_match_its_pin_is_deleted_and_refused() {
        let dir = tempfile::tempdir().expect("temp dir");
        let setup = setup(dir.path(), true);
        let fetched = std::sync::Mutex::new(Vec::new());
        let error = setup
            .install(|download, dest| {
                fetched.lock().expect("log").push(dest.clone());
                async move {
                    std::fs::write(&dest, format!("not {}", download.file))
                        .map_err(|error| error.to_string())
                }
            })
            .await
            .expect_err("refused");
        assert!(
            error.contains("does not match its pinned SHA-256"),
            "{error}"
        );
        let fetched = fetched.into_inner().expect("log");
        assert_eq!(fetched.len(), 1);
        assert!(!fetched[0].exists(), "the bad file is deleted");
        assert!(matches!(setup.status(), Status::Missing { .. }));
    }

    /// Two requests at once, as after a page reload during the setup: one download and one unpack serve both.
    #[tokio::test]
    async fn an_install_asked_for_twice_at_once_unpacks_once() {
        use sha2::Digest;
        let dir = tempfile::tempdir().expect("temp dir");
        let unpacks = dir.path().join("unpacks");
        let zstd = dir.path().join("bin").join("zstd");
        let script = format!(
            "#!/bin/sh\necho x >> '{}'\nsleep 1\ncp \"$4\" \"$6\"\n",
            unpacks.display()
        );
        let setup = setup(dir.path(), true).with_download(Download {
            url: "https://example.invalid/root.ext4.zst".into(),
            snapshot: "20261130T000000Z".into(),
            file: "root.ext4.zst".into(),
            size: 4,
            sha256: hex::encode(sha2::Sha256::digest(b"disk")),
        });
        spawn::write_program(&zstd, &script);
        let fetches = std::sync::atomic::AtomicUsize::new(0);
        let fetch = |_: Download, dest: PathBuf| {
            fetches.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async move { std::fs::write(dest, "disk").map_err(|error| error.to_string()) }
        };
        let (first, second) = tokio::join!(setup.install(fetch), setup.install(fetch));
        assert_eq!((first, second), (Ok(()), Ok(())));
        assert_eq!(fetches.into_inner(), 1);
        let unpacked = std::fs::read_to_string(&unpacks).unwrap_or_default();
        assert_eq!(unpacked.lines().count(), 1);
        assert_eq!(setup.status(), Status::Ready);
    }

    fn vm(project: &Path) -> VmConfig {
        VmConfig {
            project: project.to_path_buf(),
            network: false,
            proxy_gate: None,
            vcpus: 1,
            ram_mib: 512,
        }
    }

    #[test]
    fn a_project_keeps_its_layer_and_a_chat_without_one_gets_a_throwaway_one() {
        let dir = tempfile::tempdir().expect("temp dir");
        let chats = dir.path().join("chats");
        let setup = setup(dir.path(), true).with_throwaway(chats.clone());
        let project = dir.path().join("project");
        let config = setup.config(vm(&project));
        assert!(
            config.krun.root_read_only,
            "every VM boots the image read-only"
        );
        match config.layer {
            Layer::Kept(kept) => assert_eq!(
                kept.layer(),
                dir.path()
                    .join("projects")
                    .join(layer::key(&project))
                    .join("layer.ext4")
            ),
            Layer::Throwaway(_) => panic!("a project gets its kept layer"),
        }
        match setup.config(vm(&chats.join("c1"))).layer {
            Layer::Throwaway(runs) => assert_eq!(runs, setup.runs()),
            Layer::Kept(_) => panic!("a chat without a project gets a throwaway layer"),
        }
    }

    #[tokio::test]
    async fn a_reset_deletes_the_layer_and_a_new_image_is_reported_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let setup = Arc::new(setup(dir.path(), true));
        let project = dir.path().join("project");
        std::fs::create_dir(&project).expect("mkdir");
        let config = setup.config(vm(&project));
        let image = config.image.clone().expect("pinned");
        let kept = ProjectLayer::new(&setup.projects(), &project);
        kept.prepare(&image, &project, &config.mke2fs)
            .await
            .expect("made");
        assert!(setup.disk_size(&project).is_some());

        let pool = Arc::clone(&setup).pool();
        setup.reset(&pool, &project).await.expect("reset");
        assert_eq!(setup.disk_size(&project), None);
        assert!(kept.meta().expect("ok").is_none(), "project.json goes too");
        setup
            .reset(&pool, &project)
            .await
            .expect("nothing to reset");

        let old = Image {
            file: "old.ext4".into(),
            snapshot: "20200101T000000Z".into(),
        };
        kept.prepare(&old, &project, &config.mke2fs)
            .await
            .expect("made");
        let held = std::fs::File::options()
            .read(true)
            .write(true)
            .open(kept.layer())
            .expect("opens");
        held.try_lock().expect("another process's VM");
        let error = setup.reset(&pool, &project).await.expect_err("in use");
        assert!(matches!(error, SandboxError::InUse), "{error}");
        // Unlocked, not only closed: a child forked by a test beside may still hold a copy of the descriptor.
        held.unlock().expect("unlocks");

        setup.sweep_projects();
        assert_eq!(setup.disk_size(&project), None, "made on an older image");
        assert!(setup.take_image_notice());
        assert!(!setup.take_image_notice(), "said once");
    }

    #[test]
    fn throwaway_layers_of_a_gone_process_are_swept() {
        let dir = tempfile::tempdir().expect("temp dir");
        let setup = setup(dir.path(), true);
        std::fs::create_dir_all(setup.runs()).expect("mkdir");
        let ours = setup
            .runs()
            .join(format!("{}-0.ext4", spawn::current_pid()));
        let gone = setup.runs().join(format!("{}-0.ext4", u32::MAX));
        std::fs::write(&ours, "").expect("writes");
        std::fs::write(&gone, "").expect("writes");
        setup.sweep_runs();
        assert!(ours.exists());
        assert!(!gone.exists());
    }
}
