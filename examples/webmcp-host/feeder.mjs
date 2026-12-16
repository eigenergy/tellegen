import { documentModelContext, registerTellegenHost } from "@tellegen/webmcp";

// Public synthetic network. Bus 1 supplies two radial loads without losses.
// Each line carries the demand of its downstream bus.
const lines = [
  { id: "1-2", demand: 12, rating: 20 },
  { id: "1-3", demand: 18, rating: 25 },
];

export function registerFeeder(context, currentGrant, signal) {
  return registerTellegenHost(context, {
    signal,
    authorize: () => currentGrant(),
    builtins: ["inspect_case"],
    adapter: {
      inspectCase: () => ({
        case_id: "public-feeder",
        revision: "base",
        demand_mw: lines.reduce((total, line) => total + line.demand, 0),
        line_ids: lines.map((line) => line.id),
      }),
    },
    customTools: [
      {
        name: "line_margin",
        description:
          "Report remaining line capacity in MW on the public feeder.",
        annotations: { readOnlyHint: true },
        inputSchema: {
          type: "object",
          additionalProperties: false,
          required: ["line_id"],
          properties: {
            line_id: { type: "string", enum: lines.map((line) => line.id) },
          },
        },
        dataSchema: {
          type: "object",
          additionalProperties: false,
          required: ["margin_mw"],
          properties: { margin_mw: { type: "number" } },
        },
        run({ line_id }, signal) {
          signal.throwIfAborted();
          const line = lines.find((line) => line.id === line_id);
          return { margin_mw: line.rating - line.demand };
        },
      },
    ],
  });
}

export function attachFeeder(page, button, status) {
  let visible = false;
  async function show() {
    if (visible) return;
    visible = true;
    const lifecycle = new AbortController();
    let grant = null;
    page.addEventListener(
      "pagehide",
      () => {
        visible = false;
        grant?.abort();
        grant = null;
        lifecycle.abort();
        button.onclick = null;
        button.disabled = true;
        button.textContent = "Allow access";
        status.value = "Access off";
      },
      { once: true },
    );
    try {
      const context = documentModelContext(page.document);
      const handle = await registerFeeder(
        context,
        () => grant?.signal ?? false,
        lifecycle.signal,
      );
      if (lifecycle.signal.aborted) return;
      button.disabled = !handle.supported;
      status.value = handle.supported
        ? "Access off"
        : "WebMCP unavailable in this browser";
      if (handle.supported)
        button.onclick = () => {
          grant?.abort();
          grant = grant ? null : new AbortController();
          button.textContent = grant ? "Revoke access" : "Allow access";
          status.value = grant ? handle.toolNames.join(", ") : "Access off";
        };
    } catch {
      if (!lifecycle.signal.aborted)
        status.value = "The browser refused to register the tools.";
    }
  }
  page.addEventListener("pageshow", (event) => {
    if (event.persisted) void show();
  });
  return show();
}
