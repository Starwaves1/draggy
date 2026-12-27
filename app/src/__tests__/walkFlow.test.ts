// @vitest-environment node
import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
// @ts-expect-error plain script, no types
import { readFlow } from "../../scripts/walk/flow.mjs";

/** How a walk's flow file is read: what a tester writes, and what they are told when a line is wrong. */

const steps = (...lines: string[]) => readFlow(["# Title", ...lines.map((line) => `- ${line}`)].join("\n")).steps;

describe("a flow file", () => {
  it("reads clicks, files, fields and waits", () => {
    expect(steps('click last "Edit"', 'click "Add files" and choose "a.txt"', 'type "Say \\"hi\\"" into "Ask anything"', "wait for the answer up to 90 seconds", 'don\'t see "Error"')).toMatchObject([
      { do: "click", nth: -1, name: "Edit" },
      { do: "click", name: "Add files", file: "a.txt" },
      { do: "type", text: 'Say "hi"', field: "Ask anything" },
      { do: "answer", limit: 90_000 },
      { do: "see", text: "Error", not: true },
    ]);
  });

  it("reads steps that allow for two outcomes", () => {
    expect(steps('wait for "Done" or "Skip" up to 5 seconds', 'click last "Skip" if it is there', 'wait for "Done"')).toMatchObject([
      { do: "wait", text: "Done", other: "Skip", limit: 5000 },
      { do: "click", name: "Skip", nth: -1, maybe: true },
      { do: "wait", text: "Done", other: undefined, limit: 30_000 },
    ]);
  });

  it("reads what the model answers", () => {
    const { replies } = readFlow('# Title\nmodel: slowly think "Hm" say "Yes"\nmodel: call read_file {"path":"a"}\nmodel: fail 429\n- look');
    expect(replies).toEqual([{ slow: true, think: "Hm", say: "Yes" }, { call: { name: "read_file", args: { path: "a" } } }, { fail: 429 }]);
  });

  it("names the line it can't read and lists the steps", () => {
    expect(() => readFlow('# Title\n- look\n- klick "Send"')).toThrow(/Line 3: no such step[\s\S]*- click /);
  });

  it("refuses a flow without a title or steps", () => {
    expect(() => readFlow("- look")).toThrow(/title/);
    expect(() => readFlow("# Title")).toThrow(/steps/);
  });

  const folder = new URL("../../scripts/walk/flows/", import.meta.url);
  it.each(readdirSync(folder).filter((name) => name.endsWith(".flow")))("can read the example %s", (name) => {
    expect(readFlow(readFileSync(new URL(name, folder), "utf8")).steps.length).toBeGreaterThan(3);
  });
});
