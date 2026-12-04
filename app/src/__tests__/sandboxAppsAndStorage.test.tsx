// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { SandboxGroup } from "../settings/CodePages";
import Preferences from "../onboarding/steps/Preferences";
import { refreshSandbox } from "../app/sandbox";
import { SANDBOX_TIERS } from "../app/sandboxCatalog";
import type { AppSettings, SandboxStatus, SandboxTierInfo } from "../types";

const t = (key: string) => key;

const PINNED_ALL_TIERS: SandboxTierInfo[] = SANDBOX_TIERS.map((entry) => ({
  ...entry,
  pinned: true,
  downloadBytes: entry.downloadBytes ?? 500_000_000,
}));

function makeStatus(extra?: Partial<SandboxStatus>): SandboxStatus {
  return {
    state: "ready",
    tier: "minimal",
    selectedTier: "minimal",
    tiers: PINNED_ALL_TIERS,
    hostFreeBytes: 60 * 1024 ** 3,
    lowDiskWarn: false,
    lowDiskBlock: false,
    ...extra,
  } as SandboxStatus;
}

async function stubSandbox(status: SandboxStatus) {
  const api = {
    status: vi.fn(async () => status),
    install: vi.fn(async () => ({ success: true, tier: "full" as const })),
    setTier: vi.fn(async () => ({ success: true })),
    prepare: vi.fn(async () => ({ success: true })),
    gitNotice: vi.fn(async () => null),
  };
  vi.stubGlobal("draggy", { sandbox: api, commands: { cancel: vi.fn() } });
  await act(async () => {
    await refreshSandbox();
  });
  return api;
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("sandbox tiers in Setup and Settings", () => {
  it("asks confirmation before switching pinned tiers in Settings and passes the chosen tier", async () => {
    const api = await stubSandbox(makeStatus());
    const onUpdate = vi.fn();
    render(
      <SandboxGroup
        settings={{ language: "en", sandboxTier: "minimal" } as AppSettings}
        onUpdate={onUpdate}
        t={t}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "sandboxTier" }));
    fireEvent.click(screen.getByRole("option", { name: /sandboxTierFull/ }));

    expect(screen.getByText("sandboxSwitchTierTitle")).toBeTruthy();
    expect(api.install).not.toHaveBeenCalled();

    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "sandboxConfirmDownload" }));
    });
    expect(onUpdate).toHaveBeenCalledWith({ sandboxTier: "full" });
    expect(api.install).toHaveBeenCalledWith({ tier: "full" });
  });

  it("disables switching when only Minimal is published so unpinned tiers cannot be faked", async () => {
    await stubSandbox(makeStatus({ tiers: SANDBOX_TIERS }));
    render(
      <SandboxGroup
        settings={{ language: "en" } as AppSettings}
        onUpdate={vi.fn()}
        t={t}
      />,
    );
    const tierBtn = screen.getByRole("button", { name: "sandboxTier" }) as HTMLButtonElement;
    expect(tierBtn.disabled).toBe(true);
  });

  it("saves a pinned sandbox tier during Setup without downloading yet", async () => {
    const api = await stubSandbox(makeStatus({ state: "missing", bytes: 154_000_000 } as SandboxStatus));
    const onUpdate = vi.fn();
    render(
      <Preferences
        settings={{ language: "en", searchProvider: "auto", codePermissionMode: "acceptEdits", defaultEffort: "medium", showMetrics: false } as AppSettings}
        onUpdateSettings={onUpdate}
        mode="code"
        onMode={vi.fn()}
        offers={{ voice: null, library: null, image: null }}
        chosen={{ voice: false, library: false, image: false }}
        onExtra={vi.fn()}
        language="en"
        t={t}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "sandboxTier" }));
    await act(async () => {
      fireEvent.click(screen.getByRole("option", { name: /sandboxTierFull/ }));
    });
    expect(onUpdate).toHaveBeenCalledWith({ sandboxTier: "full" });
    expect(api.setTier).toHaveBeenCalledWith("full");
    expect(api.install).not.toHaveBeenCalled();
  });

  it("preselects Standard in Setup once its image is pinned (R16)", async () => {
    await stubSandbox(makeStatus({ tier: null, selectedTier: "standard", tiers: PINNED_ALL_TIERS }));
    render(
      <Preferences
        settings={{ searchProvider: "auto", codePermissionMode: "ask", defaultEffort: "medium" } as AppSettings}
        onUpdateSettings={vi.fn()}
        mode="code"
        onMode={vi.fn()}
        offers={{ voice: null, library: null, image: null }}
        chosen={{ voice: false, library: false, image: false }}
        onExtra={vi.fn()}
        language="en"
        t={t}
      />,
    );

    expect(screen.getByRole("button", { name: "sandboxTier" }).textContent).toContain("sandboxTierStandard");
  });
});
