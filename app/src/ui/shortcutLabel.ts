/** A shortcut as this system shows it, matching the docs' shortcuts page. Write it as "Mod+Shift+P":
 * Mod reads ⌘ on macOS and Ctrl elsewhere, and a written Ctrl stays Ctrl everywhere, as in Ctrl+Tab. */
export function shortcutLabel(keys: string, mac = isMacOS()): string {
  return keys.replace(/^Mod\+/, mac ? "⌘" : "Ctrl+");
}

function isMacOS(): boolean {
  return typeof navigator !== "undefined" && /Macintosh|Mac OS X/i.test(navigator.userAgent);
}
