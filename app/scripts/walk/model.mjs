/** The scripted model. `createModel` hands out the planned replies in order and streams them as an OpenAI-compatible
 * server does. The browser walk puts it behind the chat gateway; `serveModel` runs it as a local server for the real app. */
import { createServer } from "node:http";

export const MODEL_ID = "stand-in-model";
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** How long until the first word and between words, in ms: a quick cloud model, and a small computer. */
const PACE = { normal: { first: 500, word: 25 }, slow: { first: 6000, word: 250 } };

const textOf = (content) =>
  typeof content === "string" ? content : (content ?? []).map((part) => part.text ?? "").join(" ");

export function createModel(replies) {
  const planned = [...replies];
  /** What the app asked and what it got, for the report. */
  const asked = [];

  function next(body) {
    const messages = body.messages ?? [];
    const last = messages.at(-1) ?? {};
    // After an answer the app has a local model read the chat ahead, for one token. That is no question of the person's.
    if (body.max_tokens === 1) return { say: "." };
    const plan = planned.shift();
    const reply = plan ?? { say: last.role === "tool" ? "Done." : `The flow has no reply left, so this is the stand-in's own. You wrote: ${textOf(last.content).slice(-200)}` };
    asked.push({
      planned: Boolean(plan),
      reply: Object.keys(reply).join(", "),
      lastRole: last.role,
      messages: messages.length,
      tools: (body.tools ?? []).length,
      // Only for walk.json: whether a memory or an instruction from the settings got here.
      system: textOf(messages.find((message) => message.role === "system")?.content),
      // Whether the attached file reached the model is part of what a walk checks.
      sent: textOf([...messages].reverse().find((message) => message.role === "user")?.content).slice(-1500),
    });
    if (reply.call && !(body.tools ?? []).some((tool) => tool.function?.name === reply.call.name)) {
      asked.at(-1).problem = `the app offered no tool ${reply.call.name}, only: ${(body.tools ?? []).map((tool) => tool.function?.name).join(", ") || "none"}`;
    }
    return { ...reply, record: asked.at(-1), whole: body.stream === false };
  }

  /** Writes `reply` as server-sent events. Ends early when the reader leaves, as after Stop. */
  async function stream(reply, response) {
    const record = reply.record;
    const pace = PACE[reply.slow ? "slow" : "normal"];
    let gone = false;
    response.on("close", () => {
      gone = !response.writableEnded;
      if (gone && record) record.stopped = true;
    });
    const send = (delta, finish = null, more = {}) =>
      response.write(`data: ${JSON.stringify({ id: "walk", object: "chat.completion.chunk", model: MODEL_ID, choices: [{ index: 0, delta, finish_reason: finish }], ...more })}\n\n`);
    if (reply.whole) {
      await sleep(pace.first);
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ object: "chat.completion", model: MODEL_ID, choices: [{ index: 0, message: { role: "assistant", content: reply.say ?? "" }, finish_reason: "stop" }] }));
      if (record) record.told = true;
      return;
    }
    response.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
    response.flushHeaders();
    let words = 0;
    await sleep(pace.first);
    for (const [field, value] of [["reasoning_content", reply.think], ["content", reply.say]]) {
      for (const word of value?.match(/\s*\S+\s*/g) ?? []) {
        if (gone) return;
        send({ [field]: word });
        words += 1;
        await sleep(pace.word);
      }
    }
    if (gone) return;
    if (reply.call) send({ tool_calls: [{ index: 0, id: `call_${asked.length}`, type: "function", function: { name: reply.call.name, arguments: JSON.stringify(reply.call.args) } }] });
    const used = reply.full ? 122_000 : 900;
    send({}, reply.call ? "tool_calls" : "stop", { usage: { prompt_tokens: used, completion_tokens: words, total_tokens: used + words } });
    response.end("data: [DONE]\n\n");
    if (record) record.told = true;
  }

  return { next, stream, asked, left: () => planned.length };
}

export async function readBody(request) {
  const parts = [];
  for await (const part of request) parts.push(part);
  return parts.length ? JSON.parse(Buffer.concat(parts).toString("utf8")) : {};
}

/** The model as the local server LM Studio would be, on its port, so the app finds it by itself. */
export async function serveModel(replies, port = 1234) {
  const model = createModel(replies);
  const server = createServer(async (request, response) => {
    const json = (status, body) => response.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(body));
    if (request.url === "/walk/asked") return json(200, model.asked);
    if (request.method === "GET" && request.url.endsWith("/models")) return json(200, { object: "list", data: [{ id: MODEL_ID, object: "model", type: "vlm", state: "loaded", max_context_length: 128_000, loaded_context_length: 128_000, capabilities: ["tool_use"] }] });
    if (!request.url.endsWith("/chat/completions")) return json(404, { error: { message: "not here" } });
    const reply = model.next(await readBody(request));
    if (reply.fail) return json(reply.fail, { error: { message: "The stand-in was told to fail." } });
    await model.stream(reply, response);
  });
  await new Promise((resolve, reject) => server.once("error", reject).listen(port, "127.0.0.1", resolve));
  return { model, close: () => server.close() };
}
