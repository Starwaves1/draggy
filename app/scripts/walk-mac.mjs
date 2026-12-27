/** Walks through a flow in the real app on a Mac, with the scripted model as the local server LM Studio would be.
 *
 *   node scripts/walk-mac.mjs <flow file> --app <binary> --out <folder>
 *
 * For a throwaway Mac only: it takes over the mouse and keyboard, and starts Draggy with an empty folder of its own.
 * The terminal needs leave for accessibility and screen recording, which GitHub's Macs give. */
import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, cpSync, createWriteStream, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { createInterface } from "node:readline";
import { readFlow } from "./walk/flow.mjs";
import { serveModel } from "./walk/model.mjs";
import { whyNot } from "./walk/mac/safe.mjs";
import { writeReport } from "./walk/report.mjs";

const args = process.argv.slice(2);
const option = (name) => (args.includes(`--${name}`) ? args[args.indexOf(`--${name}`) + 1] : undefined);
const flowFile = args[0];
if (process.platform !== "darwin" || !flowFile || !option("app") || !option("out")) {
  console.error("On a Mac: node scripts/walk-mac.mjs <flow file> --app <binary> --out <folder>");
  process.exit(2);
}
const refused = whyNot(path.resolve(option("app")));
if (refused) {
  console.error(refused);
  process.exit(2);
}
const here = import.meta.dirname;
const flow = readFlow(readFileSync(flowFile, "utf8"));
const out = path.resolve(option("out"));
mkdirSync(out, { recursive: true });
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const helper = path.join(tmpdir(), "draggy-walk-hands");
if (!existsSync(helper)) execFileSync("swiftc", ["-O", path.join(here, "walk/mac/hands.swift"), "-o", helper], { stdio: "inherit" });

if (flow.start === "bare" || flow.start === "cloud") throw new Error(`"start: ${flow.start}" works only in the browser walk`);
const { model, close } = await serveModel(flow.replies);
const home = mkdtempSync(path.join(tmpdir(), "draggy-walk-"));
let app, hands, replies;

async function start() {
  app = spawn(path.resolve(option("app")), { env: { ...process.env, APPDATA: home } });
  const log = createWriteStream(path.join(out, "app.log"), { flags: "a" });
  app.stdout.pipe(log);
  app.stderr.pipe(log);
  hands = spawn(helper, [String(app.pid)], { stdio: ["pipe", "pipe", "inherit"] });
  replies = createInterface({ input: hands.stdout })[Symbol.asyncIterator]();
  const { trusted, sees } = await ask({ do: "trusted" });
  if (!trusted || !sees) throw new Error("this Mac gives no leave for accessibility or for pictures of the screen");
  for (let tries = 0; ; tries += 1) {
    const { controls = [] } = await ask({ do: "look" });
    if (controls.length > 0) break;
    if (tries === 120) throw new Error("the app showed nothing in 60 seconds");
    await sleep(500);
  }
  await ask({ do: "front", ...flow.size });
  await sleep(1000);
}

async function ask(command) {
  hands.stdin.write(`${JSON.stringify(command)}\n`);
  const { value, done } = await replies.next();
  if (done) throw new Error("the helper stopped");
  return JSON.parse(value);
}

const stop = async () => {
  hands?.kill();
  app?.kill();
  await sleep(1500);
};

const squash = (text) => text.replace(/\s+/g, " ").trim().toLowerCase();
const center = ({ x, y, width, height }) => ({ x: x + width / 2, y: y + height / 2 });

/** The same rules as in the browser (`find` in walk/page.mjs): the whole name, then its beginning, then any part. */
async function find(name, nth, kind) {
  let problem;
  for (let tries = 0; tries < 10; tries += 1) {
    const { controls = [], texts = [] } = await ask({ do: "look" });
    const wanted = squash(name);
    const all = controls.filter((one) => kind !== "field" || one.field);
    const read = kind === "text" ? texts.filter(({ text }) => squash(text).includes(wanted)) : [];
    const hits = read.length ? read : ([(text) => text === wanted, (text) => text.startsWith(wanted), (text) => text.includes(wanted)]
      .map((test) => all.filter((one) => test(squash(one.name)) || test(squash(one.hint ?? "")))).find((found) => found.length) ?? []);
    const hit = hits.at(nth ?? 0);
    if (hits.length > 1 && nth === undefined) problem = `${hits.length} things are called "${name}", say which: first, 2nd, last`;
    else if (!hit) problem = `nothing called "${name}" is on the screen`;
    else if (hit.disabled) problem = `"${name}" is switched off`;
    else return center(hit.box);
    await sleep(300);
  }
  throw new Error(problem);
}

const onScreen = async () => {
  const { controls = [], texts = [] } = await ask({ do: "look" });
  return { all: squash([...texts.map(({ text }) => text), ...controls.map((one) => `${one.name} ${one.value ?? ""}`)].join(" ")), stop: controls.some(({ name }) => /^stop( \(|$)/i.test(name)) };
};

/** The path of a file the flow chooses. A folder becomes a copy with a git history, so a walk can change it. */
function given(name) {
  const source = path.resolve(path.dirname(flowFile), "files", name);
  if (!statSync(source).isDirectory()) return source;
  const copy = path.join(home, name);
  if (!existsSync(copy)) {
    cpSync(source, copy, { recursive: true });
    const git = (...words) => execFileSync("git", ["-c", "user.name=Walker", "-c", "user.email=walker@example.com", ...words], { cwd: copy });
    git("init", "-q", "-b", "main");
    git("add", ".");
    git("commit", "-q", "-m", "Start");
  }
  return copy;
}

let acted = 0;
let askedBefore = 0;
const act = async (command) => {
  acted = Date.now();
  askedBefore = model.asked.length;
  const moved = await ask(command);
  if (moved.problem) throw new Error(moved.problem);
  return { moved };
};
async function until(limit, problem, ready) {
  const from = Date.now();
  while (Date.now() - from < limit) {
    if (ready(await onScreen())) return { after: Date.now() - (acted || from) };
    await sleep(100);
  }
  throw new Error(problem);
}

const take = {
  click: async ({ name, nth, file, maybe }) => {
    if (maybe && !(await onScreen()).all.includes(squash(name))) return { skipped: `nothing called "${name}" is on the screen` };
    const result = await act({ do: "click", ...(await find(name, nth)) });
    if (!file) return result;
    // The Mac's own panel for opening files: go to a folder by its path, then open.
    await sleep(1500);
    await ask({ do: "press", key: "Mod+Shift+g" });
    await ask({ do: "type", text: given(file) });
    await sleep(500);
    await ask({ do: "press", key: "Enter" });
    await sleep(1000);
    acted = Date.now();
    await ask({ do: "press", key: "Enter" });
    return result;
  },
  hover: async ({ name, nth }) => void (await ask({ do: "move", ...(await find(name, nth, "text")) })),
  type: async ({ text, field, replace }) => {
    if (field) await act({ do: "click", ...(await find(field, undefined, "field")), limit: 300 });
    if (replace) await ask({ do: "press", key: "Mod+a", limit: 200 });
    return act({ do: "type", text });
  },
  drop: async ({ file }) => {
    // Alone in its folder, the file is in view however small the Finder's window is.
    const alone = path.join(mkdtempSync(path.join(home, "drop-")), path.basename(file));
    copyFileSync(given(file), alone);
    execFileSync("open", ["-R", alone]);
    await sleep(2500);
    const finder = Number(execFileSync("pgrep", ["-x", "Finder"], { encoding: "utf8" }));
    const { window } = await ask({ do: "look" });
    return act({ do: "drag", name: path.basename(file), finder, ...center(window), picture: path.join(out, "held.png") });
  },
  back: () => act({ do: "back" }),
  press: ({ key }) => act({ do: "press", key }),
  scroll: async ({ to }) => {
    const { window } = await ask({ do: "look" });
    await ask({ do: "move", ...center(window) });
    return act({ do: "scroll", by: to === "up" ? 600 : -600 });
  },
  wait: ({ text, other = text, limit }) => until(limit, `"${text}" did not appear in ${limit / 1000} s`, ({ all }) => all.includes(squash(text)) || all.includes(squash(other))),
  // A quick answer is over before anybody could see the Stop button, so the model says whether it answered.
  answer: ({ limit }) => until(limit, `no answer, or it had not ended after ${limit / 1000} s`, ({ stop: answering }) => model.asked.length > askedBefore && model.asked.at(-1).told && !answering),
  pause: ({ ms }) => sleep(ms),
  see: async ({ text, not }) => {
    if ((await onScreen()).all.includes(squash(text)) === Boolean(not)) throw new Error(not ? `"${text}" is there` : `"${text}" is not there`);
  },
  look: () => {},
  restart: async () => {
    await stop();
    await start();
  },
};

const steps = [];
/** Takes one step, and keeps its picture and what was on the screen. False when a person would be stuck. */
async function walkStep(step, index) {
  const result = { index, words: step.words, do: step.do };
  try {
    Object.assign(result, await (step.do === "open" ? start() : take[step.do](step)));
    await sleep(300);
  } catch (error) {
    result.problem = error.message;
  }
  result.picture = `${String(index).padStart(2, "0")}.png`;
  execFileSync("screencapture", ["-x", path.join(out, result.picture)]);
  const { controls = [], texts = [] } = await ask({ do: "look" }).catch(() => ({}));
  steps.push({ ...result, controls: controls.map((one) => ({ ...one, box: undefined, field: undefined })), texts: texts.map(({ text }) => text) });
  console.log(`${String(index).padStart(3)}  ${step.words}${result.problem ? `\n     STOPPED: ${result.problem}` : ""}`);
  return !result.problem;
}

// A real app has no ready state to load, so a flow that wants one goes through the first start like a person.
const setup = flow.start === "ready" ? readFlow(readFileSync(path.join(here, "walk/flows/first-answer.flow"), "utf8")).steps : [];
const before = setup.slice(0, setup.findIndex((step) => step.name === "Open Draggy") + 1);
flow.steps = [...before, ...flow.steps];
for (const [index, step] of [{ do: "open", words: "open Draggy" }, ...flow.steps].entries()) if (!(await walkStep(step, index))) break;
await stop();
close();
// The folder was this walk's own, so its logs hold nothing of anybody's.
for (const file of readdirSync(home, { recursive: true })) if (/\.(log|jsonl)$/.test(file)) copyFileSync(path.join(home, file), path.join(out, path.basename(file)));

const report = writeReport({ flow, steps, unknown: [], logged: [], asked: model.asked, left: model.left(), where: "the real app on a Mac", ended: "" });
writeFileSync(path.join(out, "walk.json"), JSON.stringify({ flow, steps, asked: model.asked }, null, 2));
writeFileSync(path.join(out, "walk.md"), report.text);
console.log(`\n${report.verdict}`);
process.exit(report.ok ? 0 : 1);
