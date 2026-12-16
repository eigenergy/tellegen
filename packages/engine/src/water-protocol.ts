/** Messages between the page and the experimental water worker. */

export type WaterWorkerRequest =
  | { type: "probe"; wasmUrl: string; control?: boolean }
  | { type: "call"; wasmUrl: string; op: string; args: unknown };

export type WaterWorkerResponse =
  | { type: "ready"; controlVersion?: number }
  /** One progress report (a `tellegen_water::Progress`, as JSON) from the
   * call still running. */
  | { type: "progress"; report: string }
  | { type: "result"; value: unknown }
  | { type: "error"; message: string };
