/** Opens an app bundle as a double click does, and works it by what macOS tells every accessibility tool. */
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { createInterface } from "node:readline";

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
export const sh = (line) => { const run = spawnSync("bash", ["-c", line], { encoding: "utf8", maxBuffer: 1 << 28, timeout: 90_000 }); return `${run.stdout}${run.stderr}`.trim(); };
const squash = (text) => text.replace(/\s+/g, " ").trim().toLowerCase();

/** When an app did not answer, for the report: it may have been the app and not the Mac. */
export const silences = [];

export class App {
  constructor(name, bundle, helper) {
    Object.assign(this, { name, bundle, helper });
  }
  /** The app's own process, found by its path, since both apps call their program draggy-win. */
  pid() {
    const found = sh("ps -axwwo pid=,comm=").split("\n").map((line) => line.trim()).find((line) => line.endsWith(`${this.bundle}/Contents/MacOS/draggy-win`));
    return found ? Number(found.split(" ")[0]) : null;
  }
  async open(limit = 60) {
    const said = sh(`open "${this.bundle}"`);
    for (let n = 0; n < limit * 2 && !this.pid(); n += 1) await sleep(500);
    if (!this.pid()) throw new Error(`${this.name} did not start: ${said}`);
    await this.attach();
    for (let n = 0; n < limit * 2; n += 1) {
      if (((await this.ask({ do: "look" })).controls ?? []).length) break;
      await sleep(500);
    }
    await this.front();
  }
  async attach() {
    this.hands?.kill();
    this.hands = spawn(this.helper, [String(this.pid())], { stdio: ["pipe", "pipe", "inherit"], env: { ...process.env, HANDS_BLIND: "1" } });
    this.replies = createInterface({ input: this.hands.stdout })[Symbol.asyncIterator]();
  }
  /** A window that is busy gives no answer for a while. Looking is tried again; a click or key has been sent by then. */
  async ask(command, tries = 3) {
    this.hands.stdin.write(`${JSON.stringify(command)}\n`);
    const from = Date.now(), reply = this.replies.next();
    let { value, done } = await Promise.race([reply, sleep(8000).then(() => ({ done: "late" }))]);
    if (done === "late") {
      // What the app is busy with, from macOS's own sampler.
      const pid = this.pid(), file = `out/busy-${silences.length + 1}-${this.name.replace(" ", "-")}.txt`;
      if (pid) spawn("bash", ["-c", `sample ${pid} 3 -file "${file}" > /dev/null 2>&1`]);
      ({ value, done } = await Promise.race([reply, sleep(82_000).then(() => ({ done: true }))]));
      if (!done) silences.push(`${new Date(from).toISOString().slice(11, 19)} ${this.name}: "${command.do}" was answered after ${((Date.now() - from) / 1000).toFixed(1)} s`);
    }
    if (done) {
      silences.push(`${new Date().toISOString().slice(11, 19)} ${this.name}: no answer to "${command.do}" for 90 s`);
      if (!this.pid()) throw new Error(`${this.name} is not running any more`);
      await this.attach();
      if (command.do !== "look") return {};
      if (tries <= 1) throw new Error(`${this.name} gave no answer`);
      return this.ask(command, tries - 1);
    }
    return JSON.parse(value);
  }
  async front() {
    sh(`open "${this.bundle}"`);
    await this.ask({ do: "front", width: 1000, height: 700 });
    await sleep(800);
  }
  async words() {
    const { texts = [], controls = [] } = await this.ask({ do: "look" });
    return [...texts.map(({ text }) => text), ...controls.map((one) => `[${one.name}${one.value ? `: ${one.value}` : ""}${one.checked ? " x" : ""}${one.disabled ? " off" : ""}]`)].join(" | ");
  }
  async has(...some) {
    const all = squash(await this.words());
    return some.some((text) => all.includes(squash(text)));
  }
  async until(seconds, ...some) {
    for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(700)) if (await this.has(...some)) return true;
    throw new Error(`"${some.join('" or "')}" did not appear in ${seconds} s`);
  }
  async click(name, { nth = 0, field = false, tries = 12 } = {}) {
    const wanted = squash(name);
    for (let n = 0; n < tries; n += 1) {
      const { controls = [] } = await this.ask({ do: "look" });
      const all = controls.filter((one) => !field || one.field);
      const hits = [(text) => text === wanted, (text) => text.startsWith(wanted), (text) => text.includes(wanted)]
        .map((test) => all.filter((one) => test(squash(one.name)) || test(squash(one.hint ?? "")))).find((found) => found.length) ?? [];
      const hit = hits.at(nth);
      if (hit && !hit.disabled) {
        await this.ask({ do: "click", x: hit.box.x + hit.box.width / 2, y: hit.box.y + hit.box.height / 2, limit: 1500 });
        return true;
      }
      await sleep(500);
    }
    throw new Error(`nothing to click called "${name}"`);
  }
  async type(text, field, tries) {
    await this.click(field, { field: true, tries });
    await this.ask({ do: "type", text });
  }
  /** Turns the wheel over a named control. */
  async scroll(over, by) {
    const { controls = [] } = await this.ask({ do: "look" });
    const { box } = controls.find((one) => squash(one.name) === squash(over)) ?? {};
    if (!box) throw new Error(`nothing called "${over}" to scroll over`);
    await this.ask({ do: "move", x: box.x + box.width / 2, y: box.y + box.height / 2 });
    for (let n = 0; n < 5; n += 1) await this.ask({ do: "scroll", by: -by / 5 });
    await sleep(600);
  }
  press(key) {
    return this.ask({ do: "press", key });
  }
  /** Quits like Command+Q, and says how long the program took to go. */
  async quit() {
    const pid = this.pid(), from = Date.now();
    await this.front();
    await this.press("Mod+q");
    for (let n = 0; n < 40 && this.pid(); n += 1) await sleep(500);
    const gone = !this.pid();
    this.hands?.kill();
    if (!gone) process.kill(pid);
    return gone ? `went in ${((Date.now() - from) / 1000).toFixed(1)} s` : "did not go in 20 s and was stopped";
  }
}
export const picture = (file) => { try { execFileSync("screencapture", ["-x", file], { timeout: 20_000 }); } catch { /* the words are kept anyway */ } };
