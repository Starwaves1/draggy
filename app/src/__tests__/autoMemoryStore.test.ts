import { readFileSync } from "node:fs";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  TRUSTED_FOLDERS_KEY,
  TRUSTED_FOLDERS_ROW,
  USER_MEMORY_KEY,
  USER_MEMORY_ROW,
  applyChange,
  changeNotes,
  copyAutoMemoryAtLaunch,
  isFolderTrusted,
  loadAutoMemory,
  parseNotes,
  readNotes,
  renderAutoMemory,
  saveEditedNotes,
  serializeNotes,
  setFolderTrusted,
} from "../project/autoMemory";
import { MEMORY_TOOLS } from "../tools/memory";
// The module as it was before dates and topics (092162b8), with only its import paths changed. Build 18 had no auto memory.
import * as before from "./fixtures/autoMemoryBefore";

const tool = MEMORY_TOOLS[0];

/** The app database as `db:get` and `db:swap` answer; `closed` answers as a database that is not open. */
function database(rows = new Map<string, string>()) {
  const state = { closed: false, writes: [] as string[], beforeSwap: undefined as undefined | (() => void) };
  const refused = { success: false, error: "The chat database is not open." };
  const db = {
    get: async (key: string) => (state.closed ? refused : { success: true, value: rows.get(key) ?? null }),
    set: async () => refused,
    swap: async (key: string, expected: string | null, value: string) => {
      if (state.closed) return refused;
      const other = state.beforeSwap;
      state.beforeSwap = undefined;
      other?.();
      if ((rows.get(key) ?? null) !== expected) return { success: true, swapped: false };
      rows.set(key, value);
      state.writes.push(key);
      return { success: true, swapped: true };
    },
  };
  return { db, rows, state };
}

const browser = new Map<string, string>();
const files = new Map<string, string>();
let fileWrites = 0;
let fileReadFails = false;

/** A new launch: a fresh database handle over the same rows. */
function launch(rows: Map<string, string>) {
  const opened = database(rows);
  vi.stubGlobal("window", {
    draggy: {
      db: opened.db,
      files: {
        read: async (_workspace: string, path: string) =>
          fileReadFails ? { success: false, error: "permission denied" } : files.has(path) ? { success: true, text: files.get(path) } : { success: false, error: "not found" },
        list: async () => ({ success: true, entries: [...files.keys()].map((path) => ({ name: path.split("/").pop() })) }),
        write: async (_workspace: string, path: string, text: string) => {
          fileWrites++;
          files.set(path, text);
          return { success: true };
        },
      },
    },
  });
  return opened;
}

const ctx = (extra: Record<string, unknown> = {}) =>
  ({ permissionMode: "default", workspaceId: "ws1", projectRoot: "/repo", chatId: "c1", pushStep: () => undefined, newId: () => "s1", t: (key: string) => key, ...extra }) as never;

beforeEach(() => {
  browser.clear();
  files.clear();
  fileWrites = 0;
  fileReadFails = false;
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => browser.get(key) ?? null,
    setItem: (key: string, value: string) => void browser.set(key, value),
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("note format", () => {
  const stored = ["- [m1] Prefers short answers", "- [m7] [t:homelab] The 3090 box runs vLLM", '<!-- draggy-memory {"m7":1764756000} -->'].join("\n");

  it("round trips topics and dates", () => {
    const notes = parseNotes(stored);
    expect(notes).toEqual([
      { id: "m1", text: "Prefers short answers" },
      { id: "m7", text: "The 3090 box runs vLLM", topic: "homelab", updated: 1764756000 },
    ]);
    expect(serializeNotes(notes)).toBe(stored);
  });

  it("keeps the prompt byte for byte as before for notes without topics, dates or not", () => {
    const long = "Uses vitest for unit tests and keeps each test file next to the module it covers".repeat(2);
    const user = parseNotes(["- [m1] Prefers short answers with code first", "- [m3] Works on a Linux desktop with an RTX 3090"].join("\n"));
    const project = parseNotes(Array.from({ length: 9 }, (_, index) => `- [m${index + 1}] ${index} ${long}`).join("\n"));
    const fixture = readFileSync(new URL("./fixtures/autoMemoryPrompt.txt", import.meta.url), "utf8");
    expect(renderAutoMemory(user, project)).toBe(fixture);
    const dated = (notes: typeof user) => notes.map((note) => ({ ...note, updated: 1764756000 }));
    expect(renderAutoMemory(dated(user), dated(project))).toBe(fixture);
    expect(before.renderAutoMemory(user, project)).toBe(fixture);
  });

  it("counts the topic in the 300 characters, so an older editor never refuses the line", () => {
    const text = `${"ab ".repeat(100).slice(0, 299 - "[t:homelab] ".length)}c`;
    const added = applyChange([], { action: "add", text, topic: "Homelab" });
    expect(added.notes[0]).toMatchObject({ topic: "homelab", text });
    expect(applyChange([], { action: "add", text: `${text}b`, topic: "homelab" }).error).toMatch(/at most 300/);
    expect(before.parseEditedNotes(before.renderNotes(before.parseNotes(serializeNotes(added.notes)))).error).toBeUndefined();
  });
});

describe("the reader and save path from before topics and dates", () => {
  const file = (notes: string) => `# Draggy auto memory\n\n${notes}\n`;
  const newer = serializeNotes([
    { id: "m1", text: "Uses pnpm", updated: 1764756000 },
    { id: "m2", text: "Deploys from main", topic: "ci", updated: 1764757000 },
  ]);

  it("reads every note and keeps topics as text", () => {
    expect(before.parseNotes(file(newer))).toEqual([
      { id: "m1", text: "Uses pnpm" },
      { id: "m2", text: "[t:ci] Deploys from main" },
    ]);
  });

  it("saves through its tool path without losing a note or a topic; only the dates go", async () => {
    files.set(".draggy/memory.md", file(newer));
    launch(new Map());
    const notes = await before.loadProjectNotes("ws1");
    const added = before.applyChange(notes, { action: "add", text: "Runs tests with vitest" });
    expect(await before.saveProjectNotes("ws1", added.notes)).toBe(true);
    expect(parseNotes(files.get(".draggy/memory.md") ?? "")).toEqual([
      { id: "m1", text: "Uses pnpm" },
      { id: "m2", text: "Deploys from main", topic: "ci" },
      { id: "m3", text: "Runs tests with vitest" },
    ]);
  });

  it("saves through its editor path without losing a note or a topic", () => {
    const edited = before.parseEditedNotes(before.renderNotes(before.parseNotes(newer)));
    expect(edited.error).toBeUndefined();
    expect(parseNotes(before.renderNotes(edited.notes)).map((note) => [note.id, note.topic, note.text])).toEqual([
      ["m1", undefined, "Uses pnpm"],
      ["m2", "ci", "Deploys from main"],
    ]);
  });
});

describe("moving user notes and trusted folders into the database", () => {
  const notes = "- [m1] Likes tabs\n- [m2] Answers in French";

  it("copies browser storage into empty rows once and leaves the browser keys as they were", async () => {
    browser.set(USER_MEMORY_KEY, notes);
    browser.set(TRUSTED_FOLDERS_KEY, '["ws1"]');
    const rows = new Map<string, string>();
    launch(rows);
    await copyAutoMemoryAtLaunch();
    expect(rows.get(USER_MEMORY_ROW)).toBe(notes);
    expect((await readNotes("user")).notes.map((note) => note.text)).toEqual(["Likes tabs", "Answers in French"]);
    expect(await isFolderTrusted("ws1")).toBe(true);
    expect(rows.get(USER_MEMORY_ROW)).toBe(notes);
    expect(rows.get(TRUSTED_FOLDERS_ROW)).toBe('["ws1"]');
    expect(browser.get(USER_MEMORY_KEY)).toBe(notes);
    expect(browser.get(TRUSTED_FOLDERS_KEY)).toBe('["ws1"]');

    const next = launch(rows);
    expect((await readNotes("user")).notes).toHaveLength(2);
    expect(next.state.writes).toEqual([]);
  });

  it("never copies over a row that exists; notes only it lacks are added once", async () => {
    browser.set(USER_MEMORY_KEY, notes);
    const rows = new Map([[USER_MEMORY_ROW, "- [m4] Likes tabs\n- [m5] Uses a 3090"]]);
    launch(rows);
    expect((await readNotes("user")).notes.map((note) => `${note.id} ${note.text}`)).toEqual(["m4 Likes tabs", "m5 Uses a 3090", "m6 Answers in French"]);
    launch(rows);
    expect((await readNotes("user")).notes).toHaveLength(3);
  });

  it("after a downgrade, adds what the older build saved and brings back nothing deleted since the copy", async () => {
    browser.set(USER_MEMORY_KEY, notes);
    const rows = new Map<string, string>();
    launch(rows);
    expect(await changeNotes("user", undefined, { action: "remove", id: "m1" })).toBeNull();

    browser.set(USER_MEMORY_KEY, `${notes}\n- [m3] Saved by the older build`);
    browser.set(TRUSTED_FOLDERS_KEY, '["ws2"]');
    launch(rows);
    expect((await readNotes("user")).notes.map((note) => note.text)).toEqual(["Answers in French", "Saved by the older build"]);
    expect(await isFolderTrusted("ws2")).toBe(true);
  });

  it("does not duplicate notes when the app stopped between the copy and its marker", async () => {
    browser.set(USER_MEMORY_KEY, notes);
    const rows = new Map<string, string>();
    const first = launch(rows);
    const swap = first.db.swap;
    first.db.swap = async (key: string, expected: string | null, value: string) => {
      if (key === `${USER_MEMORY_ROW}.copied`) throw new Error("the app stopped");
      return swap(key, expected, value);
    };
    await expect(readNotes("user")).rejects.toThrow("the app stopped");
    expect(rows.get(USER_MEMORY_ROW)).toBe(notes);

    launch(rows);
    expect((await readNotes("user")).notes).toHaveLength(2);
    expect(rows.get(`${USER_MEMORY_ROW}.copied`)).toBe(notes);
  });
});

describe("a database that cannot be read", () => {
  it("leaves the notes out of the prompt and writes nothing", async () => {
    const rows = new Map([[USER_MEMORY_ROW, "- [m1] Likes tabs\n- [m2] Uses a 3090"]]);
    const { state } = launch(rows);
    state.closed = true;

    expect(await loadAutoMemory(undefined, false)).toBeNull();
    expect(String(await tool.run({ scope: "user", action: "add", text: "New fact" }, ctx()))).toMatch(/could not be saved/);
    expect(String(await tool.run({ scope: "user", action: "list" }, ctx()))).toMatch(/could not be read/);
    await expect(saveEditedNotes("user", undefined, null, "- [m9] typed over")).rejects.toThrow(/not open/);
    expect(await setFolderTrusted("ws1", true)).toBe(false);

    state.closed = false;
    expect(state.writes).toEqual([]);
    expect(rows.get(USER_MEMORY_ROW)).toBe("- [m1] Likes tabs\n- [m2] Uses a 3090");
  });

  it("does not copy browser notes while the database cannot be read", async () => {
    browser.set(USER_MEMORY_KEY, "- [m1] Likes tabs");
    const rows = new Map<string, string>();
    const { state } = launch(rows);
    state.closed = true;
    await expect(readNotes("user")).rejects.toThrow(/not open/);
    state.closed = false;
    expect(rows.size).toBe(0);
    expect((await readNotes("user")).notes).toHaveLength(1);
    expect(browser.get(USER_MEMORY_KEY)).toBe("- [m1] Likes tabs");
  });
});

describe("two writers at once", () => {
  it("keeps both notes when two chats save together", async () => {
    const rows = new Map<string, string>();
    launch(rows);
    await Promise.all([changeNotes("user", undefined, { action: "add", text: "First" }), changeNotes("user", undefined, { action: "add", text: "Second" })]);
    expect(parseNotes(rows.get(USER_MEMORY_ROW) ?? "").map((note) => note.text)).toEqual(["First", "Second"]);
  });

  it("keeps a note another window wrote between this read and this write", async () => {
    const rows = new Map([[USER_MEMORY_ROW, "- [m1] Old"]]);
    const { state } = launch(rows);
    state.beforeSwap = () => rows.set(USER_MEMORY_ROW, "- [m1] Old\n- [m2] From the other window");
    expect(await changeNotes("user", undefined, { action: "add", text: "From this window" })).toBeNull();
    expect(parseNotes(rows.get(USER_MEMORY_ROW) ?? "").map((note) => note.text)).toEqual(["Old", "From the other window", "From this window"]);
  });

  it("refuses an editor save over notes saved after it opened, and keeps unchanged dates", async () => {
    const rows = new Map([[USER_MEMORY_ROW, serializeNotes([{ id: "m1", text: "Old", updated: 100 }, { id: "m2", text: "Two", updated: 200 }])]]);
    launch(rows);
    const opened = await readNotes("user");
    await changeNotes("user", undefined, { action: "add", text: "Saved meanwhile" });
    expect(await saveEditedNotes("user", undefined, opened.text, "- [m1] Old")).toMatch(/changed while this was open/);
    expect(parseNotes(rows.get(USER_MEMORY_ROW) ?? "")).toHaveLength(3);

    const fresh = await readNotes("user");
    expect(await saveEditedNotes("user", undefined, fresh.text, "- [m1] Old\n- [m2] [t:home] Two changed")).toBeNull();
    const saved = parseNotes(rows.get(USER_MEMORY_ROW) ?? "");
    expect(saved[0]).toEqual({ id: "m1", text: "Old", updated: 100 });
    expect(saved[1]).toMatchObject({ id: "m2", text: "Two changed", topic: "home" });
    expect(saved[1].updated).toBeGreaterThan(200);
  });
});

describe("save_memory topics and project notes", () => {
  it("labels a user note, keeps the label on replace and clears it with an empty topic", async () => {
    const rows = new Map<string, string>();
    launch(rows);
    await tool.run({ scope: "user", action: "add", text: "The 3090 box runs vLLM", topic: "homelab" }, ctx());
    expect(rows.get(USER_MEMORY_ROW)).toMatch(/^- \[m1\] \[t:homelab\] The 3090 box runs vLLM\n<!-- draggy-memory \{"m1":\d+\} -->$/);
    await tool.run({ scope: "user", action: "replace", id: "m1", text: "The 3090 box runs llama.cpp" }, ctx());
    expect((await readNotes("user")).notes[0]).toMatchObject({ topic: "homelab", text: "The 3090 box runs llama.cpp" });
    await tool.run({ scope: "user", action: "replace", id: "m1", text: "No label", topic: "" }, ctx());
    expect((await readNotes("user")).notes[0].topic).toBeUndefined();
    expect(String(await tool.run({ scope: "user", action: "list" }, ctx()))).not.toMatch(/draggy-memory|\d{10}/);
  });

  it("dates project notes in the file and leaves topics to user notes", async () => {
    launch(new Map([[TRUSTED_FOLDERS_ROW, '["ws1"]']]));
    await tool.run({ scope: "project", action: "add", text: "Uses pnpm", topic: "tooling" }, ctx());
    expect(files.get(".draggy/memory.md")).toMatch(/^# Draggy auto memory\n\n- \[m1\] Uses pnpm\n<!-- draggy-memory \{"m1":\d+\} -->\n$/);
  });

  it("never writes over a notes file it could not read", async () => {
    launch(new Map([[TRUSTED_FOLDERS_ROW, '["ws1"]']]));
    files.set(".draggy/memory.md", "- [m1] Kept");
    fileReadFails = true;
    expect(String(await tool.run({ scope: "project", action: "add", text: "New" }, ctx()))).toMatch(/could not be saved/);
    expect(fileWrites).toBe(0);
    expect(files.get(".draggy/memory.md")).toBe("- [m1] Kept");
  });
});
