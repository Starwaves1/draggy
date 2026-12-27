/** The finished test app on a throwaway Mac: first start, both apps side by side, a real answer, and removing it. */
import { appendFileSync, createWriteStream, mkdirSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { App, picture, sh, silences, sleep } from "./app.mjs";
import { createModel, serveModel } from "../app/scripts/walk/model.mjs";

const out = path.resolve("out"), home = homedir();
mkdirSync(out, { recursive: true });
let count = 0, bad = 0;
const say = (line) => { console.log(line); appendFileSync(path.join(out, "result.md"), `${line}\n`); };
const verdict = (good, what, detail = "") => { if (!good) bad += 1; say(`- ${good ? "PASS" : "FAIL"} ${what}${detail ? `: ${detail}` : ""}`); };
async function shot(app, name) {
  await sleep(500);
  count += 1;
  const file = `${String(count).padStart(2, "0")}-${name}`;
  picture(path.join(out, `${file}.png`));
  appendFileSync(path.join(out, "words.txt"), `\n== ${file} (${app.name})\n${await app.words().catch((error) => error.message)}\n`);
}
async function part(title, work) {
  say(`\n## ${title}`);
  try { await work(); } catch (error) { verdict(false, "this part ended early", error.message); picture(path.join(out, `stopped-${++count}.png`)); }
}
/** Every file or folder whose name has Draggy in it, where an app could leave one. */
const traces = () => sh(`{ find "${home}" -maxdepth 6 -iname '*draggy*' -not -path "${process.cwd()}*" -not -path "${home}/work/*" -not -path '*/Draggy Try/*' -not -path '*/Draggy/*' -not -path '*.app/*'; find /private/tmp /usr/local/bin "\${TMPDIR%/}" "\${TMPDIR%/T*}/C" /Library /Applications -maxdepth 4 -iname '*draggy*' -not -path '*.app/*'; } 2>/dev/null | sort -u`).split("\n").filter(Boolean);
const installedNames = (list) => list.filter((one) => !/draggy.?try|draggy-try/i.test(one));
const dataOf = (name) => `${home}/Library/Application Support/${name}`;
const stamp = (folder) => sh(`cd "${folder}" 2>/dev/null && find . -type f -exec stat -f '%N %z %m' {} + | sort | shasum`);

setTimeout(() => { say("\nSTOPPED: the whole check took longer than 55 minutes."); process.exit(1); }, 55 * 60_000).unref();
const helper = path.resolve("hands");
const Try = new App("Draggy Try", "/Applications/Draggy Try.app", helper);
const Installed = new App("Draggy", "/Applications/Draggy.app", helper);
const reply = (n) => `This is answer number ${n + 1} of the stand-in.`;
const { model } = await serveModel(Array.from({ length: 80 }, (_, n) => ({ say: reply(n) })));

async function setUpWithProvider(app, prefix) {
  await shot(app, `${prefix}-welcome`);
  verdict(await app.has("Welcome to Draggy"), `${app.name} opens on "Welcome to Draggy"`);
  await app.click("Continue"); await app.until(90, "How should Draggy look"); await shot(app, `${prefix}-look`);
  await app.click("Continue"); await app.until(90, "Where should the AI run"); await shot(app, `${prefix}-where`);
  // Draggy Try has the new words of the first setup.
  await app.click(app === Try ? "With an API key or your own server" : "A provider or another app"); await app.click("Continue"); await app.until(90, "Connect a provider"); await sleep(1500); await shot(app, `${prefix}-providers`);
  await app.click("LM Studio"); await sleep(4000); await shot(app, `${prefix}-connected`);
  for (let n = 0; n < 5 && !(await app.has("Open Draggy")); n += 1) { await app.click("Continue"); await sleep(1500); await shot(app, `${prefix}-next`); }
  // The engine for local models is fetched here, whichever way was chosen.
  const from = Date.now();
  let again = 0;
  for (; Date.now() - from < 300_000 && (await app.has("[Open Draggy off]")); await sleep(1500)) {
    if (!(await app.has("[Retry]"))) continue;
    await shot(app, `${prefix}-not-installed`);
    if (again++ < 2) await app.click("Retry", { tries: 2 }).catch(() => {});
    // The released app calls the button in the row "Skip setup", like the one below it.
    else await app.click("Skip this part", { tries: 2 }).catch(() => app.click("Skip setup"));
  }
  say(`${app.name}'s install page took ${Math.round((Date.now() - from) / 1000)} s and ${again} failures`);
  await shot(app, `${prefix}-installed`);
  if (await app.has("Open Draggy")) await app.click("Open Draggy", { tries: 20 });
  await sleep(3000);
  await shot(app, `${prefix}-home`);
}
async function answers(app, words, prefix) {
  await app.front();
  const before = model.asked.length;
  await app.type(words, "Reply to Draggy", 2).catch(() => app.type(words, "Ask"));
  await app.press("Enter");
  let good = false;
  for (let n = 0; n < 60 && !good; n += 1) {
    await sleep(500);
    for (let k = before; k < model.asked.length && !good; k += 1) good = await app.has(reply(k));
  }
  await shot(app, prefix);
  verdict(good, `${app.name} answers`, words);
}

const clean = traces();
say(`Names with Draggy before anything started: ${clean.join(", ") || "none"}`);

let theirData = "";
await part("The released Draggy on its own first", async () => {
  await Installed.open(); await sleep(1500);
  await setUpWithProvider(Installed, "released");
  await answers(Installed, "Hello from the released one", "released-answer");
  say(`Draggy quits: ${await Installed.quit()}`); await sleep(3000);
});
if (Installed.pid()) say(`Draggy was still open and quits: ${await Installed.quit()}`);
clean.push(...traces().filter((one) => !clean.includes(one)));
theirData = stamp(dataOf("Draggy"));
await part("First start and first setup", async () => {
  await Try.open();
  await sleep(1500);
  say(`Processes:\n\`\`\`\n${sh(`ps -axo pid,ppid,command | grep -i draggy | grep -v grep | grep -v hands`)}\n\`\`\``);
  await setUpWithProvider(Try, "try");
  await answers(Try, "Say hello, please", "try-first-answer");
});
await part("Its own names", async () => {
  const now = traces();
  say(`\`\`\`\n${now.join("\n")}\n\`\`\``);
  const strange = installedNames(now).filter((one) => !clean.includes(one));
  verdict(!strange.length, "nothing new under the installed app's names", strange.join(", "));
  verdict(theirData === stamp(dataOf("Draggy")), "no file of the installed app changed");
  verdict(sh(`ls "${dataOf("Draggy Try")}/draggy.db" "${dataOf("Draggy Try")}/logs/app.log"`).split("\n").every((line) => !line.includes("No such")), "data and log are in Draggy Try");
  say(`Open files outside its bundle:\n\`\`\`\n${sh(`lsof -p ${Try.pid()} 2>/dev/null | awk '{ $1=$2=$3=""; print }' | grep -i 'draggy' | grep -v '\\.app/' | sort -u | head -40`)}\n\`\`\``);
  say(`Listening:\n\`\`\`\n${sh("lsof -nP -iTCP -sTCP:LISTEN | grep -i -E 'draggy|llama' || echo nothing")}\n\`\`\``);
});
await part("Settings and model logos", async () => {
  await Try.press("Mod+,"); await sleep(1500); await shot(Try, "settings");
  for (const page of ["Appearance", "Usage and costs", "Providers", "Models", "API", "Chat", "Code", "Web", "Documents", "Memory", "Extensions", "Permissions", "Sandbox"]) {
    if (page === "Web") { await Try.scroll("Code", 900).catch((error) => say(`- ${error.message}`)); await shot(Try, "settings-lower-groups"); }
    await Try.click(page, { tries: 3 }).then(() => shot(Try, `settings-${page.toLowerCase().replaceAll(" ", "-")}`), (error) => say(`- ${page}: ${error.message}`));
  }
  await Try.scroll("Permissions", -1500).catch(() => {}); await Try.click("Models", { tries: 4 }).catch((error) => say(`- ${error.message}`));
  for (const name of ["qwen", "gemma", "gpt-oss"]) {
    await Try.type(name, "Search models").then(() => sleep(5000), (error) => say(`- ${name}: ${error.message}`));
    await shot(Try, `logos-${name}`);
    await Try.press("Mod+a"); await Try.press("Backspace");
  }
  await Try.click("Close", { tries: 3 }).catch(() => Try.press("Escape")); await sleep(800);
  await Try.click("stand-in", { tries: 4 }).then(() => shot(Try, "model-menu"), (error) => say(`- model menu: ${error.message}`));
  await Try.press("Escape");
});
await part("Beside the released Draggy", async () => {
  const mine = stamp(dataOf("Draggy Try"));
  await Installed.open();
  verdict(Boolean(Installed.pid() && Try.pid() && Installed.pid() !== Try.pid()), "both are open", `Draggy ${Installed.pid()}, Draggy Try ${Try.pid()}`);
  await answers(Installed, "Hello again from the released one", "released-beside");
  say(`Draggy Try's files while the other answered: ${mine === stamp(dataOf("Draggy Try")) ? "not one changed" : "some changed (its own log and saves)"}`);
  await answers(Try, "Do you still answer?", "try-beside");
  say(`\`\`\`\n${sh("lsof -nP -iTCP -sTCP:LISTEN | grep -i -E 'draggy|llama' || echo 'neither listens on a port'")}\n${sh("ls -la /private/tmp/com_draggy*")}\n\`\`\``);
  say(`Draggy quits: ${await Installed.quit()}`);
  const theirs = stamp(dataOf("Draggy"));
  verdict(Boolean(Try.pid()), "closing Draggy leaves Draggy Try open");
  await answers(Try, "And now?", "try-after-the-other-closed");
  verdict(theirs === stamp(dataOf("Draggy")), "Draggy Try changes no file of the closed Draggy");
  await Installed.open(); await sleep(2500);
  await shot(Installed, "released-again");
  verdict(!(await Installed.has("Welcome to Draggy")), "the released app still has its own setup");
  say(`Draggy Try quits: ${await Try.quit()}`);
  verdict(Boolean(Installed.pid()), "closing Draggy Try leaves Draggy open");
  const closed = stamp(dataOf("Draggy Try"));
  await answers(Installed, "Are you still there?", "released-after-the-other-closed");
  verdict(closed === stamp(dataOf("Draggy Try")), "Draggy changes no file of the closed Draggy Try");
  say(`Draggy quits: ${await Installed.quit()}`);
});
await part("A real answer from a small local model", async () => {
  await Try.open(); await sleep(2000);
  if (await Try.has("Skip setup")) { await Try.click("Skip setup"); await sleep(3000); }
  await Try.click("Settings"); await sleep(1000); await Try.click("General").catch(() => {});
  await Try.click("Start setup", { tries: 20 }); await sleep(800); await shot(Try, "setup-again"); await Try.click("Restart"); await sleep(6000);
  await Try.attach(); await Try.until(40, "Welcome to Draggy"); await Try.front();
  await Try.click("Continue"); await Try.click("Continue"); await Try.click("On this computer"); await Try.click("Continue"); await sleep(4000);
  await shot(Try, "local-models");
  await Try.click("Faster, lighter", { tries: 3 }).catch(() => {});
  await shot(Try, "local-chosen");
  for (let n = 0; n < 4 && !(await Try.has("Downloading and testing")); n += 1) { await Try.click("Continue"); await sleep(1500); }
  await shot(Try, "local-installing");
  const from = Date.now();
  for (let n = 0; n < 50 && !(await Try.has("Everything passed")); n += 1) { if (n % 10 === 9) await shot(Try, "local-progress"); await sleep(12000); }
  await shot(Try, "local-ready"); say(`Download and engine took ${Math.round((Date.now() - from) / 1000)} s`);
  await Try.click("Open Draggy"); await sleep(3000);
  await shot(Try, "local-home");
  // The app opens the last chat, which keeps the model it had.
  await Try.click("New chat"); await sleep(1500);
  if (await Try.has("[stand-in-model")) { await Try.click("stand-in-model"); await sleep(1000); await shot(Try, "local-model-menu"); await Try.click("LFM", { tries: 4 }).catch(() => Try.click("Qwen", { tries: 4 })); await sleep(1500); }
  await shot(Try, "local-new-chat");
  if (await Try.has("[stand-in-model")) throw new Error("the new chat still uses the stand-in, so an answer would prove nothing");
  await Try.type("Answer with one word: what is the capital of France?", "Ask"); await Try.press("Enter");
  let good = false;
  for (let n = 0; n < 60 && !good; n += 1) { await sleep(3000); good = (await Try.has("Paris")) && !(await Try.has("[Stop")); }
  await shot(Try, "local-answer");
  verdict(good, "a local model answers");
  say(`\`\`\`\n${sh(`ps -axo pid,ppid,%cpu,rss,command | grep -E 'llama-server|draggy-win' | grep -v grep | cut -c1-400`)}\n${sh("lsof -nP -iTCP -sTCP:LISTEN | grep -i -E 'draggy|llama'")}\n${sh(`grep -hiE 'metal|gpu|backend' "${dataOf("Draggy Try")}"/logs/*.log | tail -15 | cut -c1-300`)}\n\`\`\``);
  const strange = installedNames(traces()).filter((one) => !clean.includes(one) && !/Application Support\/Draggy$|com\.draggy\.app|com_draggy_app/.test(one));
  verdict(!strange.length, "the local model left nothing under other names", strange.join(", "));
  say(`Draggy Try quits: ${await Try.quit()}`); await sleep(3000);
  verdict(!sh("pgrep -fl llama-server"), "no model server is left running");
});
await part("Removing it", async () => {
  sh(`mkdir -p "${out}/logs/crashes" && cp -R "${dataOf("Draggy Try")}/logs/." "${out}/logs/"; mkdir -p "${out}/logs/released"; cp -R "${dataOf("Draggy")}/logs/." "${out}/logs/released/"; cp "${home}"/Library/Logs/DiagnosticReports/*raggy* "${home}"/Library/Logs/DiagnosticReports/*llama* "${out}/logs/crashes/" 2>/dev/null`);
  say(`\`\`\`\n${sh(`du -sh "${dataOf("Draggy Try")}" "${home}/Draggy Try" 2>/dev/null; ls "${dataOf("Draggy Try")}"`)}\n\`\`\``);
  if (Try.pid()) say(`Draggy Try was still open and quits: ${await Try.quit()}`);
  if (Installed.pid()) say(`Draggy was still open and quits: ${await Installed.quit()}`);
  await sleep(4000);
  const theirs = stamp(dataOf("Draggy"));
  const doomed = ["/Applications/Draggy Try.app", dataOf("Draggy Try"), `${home}/Draggy Try`, ...["WebKit/com.draggy.try", "Caches/com.draggy.try", "HTTPStorages/com.draggy.try", "HTTPStorages/com.draggy.try.binarycookies", "Preferences/com.draggy.try.plist", "Saved Application State/com.draggy.try.savedState"].map((one) => `${home}/Library/${one}`)];
  for (const one of doomed) { say(`- ${sh(`[ -e "${one}" ] && echo there || echo "never made"`)}: ${one.replace(home, "~")}`); sh(`rm -rf "${one}"`); }
  await sleep(4000);
  const left = traces().filter((one) => /draggy.?try|draggy-try/i.test(one) && !one.includes("/Downloads/"));
  // macOS gives every app such folders in its own temporary place and clears that by itself.
  const temporary = left.filter((one) => one.startsWith("/var/folders/") || one.startsWith("/private/var/folders/"));
  const other = left.filter((one) => !temporary.includes(one));
  verdict(!other.length, "nothing with its name is left outside the Mac's own temporary folders", other.join(", "));
  say(`In the Mac's temporary folders:\n\`\`\`\n${temporary.map((one) => sh(`echo "$(du -sk "${one}" | cut -f1) KB, $(find "${one}" -type f | wc -l | tr -d ' ') files: ${one}"`)).join("\n") || "nothing"}\n\`\`\``);
  say(`Files that still mention com.draggy.try inside (macOS's own lists):\n\`\`\`\n${sh(`grep -rlE 'com\\.draggy\\.try' "${home}/Library" /private/tmp 2>/dev/null | head -20 || true`) || "none"}\n\`\`\``);
  verdict(theirs === stamp(dataOf("Draggy")), "the released app's data is untouched");
  await Installed.open(); await sleep(2500); await shot(Installed, "released-after-removal");
  verdict(!(await Installed.has("Welcome to Draggy")), "the released app opens as before"); await Installed.quit();
});
say(`\nNo answer for a while: ${silences.join("; ") || "never"}`);
say(`\n${bad ? `${bad} FAILED` : "Everything passed."}`);
process.exit(bad ? 1 : 0);
