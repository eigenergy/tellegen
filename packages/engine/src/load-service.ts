import type {
  Edits,
  FormulationId,
  SolveDiagnostic,
  SolveRequest,
} from "./generated/api-types.js";
import type { ResolvedSettings } from "./generated/settings-types.js";
import {
  engineError,
  failureError,
  interruption,
  workerEvidence,
} from "./errors.js";
import { isolatedEngineHost } from "./host.js";
import { parseApiResult } from "./result-validation.js";
import { assertEngineInputLength } from "./input-limit.js";
import { optimizeAcLoadService } from "./acopf.js";

export type LoadServicePolicy =
  { mode: "minimum_unserved" } | { mode: "priced"; cost_per_mwh: number };

export interface LoadServiceReport {
  formulation: FormulationId;
  policy: LoadServicePolicy;
  qualification:
    "minimum" | "economic_optimum" | "feasible_point" | "relaxation";
  requested_mw: number;
  served_mw: number;
  unserved_mw: number;
  lower_bound_mw?: number;
  buses: { bus: number; unserved_mw: number }[];
  diagnostics: SolveDiagnostic[];
  generation_cost_per_hour?: number;
  shedding_cost_per_hour?: number;
}

export type LoadServiceRequest = SolveRequest & {
  settings?: ResolvedSettings["effective"];
};

export async function optimizeLoadService(
  moduleJson: string,
  request: LoadServiceRequest,
  policy: LoadServicePolicy,
  signal?: AbortSignal,
): Promise<LoadServiceReport> {
  assertEngineInputLength(moduleJson.length);
  signal?.throwIfAborted();
  const host = isolatedEngineHost();
  const started = performance.now();
  const cancel = () =>
    host.cancel?.(
      interruption(signal, "load_service", started, "Diagnosis cancelled"),
    );
  signal?.addEventListener("abort", cancel, { once: true });
  try {
    const value = await host.call({
      op: "load_service",
      module_json: moduleJson,
      request: JSON.stringify(request),
      policy: JSON.stringify(policy),
    });
    const result = await parseApiResult<LoadServiceReport>(
      "load_service",
      value,
    ).catch((cause) => {
      throw failureError(cause, {
        kind: host.kind === "worker" ? "worker" : "engine",
        operation: "load_service",
        stage: "validate",
        evidence: workerEvidence(cause, started),
      });
    });
    signal?.throwIfAborted();
    return result;
  } finally {
    signal?.removeEventListener("abort", cancel);
    host.cancel?.(new Error("Diagnosis finished"));
  }
}

/** Reuse the accepted case settings and the optimizer matching its physics. */
export async function diagnoseLoadService(
  moduleJson: string,
  formulation: FormulationId,
  edits: Edits,
  settings: ResolvedSettings,
  acOpfWasmUrl: string | null,
  signal?: AbortSignal,
  policy: LoadServicePolicy = { mode: "minimum_unserved" },
): Promise<LoadServiceReport> {
  if (settings.calculation !== formulation)
    throw engineError(
      "The settings belong to a different calculation",
      "invalid_request",
    );
  const request = { formulation, edits, settings: settings.effective };
  if (formulation === "acopf" || formulation === "acpf") {
    if (!acOpfWasmUrl)
      throw engineError(
        "The nonlinear AC optimizer is unavailable in this browser build",
        "unsupported",
      );
    return optimizeAcLoadService(
      acOpfWasmUrl,
      moduleJson,
      request,
      policy,
      signal,
    );
  }
  return optimizeLoadService(moduleJson, request, policy, signal);
}
