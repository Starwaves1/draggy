/** Takes the steps of a flow in one browser tab. Ardia runs this function's source, so it uses only what it is given:
 * a page with Playwright's calls, the plan, a pause and Ardia's own commands. Each step goes back to the walk's server at once, so a walk that is cut
 * off still leaves the steps it took. */
export async function walk(p, plan, sleep, browse) {
  // The app sits in a frame of the flow's own size, since Ardia gives clicks and keys only to a tab it shows, and a
  // shown tab is as large as the window. `fit` is how much smaller the frame is drawn when it does not fit.
  const inPage = (name, ...args) => p.evaluate((name, args) => frames[0].__walk[name](...args), name, args);
  const report = (step) => p.evaluate((step) => fetch("/__walk/step", { method: "POST", body: JSON.stringify(step) }).then(() => 1), step);
  const isMac = plan.mac;

  async function open() {
    await p.evaluate(() => {
      document.querySelector("iframe").src = "/__walk/open";
    });
    await sleep(300);
    for (let tries = 0; tries < 100; tries += 1) {
      const ready = await p.evaluate(() => Boolean(frames[0].__walk && frames[0].document.querySelector("#root")?.childElementCount));
      if (ready) {
        await p.evaluate(() => frames[0].focus());
        return inPage("settle", 3000);
      }
      await sleep(100);
    }
    throw new Error("the app drew nothing in 10 seconds");
  }

  /** Finds a thing by name, waiting up to four seconds for it as a person would. */
  async function pointOf(name, nth, kind) {
    for (let tries = 0; ; tries += 1) {
      const { point, problem, retry } = await inPage("find", name, nth ?? null, kind);
      if (point) {
        const fit = await p.evaluate(() => window.fit);
        return { x: point.x * fit, y: point.y * fit };
      }
      if (!retry || tries >= 40) throw new Error(problem);
      await sleep(100);
    }
  }

  async function click(name, nth, kind) {
    const { x, y } = await pointOf(name, nth, kind);
    await inPage("arm");
    await p.mouse.click(x, y);
  }

  async function until(what, texts, limit) {
    // In pieces, since one long call into the page would run into the browser's own limit.
    let waited = 0;
    for (;;) {
      const answer = await inPage("until", what, texts, Math.min(4000, limit - waited));
      if (answer.after !== undefined) return answer.after;
      waited += 4000;
      if (waited < limit) continue;
      throw new Error(what === "text" ? `"${texts.join('" or "')}" did not appear in ${limit / 1000} s` : answer.answering ? `the answer had not ended after ${limit / 1000} s` : "no answer began");
    }
  }

  const take = {
    click: async ({ name, nth, file, maybe }) => {
      if (maybe) {
        const { point, problem } = await inPage("find", name, nth ?? null, null);
        if (!point) return { skipped: problem };
      }
      if (file) await p.evaluate((file) => fetch("/__walk/choose", { method: "POST", body: JSON.stringify(file) }).then(() => 1), file);
      await click(name, nth);
    },
    hover: async ({ name, nth }) => {
      const { x, y } = await pointOf(name, nth, "text");
      await p.mouse.move(x, y);
    },
    type: async ({ text, field, replace }) => {
      if (field) await click(field, undefined, "field");
      if (replace) await p.keyboard.press(isMac ? "Meta+a" : "Control+a");
      await inPage("arm");
      await p.keyboard.type(text);
    },
    back: () => {
      throw new Error("only in the walk on a Mac can another program be in front");
    },
    // Tauri can keep a dropped file from the page, which no browser shows.
    drop: () => {
      throw new Error("a file can only be dropped in the walk on a Mac");
    },
    press: async ({ key }) => {
      await inPage("arm");
      await p.keyboard.press(key.replace(/^Mod\+/i, isMac ? "Meta+" : "Control+"));
    },
    scroll: async ({ to }) => {
      const fit = await p.evaluate(() => window.fit);
      await p.mouse.move((plan.size.width / 2) * fit, (plan.size.height / 2) * fit);
      await inPage("arm");
      await p.mouse.wheel(0, to === "up" ? -600 : 600);
    },
    wait: ({ text, other, limit }) => until("text", other === undefined ? [text] : [text, other], limit),
    answer: ({ limit }) => until("answer", [], limit),
    pause: ({ ms }) => sleep(ms),
    see: async ({ text, not }) => {
      if ((await inPage("has", text)) === Boolean(not)) throw new Error(not ? `"${text}" is there` : `"${text}" is not there`);
    },
    look: () => {},
    restart: open,
  };

  const show = () => browse("tab", p.tabId, "--show");
  /** The frame at its own size, however small it is drawn. The server writes the file. */
  async function picture(name) {
    const fit = await p.evaluate(() => window.fit);
    const clip = { x: 0, y: 0, width: plan.size.width * fit, height: plan.size.height * fit, scale: 1 / fit };
    const { text, data } = await browse("cdp", "Page.captureScreenshot", JSON.stringify({ format: "png", clip }));
    const png = (data?.data ?? data?.result?.data ?? text.match(/iVBOR[A-Za-z0-9+/=]+/)?.[0]);
    if (!png) throw new Error(`no picture: ${text.slice(0, 200)}`);
    await p.evaluate((name, png) => fetch(`/__walk/picture/${name}`, { method: "POST", body: JSON.stringify(png) }).then(() => 1), name, png);
  }

  await show();
  const steps = [{ do: "open", words: "open Draggy" }, ...plan.steps];
  for (const [index, step] of steps.entries()) {
    const result = { index, words: step.words, do: step.do };
    try {
      if (index === 0) result.moved = await open();
      else {
        const after = await take[step.do](step);
        if (["wait", "answer"].includes(step.do)) result.after = after;
        if (after?.skipped) result.skipped = after.skipped;
        const moved = await inPage("settle", 1500);
        if (!result.skipped && ["click", "type", "press", "scroll"].includes(step.do)) result.moved = moved;
      }
    } catch (error) {
      result.problem = String(error?.message ?? error).split("\n")[0];
    }
    result.picture = `${String(index).padStart(2, "0")}.png`;
    await picture(result.picture).catch(async (error) => {
      // Somebody else's tab may have been shown in between.
      await show();
      await picture(result.picture).catch(() => (result.picture = null));
      result.problem ??= result.picture ? undefined : `no picture: ${error.message.slice(0, 200)}`;
    });
    await report({ ...result, ...(await inPage("look").catch(() => ({}))) });
    if (result.problem) return "stopped";
  }
  return "walked";
}
