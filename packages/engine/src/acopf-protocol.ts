import type {
  EngineErrorCode,
  SolveEvent,
  SolveResponse,
  StoppedSolve,
} from "./generated/api-types.js";

export type AcOpfWorkerRequest =
  | { type: "probe"; wasmUrl: string; operation?: "mc_opf" }
  | {
      type: "solve";
      operation?:
        | "acopf"
        | "mc_opf"
        | "ac_scenario_metrics"
        | "ac_scenario_solve"
        | "load_service"
        | "ac_dc";
      wasmUrl: string;
      moduleJson: string;
      requestJson: string;
      /** Set this for controlled solves. True also streams events. */
      progress?: boolean;
      everyIteration?: boolean;
    };

export type AcOpfWorkerResponse =
  | { type: "ready"; distribution?: 1 }
  | {
      type: "distribution";
      response:
        | import("./generated/dispatch-types.js").Inventory
        | import("./generated/dispatch-types.js").Report;
    }
  | { type: "result"; response: SolveResponse }
  | { type: "scenario_metrics"; response: import("./index.js").ScenarioMetrics }
  | { type: "scenario_solve"; response: SolveResponse; moduleJson: string }
  | {
      type: "service_result";
      response: import("./load-service.js").LoadServiceReport;
    }
  | { type: "stopped"; stopped: StoppedSolve }
  | { type: "progress"; event: SolveEvent }
  | { type: "joint_result"; response: import("./dc-grid.js").AcDcSolution }
  | {
      type: "error";
      message: string;
      failure?: import("./errors.js").EngineFailureContext;
      code?: EngineErrorCode;
    };

export function acWorkerOperation(request: AcOpfWorkerRequest): string {
  if (request.type === "probe")
    return request.operation === "mc_opf" ? "mc_opf_probe" : "ac_probe";
  return request.operation ?? "acopf";
}

/** The largest iteration limit POUNCE takes (its integer options are 32-bit). */
export const UNCAPPED_ITERATIONS = 2_147_483_647;

/** The solver log level the app asks for: phases, every iteration and the
 * verdict, shown under the result's Details. */
export const APP_PRINT_LEVEL = 5;

/** Older downloads can omit the app's default log and iteration budget.
 * Refuse any other choices that would change the requested solve. */
export function canUseLegacyAcOpf(request: Record<string, unknown>): boolean {
  if (request.opf_start || request.soft_limits || request.objective || request.limits)
    return false;
  return Object.entries(request.solver ?? {}).every(
    ([key, value]) =>
      (key === "max_iterations" && value === UNCAPPED_ITERATIONS) ||
      (key === "print_level" && value === APP_PRINT_LEVEL),
  );
}
