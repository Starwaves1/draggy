import { useCallback, useEffect, useState } from "react";
import { Button, ConfirmDialog, Group, Row, Select, Stat } from "./Controls";
import { formatBytes } from "../formatBytes";
import { NO_SANDBOX, useSandbox } from "../app/sandbox";
import { swallowed } from "../logger";
import type { SandboxProjectDisk, SandboxStoragePolicy, SandboxStorageReport, SandboxStoredImage } from "../types";

type Translate = (key: string) => string;

const GB = 1_000_000_000;
const RETENTION_CHOICES = [14, 30, 60, 90] as const;
const BUDGET_CHOICES_GB = [10, 20, 50] as const;

type PendingAction =
  | { kind: "image"; image: SandboxStoredImage }
  | { kind: "reset"; disk: SandboxProjectDisk }
  | { kind: "delete"; disk: SandboxProjectDisk };

/** Disk usage, cleanup controls, and retention limits for sandbox images and project disks. */
export default function SandboxStorageSection({ language, t }: { language?: string; t: Translate }) {
  const { status } = useSandbox();
  const [report, setReport] = useState<SandboxStorageReport | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [pending, setPending] = useState<PendingAction | null>(null);

  const load = useCallback(() => {
    const fn = window.draggy?.sandbox?.storage;
    if (!fn) return;
    void fn()
      .then((next) => {
        setLoadFailed(false);
        setReport(next);
      })
      .catch((error) => {
        swallowed("settings", "the main process already logged this call")(error);
        setLoadFailed(true);
      });
  }, []);

  useEffect(() => {
    if (NO_SANDBOX || status.state === "macos") return;
    load();
  }, [load, status.state]);

  if (NO_SANDBOX || status.state === "macos" || loadFailed || !window.draggy?.sandbox?.storage) {
    return (
      <Group title={t("sandboxStorage")}>
        <Row label={t("sandboxStorageUnavailable")} />
      </Group>
    );
  }

  if (
    !report ||
    !Array.isArray(report.baseImages) ||
    !Array.isArray(report.projectDisks) ||
    !report.policy
  ) {
    return (
      <Group title={t("sandboxStorage")}>
        <Row label={t("loading")} />
      </Group>
    );
  }

  const fmt = (bytes: number) => formatBytes(bytes, language);
  const imagesBytes = report.baseImages.reduce((sum, img) => sum + img.diskBytes, 0);
  const projectsBytes = report.projectDisks.reduce((sum, disk) => sum + disk.diskBytes, 0);

  const savePolicy = async (patch: Partial<SandboxStoragePolicy>) => {
    const fn = window.draggy?.sandbox?.storagePolicy;
    if (!fn) return;
    const next: SandboxStoragePolicy = { ...report.policy, ...patch };
    setBusy(true);
    setMessage(null);
    try {
      const result = await fn(next);
      if (result.report) setReport(result.report);
      else load();
    } catch (error) {
      setMessage(String(error));
    } finally {
      setBusy(false);
    }
  };

  const runPrune = async () => {
    const fn = window.draggy?.sandbox?.prune;
    if (!fn) return;
    setBusy(true);
    setMessage(null);
    try {
      const result = await fn();
      if (result.report) setReport(result.report);
      else load();
      if (result.outcome) {
        setMessage(t("sandboxPrunedSummary").replace("{size}", fmt(result.outcome.freedBytes)));
      }
    } catch (error) {
      setMessage(String(error));
    } finally {
      setBusy(false);
    }
  };

  const confirmAction = async () => {
    if (!pending) return;
    const action = pending;
    setPending(null);
    setBusy(true);
    setMessage(null);
    try {
      if (action.kind === "image") {
        const result = await window.draggy?.sandbox?.removeImage?.(action.image.file);
        if (result?.report) setReport(result.report);
        else load();
        if (result && !result.success && result.error) setMessage(result.error);
      } else {
        const result = await window.draggy?.sandbox?.resetDisk?.(action.disk.key, action.kind === "delete");
        if (result?.report) setReport(result.report);
        else load();
        if (result && !result.success && result.error) setMessage(result.error);
      }
    } catch (error) {
      setMessage(String(error));
    } finally {
      setBusy(false);
    }
  };

  const retentionValue = report.policy.retentionDays === null ? "never" : String(report.policy.retentionDays);
  const budgetValue =
    report.policy.budgetBytes === null ? "none" : String(Math.round(report.policy.budgetBytes / GB));

  const tierLabel = (tier: string) =>
    t(tier === "full" ? "sandboxTierFull" : tier === "standard" ? "sandboxTierStandard" : "sandboxTierMinimal");

  return (
    <section className="space-y-4">
      <div className="space-y-2">
        <h3 className="text-[0.8125rem] font-medium leading-5 text-text-secondary">{t("sandboxStorage")}</h3>
        <div className="grid grid-cols-2 gap-3 md:grid-cols-4">
          <Stat label={t("sandboxBaseImages")} value={fmt(imagesBytes)} />
          <Stat label={t("sandboxProjectDisks")} value={fmt(projectsBytes)} />
          <Stat label={t("sandboxTempFiles")} value={fmt(report.tempBytes)} />
          <Stat label={t("sandboxHostFree")} value={fmt(report.hostFreeBytes)} />
        </div>
        {(report.lowDiskBlock || report.lowDiskWarn) && (
          <p role="status" className="text-[0.8125rem] text-warn">
            {t(report.lowDiskBlock ? "sandboxDiskCritical" : "sandboxDiskLow").replace("{size}", fmt(report.hostFreeBytes))}
          </p>
        )}
        {report.overBudget && report.budgetBytes !== null && (
          <p role="status" className="text-[0.8125rem] text-warn">
            {t("sandboxOverBudget")
              .replace("{used}", fmt(report.totalSandboxBytes))
              .replace("{limit}", fmt(report.budgetBytes))}
          </p>
        )}
        {message && (
          <p role="status" className="text-[0.8125rem] text-text-secondary">
            {message}
          </p>
        )}
      </div>

      <Group title={t("sandboxStorageLimits")}>
        <Row label={t("sandboxRetention")}>
          <Select
            label={t("sandboxRetention")}
            value={retentionValue}
            disabled={busy}
            options={[
              ...RETENTION_CHOICES.map((days) => ({
                id: String(days),
                label: t("sandboxDays").replace("{days}", String(days)),
              })),
              { id: "never", label: t("keepForever") },
            ]}
            onChange={(value) => void savePolicy({ retentionDays: value === "never" ? null : Number(value) })}
          />
        </Row>
        <Row label={t("sandboxBudget")}>
          <Select
            label={t("sandboxBudget")}
            value={budgetValue}
            disabled={busy}
            options={[
              ...BUDGET_CHOICES_GB.map((gb) => ({ id: String(gb), label: `${gb} GB` })),
              { id: "none", label: t("noLimit") },
            ]}
            onChange={(value) => void savePolicy({ budgetBytes: value === "none" ? null : Number(value) * GB })}
          />
        </Row>
        <Row
          label={t("sandboxCleanUp")}
          description={
            report.reclaimableBytes > 0
              ? t("sandboxReclaimable").replace("{size}", fmt(report.reclaimableBytes))
              : t("sandboxNothingToClean")
          }
        >
          <Button disabled={busy || report.reclaimableBytes === 0} onClick={() => void runPrune()}>
            {t("sandboxCleanUpNow")}
          </Button>
        </Row>
      </Group>

      {report.baseImages.length > 0 && (
        <Group title={t("sandboxBaseImages")}>
          {report.baseImages.map((image) => (
            <Row
              key={image.file}
              label={`${tierLabel(image.tier)} (${fmt(image.diskBytes)})`}
              description={image.file}
            >
              {image.active ? (
                <span className="text-[0.75rem] text-text-secondary">{t("sandboxActive")}</span>
              ) : (
                <Button
                  tone="danger"
                  disabled={busy || !image.removable}
                  onClick={() => setPending({ kind: "image", image })}
                >
                  {t("delete")}
                </Button>
              )}
            </Row>
          ))}
        </Group>
      )}

      {report.projectDisks.length > 0 && (
        <Group title={t("sandboxProjectDisks")}>
          {report.projectDisks.map((disk) => {
            const lastUsed = disk.lastUsedMs > 0 ? new Date(disk.lastUsedMs).toLocaleDateString(language) : "";
            const detail = disk.missingProject
              ? `${t("sandboxProjectMissing")} · ${fmt(disk.diskBytes)}`
              : lastUsed
                ? `${fmt(disk.diskBytes)} · ${lastUsed}`
                : fmt(disk.diskBytes);
            return (
              <Row key={disk.key} label={disk.projectPath ?? disk.key} description={detail}>
                <div className="flex items-center gap-2">
                  {!disk.missingProject && (
                    <Button disabled={busy} onClick={() => setPending({ kind: "reset", disk })}>
                      {t("sandboxResetDisk")}
                    </Button>
                  )}
                  <Button tone="danger" disabled={busy} onClick={() => setPending({ kind: "delete", disk })}>
                    {t("delete")}
                  </Button>
                </div>
              </Row>
            );
          })}
        </Group>
      )}

      {pending && (
        <ConfirmDialog
          title={
            pending.kind === "image"
              ? t("sandboxRemoveImageTitle")
              : pending.kind === "reset"
                ? t("sandboxResetDiskTitle")
                : t("sandboxDeleteDiskTitle")
          }
          body={
            pending.kind === "image"
              ? t("sandboxRemoveImageBody").replace("{name}", pending.image.file)
              : pending.kind === "reset"
                ? t("sandboxResetDiskBody").replace("{name}", pending.disk.projectPath ?? pending.disk.key)
                : t("sandboxDeleteDiskBody").replace("{name}", pending.disk.projectPath ?? pending.disk.key)
          }
          confirmLabel={pending.kind === "reset" ? t("sandboxResetDisk") : t("delete")}
          cancelLabel={t("cancel")}
          onCancel={() => setPending(null)}
          onConfirm={() => void confirmAction()}
        />
      )}
    </section>
  );
}
