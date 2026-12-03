import fs from "node:fs";
import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import { shortcutLabel } from "../ui/shortcutLabel";

describe("shortcutLabel", () => {
  it("writes Mod as Cmd on macOS, as the docs' shortcuts page does, and as Ctrl elsewhere", () => {
    expect(shortcutLabel("Mod+K", true)).toBe("⌘K");
    expect(shortcutLabel("Mod+Shift+P", true)).toBe("⌘Shift+P");
    expect(shortcutLabel("Mod+Alt+B", true)).toBe("⌘Alt+B");
    expect(shortcutLabel("Mod+K", false)).toBe("Ctrl+K");
    expect(shortcutLabel("Mod+Shift+P", false)).toBe("Ctrl+Shift+P");
  });

  it("keeps a written Ctrl on every system, as Ctrl+Tab is on macOS too", () => {
    expect(shortcutLabel("Ctrl+Tab", true)).toBe("Ctrl+Tab");
    expect(shortcutLabel("Ctrl+Shift+Tab", false)).toBe("Ctrl+Shift+Tab");
  });
});

const SOURCE_DIR = path.resolve(__dirname, "..");
const HELPER = path.join(SOURCE_DIR, "ui", "shortcutLabel.ts");
const MODIFIER = /\bCtrl\b|\bCmd\b|⌘|\bMod\+/;

function sources(dir: string): string[] {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === "__tests__" ? [] : sources(full);
    return /\.tsx?$/.test(entry.name) && !entry.name.endsWith(".d.ts") ? [full] : [];
  });
}

/** Text in the source that can reach the screen: string literals, template parts and JSX text. */
function shownText(file: string): { node: ts.Node; text: string }[] {
  const code = fs.readFileSync(file, "utf8");
  // Parsing every file is slow; only files that name a modifier somewhere can hold a label.
  if (!MODIFIER.test(code)) return [];
  const source = ts.createSourceFile(file, code, ts.ScriptTarget.Latest, true);
  const found: { node: ts.Node; text: string }[] = [];
  const visit = (node: ts.Node) => {
    if (ts.isStringLiteralLike(node) || ts.isTemplateLiteralToken(node) || ts.isJsxText(node)) {
      found.push({ node, text: node.text });
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return found;
}

function isHelperArgument(node: ts.Node): boolean {
  const call = node.parent;
  return ts.isCallExpression(call) && ts.isIdentifier(call.expression) && call.expression.text === "shortcutLabel";
}

describe("shortcut labels", () => {
  it("are all written through shortcutLabel, so macOS never shows Ctrl for a Cmd key", () => {
    const offenders: string[] = [];
    for (const file of sources(SOURCE_DIR)) {
      if (file === HELPER) continue;
      for (const { node, text } of shownText(file)) {
        if (MODIFIER.test(text) && !isHelperArgument(node)) {
          offenders.push(`${path.relative(SOURCE_DIR, file)}: ${JSON.stringify(text)}`);
        }
      }
    }
    expect(offenders).toEqual([]);
  });
});
