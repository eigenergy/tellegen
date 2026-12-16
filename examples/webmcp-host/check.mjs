import { schemaErrors } from "@tellegen/webmcp";
import { attachFeeder, registerFeeder } from "./feeder.mjs";
import assert from "node:assert/strict";

const tools = new Map();
const context = {
  async registerTool(tool, { signal }) {
    if (tools.has(tool.name)) throw new Error("Duplicate registration");
    tools.set(tool.name, tool);
    signal.addEventListener("abort", () => tools.delete(tool.name), {
      once: true,
    });
  },
};

let grant = null;
const host = await registerFeeder(context, () => grant?.signal ?? false);
const inspect = tools.get("inspect_case");
const margin = tools.get("line_margin");

async function check(tool, args, key, expected) {
  const result = await tool.execute(args);
  const value = result.ok ? result.data[key] : result.error.code;
  if (schemaErrors(tool.outputSchema, result).length || value !== expected)
    throw new Error(`Unexpected ${tool.name} result ${JSON.stringify(result)}`);
}

await check(inspect, {}, null, "APPROVAL_REQUIRED");
grant = new AbortController();
await check(inspect, {}, "demand_mw", 30);
await check(margin, { line_id: "1-3" }, "margin_mw", 7);
await check(margin, { line_id: "1-4" }, null, "INVALID_INPUT");
grant.abort();
await check(margin, { line_id: "1-2" }, null, "APPROVAL_REQUIRED");
host.dispose();
if (tools.size) throw new Error("Leaked registration");
grant = new AbortController();
await check(inspect, {}, null, "CANCELLED");

const page = Object.assign(new EventTarget(), {
  document: { modelContext: context },
});
const button = { disabled: true, textContent: "Allow access" };
const status = {};
await attachFeeder(page, button, status);
for (let i = 0; i < 2; i++) {
  const before = tools.get("inspect_case");
  await check(before, {}, null, "APPROVAL_REQUIRED");
  button.onclick();
  await check(before, {}, "demand_mw", 30);
  page.dispatchEvent(new Event("pagehide"));
  assert.equal(tools.size, 0);
  assert.equal(status.value, "Access off");
  assert.equal(button.disabled, true);
  assert.equal(button.textContent, "Allow access");
  page.dispatchEvent(Object.assign(new Event("pageshow"), { persisted: true }));
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(tools.size, 2);
  assert.equal(button.disabled, false);
  await check(before, {}, null, "CANCELLED");
  await check(tools.get("inspect_case"), {}, null, "APPROVAL_REQUIRED");
}
page.dispatchEvent(new Event("pagehide"));
assert.equal(tools.size, 0);
console.log("Public feeder checks passed.");
