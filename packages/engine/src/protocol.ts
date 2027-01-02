/** The engine call protocol: one request shape shared by the worker host
 * (postMessage) and the main-thread host (direct dispatch), so a request built
 * once runs on either side. Payloads are the wasm surface's own JSON strings
 * (or raw display bytes, or numeric arrays and synthetic previews that cross
 * as transferable typed arrays); the typed translation stays in index.ts.
 * Study and session handles are allocated by the caller, which keeps them
 * valid when pending requests replay against the other host. */

import type { EngineErrorCode } from "./generated/api-types.js";
import type {
  WasmBalancedInput,
  WasmCaseCollection,
  WasmDistributionSession,
  WasmMcInput,
  WasmMcPfSession,
  WasmMcSimulation,
  WasmModule,
  WasmRetainedBalancedIngest,
  WasmRetainedIngest,
  WasmStudy,
  WasmSynthSession,
} from "./module.js";

export type EngineRequest =
  | { op: "collection_supported" }
  | { op: "collection_zip"; collection: number; name: string; bytes: Uint8Array }
  | { op: "collection_files"; collection: number; name: string; names: string; offsets: Uint32Array; bytes: Uint8Array }
  | { op: "collection_nested"; collection: number; parent: number; member: string }
  | { op: "collection_ingest"; collection: number; selection: string }
  | { op: "collection_original"; collection: number }
  | { op: "collection_source"; collection: number; selection: string; scope: "selected" | "project" }
  | { op: "collection_free"; collection: number }
  | { op: "preload" }
  | { op: "solve_dc_grid"; input_json: string }
  | {
      op: "solve_ac_dc";
      module_json: string;
      formulation: string;
      automatic_regulators: boolean;
    }
  | { op: "solve_regulated"; module_json: string }
  | { op: "settings_describe" }
  | { op: "settings_resolve"; request: string }
  | { op: "settings_calculate"; request: string }
  | { op: "export_network_case"; module_json: string; edits: string; format: string; settings?: string }
  | { op: "load_service"; module_json: string; request: string; policy: string }
  | { op: "study_scenario"; study: number; edits: string }
  | { op: "saved_document_restore"; document: string }
  | { op: "saved_document_put"; id_key: string; kind: string; text: string }
  | { op: "saved_document_finish" }
  | { op: "saved_document_open"; source: "create" | "bundle"; text: string }
  | { op: "saved_document_run"; request: string }
  | { op: "saved_document_manifest" }
  | { op: "saved_document_close" }
  | { op: "saved_document_artifact"; key: string }
  | { op: "study_document_create"; request: string }
  | { op: "study_document_import"; bundle: string }
  | { op: "study_document_run"; bundle: string; request: string }
  | { op: "classify_json"; bytes: Uint8Array }
  /** With `input`, a multiconductor module stays in the engine under that
   * handle and the payload carries no `module_json`. */
  | { op: "ingest_json_drop"; bytes: Uint8Array; input?: number }
  /** With `input`, a balanced module stays in the engine under that handle
   * and the payload carries no `module_json`. */
  | { op: "ingest_case"; bytes: Uint8Array; format: string; layer?: string; input?: number }
  | { op: "balanced_input_apply_geo"; input: number; output: number; layer: string }
  | { op: "balanced_input_apply_layout"; input: number; output: number; coords: string; kind: string }
  | { op: "balanced_input_apply_display_geo"; input: number; output: number; bytes: Uint8Array }
  | { op: "balanced_input_extract_geo"; input: number }
  | { op: "balanced_input_module_json"; input: number }
  | { op: "balanced_input_free"; input: number }
  | { op: "ingest_dist_case"; text: string; format: string }
  | {
      op: "ingest_dist_case_bytes";
      bytes: Uint8Array;
      format: string;
      input?: number;
    }
  | { op: "parse_display"; bytes: Uint8Array; format: string }
  | { op: "parse_geo"; bytes: Uint8Array; hint: string }
  | { op: "apply_geo"; module_json: string; layer: string }
  | { op: "apply_layout"; module_json: string; coords: string; kind: string }
  | { op: "extract_geo"; module_json: string }
  | { op: "mc_schematic_layout"; graph_json: string; options_json: string }
  | { op: "tx_schematic_layout"; input_json: string; options_json: string }
  | { op: "apply_display_geo"; module_json: string; bytes: Uint8Array }
  | { op: "capabilities" }
  | { op: "solve_module"; module_json: string; request: string }
  | { op: "solve_mc_bmopf"; text: string; options: string }
  | { op: "prepare_mc_fixed_controls"; module_json: string }
  | { op: "prepare_mc_energized_network"; module_json: string }
  | { op: "solve_mc_module"; module_json: string; options: string }
  | {
      op: "solve_mc_study";
      module_json: string;
      study_id: string;
      study_title: string;
      options: string;
    }
  | { op: "replay_mc_study"; snapshot: string }
  | { op: "apply_mc_study_geo"; snapshot: string; layer: string }
  | {
      op: "mc_pf_session_new";
      session: number;
      module_json: string;
      options: string;
    }
  | {
      op: "mc_pf_session_from_input";
      session: number;
      input: number;
      options: string;
    }
  | { op: "mc_pf_session_input"; session: number; input: number }
  | { op: "mc_input_prepare_energized"; input: number; output: number }
  | { op: "mc_dist_export"; input: number | string; format: string; options: string }
  | { op: "mc_input_module_json"; input: number }
  | { op: "mc_input_free"; input: number }
  | { op: "mc_pf_session_result"; session: number }
  | { op: "mc_pf_session_result_tables"; session: number }
  | { op: "mc_pf_session_summary"; session: number }
  | { op: "mc_pf_session_detail"; session: number; query: string }
  | { op: "mc_pf_session_terminal_ids"; session: number }
  | { op: "mc_pf_session_terminal_voltages"; session: number }
  | { op: "mc_pf_session_terminal_currents"; session: number }
  | { op: "mc_pf_session_profile"; session: number; cold: boolean }
  | { op: "mc_pf_session_materialization_count"; session: number }
  | { op: "mc_pf_session_load_branches"; session: number }
  | { op: "mc_pf_session_replace_load_powers"; session: number; edits: string }
  | { op: "mc_pf_session_input_module"; session: number }
  | {
      op: "mc_pf_session_snapshot";
      session: number;
      study_id: string;
      study_title: string;
    }
  | { op: "mc_pf_session_free"; session: number }
  | {
      op: "mc_simulation_new";
      simulation: number;
      names: string;
      offsets: Uint32Array;
      bytes: Uint8Array;
      main: string;
      request: string;
    }
  | {
      op: "mc_simulation_advance";
      simulation: number;
      max_steps: number;
      budget_ms: number;
    }
  | { op: "mc_simulation_free"; simulation: number }
  | { op: "memory_stats" }
  | { op: "reset_peak_memory" }
  | {
      op: "study_new";
      settings?: string;
      study: number;
      module_json: string;
      formulation: string;
    }
  | {
      op: "study_from_input";
      settings?: string;
      study: number;
      input: number;
      formulation: string;
    }
  | {
      op: "study_replace_edits";
      study: number;
      edits: string;
      sensitivities: string;
    }
  | { op: "study_preview"; study: number; edits: string; operands: string }
  | { op: "study_demand_sensitivity"; study: number; bus: number }
  | { op: "study_solution"; study: number }
  | { op: "study_ac_pf_q_limits"; study: number }
  | { op: "study_plan"; study: number; spec: string }
  | { op: "study_save_module"; study: number }
  | { op: "study_save_instance_module"; study: number }
  | { op: "study_save_solution_module"; study: number }
  | { op: "study_export"; study: number; format: string }
  | { op: "study_apply_geo"; study: number; layer: string }
  | { op: "study_free"; study: number }
  | {
      op: "distribution_session_new";
      session: number;
      request: string;
      osm: string;
      upstream?: string;
    }
  | { op: "distribution_session_advance"; session: number }
  | { op: "distribution_session_report"; session: number }
  | {
      op: "distribution_session_feeder";
      session: number;
      feeder: number;
      demand: string;
      input: number;
    }
  | { op: "distribution_session_free"; session: number }
  | { op: "synth_load_places"; bytes: Uint8Array }
  | { op: "synth_overpass_queries"; request: string }
  | {
      op: "synth_session_new";
      session: number;
      request: string;
      osm: string | null;
    }
  | { op: "synth_session_advance"; session: number }
  | { op: "synth_session_preview"; session: number }
  | { op: "synth_session_report"; session: number }
  | { op: "synth_session_module"; session: number }
  | { op: "synth_session_ingest"; session: number }
  /** The ingest payload without `module_json`. */
  | { op: "synth_session_ingest_view"; session: number }
  | { op: "synth_session_export_gridfm"; session: number }
  | { op: "synth_session_free"; session: number }
  | { op: "synth_generate"; request: string; osm: string | null };

export type WorkerRequest =
  | (EngineRequest & { id: number })
  | { op: "cancel_study_operation"; id: number };

/** A synthetic generation preview as flat arrays for binary map layers: bus
 * `[lon, lat]` pairs, kinds (0 load, 1 substation, 2 generator, 3 converter)
 * and kV in bus order (bus id = index + 1); concatenated branch route points,
 * the point index where each route starts (one entry more than there are
 * branches), and branch kV. */
export interface SynthPreviewValue {
  kind: "synth_preview";
  busPositions: Float64Array;
  busKinds: Uint8Array;
  busKv: Float32Array;
  branchPositions: Float64Array;
  branchStartIndices: Uint32Array;
  branchKv: Float32Array;
}

/** A complete multiconductor result as the engine packs its columns: counts
 * (iterations, terminals, ports, source reactions), the names as a JSON array,
 * and one index and one value array in the order `McPfResultBuffers`
 * documents. `index.ts` unpacks it into `McPfResultTables`. */
export interface McPfResultBuffersValue {
  kind: "mc_pf_result_buffers";
  metadata: string;
  counts: Uint32Array;
  strings: string;
  indices: Uint32Array;
  values: Float64Array;
}

/** The steps one batch of a time simulation completed, one row after another,
 * and its progress as JSON. */
export interface McSimulationBatchValue {
  kind: "mc_simulation_batch";
  progress: string;
  rows: Float64Array;
}

export interface DistExportValue {
  kind: "mc_dist_export";
  metadata: string;
  files: Uint8Array[];
}

/** One engine answer: wasm JSON text, nothing, a numeric array, a synthetic
 * preview, or packed result columns. */
export type EngineValue =
  string | null | Float64Array | Uint8Array | SynthPreviewValue | McPfResultBuffersValue
  | McSimulationBatchValue | DistExportValue;

/** The buffers an answer moves to the caller instead of copying. */
export function transferables(value: EngineValue): Transferable[] {
  if (value instanceof Float64Array || value instanceof Uint8Array) return [value.buffer];
  if (value && typeof value === "object" && value.kind === "mc_dist_export") {
    return value.files.map((bytes) => bytes.buffer);
  }
  if (value && typeof value === "object" && value.kind === "mc_simulation_batch") {
    return [value.rows.buffer];
  }
  if (
    value !== null &&
    typeof value === "object" &&
    value.kind === "mc_pf_result_buffers"
  ) {
    return [value.counts.buffer, value.indices.buffer, value.values.buffer];
  }
  if (
    value !== null &&
    typeof value === "object" &&
    value.kind === "synth_preview"
  ) {
    return [
      value.busPositions.buffer,
      value.busKinds.buffer,
      value.busKv.buffer,
      value.branchPositions.buffer,
      value.branchStartIndices.buffer,
      value.branchKv.buffer,
    ];
  }
  return [];
}

export type WorkerResponse =
  /** The script can accept calls. If the worker crashes during its first solve,
   * the host reports the failure to the caller. */
  | { type: "ready" }
  /** `worker_ms` is the time the worker spent running the request, so a
   * caller can separate engine time from transfer and parsing. `received_at`
   * and `posted_at` are when the worker took the request and posted this
   * answer, in milliseconds since the Unix epoch
   * (`performance.timeOrigin + performance.now()`), so a benchmark can time
   * each copy between the threads. */
  | {
      id: number;
      ok: true;
      value: EngineValue;
      worker_ms?: number;
      received_at?: number;
      posted_at?: number;
    }
  /** `fatal` marks an error the wasm instance cannot be trusted after — a trap
   * leaves linear memory, the allocator, and every live Study undefined. The
   * host tears the worker down rather than serving the next request from it. */
  | {
      id: number;
      ok: false;
      error: string;
      failure?: import("./errors.js").EngineFailureContext;
      /** The engine's error code, when the thrown error carried one. */
      code?: EngineErrorCode;
      fatal?: boolean;
    };

/** @internal Keep wasm-bindgen handles out of the public request types. */
export interface EngineHandles {
  savedLoader?: WasmModule["SavedStudyLoader"]["prototype"];
  savedDocument?: WasmModule["SavedStudySession"]["prototype"];
  collections: Map<number, WasmCaseCollection>;
  studies: Map<number, WasmStudy>;
  /** Parsed balanced modules kept for geo updates and studies. */
  balancedInputs: Map<number, WasmBalancedInput>;
  mcPfSessions: Map<number, WasmMcPfSession>;
  mcSimulations: Map<number, WasmMcSimulation>;
  /** Parsed multiconductor modules kept for calculations. */
  mcInputs: Map<number, WasmMcInput>;
  distributionSessions: Map<number, WasmDistributionSession>;
  synthSessions: Map<number, WasmSynthSession>;
}

/** @internal An empty handle table for one side of the boundary. */
export function emptyHandles(): EngineHandles {
  return {
    collections: new Map(),
    studies: new Map(),
    balancedInputs: new Map(),
    mcPfSessions: new Map(),
    mcSimulations: new Map(),
    mcInputs: new Map(),
    distributionSessions: new Map(),
    synthSessions: new Map(),
  };
}

/** @internal Run one request against a loaded wasm module. `studies` maps caller
 * allocated handles to live wasm Study instances on this side of the
 * boundary. */
export function runRequest(
  mod: WasmModule,
  handles: EngineHandles,
  req: EngineRequest,
  cancelled: () => boolean = () => false,
): EngineValue | Promise<string> {
  const study = (handle: number): WasmStudy => {
    const s = handles.studies.get(handle);
    if (!s) throw new Error(`unknown study handle ${handle}`);
    return s;
  };
  const collection = (handle: number): WasmCaseCollection => {
    const value = handles.collections.get(handle);
    if (!value) throw new Error(`unknown collection handle ${handle}`);
    return value;
  };
  const acquireCollection = (handle: number, value: WasmCaseCollection): string => {
    try {
      if (handles.collections.has(handle)) throw new Error("collection handle already exists");
      const inspection = value.inspect();
      handles.collections.set(handle, value);
      return inspection;
    } catch (error) {
      value.free();
      throw error;
    }
  };
  const mcPfSession = (handle: number): WasmMcPfSession => {
    const session = handles.mcPfSessions.get(handle);
    if (!session)
      throw new Error(`unknown multiconductor PF session handle ${handle}`);
    return session;
  };
  const mcInput = (handle: number): WasmMcInput => {
    const input = handles.mcInputs.get(handle);
    if (!input)
      throw new Error(`unknown multiconductor input handle ${handle}`);
    return input;
  };
  const balancedInput = (handle: number): WasmBalancedInput => {
    const input = handles.balancedInputs.get(handle);
    if (!input)
      throw new Error(`unknown balanced input handle ${handle}`);
    return input;
  };
  // Keep the ingest's module under the caller's handle and answer its payload.
  const retain = (ingest: WasmRetainedIngest, handle: number): string => {
    try {
      const input = ingest.take_input();
      if (input) handles.mcInputs.set(handle, input);
      return ingest.take_payload();
    } finally {
      ingest.free();
    }
  };
  const retainBalanced = (
    ingest: WasmRetainedBalancedIngest,
    handle: number,
  ): string => {
    try {
      const input = ingest.take_input();
      if (input) handles.balancedInputs.set(handle, input);
      return ingest.take_payload();
    } finally {
      ingest.free();
    }
  };
  const distributionSession = (handle: number): WasmDistributionSession => {
    const session = handles.distributionSessions.get(handle);
    if (!session)
      throw new Error(`unknown distribution session handle ${handle}`);
    return session;
  };
  const synthSession = (handle: number): WasmSynthSession => {
    const session = handles.synthSessions.get(handle);
    if (!session)
      throw new Error(`unknown synthetic generation session handle ${handle}`);
    return session;
  };
  switch (req.op) {
    case "collection_supported":
      return JSON.stringify(mod.collection_supported());
    case "collection_zip":
      return acquireCollection(req.collection, mod.CaseCollection.from_zip(req.name, req.bytes));
    case "collection_files":
      return acquireCollection(req.collection, mod.CaseCollection.from_files(req.name, req.names, req.offsets, req.bytes));
    case "collection_nested":
      return acquireCollection(req.collection, collection(req.parent).open_nested(req.member));
    case "collection_ingest":
      return collection(req.collection).ingest(req.selection);
    case "collection_original":
      return collection(req.collection).original_zip();
    case "collection_source":
      return collection(req.collection).source_zip(req.selection, req.scope);
    case "collection_free":
      handles.collections.get(req.collection)?.free();
      handles.collections.delete(req.collection);
      return null;
    case "saved_document_restore":
      handles.savedLoader?.free();
      handles.savedLoader = new mod.SavedStudyLoader(req.document);
      return "";
    case "saved_document_put":
      if (!handles.savedLoader) throw new Error("Saved study loader is unavailable");
      handles.savedLoader.add(req.id_key, req.kind, req.text);
      return "";
    case "saved_document_finish": {
      const loader = handles.savedLoader;
      if (!loader) throw new Error("Saved study loader is unavailable");
      delete handles.savedLoader;
      const opened = loader.finish();
      handles.savedDocument?.free();
      handles.savedDocument = opened;
      return opened.manifest();
    }
    case "saved_document_open": {
      const opened = req.source === "create" ? mod.SavedStudySession.create(req.text) : mod.SavedStudySession.open(req.text);
      handles.savedDocument?.free();
      handles.savedDocument = opened;
      return opened.manifest();
    }
    case "saved_document_close":
      handles.savedLoader?.free();
      delete handles.savedLoader;
      handles.savedDocument?.free();
      delete handles.savedDocument;
      return null;
    case "saved_document_manifest":
    case "saved_document_artifact":
    case "saved_document_run": {
      const session = handles.savedDocument;
      if (!session) throw new Error("Saved study worker session is unavailable");
      if (req.op === "saved_document_manifest") return session.manifest();
      if (req.op === "saved_document_artifact") return session.artifact_text(req.key);
      return session.run(req.request, cancelled);
    }
    case "study_document_create":
      return mod.study_document_create(req.request);
    case "study_document_import":
      return mod.study_document_import(req.bundle);
    case "study_document_run":
      return mod.study_document_run(req.bundle, req.request, cancelled);
    case "preload":
      return null; // loading the module was the work
    case "classify_json":
      return mod.classify_json(req.bytes);
    case "ingest_json_drop":
      return req.input === undefined
        ? mod.ingest_json_drop(req.bytes)
        : retain(mod.ingest_json_drop_retained(req.bytes), req.input);
    case "ingest_case":
      return req.input === undefined
        ? mod.ingest_case(req.bytes, req.format, req.layer)
        : retainBalanced(
            mod.ingest_case_retained(req.bytes, req.format, req.layer),
            req.input,
          );
    case "balanced_input_apply_geo":
      return retainBalanced(
        balancedInput(req.input).apply_geo(req.layer),
        req.output,
      );
    case "balanced_input_apply_layout":
      return retainBalanced(
        balancedInput(req.input).apply_layout(req.coords, req.kind),
        req.output,
      );
    case "balanced_input_apply_display_geo":
      return retainBalanced(
        balancedInput(req.input).apply_display_geo(req.bytes),
        req.output,
      );
    case "balanced_input_extract_geo":
      return balancedInput(req.input).extract_geo();
    case "balanced_input_module_json":
      return balancedInput(req.input).module_json();
    case "balanced_input_free":
      handles.balancedInputs.get(req.input)?.free();
      handles.balancedInputs.delete(req.input);
      return null;
    case "ingest_dist_case":
      return mod.ingest_dist_case(req.text, req.format);
    case "ingest_dist_case_bytes":
      return req.input === undefined
        ? mod.ingest_dist_case_bytes(req.bytes, req.format)
        : retain(
            mod.ingest_dist_case_bytes_retained(req.bytes, req.format),
            req.input,
          );
    case "parse_display":
      return mod.parse_display(req.bytes, req.format);
    case "parse_geo":
      return mod.parse_geo(req.bytes, req.hint);
    case "apply_geo":
      return mod.apply_geo(req.module_json, req.layer);
    case "apply_layout":
      return mod.apply_layout(req.module_json, req.coords, req.kind);
    case "extract_geo":
      return mod.extract_geo(req.module_json);
    case "mc_schematic_layout":
      return mod.mc_schematic_layout(req.graph_json, req.options_json);
    case "solve_ac_dc":
      return mod.solve_ac_dc(
        req.module_json,
        req.formulation,
        req.automatic_regulators,
      );
    case "solve_regulated":
      return mod.solve_regulated(req.module_json);
    case "solve_dc_grid":
      return mod.solve_dc_grid(req.input_json);
    case "tx_schematic_layout":
      return mod.tx_schematic_layout(req.input_json, req.options_json);
    case "apply_display_geo":
      return mod.apply_display_geo(req.module_json, req.bytes);
    case "settings_describe":
      return mod.describe_settings();
    case "settings_resolve":
      return mod.resolve_settings(req.request);
    case "settings_calculate":
      return mod.calculate_with_settings(req.request);
    case "capabilities":
      return mod.capabilities_json();
    case "solve_module":
      return mod.solve_module(req.module_json, req.request);
    case "solve_mc_bmopf":
      return mod.solve_mc_bmopf(req.text, req.options);
    case "prepare_mc_fixed_controls":
      return mod.prepare_mc_fixed_controls(req.module_json);
    case "prepare_mc_energized_network":
      return mod.prepare_mc_energized_network(req.module_json);
    case "solve_mc_module":
      return mod.solve_mc_module(req.module_json, req.options);
    case "solve_mc_study":
      return mod.solve_mc_study(
        req.module_json,
        req.study_id,
        req.study_title,
        req.options,
      );
    case "replay_mc_study":
      return mod.replay_mc_study(req.snapshot);
    case "apply_mc_study_geo":
      return mod.apply_mc_study_geo(req.snapshot, req.layer);
    case "mc_pf_session_new": {
      const session = new mod.McPfSession(req.module_json, req.options);
      handles.mcPfSessions.set(req.session, session);
      return session.summary();
    }
    case "mc_pf_session_from_input": {
      const session = mod.McPfSession.from_input(
        mcInput(req.input),
        req.options,
      );
      handles.mcPfSessions.set(req.session, session);
      return session.summary();
    }
    case "mc_pf_session_input":
      handles.mcInputs.set(req.input, mcPfSession(req.session).input());
      return null;
    case "mc_input_prepare_energized":
      return retain(mcInput(req.input).prepare_energized(), req.output);
    case "mc_dist_export": {
      const input = typeof req.input === "string"
        ? new mod.McInput(req.input)
        : mcInput(req.input);
      try {
        const out = input.export_dist(req.format, req.options);
        try {
          return {
            kind: "mc_dist_export",
            metadata: out.take_metadata(),
            files: Array.from({ length: out.file_count() }, (_, i) => out.take_file(i)),
          };
        } finally {
          out.free();
        }
      } finally {
        if (typeof req.input === "string") input.free();
      }
    }
    case "mc_input_module_json":
      return mcInput(req.input).module_json();
    case "mc_input_free":
      handles.mcInputs.get(req.input)?.free();
      handles.mcInputs.delete(req.input);
      return null;
    case "mc_pf_session_result":
      return mcPfSession(req.session).result();
    case "mc_pf_session_result_tables": {
      const buffers = mcPfSession(req.session).result_tables();
      try {
        return {
          kind: "mc_pf_result_buffers",
          metadata: buffers.metadata(),
          counts: buffers.counts(),
          strings: buffers.take_strings(),
          indices: buffers.take_indices(),
          values: buffers.take_values(),
        };
      } finally {
        buffers.free();
      }
    }
    case "mc_pf_session_summary":
      return mcPfSession(req.session).summary();
    case "mc_pf_session_detail":
      return mcPfSession(req.session).detail(req.query);
    case "mc_pf_session_terminal_ids":
      return mcPfSession(req.session).terminal_ids();
    case "mc_pf_session_terminal_voltages":
      return mcPfSession(req.session).terminal_voltages();
    case "mc_pf_session_terminal_currents":
      return mcPfSession(req.session).terminal_currents();
    case "mc_pf_session_profile":
      return req.cold
        ? mcPfSession(req.session).cold_profile()
        : mcPfSession(req.session).profile();
    case "mc_pf_session_materialization_count":
      return String(mcPfSession(req.session).materialization_count());
    case "mc_pf_session_load_branches":
      return mcPfSession(req.session).load_branches();
    case "mc_pf_session_replace_load_powers":
      return mcPfSession(req.session).replace_load_powers(req.edits);
    case "mc_pf_session_input_module":
      return mcPfSession(req.session).input_module();
    case "mc_pf_session_snapshot":
      return mcPfSession(req.session).snapshot(req.study_id, req.study_title);
    case "mc_pf_session_free":
      handles.mcPfSessions.get(req.session)?.free();
      handles.mcPfSessions.delete(req.session);
      return null;
    case "mc_simulation_new": {
      const simulation = new mod.McSimulation(
        req.names,
        req.offsets,
        req.bytes,
        req.main,
        req.request,
      );
      handles.mcSimulations.set(req.simulation, simulation);
      return simulation.info();
    }
    case "mc_simulation_advance": {
      const simulation = handles.mcSimulations.get(req.simulation);
      if (!simulation) throw new Error("the simulation was closed");
      const batch = simulation.advance(req.max_steps, req.budget_ms);
      try {
        return {
          kind: "mc_simulation_batch",
          progress: batch.progress(),
          rows: batch.take_rows(),
        };
      } finally {
        batch.free();
      }
    }
    case "mc_simulation_free":
      handles.mcSimulations.get(req.simulation)?.free();
      handles.mcSimulations.delete(req.simulation);
      return null;
    case "memory_stats":
      return mod.memory_stats();
    case "reset_peak_memory":
      mod.reset_peak_memory();
      return null;
    case "study_new":
      handles.studies.set(
        req.study,
        req.settings
          ? mod.Study.with_settings(req.module_json, req.settings)
          : new mod.Study(req.module_json, req.formulation),
      );
      return null;
    case "study_from_input":
      handles.studies.set(
        req.study,
        req.settings
          ? mod.Study.from_input_with_settings(
              balancedInput(req.input),
              req.settings,
            )
          : mod.Study.from_input(balancedInput(req.input), req.formulation),
      );
      return null;
    case "study_replace_edits":
      return study(req.study).replace_edits(req.edits, req.sensitivities);
    case "study_demand_sensitivity":
      return study(req.study).demand_sensitivity(req.bus);
    case "study_preview":
      return study(req.study).preview_replacement(req.edits, req.operands);
    case "export_network_case":
      return req.settings === undefined
        ? mod.export_network_case(req.module_json, req.edits, req.format)
        : mod.export_network_case_with_settings(req.module_json, req.edits, req.format, req.settings);
    case "load_service":
      return mod.optimize_load_service(req.module_json, req.request, req.policy);
    case "study_scenario":
      return study(req.study).scenario_metrics(req.edits);
    case "study_solution":
      return study(req.study).solution();
    case "study_ac_pf_q_limits":
      return study(req.study).ac_pf_q_limits();
    case "study_plan":
      return study(req.study).plan(req.spec);
    case "study_save_instance_module":
      return study(req.study).save_instance_module();
    case "study_save_module":
      return study(req.study).save_module();
    case "study_save_solution_module":
      return study(req.study).save_solution_module();
    case "study_export":
      return study(req.study).export(req.format);
    case "study_apply_geo":
      return study(req.study).apply_geo(req.layer);
    case "study_free":
      handles.studies.get(req.study)?.free();
      handles.studies.delete(req.study);
      return null;
    case "distribution_session_new":
      handles.distributionSessions.set(
        req.session,
        new mod.DistributionSession(req.request, req.osm, req.upstream),
      );
      return null;
    case "distribution_session_advance":
      return distributionSession(req.session).advance();
    case "distribution_session_report":
      return distributionSession(req.session).report();
    case "distribution_session_feeder":
      handles.mcInputs.set(
        req.input,
        distributionSession(req.session).feeder(req.feeder, req.demand),
      );
      return null;
    case "distribution_session_free":
      handles.distributionSessions.get(req.session)?.free();
      handles.distributionSessions.delete(req.session);
      return null;
    case "synth_load_places":
      return mod.synth_load_places(req.bytes);
    case "synth_overpass_queries":
      return mod.synth_overpass_queries(req.request);
    case "synth_session_new":
      handles.synthSessions.set(
        req.session,
        new mod.SynthSession(req.request, req.osm ?? undefined),
      );
      return null;
    case "synth_session_advance":
      return synthSession(req.session).advance();
    case "synth_session_preview": {
      const buffers = synthSession(req.session).preview_buffers();
      try {
        return {
          kind: "synth_preview",
          busPositions: buffers.bus_positions(),
          busKinds: buffers.bus_kinds(),
          busKv: buffers.bus_kv(),
          branchPositions: buffers.branch_positions(),
          branchStartIndices: buffers.branch_start_indices(),
          branchKv: buffers.branch_kv(),
        };
      } finally {
        buffers.free();
      }
    }
    case "synth_session_report":
      return synthSession(req.session).report();
    case "synth_session_module":
      return synthSession(req.session).module();
    case "synth_session_ingest":
      return synthSession(req.session).ingest();
    case "synth_session_ingest_view":
      return synthSession(req.session).ingest_view();
    case "synth_session_export_gridfm":
      return synthSession(req.session).export_gridfm();
    case "synth_session_free":
      handles.synthSessions.get(req.session)?.free();
      handles.synthSessions.delete(req.session);
      return null;
    case "synth_generate":
      return mod.synth_generate(req.request, req.osm ?? undefined);
  }
}
