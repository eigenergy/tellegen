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
      wasmUrl: string;
      moduleJson: string;
      requestJson: string;
      /** Stream progress events (and checkpoints) while the solve runs. */
      progress?: boolean;
    };

export type AcOpfWorkerResponse =
  | { type: "ready" }
  | { type: "result"; response: SolveResponse }
  /** A solve its limits stopped, with the last point it reached. */
  | { type: "stopped"; stopped: StoppedSolve }
  /** One progress event; the call is still running. */
  | { type: "progress"; event: SolveEvent }
  | { type: "joint_result"; response: import("./dc-grid.js").AcDcSolution }
  | { type: "error"; message: string; code?: EngineErrorCode };
