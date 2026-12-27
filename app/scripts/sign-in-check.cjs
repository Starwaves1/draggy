// Starts both account sign-ins in the built app, stops each at the maker's page and cancels it. Nobody signs in.
const fs = require("node:fs");
const path = require("node:path");
const { execFileSync, spawn } = require("node:child_process");
const out = path.resolve(process.argv[2]);
fs.mkdirSync(out, { recursive: true });
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function inApp() {
  const api = window.draggy.providers;
  const report = { offered: (await api.catalog()).filter((one) => one.kind === "account").map(({ id, download }) => ({ id, download })), tries: [] };
  for (const { id: type } of report.offered) {
    const added = await api.add({ type });
    // The screens may have added this account already, and there is only one of each.
    const id = added.instance?.id ?? type;
    const steps = [];
    let atPage;
    const page = new Promise((resolve) => { atPage = resolve; });
    const stop = api.onAccountProgress((progress) => {
      if (progress.id !== id) return;
      if (steps.at(-1) !== progress.step) steps.push(progress.step);
      if (progress.step === "browser") atPage(new URL(progress.url).host);
    });
    const answer = api.accountSignIn(id);
    const host = await Promise.race([page, answer.then(() => null), new Promise((resolve) => setTimeout(() => resolve("too late"), 240000))]);
    await new Promise((resolve) => setTimeout(resolve, 3000));
    await api.accountCancel(id);
    const end = await answer;
    stop();
    report.tries.push({ type, host, steps, end, status: await api.accountStatus(id) });
  }
  return report;
}

async function overWebDriver(app) {
  const driver = spawn("tauri-driver", [], { stdio: "inherit", env: process.env });
  await sleep(2000);
  const call = async (method, url, body) => {
    const answer = await (await fetch(`http://127.0.0.1:4444${url}`, { method, body: body && JSON.stringify(body) })).json();
    if (answer.value?.error) throw new Error(JSON.stringify(answer.value).slice(0, 600));
    return answer.value;
  };
  const { sessionId } = await call("POST", "/session", { capabilities: { alwaysMatch: { "tauri:options": { application: path.resolve(app) }, timeouts: { script: 600000 } } } });
  const at = `/session/${sessionId}`;
  const run = (script) => call("POST", `${at}/execute/async`, { script, args: [] });
  const shot = async (name) => fs.writeFileSync(path.join(out, `${name}.png`), Buffer.from(await call("GET", `${at}/screenshot`), "base64"));
  for (let tries = 0; tries < 60; tries += 1) {
    for (const window of await call("GET", `${at}/window/handles`)) {
      await call("POST", `${at}/window`, { handle: window });
      if (await run("arguments[0](Boolean(window.draggy?.providers) && document.body.innerText.trim().length > 40)")) tries = 1000;
      if (tries >= 1000) break;
    }
    await sleep(500);
  }
  const click = (name) => run(`const done = arguments[0]; const b = [...document.querySelectorAll('button, [role=radio], label')].filter((one) => one.offsetParent && one.innerText.trim().startsWith(${JSON.stringify(name)})).at(-1); b?.click(); setTimeout(() => done(Boolean(b)), 1200)`);
  const pictures = async () => {
    await shot("1-first-start");
    for (const name of ["Continue", "Continue", "A provider or another app", "Continue"]) console.log("click", name, await click(name));
    await shot("2-providers");
    console.log("click sign in", await click("Sign in with Claude"));
    await shot("3-getting-ready");
    for (let n = 0; n < 60 && !(await run("arguments[0](/Finish signing in|problem|did not finish/.test(document.body.innerText))")); n += 1) await sleep(2000);
    await shot("4-at-the-page");
    console.log("cancel", await click("Cancel"));
    await shot("5-cancelled");
  };
  await pictures();
  const report = await run(`const done = arguments[arguments.length - 1]; (${inApp})().then(done, (error) => done({ failed: String(error) }))`);
  return { report, close: async () => { await call("DELETE", at).catch(() => {}); driver.kill(); } };
}

async function overDebugger() {
  const { launch, inPage } = require("./tauri-app.cjs");
  const app = await launch({ port: 9222, prefix: "draggy-sign-in-" });
  await app.page.waitForFunction(() => window.draggy?.providers, null, { timeout: 60000 });
  return { report: await inPage(app.page, inApp), close: () => app.close() };
}

const programs = () => process.platform === "win32"
  ? execFileSync("tasklist", { encoding: "utf8" }).split("\n").filter((line) => /^(claude|codex)/i.test(line))
  : execFileSync("ps", ["-eo", "pid,args"], { encoding: "utf8" }).split("\n").filter((line) => /\/(claude|codex)\/bin\//.test(line));

(async () => {
  const { report, close } = process.platform === "win32" ? await overDebugger() : await overWebDriver(process.argv[3]);
  report.leftRunning = programs();
  await close();
  fs.writeFileSync(path.join(out, "report.json"), JSON.stringify(report, null, 2));
  console.log(JSON.stringify(report, null, 2));
  const good = report.tries?.length === 2 && report.tries.every((one) => one.host && one.host !== "too late" && one.end.status?.cancelled) && !report.leftRunning.length;
  process.exit(good ? 0 : 1);
})().catch((error) => { console.error(error); process.exit(1); });
