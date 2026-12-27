/** Reads a flow: a title, a few settings, what the model answers, and the steps a person takes. */

const COUNT = { first: 0, "2nd": 1, "3rd": 2, "4th": 3, last: -1 };
const TEXT = String.raw`("(?:[^"\\]|\\.)*")`;
const step = (pattern) => new RegExp(`^${pattern.replaceAll("TEXT", TEXT)}$`, "i");
const text = (quoted) => (quoted === undefined ? undefined : JSON.parse(quoted));
const seconds = (value, otherwise) => (value === undefined ? otherwise : Number(value)) * 1000;

/** Each step a flow can hold: how it is written, and what it becomes. */
const STEPS = [
  ['click [first|last|2nd|3rd|4th] "Name" if it is there', step("click (?:(first|last|2nd|3rd|4th) )?TEXT if it is there"), (nth, name) => ({ do: "click", nth: COUNT[nth?.toLowerCase()], name: text(name), maybe: true })],
  ['click [first|last|2nd|3rd|4th] "Name" [and choose "file"]', step("click (?:(first|last|2nd|3rd|4th) )?TEXT(?: and choose TEXT)?"), (nth, name, file) => ({ do: "click", nth: COUNT[nth?.toLowerCase()], name: text(name), file: text(file) })],
  ['hover [first|last|2nd|3rd|4th] "Text"', step("hover (?:(first|last|2nd|3rd|4th) )?TEXT"), (nth, name) => ({ do: "hover", nth: COUNT[nth?.toLowerCase()], name: text(name) })],
  ['type "Text" [into "Field"]', step("type TEXT(?: into TEXT)?"), (value, field) => ({ do: "type", text: text(value), field: text(field) })],
  ['replace with "Text" [into "Field"]', step("replace with TEXT(?: into TEXT)?"), (value, field) => ({ do: "type", text: text(value), field: text(field), replace: true })],
  ['drop "file"', step("drop TEXT"), (file) => ({ do: "drop", file: text(file) })],
  ["press Enter (or Escape, Tab, Shift+Enter, Mod+k ...)", step("press (\\S+)"), (key) => ({ do: "press", key })],
  ["scroll up / scroll down", step("scroll (up|down)"), (to) => ({ do: "scroll", to: to.toLowerCase() })],
  ["wait for the answer [up to 60 seconds]", step("wait for the answer(?: up to ([\\d.]+) seconds?)?"), (limit) => ({ do: "answer", limit: seconds(limit, 60) })],
  ['wait for "Text" [or "Other text"] [up to 60 seconds]', step("wait for TEXT(?: or TEXT)?(?: up to ([\\d.]+) seconds?)?"), (value, other, limit) => ({ do: "wait", text: text(value), other: text(other), limit: seconds(limit, 30) })],
  ["wait 2 seconds", step("wait ([\\d.]+) seconds?"), (value) => ({ do: "pause", ms: seconds(value) })],
  ['see "Text"', step("see TEXT"), (value) => ({ do: "see", text: text(value) })],
  ['don\'t see "Text"', step("don't see TEXT"), (value) => ({ do: "see", text: text(value), not: true })],
  ["look", step("look"), () => ({ do: "look" })],
  ["come back", step("come back"), () => ({ do: "back" })],
  ["restart", step("restart"), () => ({ do: "restart" })],
];

/** One planned reply, where `nearly full` says the chat has almost used up the model's room: `slowly think "…" say "…" call tool {…}`, `draw "…"` or `fail 429`. */
function readReply(line) {
  const reply = {};
  let rest = line.trim();
  const take = (pattern) => {
    const hit = rest.match(pattern);
    if (hit) rest = rest.slice(hit[0].length).trim();
    return hit;
  };
  if (take(/^slowly\b/i)) reply.slow = true;
  if (take(/^nearly full\b/i)) reply.full = true;
  const failed = take(/^fail (\d{3})/i);
  if (failed) reply.fail = Number(failed[1]);
  const think = take(new RegExp(`^think ${TEXT}`, "i"));
  if (think) reply.think = text(think[1]);
  const say = take(new RegExp(`^say ${TEXT}`, "i"));
  if (say) reply.say = text(say[1]);
  const draw = take(new RegExp(`^draw ${TEXT}`, "i"));
  if (draw) reply.call = { name: "generate_image", args: { prompt: text(draw[1]) } };
  const call = take(/^call (\w+) (\{.*\})$/i);
  if (call) reply.call = { name: call[1], args: JSON.parse(call[2]) };
  if (rest || Object.keys(reply).length === 0) throw new Error(`can't read "${rest || line}"`);
  return reply;
}

export function readFlow(source) {
  const flow = { title: "", start: "ready", size: { width: 1280, height: 800 }, replies: [], steps: [] };
  source.split(/\r?\n/).forEach((raw, index) => {
    const line = raw.trim();
    const wrong = (why) => new Error(`Line ${index + 1}: ${why}\n  ${line}`);
    if (!line || line.startsWith("//")) return;
    try {
      const setting = line.match(/^(start|size|model):\s*(.+)$/i);
      if (line.startsWith("# ")) flow.title = line.slice(2);
      else if (setting?.[1].toLowerCase() === "model") flow.replies.push(readReply(setting[2]));
      else if (setting?.[1].toLowerCase() === "start") {
        if (!["ready", "cloud", "fresh", "bare"].includes(setting[2])) throw new Error("start is ready, cloud, fresh or bare");
        flow.start = setting[2];
      } else if (setting) {
        const [, width, height] = setting[2].match(/^(\d+)x(\d+)$/) ?? [];
        if (!width) throw new Error("size looks like 1280x800");
        flow.size = { width: Number(width), height: Number(height) };
      } else if (line.startsWith("- ")) {
        const words = line.slice(2).trim();
        const kind = STEPS.find(([, pattern]) => pattern.test(words));
        if (!kind) throw new Error(`no such step. Steps are:\n${STEPS.map(([how]) => `    - ${how}`).join("\n")}`);
        flow.steps.push({ words, ...kind[2](...words.match(kind[1]).slice(1)) });
      } else throw new Error('a line starts with "- ", "# ", "//", "start:", "size:" or "model:"');
    } catch (error) {
      throw wrong(error.message);
    }
  });
  if (!flow.title) throw new Error('The first line is the title: "# What the person wants to do"');
  if (flow.steps.length === 0) throw new Error('A flow needs steps, such as: - click "New chat"');
  return flow;
}
