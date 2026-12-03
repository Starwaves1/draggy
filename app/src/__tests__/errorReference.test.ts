import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import registry from "../../../shared/errors/registry.json";
import { BY_KIND, BY_TEXT, IMAGE_ERRORS, failureText } from "../ai/engineErrors";
import { translations } from "../translations";

// shared/errors/registry.json maps every error to its entry on the docs' error page, to a planned entry (todo),
// or to the reason it needs none. Core's error_registry.rs checks the Rust side, the docs test the entries.

const SRC = path.resolve(import.meta.dirname, "..");
const read = (file: string) => readFileSync(path.join(SRC, file), "utf8");
const listed = (key: string) => key in registry.errors || key in registry.todo;
const unlisted = (keys: Iterable<string>) => [...new Set(keys)].filter((key) => !listed(key)).sort();

const en = translations.en;
const FAILURE_KEY = /Error|Fail|Unavailable|Blocked|Missing|Denied|Invalid|TooLarge|NotFound|Refused|Unreadable|Unsupported|Locked|Timeout|TimedOut|Offline|NoMemory|OutOfMemory|NotEnough|Interrupted|Untrusted/;
const FAILURE_TEXT = /\b(could not|couldn't|cannot|can't|failed|not found|timed out|is missing|refused|unavailable|denied|invalid|too large|blocked|error|went wrong|unable to|not enough|ran out)\b/i;

/** The quoted values of the object literal that starts at `const <name>` in `file`. */
function tableValues(file: string, name: string): string[] {
  const text = read(file);
  const start = text.indexOf(`const ${name}`);
  expect(start, `${name} in ${file}`).toBeGreaterThan(-1);
  const body = text.slice(start, text.indexOf("};", start));
  return [...body.matchAll(/:\s*"(\w+)"/g)].map((m) => m[1]);
}

/** Every renderer source file, without tests and without tools/, whose results go to the model. */
const sources = readdirSync(SRC, { recursive: true, encoding: "utf8" })
  .map((file) => file.replaceAll("\\", "/"))
  .filter((file) => /\.tsx?$/.test(file) && !file.startsWith("__tests__/") && !file.startsWith("tools/"));

// Text Draggy did not write: a caught error's message or an IPC answer's `error`, put into state or rendered.
const FOREIGN = [
  /\bset[A-Z]\w*\(.*(\.message\b|\.error\b|String\((e|err|error|failure|reason|cause)\))/,
  /(?<![$\w])\{\s*\w+(\??\.\w+)*\.message\s*\}/,
];
const FOREIGN_TEMPLATE = /\$\{\s*\w+(\??\.\w+)*\.(error|message)\s*\}/;
const WRAPPED = /\b(failureText|engineFailure|imageFailure)\(/;

/** Each `setX(` call that spans lines, as one line, so a multi-line display site is checked like a one-line one. */
function multiLineSetters(file: string) {
  const text = read(file);
  return [...text.matchAll(/\bset[A-Z]\w*\(/g)].flatMap((match) => {
    let depth = 0;
    let end = match.index + match[0].length - 1;
    for (; end < text.length; end++) {
      if (text[end] === "(") depth++;
      else if (text[end] === ")" && --depth === 0) break;
    }
    const call = text.slice(match.index, end + 1);
    if (!call.includes("\n")) return [];
    return [{ line: call.replace(/\s+/g, " "), at: `${file}:${text.slice(0, match.index).split("\n").length}` }];
  });
}

/** The `show:` sites the code names, from each `failureText("<site>", ...)` call. */
const sites = sources.flatMap((file) => [...read(file).matchAll(/(?<!function )\bfailureText\(\s*("([^"]+)")?/g)].map((m) => ({ file, site: m[2] })));

describe("the error registry", () => {
  it("lists every translation key whose name or English text reads as a failure", () => {
    const failures = Object.keys(en).filter((key) => FAILURE_KEY.test(key) || FAILURE_TEXT.test(en[key]));
    expect(failures.length).toBeGreaterThan(150);
    expect(unlisted(failures.map((key) => `t:${key}`))).toEqual([]);
  });

  it("lists every key of the tables that turn a failure into words", () => {
    const keys = [
      ...Object.keys(BY_KIND).map((kind) => `kind:${kind}`),
      ...Object.keys(IMAGE_ERRORS).map((code) => `code:${code}`),
      ...BY_TEXT.map(({ key }) => `t:${key}`),
      ...tableValues("chat/AssistantTurn.tsx", "ERROR_KIND_KEYS").map((key) => `t:${key}`),
      ...tableValues("chat/SandboxNotice.tsx", "UNAVAILABLE").map((key) => `t:${key}`),
      ...[...read("downloadErrors.ts").matchAll(/\bt\("(\w+)"\)/g)].map((m) => `t:${m[1]}`),
    ];
    expect(keys.length).toBeGreaterThan(60);
    expect(unlisted(keys)).toEqual([]);
  });

  it("lists every registry key the code names", () => {
    const named = sources.flatMap((file) => [...read(file).matchAll(/"((?:t|kind|code|show):[^"$]+)"/g)].map((m) => m[1]));
    expect(unlisted(named)).toEqual([]);
  });

  it("wraps every place that shows text Draggy did not write in failureText, under a registered site", () => {
    const bare = sources.flatMap((file) =>
      read(file)
        .split("\n")
        .map((line, i) => ({ line, at: `${file}:${i + 1}` }))
        .filter(({ line }) => FOREIGN.some((rule) => rule.test(line)) || (file.endsWith(".tsx") && FOREIGN_TEMPLATE.test(line)))
        .filter(({ line }) => !WRAPPED.test(line))
        .map(({ line, at }) => `${at}: ${line.trim()}`),
    );
    const spread = sources
      .flatMap(multiLineSetters)
      .filter(({ line }) => FOREIGN[0].test(line) && !WRAPPED.test(line))
      .map(({ line, at }) => `${at}: ${line}`);
    expect([...bare, ...spread]).toEqual([]);
    expect(sites.filter(({ site }) => !site).map(({ file }) => `${file}: failureText needs its site as a string literal`)).toEqual([]);
    expect(unlisted(sites.map(({ site }) => `show:${site}`))).toEqual([]);
  });

  it("does not send an API server that will not listen to the engine's port entry", () => {
    expect(failureText("settings/ApiServerField.tsx#status-error", "listen EADDRINUSE")).not.toContain("port-in-use");
  });

  it("has no line for a translation key or site that is gone", () => {
    const shown = new Set(sites.map(({ site }) => `show:${site}`));
    const stale = [...Object.keys(registry.errors), ...Object.keys(registry.todo)].filter(
      (key) => (key.startsWith("t:") && !(key.slice(2) in en)) || (key.startsWith("show:") && !shown.has(key)),
    );
    expect(stale).toEqual([]);
  });
});
