import type {
  EngineErrorCode,
  SolveEvent,
  SolveResponse,
  StoppedSolve,
} from "./generated/api-types.js";

export type AcOpfWorkerRequest =
  | { type: "probe"; wasmUrl: string }
  | {
      type: "solve";
      operation?:
        | "acopf"
        | "ac_scenario_metrics"
        | "ac_scenario_solve"
        | "load_service"
        | "ac_dc";
      wasmUrl: string;
      moduleJson: string;
      requestJson: string;
      /** Set this for controlled solves. True also streams events. */
      progress?: boolean;
    };

export type AcOpfWorkerResponse =
  | { type: "ready" }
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
  return request.type === "probe" ? "ac_probe" : (request.operation ?? "acopf");
}
