//! What every OS's setup shares: the pinned image, app tiers, free-space guard, checked download, and why no VM can start.

use std::collections::BTreeMap;
use std::future::Future;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const IMAGE_PIN: &str = include_str!("../../../../../app/scripts/sandbox-image-pin.json");
#[cfg(any(target_os = "macos", test))]
const VZ_PIN: &str = include_str!("../../../../../app/scripts/sandbox-vz-pin.json");
const RELEASES: &str = "https://github.com/Lucki74/draggy/releases/download";
const TIER_FILE: &str = "tier.json";

/// Host free space below this warns in Settings and Setup.
pub const LOW_DISK_WARN_BYTES: u64 = 15 * 1024 * 1024 * 1024;
/// Host free space that must remain after any sandbox download or install.
pub const LOW_DISK_BLOCK_BYTES: u64 = 5 * 1024 * 1024 * 1024;

/// Which set of preinstalled apps the sandbox image carries.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum SandboxTier {
    #[default]
    Minimal,
    Standard,
    Full,
}

impl SandboxTier {
    pub const ALL: [Self; 3] = [Self::Minimal, Self::Standard, Self::Full];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Minimal => "minimal",
            Self::Standard => "standard",
            Self::Full => "full",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "minimal" => Some(Self::Minimal),
            "standard" => Some(Self::Standard),
            "full" | "office" => Some(Self::Full),
            _ => None,
        }
    }
}

/// Pinned metadata for one sandbox tier, safe to show in Setup and Settings with no network call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TierInfo {
    pub id: SandboxTier,
    pub packages: Vec<String>,
    /// Exact measured download size in bytes when `pinned` is true; `None` until the tier image is published.
    pub download_bytes: Option<u64>,
    /// True when a SHA-256-pinned image archive exists for this machine's architecture.
    pub pinned: bool,
}

#[derive(Deserialize)]
struct Pinned {
    file: String,
    size: u64,
    sha256: String,
}

/// One architecture's build: the rootfs tarball WSL imports and the ext4 disk libkrun boots.
#[derive(Deserialize)]
struct ImageBuild {
    #[serde(flatten)]
    tarball: Pinned,
    disk: Pinned,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TierPin {
    packages: Vec<String>,
    #[serde(default)]
    amd64: Option<ImageBuild>,
    #[serde(default)]
    arm64: Option<ImageBuild>,
}

#[derive(Deserialize)]
struct ImagePin {
    snapshot: String,
    suite: String,
    #[serde(default)]
    packages: Vec<String>,
    #[serde(default)]
    tiers: BTreeMap<String, TierPin>,
    amd64: ImageBuild,
    arm64: ImageBuild,
}

/// A file the vz pin names by its key.
#[cfg(any(target_os = "macos", test))]
#[derive(Deserialize)]
struct Hashed {
    size: u64,
    sha256: String,
}

#[cfg(any(target_os = "macos", test))]
#[derive(Deserialize)]
struct VzBuild {
    #[serde(rename = "Image")]
    kernel: Hashed,
    #[serde(rename = "initramfs.cpio.gz")]
    initramfs: Hashed,
}

#[cfg(any(target_os = "macos", test))]
#[derive(Deserialize)]
struct VzPin {
    release: String,
    arm64: VzBuild,
}

/// What Virtualization.framework boots the root disk with, from the release the vz pin names.
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootFiles {
    pub release: String,
    pub kernel: Download,
    pub initramfs: Download,
}

#[derive(Serialize, Deserialize)]
struct SavedTier {
    tier: SandboxTier,
}

/// Which of an architecture's pinned files to fetch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageKind {
    Tarball,
    Disk,
}

/// One release file to fetch and the hash it must have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Download {
    pub url: String,
    /// The Debian snapshot the image was built from. Later snapshots sort later.
    pub snapshot: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
}

/// Why no VM can start here. Callers turn each into their own text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Unavailable {
    /// Neither x86_64 nor arm64, or on macOS not arm64, the only kind a guest kernel is pinned for.
    Arch,
    /// No /dev/kvm: virtualization is off or the machine is itself a VM without nesting.
    NoKvm,
    /// /dev/kvm exists but this user may not open it.
    KvmDenied,
    /// macOS: the hypervisor is not available, as on a Mac that is itself a VM without nested virtualization.
    NoHypervisor,
    /// The draggy-sandbox launcher is not installed next to the program.
    NoLauncher,
    /// macOS: the launcher is installed but did not run, as when Gatekeeper blocks it.
    LauncherBlocked,
    /// libkrun is not installed with the program.
    NoLibkrun,
    /// The root disk still has to be downloaded, and `zstd`, which unpacks it, is not on PATH.
    NoZstd,
    /// Linux: `mke2fs`, which makes each project's layer, is not installed.
    NoMke2fs,
    /// Windows: WSL is not installed.
    NoWsl,
    /// Windows: WSL is installed but has no `wslc`, which came in WSL 3.
    WslOld,
    /// Windows: WSL cannot start its VM, because virtualization is off or Virtual Machine Platform is not enabled.
    NoVirtualization,
    /// Windows: WSL was installed and works only after Windows restarts.
    RestartPending,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    Ready,
    /// The image needs a download the user has to agree to first.
    Missing {
        bytes: u64,
    },
    /// Windows: WSL has to be installed or updated first, as administrator, then Windows restarts. `reason` is
    /// `NoWsl` or `WslOld`; `bytes` is the image download that follows.
    NeedsWsl {
        reason: Unavailable,
        bytes: u64,
    },
    Unavailable {
        reason: Unavailable,
    },
    /// Windows: WSL answered with an error none of the reasons explain.
    Failed {
        error: String,
    },
}

fn arch() -> Option<&'static str> {
    match std::env::consts::ARCH {
        "x86_64" => Some("amd64"),
        "aarch64" => Some("arm64"),
        _ => None,
    }
}

/// The pinned image file of `kind` for this machine's architecture, unless none is pinned for it.
pub fn pinned(kind: ImageKind) -> Option<Download> {
    pinned_for_tier(SandboxTier::Minimal, kind)
}

/// The pinned image file for `tier` and `kind` on this machine's architecture, when that tier has a pinned release.
/// `Minimal` falls back to the top-level pin for compatibility with earlier manifests.
pub fn pinned_for_tier(tier: SandboxTier, kind: ImageKind) -> Option<Download> {
    let arch = arch()?;
    let pin: ImagePin = serde_json::from_str(IMAGE_PIN).ok()?;
    pinned_for_tier_in(&pin, arch, tier, kind)
}

fn pinned_for_tier_in(
    pin: &ImagePin,
    arch: &str,
    tier: SandboxTier,
    kind: ImageKind,
) -> Option<Download> {
    let tier_build = pin.tiers.get(tier.as_str()).and_then(|entry| {
        if arch == "amd64" {
            entry.amd64.as_ref()
        } else {
            entry.arm64.as_ref()
        }
    });
    let build = match (tier, tier_build) {
        (_, Some(build)) => build,
        (SandboxTier::Minimal, None) => {
            if arch == "amd64" {
                &pin.amd64
            } else {
                &pin.arm64
            }
        }
        (_, None) => return None,
    };
    let file = match kind {
        ImageKind::Tarball => &build.tarball,
        ImageKind::Disk => &build.disk,
    };
    if file.file.is_empty() || file.sha256.is_empty() {
        return None;
    }
    Some(Download {
        url: format!("{RELEASES}/sandbox-image-{}/{}", pin.snapshot, file.file),
        snapshot: pin.snapshot.clone(),
        file: file.file.clone(),
        size: file.size,
        sha256: file.sha256.clone(),
    })
}

/// The pinned image's name, like `trixie-20261130`, and its Debian suite.
pub fn image_name() -> Option<(String, String)> {
    let pin: ImagePin = serde_json::from_str(IMAGE_PIN).ok()?;
    let day = pin.snapshot.get(..8)?;
    Some((format!("{}-{day}", pin.suite), pin.suite))
}

/// The pinned kernel and initramfs, which exist only for arm64.
#[cfg(any(target_os = "macos", test))]
pub fn boot_files() -> Option<BootFiles> {
    (arch()? == "arm64").then(vz_pin).flatten()
}

#[cfg(any(target_os = "macos", test))]
fn vz_pin() -> Option<BootFiles> {
    let pin: VzPin = serde_json::from_str(VZ_PIN).ok()?;
    let download = |file: &str, hashed: Hashed| Download {
        url: format!("{RELEASES}/{}/{file}", pin.release),
        snapshot: pin.release.clone(),
        file: file.to_owned(),
        size: hashed.size,
        sha256: hashed.sha256,
    };
    Some(BootFiles {
        kernel: download("Image", pin.arm64.kernel),
        initramfs: download("initramfs.cpio.gz", pin.arm64.initramfs),
        release: pin.release,
    })
}

/// Default tier when the user has not saved a choice yet: `Standard` once its image is pinned, else `Minimal`.
pub fn default_tier(kind: ImageKind) -> SandboxTier {
    let Some(arch) = arch() else {
        return SandboxTier::Minimal;
    };
    let Ok(pin) = serde_json::from_str::<ImagePin>(IMAGE_PIN) else {
        return SandboxTier::Minimal;
    };
    default_tier_in(&pin, arch, kind)
}

fn default_tier_in(pin: &ImagePin, arch: &str, kind: ImageKind) -> SandboxTier {
    if pinned_for_tier_in(pin, arch, SandboxTier::Standard, kind).is_some() {
        SandboxTier::Standard
    } else {
        SandboxTier::Minimal
    }
}

fn platform_image_kind() -> ImageKind {
    if cfg!(target_os = "windows") {
        ImageKind::Tarball
    } else {
        ImageKind::Disk
    }
}

/// Metadata for every sandbox tier, read strictly from the local pin with no network access.
pub fn all_tiers(kind: ImageKind) -> Vec<TierInfo> {
    let Ok(pin) = serde_json::from_str::<ImagePin>(IMAGE_PIN) else {
        return Vec::new();
    };
    SandboxTier::ALL
        .into_iter()
        .map(|tier| {
            let dl = pinned_for_tier(tier, kind);
            let entry = pin.tiers.get(tier.as_str());
            let packages = entry
                .map(|item| item.packages.clone())
                .unwrap_or_else(|| pin.packages.clone());
            TierInfo {
                id: tier,
                packages,
                download_bytes: dl.as_ref().map(|item| item.size),
                pinned: dl.is_some(),
            }
        })
        .collect()
}

/// Infers the tier encoded in a built image file name (for example `draggy-sandbox-full-trixie-...`).
pub fn tier_from_filename(name: &str) -> SandboxTier {
    if name.contains("-full-") {
        SandboxTier::Full
    } else if name.contains("-standard-") {
        SandboxTier::Standard
    } else {
        SandboxTier::Minimal
    }
}

/// Reads the tier explicitly saved under `dir`, or `None` when no `tier.json` exists yet.
pub fn saved_tier(dir: &Path) -> Option<SandboxTier> {
    let text = std::fs::read_to_string(dir.join(TIER_FILE)).ok()?;
    serde_json::from_str::<SavedTier>(&text)
        .ok()
        .map(|saved| saved.tier)
}

/// The tier saved under `dir`, or `default_tier` (`Standard` once pinned, else `Minimal`) when none was chosen yet.
pub fn selected_tier(dir: &Path) -> SandboxTier {
    saved_tier(dir).unwrap_or_else(|| default_tier(platform_image_kind()))
}

/// Saves the chosen tier atomically under `dir`.
pub fn save_selected_tier(dir: &Path, tier: SandboxTier) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let body =
        serde_json::to_string_pretty(&SavedTier { tier }).map_err(|error| error.to_string())?;
    let tmp = dir.join(format!("{TIER_FILE}.tmp"));
    let target = dir.join(TIER_FILE);
    std::fs::write(&tmp, body).map_err(|error| error.to_string())?;
    std::fs::rename(&tmp, &target).map_err(|error| {
        let _ = std::fs::remove_file(&tmp);
        error.to_string()
    })
}

/// Free bytes available to this user on the filesystem holding `path` (or its nearest existing ancestor).
pub fn free_bytes(path: &Path) -> Option<u64> {
    let mut probe = path;
    while !probe.exists() {
        probe = probe.parent()?;
    }
    free_bytes_existing(probe)
}

#[cfg(unix)]
#[allow(clippy::useless_conversion)]
fn free_bytes_existing(dir: &Path) -> Option<u64> {
    let stats = nix::sys::statvfs::statvfs(dir).ok()?;
    // u64 on Linux, u32 and u64 on macOS.
    let blocks = u64::from(stats.blocks_available());
    let fragment = u64::from(stats.fragment_size());
    Some(blocks.saturating_mul(fragment))
}

#[cfg(windows)]
fn free_bytes_existing(dir: &Path) -> Option<u64> {
    fs4::available_space(dir).ok()
}

/// Checks that the volume holding `dir` has at least `required_bytes + LOW_DISK_BLOCK_BYTES` free.
pub fn check_free_space(dir: &Path, required_bytes: u64) -> Result<u64, String> {
    let Some(avail) = free_bytes(dir) else {
        return Ok(0);
    };
    let floor = required_bytes.saturating_add(LOW_DISK_BLOCK_BYTES);
    if avail < floor {
        let need_mb = floor.div_ceil(1_000_000);
        let have_mb = avail / 1_000_000;
        return Err(format!(
            "Not enough free disk space: {have_mb} MB free, need at least {need_mb} MB (keeping 5 GB free)."
        ));
    }
    Ok(avail)
}

/// Fetches `download` into `dir` with `fetch` and checks its SHA-256 against the pin. A file that does not match is
/// deleted. Returns the checked file.
pub async fn fetch_checked<F, Fut>(
    dir: &Path,
    fetch: &F,
    download: &Download,
) -> Result<PathBuf, String>
where
    F: Fn(Download, PathBuf) -> Fut,
    Fut: Future<Output = Result<(), String>>,
{
    let part = dir.join(format!("{}.part", download.file));
    let _ = std::fs::remove_file(&part);
    fetch(download.clone(), part.clone()).await?;
    let path = part.clone();
    let hash = tokio::task::spawn_blocking(move || sha256_file(&path))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    if hash != download.sha256 {
        let _ = std::fs::remove_file(&part);
        tracing::warn!(target: "tools.vm", file = %download.file, "download does not match its pin");
        return Err(format!(
            "{} does not match its pinned SHA-256, so it was deleted.",
            download.file
        ));
    }
    Ok(part)
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            return Ok(hex::encode(hasher.finalize()));
        }
        hasher.update(&buffer[..count]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_files_come_from_the_pinned_releases() {
        for (kind, end) in [
            (ImageKind::Disk, ".ext4.zst"),
            (ImageKind::Tarball, ".tar.zst"),
        ] {
            let image = pinned(kind).expect("pinned");
            assert!(
                image.url.starts_with(
                    "https://github.com/Lucki74/draggy/releases/download/sandbox-image-"
                ),
                "{}",
                image.url
            );
            assert!(image.url.ends_with(end), "{}", image.url);
            assert!(!image.file.ends_with(".ext4.zst") || kind == ImageKind::Disk);
            assert_eq!(image.sha256.len(), 64);
        }
    }

    #[test]
    fn the_image_is_named_after_its_suite_and_snapshot_day() {
        let (name, suite) = image_name().expect("pinned");
        assert!(name.starts_with(&format!("{suite}-")), "{name}");
        assert!(
            pinned(ImageKind::Disk)
                .expect("pinned")
                .file
                .contains(&name),
            "{name}"
        );
    }

    #[test]
    fn the_boot_files_come_from_the_release_the_vz_pin_names() {
        assert_eq!(boot_files().is_some(), std::env::consts::ARCH == "aarch64");
        let boot = vz_pin().expect("pinned");
        assert!(boot.release.starts_with("sandbox-vz-"), "{}", boot.release);
        for (download, file) in [
            (&boot.kernel, "Image"),
            (&boot.initramfs, "initramfs.cpio.gz"),
        ] {
            assert_eq!(
                download.url,
                format!(
                    "https://github.com/Lucki74/draggy/releases/download/{}/{file}",
                    boot.release
                )
            );
            assert_eq!(download.file, file);
            assert_eq!(download.sha256.len(), 64);
            assert!(download.size > 0);
        }
    }

    #[test]
    fn tiers_list_packages_and_only_report_measured_sizes_for_pinned_images() {
        let tiers = all_tiers(ImageKind::Disk);
        assert_eq!(tiers.len(), 3);
        assert_eq!(tiers[0].id, SandboxTier::Minimal);
        assert_eq!(tiers[1].id, SandboxTier::Standard);
        assert_eq!(tiers[2].id, SandboxTier::Full);
        assert!(tiers[0].pinned);
        assert!(tiers[0].download_bytes.is_some());
        assert!(tiers[1].packages.iter().any(|pkg| pkg == "ffmpeg"));
        assert!(tiers[1].packages.iter().any(|pkg| pkg == "pandoc"));
        assert!(
            tiers[2]
                .packages
                .iter()
                .any(|pkg| pkg == "libreoffice-writer-nogui")
        );
        assert!(
            !tiers[0]
                .packages
                .iter()
                .any(|pkg| pkg == "libreoffice-writer-nogui")
        );
        for tier in &tiers {
            assert_eq!(tier.download_bytes.is_some(), tier.pinned);
        }
    }

    #[test]
    fn selected_tier_defaults_to_pinned_standard_else_minimal_and_round_trips() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert_eq!(
            selected_tier(dir.path()),
            default_tier(platform_image_kind())
        );
        save_selected_tier(dir.path(), SandboxTier::Full).expect("saves");
        assert_eq!(selected_tier(dir.path()), SandboxTier::Full);
        assert_eq!(SandboxTier::parse("office"), Some(SandboxTier::Full));
        assert_eq!(SandboxTier::parse("standard"), Some(SandboxTier::Standard));
        assert_eq!(SandboxTier::parse("unknown"), None);

        // Verify default_tier switches from Minimal to Standard once Standard is pinned (R16).
        let mut pin: ImagePin = serde_json::from_str(IMAGE_PIN).expect("parses pin");
        if let Some(standard) = pin.tiers.get_mut("standard") {
            standard.amd64 = None;
            standard.arm64 = None;
        }
        assert_eq!(
            default_tier_in(&pin, "amd64", ImageKind::Disk),
            SandboxTier::Minimal
        );
        if let Some(standard) = pin.tiers.get_mut("standard") {
            let built = ImageBuild {
                tarball: Pinned {
                    file: "draggy-sandbox-standard-trixie-20261130-amd64.tar.zst".into(),
                    size: 123_456,
                    sha256: "a".repeat(64),
                },
                disk: Pinned {
                    file: "draggy-sandbox-standard-trixie-20261130-amd64.ext4.zst".into(),
                    size: 234_567,
                    sha256: "b".repeat(64),
                },
            };
            standard.amd64 = Some(built);
        }
        assert_eq!(
            default_tier_in(&pin, "amd64", ImageKind::Disk),
            SandboxTier::Standard
        );
        assert_eq!(
            default_tier_in(&pin, "amd64", ImageKind::Tarball),
            SandboxTier::Standard
        );
    }

    #[test]
    fn free_space_check_rejects_impossible_requirement() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(free_bytes(dir.path()).is_some());
        assert!(check_free_space(dir.path(), u64::MAX / 2).is_err());
    }
}
