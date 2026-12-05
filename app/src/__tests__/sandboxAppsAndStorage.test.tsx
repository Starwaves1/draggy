// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { SandboxGroup } from "../settings/CodePages";
import SandboxStorageSection from "../settings/SandboxStorageSection";
import SettingsPage from "../settings/SettingsPage";
import { SETTINGS_GROUPS, searchSettings } from "../settings/pages";
import ApprovalCard from "../chat/ApprovalCard";
import Preferences from "../onboarding/steps/Preferences";
import { refreshSandbox } from "../app/sandbox";
import { buildSandboxAppApproval, isValidDebianPackage, SANDBOX_TIERS } from "../app/sandboxCatalog";
import { decide } from "../agent/permissions";
import { registerCommandTools } from "../tools/commands";
import { availableTools, runTool, type ToolContext, type ToolEnvironment } from "../tools/registry";
import { defaultSettings } from "../app/settings";
import { clearFakeDraggyApi, installFakeDraggyApi } from "./helpers/draggyApi";
import type { AppSettings, SandboxStatus, SandboxStorageReport, SandboxTierInfo, SearchStep } from "../types";

const t = (key: string) => (key === "sandboxPackagesList" ? "Packages: {packages}" : key);

const PINNED_ALL_TIERS: SandboxTierInfo[] = SANDBOX_TIERS.map((entry) => ({
  ...entry,
  pinned: true,
  downloadBytes: entry.downloadBytes ?? 500_000_000,
}));

function makeStatus(extra?: Partial<SandboxStatus>): SandboxStatus {
  return {
    state: "ready",
    tier: "minimal",
    tiers: PINNED_ALL_TIERS,
    hostFreeBytes: 60 * 1024 ** 3,
    lowDiskWarn: false,
    lowDiskBlock: false,
    ...extra,
  } as SandboxStatus;
}

function makeReport(overrides?: Partial<SandboxStorageReport>): SandboxStorageReport {
  return {
    hostFreeBytes: 40 * 1024 ** 3,
    lowDiskWarn: false,
    lowDiskBlock: false,
    baseImages: [
      {
        file: "draggy-sandbox-trixie-20261130-amd64.ext4",
        tier: "minimal",
        diskBytes: 420 * 1024 ** 2,
        logicalBytes: 8 * 1024 ** 3,
        active: true,
        removable: false,
      },
      {
        file: "draggy-sandbox-standard-trixie-20261101-amd64.ext4",
        tier: "standard",
        diskBytes: 1_200 * 1024 ** 2,
        logicalBytes: 8 * 1024 ** 3,
        active: false,
        removable: true,
      },
    ],
    projectDisks: [
      {
        key: "proj-active",
        projectPath: "/home/u/app",
        diskBytes: 300 * 1024 ** 2,
        logicalBytes: 8 * 1024 ** 3,
        lastUsedMs: Date.now() - 2 * 86_400_000,
        inactiveDays: 2,
        missingProject: false,
        expired: false,
      },
      {
        key: "proj-gone",
        projectPath: "/home/u/deleted",
        diskBytes: 500 * 1024 ** 2,
        logicalBytes: 8 * 1024 ** 3,
        lastUsedMs: Date.now() - 40 * 86_400_000,
        inactiveDays: 40,
        missingProject: true,
        expired: true,
      },
    ],
    tempBytes: 12 * 1024 ** 2,
    totalSandboxBytes: 2_432 * 1024 ** 2,
    budgetBytes: 20 * 1_000_000_000,
    overBudget: false,
    reclaimableBytes: 1_712 * 1024 ** 2,
    policy: {
      retentionDays: 30,
      budgetBytes: 20 * 1_000_000_000,
    },
    ...overrides,
  };
}

async function stubSandbox(status: SandboxStatus, report: SandboxStorageReport = makeReport()) {
  const api = {
    status: vi.fn(async () => status),
    install: vi.fn(async () => ({ success: true, tier: "full" as const })),
    setTier: vi.fn(async () => ({ success: true })),
    storage: vi.fn(async () => report),
    storagePolicy: vi.fn(async (policy) => ({ success: true, report: { ...report, policy } })),
    prune: vi.fn(async () => ({
      success: true,
      outcome: { freedBytes: report.reclaimableBytes, removedTempFiles: 1, removedImages: 1, removedProjectDisks: 1 },
      report: { ...report, reclaimableBytes: 0, baseImages: [report.baseImages[0]], projectDisks: [report.projectDisks[0]] },
    })),
    removeImage: vi.fn(async () => ({
      success: true,
      freedBytes: 1_200 * 1024 ** 2,
      report: { ...report, baseImages: [report.baseImages[0]] },
    })),
    resetDisk: vi.fn(async () => ({
      success: true,
      freedBytes: 300 * 1024 ** 2,
      report,
    })),
    installApp: vi.fn(async () => ({
      success: true,
      status: "installed" as const,
      packages: ["libreoffice-writer-nogui"],
      label: "office",
      scope: "project" as const,
      updatedDefaultTier: null,
      output: "ok",
    })),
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
    const onOpenStorage = vi.fn();
    render(
      <SandboxGroup
        settings={{ language: "en", sandboxTier: "minimal" } as AppSettings}
        onUpdate={onUpdate}
        onOpenStorage={onOpenStorage}
        t={t}
      />,
    );

    const tierBtn = screen.getByRole("button", { name: "sandboxTier" });
    fireEvent.click(tierBtn);
    const fullOption = screen.getByRole("option", { name: /sandboxTierFull/ });
    fireEvent.click(fullOption);

    expect(screen.getByText("sandboxSwitchTierTitle")).toBeTruthy();
    expect(api.install).not.toHaveBeenCalled();

    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "sandboxConfirmDownload" }));
    });
    expect(onUpdate).toHaveBeenCalledWith({ sandboxTier: "full" });
    expect(api.install).toHaveBeenCalledWith({ tier: "full" });

    fireEvent.click(screen.getByRole("button", { name: "sandboxManageStorage" }));
    expect(onOpenStorage).toHaveBeenCalledTimes(1);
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
    await stubSandbox(makeStatus({ tier: null, tiers: PINNED_ALL_TIERS }));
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

describe("sandbox disk management UI and limits", () => {
  it("exposes a dedicated Storage page in Settings (R16)", () => {
    const appGroup = SETTINGS_GROUPS.find((group) => group.id === "app");
    expect(appGroup?.pages.some((page) => page.id === "storage" && page.label === "storagePage")).toBe(true);
    const hits = searchSettings("sandboxStorage", t);
    expect(hits.map((hit) => hit.page.id)).toContain("storage");
    expect(hits.map((hit) => hit.page.id)).not.toContain("data");
  });
  it("renders storage stats, updates retention limits, and prunes expired items", async () => {
    const api = await stubSandbox(makeStatus(), makeReport({ overBudget: true, lowDiskWarn: true }));
    render(<SandboxStorageSection language="en" t={t} />);

    await screen.findByText("sandboxStorage");
    expect(screen.getByText("sandboxDiskLow")).toBeTruthy();
    expect(screen.getByText("sandboxOverBudget")).toBeTruthy();
    expect(screen.getByText("/home/u/app")).toBeTruthy();
    expect(screen.getByText("/home/u/deleted")).toBeTruthy();

    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "sandboxCleanUpNow" }));
    });
    expect(api.prune).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "sandboxRetention" }));
    await act(async () => {
      fireEvent.click(screen.getByRole("option", { name: "keepForever" }));
    });
    expect(api.storagePolicy).toHaveBeenCalledWith({
      retentionDays: null,
      budgetBytes: 20 * 1_000_000_000,
    });
  });

  it("navigates from Settings -> Code -> Manage storage directly to the Storage page", async () => {
    const sandboxApi = await stubSandbox(makeStatus(), makeReport());
    vi.unstubAllGlobals();
    installFakeDraggyApi();
    try {
      (window.draggy as unknown as Record<string, unknown>).sandbox = sandboxApi;
      await act(async () => {
        await refreshSandbox();
      });
      const onTabChange = vi.fn();
      render(
        <SettingsPage
          settings={{ ...defaultSettings, language: "en", sandboxTier: "minimal" }}
          chatModel=""
          request={{ tab: "code", id: 1 }}
          onUpdate={vi.fn()}
          onSelectChatModel={vi.fn()}
          projects={[]}
          activeProjectId={null}
          onAddProject={vi.fn(async () => null)}
          onRenameProject={vi.fn()}
          onSetPermissionMode={vi.fn()}
          onRevokeGrant={vi.fn()}
          onRemoveProject={vi.fn()}
          onEditProjectMemory={vi.fn()}
          onClearChats={vi.fn()}
          onClearSessions={vi.fn()}
          onTabChange={onTabChange}
        />,
      );

      const manageBtn = await screen.findByRole("button", { name: "Manage storage" });
      fireEvent.click(manageBtn);

      await waitFor(() => expect(onTabChange).toHaveBeenCalledWith("storage"));
      expect(await screen.findByRole("heading", { name: "Storage" })).toBeTruthy();
    } finally {
      clearFakeDraggyApi();
    }
  });

  it("never renders Settings -> Storage blank on macOS, while loading, on IPC failure, or without storage IPC", async () => {
    await stubSandbox({ state: "macos" } as SandboxStatus);
    render(<SandboxStorageSection language="en" t={t} />);
    expect(screen.getByText("sandboxStorageUnavailable")).toBeTruthy();
    cleanup();

    const api = await stubSandbox(makeStatus());
    api.storage.mockImplementation(() => new Promise(() => {}));
    render(<SandboxStorageSection language="en" t={t} />);
    expect(screen.getByText("loading")).toBeTruthy();
    cleanup();

    const failApi = await stubSandbox(makeStatus());
    failApi.storage.mockRejectedValueOnce(new Error("storage failed"));
    render(<SandboxStorageSection language="en" t={t} />);
    expect(await screen.findByText("sandboxStorageUnavailable")).toBeTruthy();
    cleanup();

    await stubSandbox(makeStatus());
    vi.stubGlobal("draggy", { sandbox: {} });
    render(<SandboxStorageSection language="en" t={t} />);
    expect(screen.getByText("sandboxStorageUnavailable")).toBeTruthy();
  });
});

describe("request_sandbox_app tool, permissions, and approval card", () => {
  it("always asks the user (even in auto/turbo) and denies in plan mode", () => {
    expect(decide({ mode: "plan", tool: "request_sandbox_app" }).decision).toBe("deny");
    expect(decide({ mode: "ask", tool: "request_sandbox_app" }).decision).toBe("ask");
    expect(decide({ mode: "acceptEdits", tool: "request_sandbox_app" }).decision).toBe("ask");
    expect(decide({ mode: "turbo", tool: "request_sandbox_app" }).decision).toBe("ask");
    expect(decide({ mode: "auto", tool: "request_sandbox_app" }).decision).toBe("ask");
  });

  it("offers request_sandbox_app only when commandSandbox is vm", () => {
    registerCommandTools();
    const baseEnv = { webMode: "off" as const, codeExecution: false, libraryReady: false, hasFolder: true, canRunCommands: true };
    const vmEnv: ToolEnvironment = { ...baseEnv, commandSandbox: "vm" };
    const hostEnv: ToolEnvironment = { ...baseEnv, commandSandbox: "host" };
    const macEnv: ToolEnvironment = { ...baseEnv, commandSandbox: "mac" };
    expect(availableTools(vmEnv).map((tool) => tool.name)).toContain("request_sandbox_app");
    expect(availableTools(hostEnv).map((tool) => tool.name)).not.toContain("request_sandbox_app");
    expect(availableTools(macEnv).map((tool) => tool.name)).not.toContain("request_sandbox_app");
  });

  it("rejects invalid requests before approval and renders factual package list on ApprovalCard", () => {
    expect(isValidDebianPackage("libreoffice-writer-nogui")).toBe(true);
    expect(isValidDebianPackage("-y")).toBe(false);
    expect(isValidDebianPackage("foo;rm -rf /")).toBe(false);
    expect(buildSandboxAppApproval({ kind: "bogus", target: "office" })).toBeNull();
    expect(buildSandboxAppApproval({ kind: "apt", target: "foo;rm -rf /" })).toBeNull();

    // When Full tier is pinned, "Add to default sandbox" is offered; when unpinned, only session install is offered.
    const unpinned = buildSandboxAppApproval({ kind: "pack", target: "office", reason: "convert report" });
    expect(unpinned?.canSetDefault).toBe(false);

    const pinned = buildSandboxAppApproval(
      { kind: "pack", target: "office", reason: "convert report to PDF" },
      { tiers: PINNED_ALL_TIERS },
    );
    expect(pinned?.canSetDefault).toBe(true);

    const onAnswer = vi.fn();
    const step: SearchStep = {
      id: "s1",
      type: "approval",
      content: "approvalNeeded",
      isComplete: false,
      approval: {
        id: "s1",
        tool: "request_sandbox_app",
        target: "office",
        reason: "convert report to PDF",
        kind: "sandboxApp",
        appInstall: pinned!,
      },
    };
    render(<ApprovalCard step={step} t={t} onAnswer={onAnswer} />);
    expect(screen.getByText("approvalInstallApp")).toBeTruthy();
    expect(screen.getByText("convert report to PDF")).toBeTruthy();
    expect(screen.getByText(/libreoffice-writer-nogui/)).toBeTruthy();
    expect(screen.getByRole("button", { name: /sandboxInstallForProject/ })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /sandboxAddToDefault/ }));
    expect(onAnswer).toHaveBeenCalledWith("s1", "workspace");
  });

  it("calls sandbox.installApp with validated targets and approved scope", async () => {
    registerCommandTools();
    const api = await stubSandbox(makeStatus());
    const ctx: ToolContext = {
      workspaceId: "ws-1",
      chatId: "chat-1",
      signal: new AbortController().signal,
      newId: () => "step-1",
      pushStep: vi.fn(),
      patchStep: vi.fn(),
      syncSteps: vi.fn(),
      t,
      memo: new Map(),
      settings: { sandboxNetwork: false } as AppSettings,
    };
    const vmEnv: ToolEnvironment = {
      webMode: "off",
      codeExecution: false,
      libraryReady: false,
      hasFolder: true,
      canRunCommands: true,
      commandSandbox: "vm",
    };
    const result = await runTool(
      "request_sandbox_app",
      { kind: "pack", target: "office", reason: "need soffice", __approvedScope: "default" },
      ctx,
      vmEnv,
    );
    await waitFor(() => expect(api.installApp).toHaveBeenCalledTimes(1));
    expect(api.installApp).toHaveBeenCalledWith("ws-1", {
      runId: "chat-1-step-1",
      chatId: "chat-1",
      chatFolder: false,
      vmNetwork: false,
      kind: "pack",
      targets: ["office"],
      scope: "default",
    });
    expect(String(result)).toContain("Installed libreoffice-writer-nogui");
    expect(String(result)).toContain("this project's sandbox");
  });
});
