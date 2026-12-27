/** Walks through a flow in Draggy's real renderer, with a stand-in for the desktop part and a scripted model.
 *
 *   npm run walk -- <flow file> [--out folder] [--skip-build]
 *
 * Needs the Ardia browser. WALK_ARDIA replaces the command that starts it, WALK_BUILD goes in front of the build. */
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import path from "node:path";
import { createDesktop } from "./walk/desktop.ts";
import { readFlow } from "./walk/flow.mjs";
import { createModel, MODEL_ID, readBody } from "./walk/model.mjs";
import { installEyes, installShell } from "./walk/page.mjs";
import { writeReport } from "./walk/report.mjs";
import { walk } from "./walk/walker.mjs";

const appDir = path.resolve(import.meta.dirname, "..");
const args = process.argv.slice(2);
const option = (name) => (args.includes(`--${name}`) ? args[args.indexOf(`--${name}`) + 1] : undefined);
const flowFile = args.find((arg, index) => !arg.startsWith("--") && args[index - 1] !== "--out");
if (!flowFile) {
  console.error("npm run walk -- <flow file> [--out folder] [--skip-build]");
  process.exit(2);
}
const flow = readFlow(readFileSync(flowFile, "utf8"));
const stamp = new Date().toISOString().slice(0, 19).replace("T", "-").replaceAll(":", "");
const out = path.resolve(option("out") ?? path.join(appDir, "../scratch/walks", `${path.basename(flowFile).replace(/\.\w+$/, "")}-${stamp}`));
mkdirSync(out, { recursive: true });

/** The app is built once and again only when something it is made of is newer. */
const buildDir = path.join(appDir, "../scratch/walk-build");
const newest = (entry) => (statSync(entry).isDirectory() ? Math.max(0, ...readdirSync(entry).map((name) => newest(path.join(entry, name)))) : statSync(entry).mtimeMs);
const isBuilt = () => existsSync(path.join(buildDir, "index.html")) && statSync(path.join(buildDir, "index.html")).mtimeMs > Math.max(...["src", "public", "index.html", "vite.config.ts", "package-lock.json", "../shared"].map((name) => newest(path.join(appDir, name))));
if (!args.includes("--skip-build") && !isBuilt()) {
  console.log("Building the app, which takes a minute ...");
  const [command, ...rest] = [...(process.env.WALK_BUILD?.split(" ") ?? []), process.execPath, path.join(appDir, "node_modules/vite/bin/vite.js"), "build", "--outDir", buildDir, "--emptyOutDir", "--logLevel", "error"];
  const built = spawnSync(command, rest, { cwd: appDir, stdio: "inherit" });
  if (built.status !== 0) process.exit(built.status ?? 1);
}

const readJson = (name) => JSON.parse(readFileSync(path.join(appDir, name), "utf8"));
const steps = [];
const unknown = [];
const logged = [];
const streams = new Set();
let chosen = null;

const model = createModel(flow.replies);
const PICTURE = `<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 8 8"><rect width="8" height="8" fill="#7a9cc6"/><circle cx="6" cy="2" r="1" fill="#ffe08a"/><path d="M0 8V6l2-2 2 2 1-1 3 3z" fill="#3c6e47"/></svg>`;
const desktop = createDesktop(
  {
    start: flow.start,
    model: MODEL_ID,
    prices: readJson("../shared/pricing/prices.json"),
    picture: `data:image/svg+xml;base64,${Buffer.from(PICTURE).toString("base64")}`,
    emit: (channel, payload) => streams.forEach((stream) => stream.write(`data: ${JSON.stringify({ channel, payload })}\n\n`)),
    chooseFile: () => {
      const file = chosen;
      chosen = null;
      return file;
    },
  },
  readJson("../core/crates/providers/src/bundled_catalog.json"),
);

/** Calls that only tell Rust something. The log is kept, since what the app complains about is worth reading. */
const SENT = {
  "logs:write": ([entry]) => log([entry]),
  "logs:batch": ([entries]) => log(entries),
  "app:saves-flushed": () => {},
  "api-server:ready": () => {},
};
const log = (entries) => {
  for (const { level, context, message, data, error } of entries) {
    if (level === "WARN" || level === "ERROR") logged.push(`step ${steps.length}: ${level} ${context}: ${message} ${error?.message ?? ""} ${data ? JSON.stringify(data).slice(0, 300) : ""}`.trim());
  }
};

/** What the app asks the window itself. */
const WINDOW = { "plugin:window|is_maximized": () => false };

async function call({ kind, name, args: given }) {
  const answer = kind === "tauri" ? WINDOW[name] : kind === "invoke" ? desktop.answers.get(name) : kind === "send" ? (...sent) => SENT[name]?.(sent) : undefined;
  if (!answer || (kind === "send" && !SENT[name])) {
    if (!unknown.some((one) => one.name === name)) {
      unknown.push({ name, args: JSON.stringify(given ?? []).slice(0, 200), step: steps.length });
      console.error(`THE STAND-IN HAS NO ANSWER FOR ${name}`);
    }
    return { unknown: name, error: `The stand-in has no answer for ${name}` };
  }
  try {
    return { value: await answer(...(given ?? [])) };
  } catch (error) {
    return { unknown: `${name} (${error.message})`, error: error.message };
  }
}

/** What Rust's gateway calls each status a provider can answer with (`classify` in core/crates/providers/src/errors.rs). */
const FAILURES = { 401: "provider-invalid-key", 402: "provider-no-credit", 403: "provider-invalid-key", 404: "provider-model-not-found", 429: "provider-rate-limited" };

async function gateway(request, response) {
  if (request.url.endsWith("/tokenize")) {
    const { content } = await readBody(request);
    return response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ tokens: Array(Math.ceil(content.length / 4)).fill(0) }));
  }
  if (!request.url.endsWith("/chat")) {
    await call({ kind: "gateway", name: request.url });
    return response.writeHead(404).end();
  }
  const reply = model.next(await readBody(request));
  if (!reply.fail) return model.stream(reply, response);
  const error = { kind: FAILURES[reply.fail] ?? "provider-unknown-error", status: reply.fail, provider: flow.start === "cloud" ? "OpenAI" : "LM Studio", providerMessage: "The stand-in was told to fail.", message: "The stand-in was told to fail." };
  return response.writeHead(reply.fail, { "content-type": "application/json" }).end(JSON.stringify({ error }));
}

const MIME = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".wasm": "application/wasm", ".woff2": "font/woff2", ".json": "application/json", ".png": "image/png" };
const ISOLATED = { "cross-origin-opener-policy": "same-origin", "cross-origin-embedder-policy": "credentialless" };

/** The page around the app: a frame of the flow's size, drawn smaller when the browser's window is. */
const stage = ({ width, height }) => `<!doctype html><title>Walk</title><body style="margin:0;overflow:hidden"><iframe allow="clipboard-write" style="border:0;display:block;transform-origin:0 0;width:${width}px;height:${height}px"></iframe><script>
(onresize = () => {
  fit = Math.min(1, innerWidth / ${width}, innerHeight / ${height});
  document.querySelector("iframe").style.transform = fit < 1 ? "scale(" + fit + ")" : "";
})()</script>`;

const server = createServer(async (request, response) => {
  const { pathname } = new URL(request.url, "http://localhost");
  const json = (body) => response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(body));
  if (pathname === "/__walk/stage") return response.writeHead(200, { "content-type": "text/html", ...ISOLATED }).end(stage(flow.size));
  if (pathname === "/__walk/open") return response.writeHead(302, { location: desktop.page() }).end();
  if (pathname === "/__walk/call") return json(await call(await readBody(request)));
  if (pathname === "/__walk/shell.js") return response.writeHead(200, { "content-type": "text/javascript", "cache-control": "no-store" }).end(`(${installShell})(${JSON.stringify({ settings: desktop.settings() })});(${installEyes})();`);
  if (pathname === "/__walk/events") {
    response.writeHead(200, { "content-type": "text/event-stream" }).flushHeaders();
    streams.add(response);
    return response.on("close", () => streams.delete(response));
  }
  if (pathname === "/__walk/choose") {
    const file = path.resolve(path.dirname(flowFile), "files", await readBody(request));
    const data = readFileSync(file);
    chosen = { name: path.basename(file), size: data.length, data: data.toString("base64") };
    return json(1);
  }
  if (pathname.startsWith("/__walk/picture/")) {
    writeFileSync(path.join(out, path.basename(pathname)), Buffer.from(await readBody(request), "base64"));
    return json(1);
  }
  if (pathname === "/__walk/step") {
    const step = await readBody(request);
    steps.push(step);
    console.log(`${String(step.index).padStart(3)}  ${step.words}${step.problem ? `\n     STOPPED: ${step.problem}` : ""}`);
    return json(1);
  }
  if (pathname.startsWith("/__walk/gateway/")) return gateway(request, response);
  if (pathname.startsWith("/__walk/draggy/")) return response.writeHead(200, { "content-type": MIME[".svg"] }).end(PICTURE);

  const file = path.join(buildDir, pathname === "/" ? "index.html" : pathname);
  if (!file.startsWith(buildDir) || !existsSync(file)) return response.writeHead(404).end();
  const type = MIME[path.extname(file)] ?? "application/octet-stream";
  let body = readFileSync(file);
  if (pathname === "/") body = body.toString("utf8").replace("<head>", '<head><script src="/__walk/shell.js"></script>');
  // A browser does not know the scheme the desktop app serves its own pictures under.
  else if (type === MIME[".js"]) body = body.toString("utf8").replaceAll(/draggy:\/\/(?=\$\{)|http:\/\/draggy\.localhost\/(?=\$\{)/g, "/__walk/draggy/");
  // A hidden display has no mouse of its own, and without one a browser leaves out every hover style.
  else if (type === MIME[".css"]) body = body.toString("utf8").replace(/\((any-)?hover: ?hover\)/g, "(min-width:0px)");
  response.writeHead(200, { "content-type": type, ...ISOLATED }).end(body);
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));

for (const { file } of flow.steps) if (file && !existsSync(path.resolve(path.dirname(flowFile), "files", file))) throw new Error(`There is no files/${file} beside the flow`);
const plan = { origin: `http://127.0.0.1:${server.address().port}`, out, size: flow.size, steps: flow.steps };
const script = path.join(out, "ardia.js");
writeFileSync(script, `const p = await openTab(${JSON.stringify(`${plan.origin}/__walk/stage`)});\nreturn await (${walk})(p, ${JSON.stringify(plan)}, sleep, browse);\n`);
const [ardia, ...ardiaArgs] = (process.env.WALK_ARDIA ?? "ardia browse script").split(" ");
const browser = spawn(ardia, [...ardiaArgs, "--session", `walk-${process.pid}`, "--close", "--timeout", "160s", "-f", script], { detached: true });
// The session goes with the walk, or it would keep a place in a browser others share.
const leave = () => browser.exitCode === null && browser.pid && process.kill(-browser.pid);
for (const signal of ["SIGINT", "SIGTERM"]) process.once(signal, () => (leave(), process.exit(130)));
let said = "";
for (const output of [browser.stdout, browser.stderr]) output.on("data", (data) => (said += data));
const code = await new Promise((resolve) => browser.on("close", resolve).on("error", (error) => resolve(error.message)));

const report = writeReport({ flow, steps, unknown, logged, asked: model.asked, left: model.left(), where: "browser, stand-in desktop", ended: `the browser ended with ${code}: ${said.trim().slice(-600)}` });
writeFileSync(path.join(out, "walk.json"), JSON.stringify({ flow, steps, unknown, logged, asked: model.asked }, null, 2));
writeFileSync(path.join(out, "walk.md"), report.text);
console.log(`\n${report.verdict}\n${path.join(out, "walk.md")}`);
if (steps.length === 0) console.error(said);
process.exit(report.ok ? 0 : 1);
