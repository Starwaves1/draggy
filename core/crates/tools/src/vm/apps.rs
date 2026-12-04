//! On-demand sandbox app requests: curated packs, strict Debian package validation, and safe apt commands.

use serde::{Deserialize, Serialize};

use super::setup::SandboxTier;

/// Maximum number of individual apt packages allowed in a single request.
pub const MAX_APT_PACKAGES: usize = 20;

/// Debian snapshot host allowed during a one-shot scoped `apt-get install` (plain HTTP GET/HEAD only, CONNECT refused).
/// Matches the `snapshot.debian.org` sources baked into the sandbox root image by `scripts/sandbox-image/build.sh`.
pub const APT_MIRROR_HOSTS: [&str; 1] = ["snapshot.debian.org"];

/// Whether the model asked for a curated pack or explicit Debian packages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppInstallKind {
    Pack,
    Apt,
}

/// How broadly the approved install applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppInstallScope {
    /// Install inside the current sandbox session (or kept project disk once S2 lands).
    Project,
    /// Also select the implied default tier when its pinned image is published.
    Default,
}

/// One curated set of Debian packages the agent can ask for by short name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPack {
    pub id: &'static str,
    pub packages: &'static [&'static str],
    /// Which base tier includes this pack once published.
    pub implies_tier: Option<SandboxTier>,
}

pub const CURATED_PACKS: &[AppPack] = &[
    AppPack {
        id: "office",
        packages: &[
            "libreoffice-writer-nogui",
            "libreoffice-calc-nogui",
            "libreoffice-impress-nogui",
            "fonts-liberation",
            "fonts-noto-core",
        ],
        implies_tier: Some(SandboxTier::Full),
    },
    AppPack {
        id: "data",
        packages: &[
            "python3-numpy",
            "python3-pandas",
            "python3-scipy",
            "python3-matplotlib",
            "python3-pil",
            "python3-openpyxl",
            "python3-docx",
            "python3-pypdf",
            "python3-reportlab",
        ],
        implies_tier: Some(SandboxTier::Standard),
    },
    AppPack {
        id: "documents",
        packages: &["pandoc", "poppler-utils", "tesseract-ocr"],
        implies_tier: Some(SandboxTier::Standard),
    },
    AppPack {
        id: "media",
        packages: &["ffmpeg", "imagemagick"],
        implies_tier: Some(SandboxTier::Standard),
    },
    AppPack {
        id: "latex",
        packages: &[
            "texlive-latex-base",
            "texlive-latex-recommended",
            "texlive-fonts-recommended",
        ],
        implies_tier: None,
    },
];

/// Validated install plan derived from a model's `request_sandbox_app` call.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedInstall {
    pub kind: AppInstallKind,
    pub label: String,
    pub packages: Vec<String>,
    pub implies_tier: Option<SandboxTier>,
}

/// Looks up one curated pack by id (case-insensitive).
pub fn find_pack(id: &str) -> Option<&'static AppPack> {
    let needle = id.trim().to_ascii_lowercase();
    CURATED_PACKS.iter().find(|pack| pack.id == needle)
}

/// Validates a single Debian binary package name according to Debian Policy 5.6.1.
pub fn validate_package_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.len() < 2 || name.len() > 128 {
        return Err(format!("Invalid Debian package name: {raw:?}"));
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(format!("Invalid Debian package name: {raw:?}"));
    };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Err(format!("Invalid Debian package name: {raw:?}"));
    }
    if name.ends_with('-') {
        return Err(format!("Invalid Debian package name: {raw:?}"));
    }
    if !chars
        .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '+' | '-' | '.'))
    {
        return Err(format!("Invalid Debian package name: {raw:?}"));
    }
    Ok(name.to_owned())
}

/// Validates and deduplicates a list of Debian package names.
pub fn validate_apt_packages(raw: &[String]) -> Result<Vec<String>, String> {
    if raw.is_empty() {
        return Err("At least one package name is required.".to_owned());
    }
    if raw.len() > MAX_APT_PACKAGES {
        return Err(format!(
            "At most {MAX_APT_PACKAGES} packages may be installed in one request."
        ));
    }
    let mut out = Vec::with_capacity(raw.len());
    for entry in raw {
        let valid = validate_package_name(entry)?;
        if !out.contains(&valid) {
            out.push(valid);
        }
    }
    Ok(out)
}

/// Resolves a `pack` or `apt` request into validated Debian packages.
pub fn resolve_request(
    kind: AppInstallKind,
    targets: &[String],
) -> Result<ResolvedInstall, String> {
    match kind {
        AppInstallKind::Pack => {
            if targets.len() != 1 {
                return Err("A pack request must name exactly one pack id.".to_owned());
            }
            let pack = find_pack(&targets[0]).ok_or_else(|| {
                let known: Vec<&str> = CURATED_PACKS.iter().map(|p| p.id).collect();
                format!(
                    "Unknown sandbox pack {:?}. Available packs: {}.",
                    targets[0],
                    known.join(", ")
                )
            })?;
            let packages = pack.packages.iter().map(|pkg| (*pkg).to_owned()).collect();
            Ok(ResolvedInstall {
                kind,
                label: pack.id.to_owned(),
                packages,
                implies_tier: pack.implies_tier,
            })
        }
        AppInstallKind::Apt => {
            let packages = validate_apt_packages(targets)?;
            Ok(ResolvedInstall {
                kind,
                label: packages.join(", "),
                packages,
                implies_tier: None,
            })
        }
    }
}

/// Builds a non-interactive, cache-cleaning `apt-get install` shell command for validated Debian packages,
/// recovering any interrupted dpkg state first and updating `/etc/draggy-tools.json` on success.
///
/// Always run through `run_host_root_in_vm_scoped_hosts` (host-controlled `root: true`, `cwd: "/"` outside
/// `/mnt/project`) so unprivileged project commands cannot plant scripts or links in the working directory.
pub fn build_apt_install_command(packages: &[String]) -> Result<String, String> {
    let valid = validate_apt_packages(packages)?;
    let joined = valid.join(" ");
    let json_list = serde_json::to_string(&valid).map_err(|error| error.to_string())?;
    // Every package name is strictly `[a-z0-9][a-z0-9+.-]+` without trailing `-`, so neither shell expansion,
    // option injection, nor apt removal modifiers are possible.
    // The image already sets `Acquire::Check-Valid-Until "false"` for its pinned snapshot sources; disable HTTP pipelining
    // so every request runs as a single checked GET/HEAD through the scoped host proxy.
    Ok(format!(
        "DEBIAN_FRONTEND=noninteractive dpkg --configure -a >/dev/null 2>&1 || true; \
DEBIAN_FRONTEND=noninteractive apt-get -qq -o Acquire::http::Pipeline-Depth=0 update && \
DEBIAN_FRONTEND=noninteractive apt-get -qq -o Acquire::http::Pipeline-Depth=0 install -y --no-install-recommends -- {joined} && \
apt-get -qq clean && rm -rf /var/lib/apt/lists/* && \
python3 -c 'import json,os; p=\"/etc/draggy-tools.json\"\ntry:\n d=json.load(open(p)) if os.path.exists(p) else {{}}\nexcept Exception:\n d={{}}\nif not isinstance(d,dict): d={{}}\npkgs=d.get(\"packages\")\nif not isinstance(pkgs,list): pkgs=[]\nd[\"packages\"]=sorted(set(pkgs+{json_list}))\nopen(p,\"w\").write(json.dumps(d,indent=2)+\"\\n\")'"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_debian_package_names_strictly() {
        assert_eq!(
            validate_package_name("libreoffice-writer-nogui").unwrap(),
            "libreoffice-writer-nogui"
        );
        assert_eq!(validate_package_name("g++").unwrap(), "g++");
        assert_eq!(validate_package_name("libssl3t64").unwrap(), "libssl3t64");

        for bad in [
            "",
            "a",
            "-y",
            "--force-yes",
            "python3-",
            "foo;rm -rf /",
            "foo$(id)",
            "foo`id`",
            "foo bar",
            "UpperCase",
            "foo/bar",
            "../etc/passwd",
        ] {
            assert!(validate_package_name(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn resolves_curated_packs_and_apt_requests() {
        let office = resolve_request(AppInstallKind::Pack, &["office".into()]).expect("office");
        assert!(
            office
                .packages
                .contains(&"libreoffice-writer-nogui".to_owned())
        );
        assert_eq!(office.implies_tier, Some(SandboxTier::Full));

        let apt = resolve_request(
            AppInstallKind::Apt,
            &["jq".into(), "ripgrep".into(), "jq".into()],
        )
        .expect("apt");
        assert_eq!(apt.packages, vec!["jq", "ripgrep"]);
        assert_eq!(apt.implies_tier, None);

        assert!(resolve_request(AppInstallKind::Pack, &["not-a-pack".into()]).is_err());
    }

    #[test]
    fn apt_command_recovers_dpkg_cleans_cache_and_updates_manifest() {
        assert_eq!(APT_MIRROR_HOSTS, ["snapshot.debian.org"]);
        let cmd = build_apt_install_command(&["pandoc".into(), "poppler-utils".into()]).unwrap();
        assert!(cmd.contains("dpkg --configure -a"));
        assert!(cmd.contains("Acquire::http::Pipeline-Depth=0"));
        assert!(cmd.contains("-- pandoc poppler-utils"));
        assert!(cmd.contains("apt-get -qq clean"));
        assert!(cmd.contains("/etc/draggy-tools.json"));
    }
}
