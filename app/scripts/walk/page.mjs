/** The two halves that run inside the page. The walk sends their source over, so each uses only what it declares. */

/** Stands where Tauri's own object is: hands every call to the walk's server and its events to the app. */
export function installShell(seed) {
  if (!sessionStorage.getItem("walk")) {
    localStorage.clear();
    sessionStorage.setItem("walk", "1");
    if (seed.settings) localStorage.setItem("draggy_settings", seed.settings);
  }
  const realMedia = window.matchMedia.bind(window);
  window.matchMedia = (query) => realMedia(query.replace(/\((any-)?(hover: ?hover|pointer: ?fine)\)/g, "(min-width: 0px)"));
  const callbacks = new Map();
  const listeners = new Map();
  const staged = new Map();
  let nextId = 1;

  const ask = async (kind, name, args) => {
    const response = await fetch("/__walk/call", { method: "POST", body: JSON.stringify({ kind, name, args }) });
    const { value, error, unknown } = await response.json();
    if (unknown) shout(unknown);
    if (error) throw error;
    return value ?? null;
  };

  /** In the picture itself, so nobody reads a gap of the stand-in as a fault of the app. */
  function shout(name) {
    let banner = document.getElementById("walk-banner");
    if (!banner) {
      banner = Object.assign(document.createElement("div"), { id: "walk-banner" });
      banner.setAttribute("aria-hidden", "true");
      banner.style.cssText = "position:fixed;inset:auto 0 0 0;z-index:2147483647;pointer-events:none;background:#c00;color:#fff;font:600 13px/20px monospace;padding:2px 8px";
      document.documentElement.append(banner);
    }
    banner.textContent = `${banner.textContent || "STAND-IN HAS NO ANSWER FOR:"} ${name}`;
  }

  new EventSource("/__walk/events").onmessage = ({ data }) => {
    const { channel, payload } = JSON.parse(data);
    for (const [id, listener] of listeners) if (listener.event === channel) callbacks.get(listener.handler)?.({ event: channel, id, payload });
  };

  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: (_event, id) => listeners.delete(id) };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback: (callback) => (callbacks.set(nextId, callback), nextId++),
    unregisterCallback: (id) => callbacks.delete(id),
    convertFileSrc: (file) => file,
    async invoke(command, payload) {
      switch (command) {
        case "ipc_stage": {
          const parts = staged.get(payload.id) ?? [];
          parts[payload.index] = payload.chunk;
          staged.set(payload.id, parts);
          return null;
        }
        case "ipc_invoke": {
          const parts = payload.stagedId && staged.get(payload.stagedId);
          staged.delete(payload.stagedId);
          return ask("invoke", payload.channel, parts ? JSON.parse(parts.join("")) : payload.args);
        }
        case "ipc_send":
          return ask("send", payload.channel, payload.args);
        case "gateway_info":
          return { url: `${location.origin}/__walk/gateway`, token: "walk" };
        case "plugin:event|listen":
          listeners.set(nextId, { event: payload.event, handler: payload.handler });
          return nextId++;
        case "plugin:event|unlisten":
          listeners.delete(payload.eventId);
          return null;
        default:
          return ask("tauri", command, []);
      }
    },
  };
}

/** What a person sees and can click, and when something they can see last changed. */
export function installEyes() {
  const squash = (text) => (text ?? "").replace(/\s+/g, " ").trim();
  const CONTROLS = "a[href],button,input:not([type=hidden]),textarea,select,summary,[contenteditable=true],[role=button],[role=link],[role=menuitem],[role=menuitemradio],[role=menuitemcheckbox],[role=option],[role=radio],[role=checkbox],[role=switch],[role=tab],[role=combobox],[role=slider],[role=treeitem]";
  const TAGS = { A: "link", BUTTON: "button", TEXTAREA: "text field", SELECT: "list", SUMMARY: "button" };
  const ours = (element) => Boolean(element.closest?.("#walk-banner"));

  function shown(element) {
    const box = element.getBoundingClientRect();
    return box.width > 0 && box.height > 0 && box.bottom > 0 && box.right > 0 && box.top < innerHeight && box.left < innerWidth
      && element.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && !ours(element);
  }

  function nameOf(element) {
    const by = element.getAttribute("aria-labelledby")?.split(/\s+/).map((id) => document.getElementById(id)?.textContent).join(" ");
    const field = element.matches("input,textarea,select");
    return squash(by) || squash(element.getAttribute("aria-label")) || (field && squash(element.labels?.[0]?.textContent || element.placeholder))
      || (!field && squash(element.innerText)) || squash(element.querySelector("img[alt]")?.alt) || squash(element.title);
  }

  const roleOf = (element) => element.getAttribute("role") || (element.tagName === "INPUT" ? ({ checkbox: "checkbox", radio: "radio", range: "slider" }[element.type] ?? "text field") : TAGS[element.tagName] ?? "text field");

  /** A point of the element nothing else lies over, or null. */
  function openPoint(element) {
    const box = element.getBoundingClientRect();
    const left = Math.max(box.left, 0), right = Math.min(box.right, innerWidth), top = Math.max(box.top, 0), bottom = Math.min(box.bottom, innerHeight);
    for (const [x, y] of [[0.5, 0.5], [0.25, 0.5], [0.75, 0.5], [0.5, 0.25], [0.5, 0.75]]) {
      const point = { x: left + (right - left) * x, y: top + (bottom - top) * y };
      const hit = document.elementFromPoint(point.x, point.y);
      if (hit && (element.contains(hit) || hit.contains(element))) return point;
    }
    return null;
  }

  const controls = () => [...document.querySelectorAll(CONTROLS)].filter(shown).map((element) => {
    const about = { role: roleOf(element), name: nameOf(element).slice(0, 120) };
    if (element.disabled || element.getAttribute("aria-disabled") === "true") about.disabled = true;
    if (element.placeholder && squash(element.placeholder) !== about.name) about.hint = squash(element.placeholder);
    if (element.matches("input:not([type=checkbox]):not([type=radio]),textarea") && element.value) about.value = element.value.slice(0, 200);
    for (const state of ["checked", "selected", "pressed", "expanded"]) if (element.getAttribute(`aria-${state}`) === "true") about[state] = true;
    if (!openPoint(element)) about.covered = true;
    return { element, about };
  });

  /** The deepest elements that hold a text, for hovering over a message or finding a label. */
  function withText(wanted) {
    const found = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const element = walker.currentNode.parentElement;
      if (squash(walker.currentNode.data).toLowerCase().includes(wanted) && element && !element.closest("script,style") && shown(element)) found.push(element);
    }
    return found;
  }

  function find(name, nth, kind) {
    const wanted = squash(name).toLowerCase();
    const all = controls().filter(({ element }) => kind !== "field" || element.matches("input,textarea,[contenteditable=true]"));
    // A person goes by the hint a field shows, a screen reader by its name.
    const named = (test) => all.filter(({ element, about }) => test(about.name.toLowerCase()) || test(squash(element.placeholder).toLowerCase())).map(({ element }) => element);
    let hits = kind === "text" ? withText(wanted) : named((text) => text === wanted);
    if (hits.length === 0) hits = named((text) => text.startsWith(wanted));
    if (hits.length === 0) hits = named((text) => text.includes(wanted));
    if (hits.length === 0 && withText(wanted).length > 0) return { problem: `"${name}" is there as text, but it is nothing a person can click` };
    if (hits.length === 0) return { problem: `nothing called "${name}" is on the screen`, retry: true };
    if (hits.length > 1 && nth === undefined) return { problem: `${hits.length} things are called "${name}", say which: first, 2nd, last` };
    const element = hits.at(nth ?? 0);
    if (!element) return { problem: `there are only ${hits.length} called "${name}"` };
    if (element.disabled || element.getAttribute("aria-disabled") === "true") return { problem: `"${name}" is switched off`, retry: true };
    const point = openPoint(element);
    return point ? { point } : { problem: `"${name}" is covered by something else`, retry: true };
  }

  function texts() {
    const lines = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    let block = null;
    while (walker.nextNode() && lines.length < 200) {
      const node = walker.currentNode;
      const element = node.parentElement;
      const text = squash(node.data);
      if (!text || !element || element.closest("script,style,button,a,[role=button]") || !shown(element)) continue;
      let around = element;
      while (around.parentElement && getComputedStyle(around).display.startsWith("inline")) around = around.parentElement;
      if (around === block) lines[lines.length - 1] = `${lines.at(-1)} ${text}`.slice(0, 400);
      else lines.push(text.slice(0, 400));
      block = around;
    }
    return lines;
  }

  const has = (text) => squash(document.body.innerText).toLowerCase().includes(squash(text).toLowerCase())
    || [...document.querySelectorAll("input,textarea")].some((field) => shown(field) && squash(field.value).toLowerCase().includes(squash(text).toLowerCase()));

  // Times are the page's own clock, from the moment the browser hands it the click or key.
  let armed = false, acted = 0, first = null, lastChange = 0, movingBefore = false, answering = 0;
  const changed = () => {
    const now = performance.now();
    lastChange = now;
    if (!armed || first !== null || !acted) return;
    first = -1;
    requestAnimationFrame(() => (first = performance.now() - acted));
  };
  const act = (event) => {
    if (!armed || acted || !event.isTrusted) return;
    movingBefore = event.timeStamp - lastChange < 200;
    acted = event.timeStamp;
  };
  for (const type of ["pointerdown", "keydown", "wheel"]) addEventListener(type, act, { capture: true, passive: true });
  for (const type of ["input", "scroll"]) addEventListener(type, changed, { capture: true, passive: true });
  const stopButton = () => [...document.querySelectorAll("button[data-stop]")].some((button) => button.checkVisibility());
  new MutationObserver((records) => {
    if (stopButton()) answering = performance.now();
    for (const { target, addedNodes, removedNodes } of records) {
      const element = target.nodeType === 1 ? target : target.parentElement;
      if (element && !ours(element) && (shown(element) || [...addedNodes].some((node) => node.nodeType === 1 && shown(node))) && (addedNodes.length || removedNodes.length || element !== document.body)) return changed();
    }
  }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ["class", "style", "hidden", "open", "src", "disabled", "d"] });

  window.__walk = {
    find,
    has,
    arm() {
      armed = true;
      acted = 0;
      first = null;
    },
    /** Waits until nothing moved for a quarter second, `limit` ms at most. */
    async settle(limit) {
      const from = performance.now();
      while (performance.now() - from < limit) {
        const moving = document.getAnimations().some((one) => one.playState === "running" && one.effect?.getComputedTiming().iterations !== Infinity);
        if (!moving && performance.now() - Math.max(lastChange, from) > 250) break;
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
      return { first: first === null || first < 0 ? null : Math.round(first), last: acted ? Math.round(lastChange - acted) : null, movingBefore, still: performance.now() - lastChange > 250 };
    },
    /** Waits for a text, or for an answer to end, and says how long after the last click or key that was. */
    async until(what, texts, limit) {
      const from = performance.now();
      while (performance.now() - from < limit) {
        const ready = what === "answer" ? answering > acted && !stopButton() : texts.some(has);
        if (ready) return { after: Math.round((what === "answer" ? Math.max(answering, lastChange) : performance.now()) - (acted || from)) };
        await new Promise((resolve) => setTimeout(resolve, 30));
      }
      return { answering: stopButton() };
    },
    look: () => ({ controls: controls().map(({ about }) => about), texts: texts(), title: document.title }),
  };
}
