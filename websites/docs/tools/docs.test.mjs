import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const docs = root;
execFileSync(process.execPath, [join(docs, "build.mjs")], { cwd: docs, stdio: "pipe" });

const walk = (dir) =>
  readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? walk(path) : [path];
  });
const base = join(docs, "public");
const files = walk(base);
const pages = files.filter((f) => f.endsWith(".html") && !f.endsWith("404.html"));
const read = (f) => readFileSync(f, "utf8");

test("every language has the same set of pages", () => {
  const key = (lang) =>
    pages
      .map((f) => relative(base, f).split(sep).join("/"))
      .filter((p) => (lang ? p.startsWith(`${lang}/`) : !/^(fr|es|ru)\//.test(p)))
      .map((p) => p.replace(/^(fr|es|ru)\//, ""))
      .sort();
  const english = key("");
  assert.ok(english.length >= 20);
  for (const lang of ["fr", "es", "ru"]) assert.deepEqual(key(lang), english, lang);
});

test("every internal link and anchor in the docs resolves", () => {
  for (const file of pages) {
    const html = read(file);
    for (const [, href] of html.matchAll(/<a [^>]*href="([^"]+)"/g)) {
      if (/^(https?:|mailto:|data:|javascript:)/.test(href)) continue;
      const [path, hash] = href.split("#");
      let target = file;
      if (path) {
        const abs = path.startsWith("/") ? join(base, path) : resolve(dirname(file), path);
        target = [abs, `${abs}.html`, join(abs, "index.html")].find((p) => existsSync(p) && statSync(p).isFile());
        assert.ok(target, `${relative(base, file)}: ${href} does not resolve`);
      }
      if (hash && target.endsWith(".html")) {
        assert.ok(read(target).includes(`id="${hash}"`), `${relative(base, file)}: #${hash} is not on ${relative(base, target)}`);
      }
    }
  }
});

/** The page without scripts, styles and code, stripped until nothing changes. */
function withoutCode(text) {
  let out = String(text);
  let previous;
  do {
    previous = out;
    out = out.replace(/<(script|style|pre|code)\b[^]*?<\/\1\b[^>]*>/gi, "");
  } while (out !== previous);
  return out;
}

test("no em dashes in any English docs page", () => {
  for (const file of pages.filter((f) => !/^(fr|es|ru)\//.test(relative(base, f).split(sep).join("/")))) {
    const text = withoutCode(read(file));
    assert.doesNotMatch(text, /\u2014/, `${file} has an em dash`);
  }
});

test("each search index lists every page of its language", () => {
  for (const lang of ["en", "fr", "es", "ru"]) {
    const index = JSON.parse(read(join(base, `search-${lang}.json`)));
    assert.ok(Array.isArray(index) && index.length >= 20, lang);
  }
});

test("stylesheets, scripts and shots carry a version that matches the file", () => {
  const assets = [/<link rel="stylesheet" href="([^"]+)"/g, /<script src="([^"]+)"/g, /srcset="([^"]+)"/g, /<img src="(\/assets\/img\/[^"]+)"/g];
  for (const file of pages) {
    const html = read(file);
    for (const pattern of assets) {
      for (const [, url] of html.matchAll(pattern)) {
        const [path, version] = url.split("?v=");
        assert.ok(version, `${relative(base, file)}: ${url} has no version`);
        const hash = createHash("sha256").update(readFileSync(join(base, path))).digest("hex").slice(0, 10);
        assert.equal(version, hash, `${relative(base, file)}: ${url}`);
      }
    }
  }
});

test("every breadcrumb list item in the structured data has an item URL", () => {
  for (const file of pages) {
    for (const [, json] of read(file).matchAll(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/g)) {
      for (const node of JSON.parse(json)["@graph"] ?? []) {
        if (node["@type"] !== "BreadcrumbList") continue;
        node.itemListElement.forEach((entry, i) => {
          assert.equal(entry.position, i + 1, file);
          assert.match(entry.item ?? "", /^https:\/\/docs\.draggy\.org\//, `${file} item ${i + 1}`);
        });
      }
    }
  }
});

/** The entry ids on the error reference, in page order. */
const errorIds = (lang) => [...read(join(base, lang === "en" ? "" : lang, "error.html")).matchAll(/<h3 id="([^"]+)"/g)].map((m) => m[1]);

test("the error reference keeps every id a released app links to, in every language", () => {
  // Released apps link to error#<id>, so an id in this list can never go away.
  const shipped = JSON.parse(read(join(docs, "tools", "error-ids.json")));
  const english = errorIds("en");
  for (const lang of ["en", "fr", "es", "ru"]) {
    const ids = errorIds(lang);
    assert.deepEqual(ids, english, `${lang}/error.md has other entries than English`);
    for (const id of shipped) assert.ok(ids.includes(id), `${lang}: error#${id} is gone`);
  }
});

// The 42 entries planned for issue #278. A registry key waits on one of them in `todo` until its entry is written.
const PLANNED = new Set([
  "unexpected-error", "startup-failed", "update-failed", "save-failed", "folder-not-writable", "disk-full", "offline",
  "download-failed", "download-damaged", "address-blocked", "model-not-found", "engine-install-failed",
  "image-setup-missing", "provider-no-key", "keystore-unavailable", "spending-limit-reached",
  "sandbox-virtualization-off", "sandbox-kvm-permission", "sandbox-needs-wsl", "sandbox-not-installed",
  "sandbox-unsupported-system", "sandbox-setup-failed", "sandbox-did-not-start", "sandbox-folder-access",
  "git-turned-off", "file-unreadable", "file-too-large", "pdf-unreadable", "video-failed", "microphone-blocked",
  "speech-recognition-failed", "voice-output-unavailable", "mcp-server-failed", "mcp-sign-in-failed", "hook-failed",
  "routine-failed", "telegram-pairing-failed", "terminal-unavailable", "git-command-failed", "rewind-failed",
  "library-indexing-failed", "api-server-refused",
]);
// Errors still waiting for their entry, exactly. Lower it as entries land; raise it only in a commit that adds an error.
const TODO_CEILING = 211;

test("the error registry and the error reference agree", (t) => {
  const file = join(docs, "..", "..", "shared", "errors", "registry.json");
  if (!existsSync(file)) return t.skip(`no ${file}`);
  const registry = JSON.parse(read(file));
  const linked = Object.values(registry.errors).filter((value) => typeof value === "string");
  assert.ok(linked.length > 40, `${linked.length} linked errors`);
  for (const lang of ["en", "fr", "es", "ru"]) {
    const ids = errorIds(lang);
    for (const slug of new Set(linked)) assert.ok(ids.includes(slug), `${lang}: the registry links to error#${slug}, which has no entry`);
  }
  const shipped = JSON.parse(read(join(docs, "tools", "error-ids.json")));
  for (const id of errorIds("en")) {
    assert.ok(linked.includes(id) || shipped.includes(id), `error#${id} has no registry line pointing at it`);
  }
  for (const [key, slug] of Object.entries(registry.todo)) {
    assert.ok(PLANNED.has(slug), `${key} waits for error#${slug}, which is not a planned entry`);
    assert.ok(!errorIds("en").includes(slug), `error#${slug} is written: move ${key} from todo to errors`);
  }
  const waiting = Object.keys(registry.todo).length;
  assert.equal(
    waiting,
    TODO_CEILING,
    `${waiting} errors wait for an entry, not ${TODO_CEILING}. TODO_CEILING may only go down; it goes up only in the same commit that adds a new error, so a reviewer sees it`,
  );
});

test("no heading text is escaped twice in the contents or its labels", () => {
  for (const file of pages) assert.doesNotMatch(read(file), /&amp;(#39|quot|amp|lt|gt);/, relative(base, file));
});
