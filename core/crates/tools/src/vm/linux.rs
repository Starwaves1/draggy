//! What a Linux VM needs on disk, how it gets there, and why one cannot start. libkrun ships with the program; the
//! guest's root disk is downloaded only when the user agrees, checked against the SHA-256 pinned in app/scripts.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use super::git_guard::Guarded;
use super::krun::{KrunConfig, KrunSandbox};
use super::pool::{IDLE_STOP, Pool};
use super::project_disk::{self, ProjectDisk};
pub use super::setup::{Download, Status, Unavailable};
use super::setup::{ImageKind, fetch_checked, pinned};
use super::{ExecOutput, ExecRequest, Sandbox, SandboxError, VmConfig};
use crate::spawn::{self, CancelToken, CaptureLimits};

static NEXT_ROOT: AtomicU32 = AtomicU32::new(0);

/// How long a stop waits for the guest to write its files to the disk.
const SYNC_WAIT: Duration = Duration::from_secs(10);

/// The sandbox's folder under the app data: the root disk and each throwaway VM's copy of it, with the projects' kept
/// disks beside it. `lib_dir` is the folder of the libkrun that ships with the program.
#[derive(Clone, Debug)]
pub struct Setup {
    dir: PathBuf,
    launcher: Option<PathBuf>,
    lib_dir: Option<PathBuf>,
    kvm: PathBuf,
    /// Where `zstd` is looked for, PATH unless a test sets it.
    path: Option<std::ffi::OsString>,
    /// Folders under it, such as chats without a project, boot a throwaway copy instead of a kept disk.
    throwaway: Option<PathBuf>,
    fresh_image: Arc<AtomicBool>,
}

impl Setup {
    pub fn new(dir: PathBuf, launcher: Option<PathBuf>, lib_dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            launcher,
            lib_dir,
            kvm: PathBuf::from("/dev/kvm"),
            path: std::env::var_os("PATH"),
            throwaway: None,
            fresh_image: Arc::default(),
        }
    }

    /// VMs for folders under `dir` get a copy of the root disk that is deleted at stop.
    pub fn with_throwaway(mut self, dir: PathBuf) -> Self {
        self.throwaway = Some(dir);
        self
    }

    /// For tests: another device stands in for /dev/kvm.
    pub fn with_kvm(mut self, kvm: PathBuf) -> Self {
        self.kvm = kvm;
        self
    }

    /// For tests: `zstd` is looked for in `path` instead of PATH.
    pub fn with_path(mut self, path: std::ffi::OsString) -> Self {
        self.path = Some(path);
        self
    }

    fn zstd(&self) -> Option<PathBuf> {
        std::env::split_paths(self.path.as_ref()?)
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(|dir| dir.join("zstd"))
            .find(|candidate| candidate.is_file())
    }

    /// The root disk for this machine's architecture, unless none is pinned for it.
    pub fn download(&self) -> Option<Download> {
        pinned(ImageKind::Disk)
    }

    /// Named after the pinned file, so a new pin is a new download.
    fn root_image(&self, image: &Download) -> PathBuf {
        self.dir.join(image.file.trim_end_matches(".zst"))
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
        if self.root_image(&image).is_file() {
            return Status::Ready;
        }
        if self.zstd().is_none() {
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
        let image = self
            .download()
            .ok_or("The sandbox does not run on this processor.")?;
        let root = self.root_image(&image);
        if root.is_file() {
            return Ok(());
        }
        let zstd = self.zstd().ok_or("zstd is not installed.")?;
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

    /// Deletes root copies left by VMs of a process that is gone, such as one that crashed.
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

    /// Deletes project disks made from another image and those of folders gone for `ORPHAN_AFTER`.
    pub fn sweep_projects(&self) {
        let Some(image) = self.download() else { return };
        if project_disk::sweep(
            &self.projects(),
            &self.root_image(&image),
            SystemTime::now(),
        ) {
            self.fresh_image.store(true, Ordering::SeqCst);
        }
    }

    /// True once after a sweep deleted disks because the pinned image changed, so the app says so a single time.
    pub fn take_fresh_image(&self) -> bool {
        self.fresh_image.swap(false, Ordering::SeqCst)
    }

    /// The bytes `project`'s kept disk takes on the host, or None when it has none.
    pub fn disk_size(&self, project: &Path) -> Option<u64> {
        ProjectDisk::new(&self.projects(), project).size()
    }

    /// Cancels `project`'s runs, stops its VM and deletes its disk, so the next command starts from the image.
    pub async fn reset(&self, pool: &LinuxPool, project: &Path) -> Result<(), SandboxError> {
        let _turn = pool.stopped(project).await;
        ProjectDisk::new(&self.projects(), project)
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
        let root = if throwaway {
            Root::Copy(self.runs())
        } else {
            Root::Kept(ProjectDisk::new(&self.projects(), &vm.project))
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
                root_read_only: false,
            },
            root,
        }
    }

    /// A pool whose VMs boot from this setup and stop after five idle minutes, each with the `.git` checks around it.
    pub fn pool(self: Arc<Self>) -> Arc<LinuxPool> {
        Pool::new(IDLE_STOP, move |vm| self.config(vm))
    }
}

async fn run_tool(program: &Path, args: &[&std::ffi::OsStr]) -> Result<(), String> {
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

/// Copies the image the way every VM's disk starts, sharing blocks where the file system can.
pub(super) async fn copy_disk(image: &Path, dest: &Path) -> Result<(), String> {
    run_tool(
        Path::new("cp"),
        &[
            "--reflink=auto".as_ref(),
            "--sparse=always".as_ref(),
            image.as_os_str(),
            dest.as_os_str(),
        ],
    )
    .await
}

pub type LinuxPool = Pool<Guarded<LinuxVm>>;

#[derive(Clone, Debug)]
pub struct LinuxConfig {
    pub krun: KrunConfig,
    pub root: Root,
}

/// Which root disk a VM boots.
#[derive(Clone, Debug)]
pub enum Root {
    /// Its own copy in this folder, next to the image so a reflink copy is possible, deleted at stop.
    Copy(PathBuf),
    /// The project's kept disk, made from the image at the first boot.
    Kept(ProjectDisk),
}

impl AsRef<VmConfig> for LinuxConfig {
    fn as_ref(&self) -> &VmConfig {
        &self.krun.vm
    }
}

/// A VM's copy of the root disk, deleted with the VM, so nothing the guest wrote outside the project survives.
struct RootCopy(PathBuf);

impl Drop for RootCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A libkrun VM booted from the project's kept disk, or from its own throwaway copy of the root disk.
pub struct LinuxVm {
    vm: KrunSandbox,
    /// None for a kept disk.
    copy: Option<RootCopy>,
}

impl Sandbox for LinuxVm {
    type Config = LinuxConfig;

    async fn start(mut config: LinuxConfig) -> Result<Self, SandboxError> {
        let boot = |error: String| SandboxError::Boot(error);
        let copy = match &config.root {
            Root::Copy(runs) => {
                std::fs::create_dir_all(runs).map_err(|error| boot(error.to_string()))?;
                let copy = RootCopy(runs.join(format!(
                    "{}-{}.ext4",
                    spawn::current_pid(),
                    NEXT_ROOT.fetch_add(1, Ordering::Relaxed)
                )));
                copy_disk(&config.krun.root_disk, &copy.0)
                    .await
                    .map_err(boot)?;
                config.krun.root_disk = copy.0.clone();
                Some(copy)
            }
            Root::Kept(disk) => {
                config.krun.root_disk = disk
                    .prepare(&config.krun.root_disk, &config.krun.vm.project)
                    .await?;
                None
            }
        };
        config.krun.root_read_only = false;
        let vm = KrunSandbox::start(config.krun).await?;
        Ok(Self { vm, copy })
    }

    async fn exec(
        &self,
        request: &ExecRequest,
        cancel: &CancelToken,
        limits: CaptureLimits,
    ) -> Result<ExecOutput, SandboxError> {
        self.vm.exec(request, cancel, limits).await
    }

    /// A kept disk is synced first, since the stop kills the VM; a guest that does not answer is killed anyway.
    async fn stop(self) {
        if self.copy.is_none() {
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
        let no_zstd = dir.path().join("empty");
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

    fn vm(project: &Path) -> VmConfig {
        VmConfig {
            project: project.to_path_buf(),
            network: false,
            vcpus: 1,
            ram_mib: 512,
        }
    }

    #[test]
    fn a_project_keeps_its_disk_and_a_chat_without_one_gets_a_copy() {
        let dir = tempfile::tempdir().expect("temp dir");
        let chats = dir.path().join("chats");
        let setup = setup(dir.path(), true).with_throwaway(chats.clone());
        let project = dir.path().join("project");
        match setup.config(vm(&project)).root {
            Root::Kept(disk) => assert_eq!(
                disk.disk(),
                dir.path()
                    .join("projects")
                    .join(project_disk::key(&project))
                    .join("disk.ext4")
            ),
            Root::Copy(_) => panic!("a project gets its kept disk"),
        }
        match setup.config(vm(&chats.join("c1"))).root {
            Root::Copy(runs) => assert_eq!(runs, setup.runs()),
            Root::Kept(_) => panic!("a chat without a project gets a throwaway copy"),
        }
    }

    #[tokio::test]
    async fn a_reset_deletes_the_disk_and_a_new_image_is_reported_once() {
        let dir = tempfile::tempdir().expect("temp dir");
        let setup = Arc::new(setup(dir.path(), true));
        let project = dir.path().join("project");
        std::fs::create_dir(&project).expect("mkdir");
        let image = dir.path().join("old.ext4");
        std::fs::write(&image, "old").expect("writes");
        let disk = ProjectDisk::new(&setup.projects(), &project);
        disk.prepare(&image, &project).await.expect("made");
        assert!(setup.disk_size(&project).is_some());

        let pool = Arc::clone(&setup).pool();
        setup.reset(&pool, &project).await.expect("reset");
        assert_eq!(setup.disk_size(&project), None);
        assert!(disk.meta().is_none(), "project.json goes too");
        setup
            .reset(&pool, &project)
            .await
            .expect("nothing to reset");

        disk.prepare(&image, &project).await.expect("made");
        let held = std::fs::File::open(disk.disk()).expect("opens");
        held.try_lock().expect("another process's VM");
        let error = setup.reset(&pool, &project).await.expect_err("in use");
        assert!(matches!(error, SandboxError::InUse), "{error}");
        drop(held);

        assert!(!setup.take_fresh_image());
        setup.sweep_projects();
        assert!(setup.take_fresh_image(), "the pinned image is not old.ext4");
        assert!(!setup.take_fresh_image(), "said once");
        assert_eq!(setup.disk_size(&project), None);
    }

    #[test]
    fn root_copies_of_a_gone_process_are_swept() {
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
