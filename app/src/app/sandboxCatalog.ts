import type { SandboxTier, SandboxTierInfo } from "../types";

/** Local metadata for sandbox app tiers, kept in sync with `app/scripts/sandbox-image-pin.json`.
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

export function tierInfoFor(tier: SandboxTier, tiers?: SandboxTierInfo[]): SandboxTierInfo {
  const list = tiers && tiers.length > 0 ? tiers : SANDBOX_TIERS;
  return list.find((entry) => entry.id === tier) ?? list[0];
}
