/** Turns what a walk collected into walk.md: the table first, then what was on each screen. */

const cell = (text) => String(text ?? "").replaceAll("|", "\\|").replaceAll("\n", " ");
const plural = (count, one) => `${count} ${one}${count === 1 ? "" : "s"}`;

function firstChange({ moved, do: kind }) {
  if (!moved) return "";
  if (kind === "open") return `${moved.still ? "" : "still moving"}`;
  if (moved.first === null) return moved.every ? "none seen in 4 s" : "**nothing changed**";
  return `${moved.first} ms${moved.every ? ` (±${moved.every})` : ""}${moved.movingBefore ? " (already moving)" : ""}`;
}

function describe({ role, name, ...states }) {
  const notes = Object.entries(states).filter(([, value]) => value !== undefined).map(([state, value]) => (value === true ? state : `${state}: "${value}"`));
  return `${role} ${name ? `"${name}"` : "**without a name**"}${notes.length ? ` (${notes.join(", ")})` : ""}`;
}

export function writeReport({ flow, steps, unknown, asked, left, logged, where, ended }) {
  const failed = steps.find((step) => step.problem);
  const complete = steps.length === flow.steps.length + 1;
  const verdict = unknown.length ? "NOT VALID: the stand-in had no answer for something the app asked" : failed ? `STOPPED at step ${failed.index}: ${failed.problem}` : complete ? "walked to the end" : `CUT OFF after ${plural(steps.length, "step")}: ${ended}`;
  const lines = [`# ${flow.title}`, "", `**${verdict}** (${where}, ${flow.size.width}x${flow.size.height}, start: ${flow.start})`, ""];
  if (unknown.length) lines.push("Whatever looks empty or broken below may be the stand-in's fault. Add these to `scripts/walk/desktop.ts`:", "", ...unknown.map(({ name, args, step }) => `- \`${name}\` ${args} at step ${step}`), "");
  lines.push("| # | Step | First change | Waited | Clickable | Picture |", "| --- | --- | --- | --- | --- | --- |");
  for (const step of steps) {
    lines.push(`| ${step.index} | ${cell(step.words)}${step.problem ? `<br>**${cell(step.problem)}**` : step.skipped ? `<br>skipped: ${cell(step.skipped)}` : ""} | ${firstChange(step)} | ${step.after === undefined ? "" : `${(step.after / 1000).toFixed(1)} s`} | ${step.controls?.length ?? ""} | [${step.picture}](${step.picture}) |`);
  }
  lines.push("", `First change is the time from the click or key to the first frame in which something on the screen had changed. Waited counts from the last click or key.${where.includes("Mac") ? " On the Mac both are rough: the screen is looked at every ± ms, and Waited includes the walk's own pictures and looking, up to a few seconds." : ""}`, "", "## What the model was asked", "");
  for (const [index, one] of asked.entries()) {
    lines.push(`${index + 1}. ${plural(one.messages, "message")}, ${plural(one.tools, "tool")}. Answered with ${one.reply}${one.planned ? "" : " (**not planned in the flow**)"}${one.stopped ? ", ended early by Stop or by the app" : ""}.${one.problem ? ` **${one.problem}.**` : ""}`);
  }
  if (asked.length === 0) lines.push("Nothing.");
  if (left) lines.push("", `**${plural(left, "planned reply").replace("replys", "replies")} never asked for.**`);
  if (logged.length) lines.push("", "## Warnings and errors the app logged", "", ...logged.map((line) => `- ${line}`));
  lines.push("", "## What was on the screen", "");
  for (const step of steps) {
    lines.push(`### ${step.index}. ${step.words}`, "", "To click or fill in:", ...(step.controls ?? []).map((control) => `- ${describe(control)}`), "", "To read:", ...(step.texts ?? []).map((text) => `- ${text}`), "");
  }
  return { text: `${lines.join("\n")}\n`, ok: !failed && complete && unknown.length === 0, verdict };
}
