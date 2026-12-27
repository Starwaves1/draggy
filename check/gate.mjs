/** What macOS says at the first double click on a downloaded app, and the way it offers to open it all the same. */
import { appendFileSync, mkdirSync } from "node:fs";
import path from "node:path";
import { App, picture, sh, sleep } from "./app.mjs";

const out = path.resolve("out"), app = process.argv[2];
mkdirSync(out, { recursive: true });
setTimeout(() => { note("stopped after 8 minutes"); process.exit(0); }, 8 * 60_000).unref();
process.on("unhandledRejection", (error) => note(`unhandled: ${error.message}`));
const note = (line) => { console.log(line); appendFileSync(path.join(out, "gate.md"), `${line}\n`); };
/** A program of the Mac's own, found by its name. */
class Part extends App {
  constructor(name) { super(name, "", path.resolve("hands")); }
  pid() { return Number(sh(`pgrep -x "${this.name}" | head -1`)) || null; }
  async say() { if (!this.pid()) return "not running"; await this.attach(); return this.words(); }
  async waitFor(seconds, text) {
    for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(1500)) if ((await this.say().catch(() => "")).includes(text)) return true;
    note(`"${text}" did not come in ${seconds} s. ${this.name} says: ${await this.say().catch((error) => error.message)}`);
    return false;
  }
}
const dialog = new Part("CoreServicesUIAgent"), settings = new Part("System Settings"), password = new Part("SecurityAgent");
const keep = async (name, part) => { picture(path.join(out, `${name}.png`)); note(`\n== ${name}: ${await part.say().catch((error) => error.message)}`); };

sh(`(open "${app}" > /dev/null 2>&1 &)`);
const from = Date.now();
if (await dialog.waitFor(200, "Not Opened")) {
  note(`The question came after ${Math.round((Date.now() - from) / 1000)} s.`);
  await keep("01-first-double-click", dialog);
  await dialog.click("Done"); await sleep(3000);
  sh('open "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Security"');
  if (await settings.waitFor(40, "Open Anyway")) {
    await keep("02-privacy-and-security", settings);
    // System Settings gives no more answers while the question is open.
    settings.click("Open Anyway").catch(() => {}); await dialog.waitFor(90, "Open Anyway");
    await keep("03-open-anyway", dialog);
    dialog.click("Open Anyway", { tries: 6 }).catch((error) => note(error.message)); await sleep(8000);
    if (!password.pid() && (await dialog.say().catch(() => "")).includes("Open Anyway")) {
      note(`The click did nothing; pushed instead: ${JSON.stringify(await dialog.ask({ do: "push", name: "Open Anyway" }))}`); await sleep(10_000);
    }
    await keep("04-password", password);
    note(`After it: ${sh("ps -axo comm | grep -iE 'SecurityAgent|CoreServicesUIAgent|coreautha|LocalAuthentication|Draggy Try' | grep -v grep")}`);
    note(`== the question's program says: ${await dialog.say().catch((error) => error.message)}`);
    note(`== System Settings says: ${(await settings.say().catch((error) => error.message)).slice(0, 600)}`);
    sh("killall SecurityAgent");
  } else await keep("02-privacy-and-security", settings);
} else await keep("01-first-double-click", dialog);
sh('killall "System Settings" SecurityAgent CoreServicesUIAgent; pkill -9 -f "Draggy Try.app/Contents/MacOS"'); await sleep(4000);
note(`Still there after closing everything: ${sh("pgrep -fl 'Draggy Try' | grep -v node") || "nothing"}`);
process.exit(0);
