import type { SandboxAppApproval, SandboxPackInfo, SandboxTier, SandboxTierInfo } from "../types";

/** Local metadata for sandbox app tiers and curated packs, kept in sync with
 * `app/scripts/sandbox-image-pin.json` and `core/crates/tools/src/vm/apps.rs`.
 * Only measured pinned sizes are reported; unpinned tiers report `downloadBytes: null`. */

export const SANDBOX_TIERS: SandboxTierInfo[] = [
  {
    id: "minimal",
    packages: ["ca-certificates", "git", "build-essential", "python3", "nodejs", "npm"],
    downloadBytes: 154_469_567,
    pinned: true,
  },
  {
    id: "standard",
    packages: [
      "ca-certificates",
      "git",
      "build-essential",
      "python3",
      "nodejs",
      "npm",
      "curl",
      "jq",
      "ripgrep",
      "pandoc",
      "poppler-utils",
      "ffmpeg",
      "imagemagick",
      "sqlite3",
      "tesseract-ocr",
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
    downloadBytes: null,
    pinned: false,
  },
  {
    id: "full",
    packages: [
      "ca-certificates",
      "git",
      "build-essential",
      "python3",
      "nodejs",
      "npm",
      "curl",
      "jq",
      "ripgrep",
      "pandoc",
      "poppler-utils",
      "ffmpeg",
      "imagemagick",
      "sqlite3",
      "tesseract-ocr",
      "python3-numpy",
      "python3-pandas",
      "python3-scipy",
      "python3-matplotlib",
      "python3-pil",
      "python3-openpyxl",
      "python3-docx",
      "python3-pypdf",
      "python3-reportlab",
      "libreoffice-writer-nogui",
      "libreoffice-calc-nogui",
      "libreoffice-impress-nogui",
      "fonts-liberation",
      "fonts-noto-core",
      "graphviz",
    ],
    downloadBytes: null,
    pinned: false,
  },
];

export const SANDBOX_PACKS: SandboxPackInfo[] = [
  {
    id: "office",
    packages: [
      "libreoffice-writer-nogui",
      "libreoffice-calc-nogui",
      "libreoffice-impress-nogui",
      "fonts-liberation",
      "fonts-noto-core",
    ],
    impliesTier: "full",
  },
  {
    id: "data",
    packages: [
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
    impliesTier: "standard",
  },
  {
    id: "documents",
    packages: ["pandoc", "poppler-utils", "tesseract-ocr"],
    impliesTier: "standard",
  },
  {
    id: "media",
    packages: ["ffmpeg", "imagemagick"],
    impliesTier: "standard",
  },
  {
    id: "latex",
    packages: ["texlive-latex-base", "texlive-latex-recommended", "texlive-fonts-recommended"],
    impliesTier: null,
  },
];

const PACKAGE_PATTERN = /^[a-z0-9][a-z0-9+.-]{1,127}$/;
export const MAX_APT_PACKAGES = 20;

export function tierInfoFor(tier: SandboxTier, fromHost?: SandboxTierInfo[]): SandboxTierInfo {
  const list = fromHost && fromHost.length > 0 ? fromHost : SANDBOX_TIERS;
  return list.find((entry) => entry.id === tier) ?? SANDBOX_TIERS[0];
}

export function normalizeAppTargets(raw: unknown): string[] {
  const parts = Array.isArray(raw)
    ? raw.map((item) => String(item))
    : typeof raw === "string"
      ? raw.split(/[\s,]+/)
      : [];
  const unique: string[] = [];
  for (const part of parts) {
    const trimmed = part.trim();
    if (trimmed && !unique.includes(trimmed)) unique.push(trimmed);
  }
  return unique;
}

export function isValidDebianPackage(name: string): boolean {
  const trimmed = name.trim();
  return PACKAGE_PATTERN.test(trimmed) && !trimmed.endsWith("-");
}

/** Builds structured approval-card metadata from a `request_sandbox_app` tool call, or `null` if invalid. */
export function buildSandboxAppApproval(
  args: Record<string, unknown>,
  options?: { packs?: SandboxPackInfo[]; tiers?: SandboxTierInfo[]; chatOnly?: boolean },
): SandboxAppApproval | null {
  const kind = args.kind === "pack" ? "pack" : args.kind === "apt" ? "apt" : null;
  if (!kind) return null;
  const targets = normalizeAppTargets(args.target ?? args.targets);
  if (targets.length === 0) return null;
  const reason = typeof args.reason === "string" ? args.reason.trim() : "";

  if (kind === "pack") {
    const id = targets[0].toLowerCase();
    const list = options?.packs && options.packs.length > 0 ? options.packs : SANDBOX_PACKS;
    const pack = list.find((entry) => entry.id === id);
    if (!pack) return null;
    const tierList = options?.tiers && options.tiers.length > 0 ? options.tiers : SANDBOX_TIERS;
    const impliedPinned =
      pack.impliesTier !== null && Boolean(tierList.find((entry) => entry.id === pack.impliesTier)?.pinned);
    return {
      kind: "pack",
      targets: [pack.id],
      packages: pack.packages,
      label: pack.id,
      reason,
      canSetDefault: impliedPinned && !options?.chatOnly,
    };
  }

  if (targets.length > MAX_APT_PACKAGES || targets.some((pkg) => !isValidDebianPackage(pkg))) {
    return null;
  }
  return {
    kind: "apt",
    targets,
    packages: targets,
    label: targets.join(", "),
    reason,
    canSetDefault: false,
  };
}
