import { validateApiResult } from "./result-validation.js";
import type {
  ChannelId,
  Inventory,
  Report,
} from "./generated/dispatch-types.js";
import type { McOpfRequest } from "./mc-opf.js";

function key(target: ChannelId) {
  if (!Number.isSafeInteger(target.channel))
    throw new Error("Invalid channel index");
  return JSON.stringify([target.kind, target.device, target.channel]);
}

/** The generated schema checks fields and types. Also check correspondence
 * with the request and the qualification of any prices. */
export async function validateDispatch(
  reply: Inventory | Report,
  request: McOpfRequest | { calculation: "inspect" },
) {
  const inspecting = request.calculation === "inspect";
  await validateApiResult(
    inspecting ? "dispatch_inventory" : "dispatch_report",
    reply,
  );
  if (reply.calculation !== request.calculation)
    throw new Error("Distribution OPF calculation mismatch");
  const rows =
    reply.calculation === "inspect" ? reply.channels : reply.setpoints;
  const ids = new Set(rows.map((row) => key(row.target)));
  if (ids.size !== rows.length) throw new Error("Duplicate dispatch channel");
  if (reply.calculation === "inspect" || request.calculation === "inspect")
    return;
  const linear = request.calculation === "mc_linear_opf";
  const stopped = reply.status === "stopped";
  const invalid = (detail: string): never => {
    throw new Error(`Invalid distribution OPF report. ${detail}`);
  };
  if (
    reply.objective === "auto" ||
    (request.dispatch?.objective &&
      request.dispatch.objective !== "auto" &&
      request.dispatch.objective !== reply.objective)
  )
    invalid("Unexpected objective");
  if (
    (linear &&
      (reply.status !== "linear_estimate" ||
        reply.point.method !== "lin_dist3_flow" ||
        reply.reference === null ||
        reply.start !== null ||
        reply.marginal_status !== null)) ||
    (!linear &&
      (reply.status === "linear_estimate" ||
        reply.point.method !== "ivr" ||
        reply.reference !== null ||
        reply.start !== (request.options?.start ?? "case")))
  )
    invalid("Inconsistent formulation or starting point");
  for (const [point, error] of [
    [reply.baseline, reply.baseline_error],
    [reply.checked, reply.check_error],
  ] as const) {
    if (
      (point === null) === (error === null) ||
      (point && point.method !== "power_flow" && point.method !== "fixed_ivr")
    )
      invalid("Expected an AC measurement or its error");
  }
  if (
    stopped !== (reply.stop_reason !== null) ||
    stopped !== (reply.objective_value === null) ||
    (stopped && (reply.checked !== null || reply.marginal_status !== null))
  )
    invalid("Inconsistent stop or verification status");
  if (
    !linear &&
    reply.marginal_status !== null &&
    !request.options?.options?.collect_duals
  )
    invalid("Unexpected multiplier report");
  const requested = new Map(
    (request.dispatch?.controls ?? []).map((c) => [key(c.target), c]),
  );
  for (const item of reply.setpoints) {
    const id = key(item.target);
    const selected = requested.get(id);
    if (
      !item.bounds_w.every(
        (v, i) => v === (selected?.active_w[i] ?? item.baseline_w),
      ) ||
      !item.bounds_var.every(
        (v, i) => v === (selected?.reactive_var[i] ?? item.baseline_var),
      )
    )
      invalid("Changed channel limits");
    requested.delete(id);
  }
  if (requested.size) invalid("Missing controlled channel");
  let hidden = 0,
    unchecked = 0;
  for (const group of [
    reply.analysis.device_bounds,
    reply.analysis.network_limits,
  ]) {
    for (const row of group) {
      if (
        row.marginal !== null &&
        (row.state === "not_enforced" ||
          (!linear && reply.marginal_status !== "conditional"))
      )
        invalid("Unqualified marginal");
      if (row.checked === null) unchecked++;
      if (row.hidden_violation) hidden++;
      if (
        (row.checked !== null && !reply.checked) ||
        (row.checked === null && row.checked_violation) ||
        (row.hidden_violation &&
          (!row.checked_violation ||
            row.state === "not_enforced" ||
            row.state === "violated"))
      )
        invalid("Inconsistent AC violation flag");
    }
  }
  if (
    hidden !== reply.analysis.hidden_violations ||
    unchecked !== reply.analysis.unchecked_limits
  )
    invalid("Invalid limit totals");
}
