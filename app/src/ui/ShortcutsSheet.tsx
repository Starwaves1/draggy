import React from "react";
import { Dialog } from "./Dialog";
import { Kbd } from "./Kbd";
import { shortcutLabel } from "./shortcutLabel";

export interface ShortcutsSheetProps {
  open: boolean;
  onClose: () => void;
  t: (key: string) => string;
}

interface ShortcutItem {
  label: string;
  keys: string[];
}

interface ShortcutGroup {
  title: string;
  items: ShortcutItem[];
}

/** Shows the full keyboard map grouped by task, opened with Ctrl+/.
 * Uses standard modifier keys and platform conventions. */
export function ShortcutsSheet({ open, onClose, t }: ShortcutsSheetProps) {
  const groups: ShortcutGroup[] = [
    {
      title: t("shortcutsSectionGeneral"),
      items: [
        { label: t("commandPalette"), keys: [shortcutLabel("Mod+K"), shortcutLabel("Mod+Shift+P")] },
        { label: t("keyboardShortcuts"), keys: [shortcutLabel("Mod+/")] },
        { label: t("settings"), keys: [shortcutLabel("Mod+,")] },
        { label: t("toggleSidebar"), keys: [shortcutLabel("Mod+B")] },
        { label: t("stopGenerating"), keys: ["Esc"] },
      ],
    },
    {
      title: t("shortcutsSectionNavigation"),
      items: [
        { label: t("newDiscussion"), keys: [shortcutLabel("Mod+N")] },
        { label: `${t("chatMode")} / ${t("codeMode")}`, keys: [shortcutLabel("Mod+Shift+X")] },
        { label: t("nextSession"), keys: [shortcutLabel("Ctrl+Tab")] },
        { label: t("previousSession"), keys: [shortcutLabel("Ctrl+Shift+Tab")] },
        { label: t("viewMode"), keys: [shortcutLabel("Mod+O")] },
      ],
    },
    {
      title: t("shortcutsSectionPanes"),
      items: [
        { label: t("projectFiles"), keys: [shortcutLabel("Mod+Shift+F")] },
        { label: t("diffPane"), keys: [shortcutLabel("Mod+Shift+D")] },
        { label: t("browser"), keys: [shortcutLabel("Mod+Shift+B")] },
        { label: t("plan"), keys: [shortcutLabel("Mod+Shift+L")] },
        { label: t("terminal"), keys: [shortcutLabel("Mod+Shift+T")] },
        { label: t("sendToBackground"), keys: [shortcutLabel("Mod+Alt+B")] },
        { label: t("closePane"), keys: [shortcutLabel("Mod+\\")] },
        { label: t("talk"), keys: [shortcutLabel("Mod+Shift+Space")] },
      ],
    },
    {
      title: t("shortcutsSectionComposer"),
      items: [
        { label: t("permissionMode"), keys: [shortcutLabel("Mod+Shift+M")] },
        { label: t("model"), keys: [shortcutLabel("Mod+Shift+I")] },
        { label: t("effort"), keys: [shortcutLabel("Mod+Shift+E")] },
        { label: t("mentionFiles"), keys: ["@"] },
      ],
    },
  ];

  return (
    <Dialog open={open} onClose={onClose} title={t("keyboardShortcuts")} closeLabel={t("closeDialog")} width={560}>
      <div className="grid grid-cols-1 md:grid-cols-2 gap-x-6 gap-y-4 max-h-[60vh] overflow-y-auto pe-1">
        {groups.map((group) => (
          <div key={group.title} className="space-y-2">
            <h3 className="text-[0.75rem] font-medium text-text-tertiary">{group.title}</h3>
            <div className="divide-y divide-rule/60">
              {group.items.map((item) => (
                <div key={item.label} className="flex items-center justify-between py-1.5 text-[0.8125rem]">
                  <span className="text-text-secondary truncate pe-2">{item.label}</span>
                  <div className="flex items-center gap-1 flex-shrink-0">
                    {item.keys.map((k) => (
                      <Kbd key={k}>{k}</Kbd>
                    ))}
                  </div>
                </div>
              ))}
            </div>
          </div>
        ))}
      </div>
    </Dialog>
  );
}
