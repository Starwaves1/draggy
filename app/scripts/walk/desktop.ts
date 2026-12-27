/** The desktop part as a walk sees it: chats, settings and files in memory, answered as Rust answers. Each answer is
 * typed by the app's own API, so a changed shape fails the type check. Whatever is missing here is reported, never
 * answered: an app that shows nothing because the stand-in kept quiet would look like a finding. */
import { createDraggyApi } from "../../src/platform/draggyApi.ts";
import type { Memory } from "../../src/project/autoMemory.ts";
import type { PriceTable } from "../../src/stats/cost.ts";
import type { ChatSession, Message, MetricRow, OnboardingRecord, ProviderInstance, ProviderModel, Workspace } from "../../src/types";

type Api = NonNullable<Window["draggy"]>;
type Answers<T> = {
  [K in keyof T]?: NonNullable<T[K]> extends (...args: infer A) => infer R ? (...args: A) => R | Awaited<R> : Answers<NonNullable<T[K]>>;
};

export interface DesktopOptions {
  /** `ready` is an app that has a local model and no chats, `cloud` one that has a provider with a key. `fresh` opens the first-run setup on a computer where LM Studio
   * runs, `bare` the same on a computer with no model at all. */
  start: "fresh" | "bare" | "ready" | "cloud";
  model: string;
  prices: PriceTable;
  /** What a made picture shows, as a data URL. */
  picture: string;
  emit: (channel: string, payload: unknown) => void;
  /** The file the flow chose for the next dialog; null means the person closed it. */
  chooseFile: () => { name: string; size: number; data: string } | null;
}

interface CatalogEntry { id: string; name: string; kind: ProviderInstance["kind"]; protocol: string; vendor?: string | null; keyUrl?: string | null; auth?: string; keyOptional?: boolean; baseUrl?: string; remote?: boolean }

const ENGINE_BYTES = 210e6;
const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export function createDesktop({ start, model, prices, picture, emit, chooseFile }: DesktopOptions, catalog: CatalogEntry[]) {
  const chats = new Map<string, ChatSession>();
  const values = new Map<string, string>();
  const workspaces = new Map<string, Workspace>();
  const providers = new Map<string, ProviderInstance>();
  const turns: MetricRow[] = [];
  const created: { name: string; content: string }[] = [];
  const drawn = new Set<string>();
  const installed: { filename: string; size: number }[] = [];
  const isSetUp = start === "ready" || start === "cloud";
  let setup: OnboardingRecord | null = isSetUp ? { version: 1, status: "done", path: "provider" } : null;
  let engineReady = false;
  let engineModel: string | null = null;

  const done = () => ({ success: true as const });
  const fail = (message: string) => ({ success: false as const, error: { kind: "provider-unknown-error", message } });

  function addProvider(type: string, label?: string, baseUrl?: string): ProviderInstance | null {
    const entry = catalog.find((one) => one.id === type);
    if (!entry) return null;
    const instance: ProviderInstance = {
      id: `${type}-${providers.size + 1}`, type, label: label || entry.name, name: entry.name, kind: entry.kind, protocol: entry.protocol,
      baseUrl: baseUrl || entry.baseUrl || "", enabled: false, pinnedModels: [], promptProfile: "auto", modelOverrides: {},
      hasKey: false, keyHint: "", needsKey: !(entry.auth === "none" || entry.keyOptional), newModels: [],
    };
    providers.set(instance.id, instance);
    return instance;
  }

  const modelsOf = (instance: ProviderInstance): ProviderModel[] => [{
    id: model, ref: `@${instance.id}/${model}`, name: null, contextLength: 128_000, maxOutputTokens: 8192, capabilities: instance.kind === "local" ? ["completion", "tools", "vision"] : ["tools", "vision", "thinking"],
    cloud: instance.kind !== "local", pinned: instance.pinnedModels.includes(model), noise: false, override: null,
  }];

  if (isSetUp) {
    const ready = addProvider(start === "cloud" ? "openai" : "lmstudio")!;
    Object.assign(ready, { enabled: true, hasKey: ready.needsKey, keyHint: ready.needsKey ? "a1b2" : "" });
    ready.pinnedModels = [model];
    values.set("draggy_settings", JSON.stringify({ modelName: `@${ready.id}/${model}`, language: "en" }));
  }

  /** A download that takes `ms`, told in the steps the real one reports. */
  async function download(ms: number, report: (share: number) => void) {
    for (let step = 1; step <= 10; step += 1) {
      await wait(ms / 10);
      report(step / 10);
    }
  }

  const answers: Answers<Api> = {
    appInfo: () => ({ version: "3.0.0", node: "", chrome: "", platform: "linux", arch: "x64", packaged: true }),
    getSystemSpecs: () => ({ cpu: "AMD Ryzen 7 7840U", ram: 32, vram: 8, gpu: "NVIDIA GeForce RTX 4060", platform: "linux", arch: "x64" }),
    checkInternet: () => true,
    checkDiskSpace: () => 200 * 1024 ** 3,
    notifyDone: () => ({ shown: true }),
    notifyShow: () => ({ shown: true }),
    startup: { ready: () => undefined },
    onboarding: {
      state: () => ({ plan: setup?.status === "done" ? "done" : "show", record: setup }),
      start: () => ({ success: true, record: (setup ??= { version: 1, status: "in-progress" }) }),
      complete: (path) => ({ success: true, record: (setup = { version: 1, status: "done", path }) }),
    },
    db: {
      loadChats: () => ({ success: true, chats: [...chats.values()].map(({ messages, ...chat }) => ({ ...chat, messages: null, messageCount: messages.length })) }),
      loadChat: (id) => ({ success: true, chat: chats.get(id) ?? null, attachmentsLeftOut: false }),
      openNotice: () => null,
      saveChat: (session) => {
        const chat = session as ChatSession;
        chats.set(chat.id, chat);
        return done();
      },
      saveMessages: ({ chat, changed, count }) => {
        const fields = chat as ChatSession;
        const held = chats.get(fields.id);
        if (!held) return { success: false, stale: true };
        const messages: Message[] = held.messages.slice(0, count);
        for (const { position, message } of changed) messages[position] = message;
        chats.set(fields.id, { ...fields, messages });
        return done();
      },
      deleteChat: (id) => (chats.delete(id), done()),
      clearChats: () => (chats.clear(), done()),
      searchChats: (query) => ({
        success: true,
        results: [...chats.values()].flatMap((chat) =>
          chat.messages
            .filter((message) => message.content.toLowerCase().includes(query.toLowerCase()))
            .map((message) => ({ chatId: chat.id, messageId: message.id, title: chat.title, excerpt: message.content.slice(0, 160) })),
        ),
      }),
      get: (key) => ({ success: true, value: values.get(key) ?? null }),
      set: (key, value) => (values.set(key, value), done()),
      importSessions: (sessions) => ({ success: true, imported: sessions.length }),
      stats: () => ({ success: true, stats: { chats: chats.size, messages: 0, attachments: 0, attachmentBytes: 0 } }),
    },
    memory: {
      change: ({ scope, workspaceId = "default", write }) => {
        const key = scope === "user" ? "memory.user" : `memory.project.${workspaceId}`;
        const held = JSON.parse(values.get(key) ?? "[]") as Memory[];
        const change = "change" in write ? write.change : null;
        const old = change && change.action !== "add" ? held.find((one) => one.id === change.id) : undefined;
        const page = change && change.action !== "remove" ? { id: `m${held.length + 1}`, title: "", body: "", ...old, ...JSON.parse(JSON.stringify({ title: change.title, body: change.body, topic: change.topic })), updated: Date.now() } : null;
        const memories = "seed" in write ? write.seed : [...held.filter((one) => one !== old), ...(page ? [page] : [])];
        values.set(key, JSON.stringify(memories));
        return { success: true, memories };
      },
    },
    chats: {
      folder: (chatId) => ({ success: true, path: `/home/you/Draggy/${chatId}` }),
      loadQueues: () => ({ success: true, queues: {} }),
      importQueues: () => ({ success: true, imported: 0 }),
      patchMeta: (chatId, patch) => {
        const chat = chats.get(chatId);
        if (chat) chats.set(chatId, { ...chat, ...(patch as Partial<ChatSession>) });
        return { success: true, updated: Boolean(chat) };
      },
    },
    workspaces: {
      list: () => ({ success: true, workspaces: [...workspaces.values()] }),
      save: (workspace) => (workspaces.set(workspace.id, workspace), { success: true, workspace }),
      remove: (id) => (workspaces.delete(id), { success: true, deleted: 0 }),
      pickFolder: () => ({ success: false, cancelled: true }),
    },
    providers: {
      catalog: () => catalog.map((entry) => {
        const keyless = entry.auth === "none" || Boolean(entry.keyOptional);
        return {
          id: entry.id, name: entry.name, kind: entry.kind, protocol: entry.protocol, vendor: (entry.vendor ?? null) as null, keyUrl: entry.keyUrl ?? null,
          needsKey: !keyless, available: true, baseUrl: entry.baseUrl || null, editableBaseUrl: entry.kind === "local" || entry.id === "custom", remote: entry.remote ?? false, download: null,
        };
      }),
      list: () => [...providers.values()],
      add: ({ type, label, baseUrl }) => {
        const instance = addProvider(type, label, baseUrl);
        return instance ? { success: true, instance } : fail(`unknown provider ${type}`);
      },
      update: (id, patch) => {
        const instance = providers.get(id);
        if (!instance) return fail(`unknown provider ${id}`);
        Object.assign(instance, patch);
        return { success: true, instance };
      },
      remove: (id) => (providers.delete(id), done()),
      setKey: (id, key) => {
        const instance = providers.get(id);
        if (!instance) return fail(`unknown provider ${id}`);
        Object.assign(instance, { hasKey: Boolean(key), keyHint: key.slice(-4) });
        return { success: true, instance };
      },
      test: () => ({ success: true, count: 1 }),
      models: (id) => {
        const instance = providers.get(id);
        return instance ? { success: true, models: modelsOf(instance) } : fail(`unknown provider ${id}`);
      },
      scan: async () => {
        await wait(400);
        return { success: true, checked: 34, servers: start === "bare" ? [] : [{ type: "lmstudio", name: "LM Studio", port: 1234, baseUrl: "http://127.0.0.1:1234/v1", guessed: false }] };
      },
      accountStatus: () => ({ success: true, status: { signedIn: false } }),
    },
    gguf: {
      status: () => ({ running: Boolean(engineModel), port: 8080, model: engineModel, contextSize: 32768, baseUrl: "http://127.0.0.1:8080", hasBinary: engineReady, ready: engineReady, runnerType: "vulkan", modelsDir: "/home/you/.local/share/Draggy/models" }),
      setupEngine: async () => {
        await download(3000, (share) => emit("gguf:progress", { phase: "downloading", completed: share * ENGINE_BYTES, total: ENGINE_BYTES, percent: share * 100, label: "AI Engine" }));
        engineReady = true;
        return { success: true, runnerType: "vulkan" };
      },
      listModels: () => installed.map(({ filename, size }) => ({ name: filename, filename, size, path: `/home/you/.local/share/Draggy/models/${filename}`, architecture: "qwen3", contextLength: 131072, blockCount: 36, fileType: 15, capabilities: ["completion", "tools", "thinking"] })),
      downloadModel: async ({ filename }) => {
        const total = 5.2e9;
        await download(5000, (share) => emit("gguf:progress", { phase: share < 1 ? "downloading" : "done", completed: share * total, total, percent: share * 100, label: filename }));
        installed.push({ filename, size: total });
        return { success: true, filename, path: `/home/you/.local/share/Draggy/models/${filename}` };
      },
      cancelDownload: done,
      start: async ({ modelPath }) => {
        await wait(1500);
        engineModel = modelPath.split("/").pop() ?? null;
        return { success: true, port: 8080, contextSize: 32768 };
      },
      stop: () => ((engineModel = null), done()),
    },
    resolveModelUrl: (reference) => ({ url: `https://huggingface.co/${reference}`, filename: `${reference.split("/").pop()?.split(":")[0]}.gguf`, size: 5.2e9 }),
    modelLocation: {
      state: () => ({ current: "/home/you/.local/share/Draggy/models", chosen: false, locked: false, candidates: [] }),
      set: done,
    },
    sd: {
      // A ready engine, so the model is offered the picture tool and `draw` works.
      status: () => ({
        success: true, installed: true, runner: "vulkan", runners: ["vulkan", "cpu"], defaultRunner: "vulkan", model: "stand-in", ready: true,
        models: [{ id: "stand-in", name: "Stand-in", variant: "", kind: "single", curated: true, installed: true, partial: false, size: 4e9, vramGB: 6, defaults: { width: 1024, height: 1024, steps: 8, cfgScale: 1 }, license: "Apache-2.0", licenseUrl: "", files: [{ role: "model", filename: "stand-in.gguf", size: 4e9, present: true }] }],
      }),
      configure: done,
      cancel: done,
      generate: async ({ requestId, destination, width = 1024, height = 1024, seed = 7 }) => {
        emit("sd:progress", { requestId, status: "loading-model" });
        await wait(1000);
        for (let percent = 20; percent <= 100; percent += 20) {
          emit("sd:progress", { requestId, status: "generating", percent });
          await wait(400);
        }
        const path = destination?.kind === "project" ? destination.path : "/home/you/Draggy/picture.png";
        drawn.add(path);
        return { success: true, path, filename: "picture.png", width, height, seed, model: "stand-in" };
      },
    },
    images: { cloudModels: () => ({ providers: [] }) },
    video: {
      // The wire carries one object here, not the API's own arguments; no answer below reads it.
      pick: () => {
        const file = chooseFile();
        return file ? { success: true, files: [{ path: `/home/you/${file.name}`, ...file }] } : { success: false, cancelled: true, error: "" };
      },
    },
    exportChat: ({ defaultName }) => ({ saved: true, file: `/home/you/Documents/${defaultName}` }),
    readDocument: (filename) => ({ success: true, text: `The stand-in cannot read ${filename}. In the real app its text is here.` }),
    createFile: (filename, content) => (created.push({ name: filename, content }), { success: true, filename, filepath: `/home/you/Draggy/${filename}` }),
    listCreatedFiles: () => ({ success: true, files: [] }),
    searchWebDetailed: async (query) => {
      await wait(900);
      return {
        provider: "duckduckgo", tried: ["duckduckgo"], status: "ok",
        results: ["Overview", "Guide", "Discussion"].map((kind, index) => ({ title: `${kind}: ${query}`, url: `https://example.com/${kind.toLowerCase()}`, snippet: `Result ${index + 1} about ${query}.`, content: `Result ${index + 1} about ${query}.` })),
      };
    },
    readUrl: async (url) => {
      await wait(700);
      return { title: "Example page", text: `# Example page\n\nThe stand-in's text for ${url}.`, url };
    },
    setSearchConfig: done,
    serviceKeyStatus: () => ({ hasKey: false, keystore: true }),
    keyring: { status: () => null },
    updater: {
      state: () => ({ status: "current", version: null, percent: 0, notes: null }),
      check: () => ({ status: "current", version: null, percent: 0, notes: null }),
    },
    mcp: {
      catalogue: () => ({ success: true, servers: [] }),
      config: () => ({ success: true, config: {} }),
      running: () => ({ success: true, servers: [] }),
      startEnabled: () => ({ success: true, servers: [] }),
      enabled: () => ({ success: true, ids: [] }),
    },
    skills: { list: () => ({ success: true, skills: [] }) },
    library: {
      list: () => ({ success: true, sources: [] }),
      stats: () => ({ success: true, stats: { sources: 0, files: 0, chunks: 0, embedModel: "", ceiling: 0 } }),
      stack: () => ({ success: true, settings: { embedder: { kind: "local" }, store: { kind: "embedded" } }, keys: { embedder: { hasKey: false }, store: { hasKey: false } } }),
    },
    research: {
      list: () => ({ success: true, runs: [] }),
      resumable: () => ({ success: true, runs: [] }),
      session: { ready: done },
    },
    files: {
      list: () => ({ success: true, entries: [] }),
      read: (_workspace, path) => (drawn.has(path) ? { success: true, dataUrl: picture } : { success: false, error: `${path} does not exist.` }),
      checkpoints: () => ({ success: true, checkpoints: [] }),
      checkpointsHeld: () => ({ success: true, held: [] }),
      checkpointStatus: () => ({ success: true, states: [] }),
    },
    git: { status: () => ({ success: true, available: false, isRepo: false }) },
    sandbox: {
      status: () => ({ state: "ready" }),
      image: () => null,
      gitNotice: () => null,
      prepare: done,
    },
    browserDriver: { status: () => ({ state: "ready", engine: "chrome-for-testing", version: "149" }) },
    browserAgent: { release: done, trustedSites: () => [] },
    browserPane: { setBounds: done, setVisible: done, closed: done },
    voice: {
      status: () => ({
        supported: false, installed: false, downloading: false, active: false, totalBytes: 0, downloadedBytes: 0, missingFiles: [], voices: [], defaultVoice: "", activeVoice: "", modelsDir: "",
      }),
    },
    tasks: { list: () => ({ success: true, tasks: [] }), hasRunning: () => ({ success: true, running: false }), takeInbox: () => ({ success: true, items: [] }), forget: done },
    shell: { list: () => ({ success: true, shells: [] }) },
    remote: { push: done },
    commands: { resetState: done },
    metrics: { record: (row) => (turns.unshift(row), { success: true }), list: (since = 0) => ({ success: true, rows: turns.filter((row) => row.recordedAt >= since) }) },
    pricing: {
      table: () => ({ success: true, table: prices, origin: "bundled" }),
      configure: done,
      rates: () => ({ success: true, rates: null }),
      status: () => ({ success: true }),
    },
    diagnostics: { crashNotice: () => ({ show: false }) },
    runner: { probe: () => ({ success: true, python: false, pythonCommand: null, javascript: true, platform: "linux" }) },
    getLogLevel: () => ({ level: "info", scopes: [], keep: false, until: null }),
    risk: { status: () => ({ supported: false, installed: false, loaded: false, size: null, model: "" }) },
    cli: { status: () => null },
    colibri: { status: () => ({ installed: false, state: { current: null, previous: null, variant: null }, engine: { kind: null, running: false, port: null, model: null } }) },
  };

  return {
    answers: byChannel(answers),
    /** The page a start of the app opens on, as Rust decides it. */
    page: () => (setup?.status === "done" ? "/" : "/?onboarding=true"),
    settings: () => values.get("draggy_settings") ?? null,
  };
}

type Answer = (...args: unknown[]) => unknown;

/** Finds the channel behind each answer by asking the app's own API which one it calls. */
function byChannel(answers: object): Map<string, Answer> {
  const channels = new Map<string, Answer>();
  let called = "";
  const note = (channel: string) => ((called = channel), new Promise<never>(() => {}));
  const api = createDraggyApi({ invoke: note, send: note, on: () => {}, removeListener: () => {} });
  const walk = (own: Record<string, unknown>, real: Record<string, unknown>, path: string) => {
    for (const [name, answer] of Object.entries(own)) {
      const target = real[name];
      if (typeof answer !== "function") walk(answer as Record<string, unknown>, target as Record<string, unknown>, `${path}${name}.`);
      else {
        called = "";
        (target as Answer)();
        if (!called) throw new Error(`${path}${name} calls no channel`);
        channels.set(called, answer as Answer);
      }
    }
  };
  walk(answers as Record<string, unknown>, api as unknown as Record<string, unknown>, "");
  return channels;
}
