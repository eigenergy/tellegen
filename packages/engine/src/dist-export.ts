import type { EngineHost } from "./host.js";
import type { PowerIoDiagnostic } from "./index.js";
import {
  assertEngineInputLength,
  MAX_ENGINE_INPUT_BYTES,
} from "./input-limit.js";
import { parseApiResult } from "./result-validation.js";

export type DistExportFormat =
  | "dss"
  | "bmopf-json"
  | "pmd-json"
  | "pmd-math-json"
  | "cim-dist"
  | "ravens-json"
  | "gridlabd"
  | "gridlabd-arras";

type VoltageBound = "vpn_min" | "vpn_max" | "vpp_min" | "vpp_max";
type LineBound = "i_max" | "s_max";
type Overrides<K extends string> = Record<
  string,
  Partial<Record<K, readonly number[]>>
>;
type Declarations<K extends string> = Record<
  string,
  Record<K, (number | null)[] | null>
>;

export interface DistExportOptions {
  /** Compress each file separately, with a zero timestamp. */
  gzip?: boolean;
  /** Reduce the per-file ceiling. Applies before and after compression. */
  max_file_bytes?: number;
  /** Drop unused grounded neutral and earth terminals when safe. Defaults to true. */
  prune_grounded?: boolean;
  /** Apply explicit limits on a network copy. Exact equipment names only. */
  planning?: {
    /** Volts in phase or phase-pair order. */
    buses?: Overrides<VoltageBound>;
    /** Amperes and volt-amperes in conductor order. */
    lines?: Overrides<LineBound>;
    /** Record the factor used to size the transformer. Preserves winding bases. */
    transformer_rating_factor?: number;
  };
}

export interface DistExportProvenance {
  name: string | null;
  /** Before conversion. Null entries indicate missing or unbounded quantities. */
  planning: {
    buses: Declarations<VoltageBound>;
    lines: Declarations<LineBound>;
    transformer_rating_factor: number | null;
  };
  linecodes: Declarations<LineBound>;
  winding_s_rating_va: Record<string, (number | null)[]>;
  pruned_grounded: Record<string, string[]>;
  /** Buses with voltage pairs retained as PMD MATHEMATICAL metadata. */
  pmd_pair_buses: string[];
}

export interface ExportedDistCase {
  format: DistExportFormat;
  extension: string;
  /** Describes serialization. Check diagnostics for losses. */
  fidelity: "canonical" | "exact_same_format";
  /** The same buffer as files[0].bytes. */
  bytes: Uint8Array;
  /** Entry file first. Keep companion files in the same directory. */
  files: { name: string; bytes: Uint8Array }[];
  diagnostics: PowerIoDiagnostic[];
  provenance: DistExportProvenance;
}

type Manifest = Omit<ExportedDistCase, "bytes" | "files"> & {
  files: { name: string; byte_length: number }[];
};

// Check UTF-8 size before the worker copy, without allocating an encoded
// copy of a large IR document. Most inputs fit even at three bytes per unit.
function checkText(text: string) {
  assertEngineInputLength(text.length);
  if (text.length * 3 <= MAX_ENGINE_INPUT_BYTES) return;
  let bytes = 0;
  for (const c of text) {
    const code = c.charCodeAt(0);
    bytes += c.length === 2 ? 4 : code < 128 ? 1 : code < 2048 ? 2 : 3;
    if (bytes > MAX_ENGINE_INPUT_BYTES) assertEngineInputLength(bytes);
  }
}

export async function requestDistExport(
  host: EngineHost,
  input: number | string,
  format: DistExportFormat,
  options: DistExportOptions,
): Promise<ExportedDistCase> {
  if (typeof input === "string") checkText(input);
  checkText(format);
  const settings = JSON.stringify(options, (_, value) => {
    if (typeof value === "number" && !Number.isFinite(value))
      throw new Error("Distribution export options must be finite");
    return value;
  });
  checkText(settings);
  const result = await host.call({
    op: "mc_dist_export",
    input,
    format,
    options: settings,
  });
  if (
    !result ||
    typeof result !== "object" ||
    !("kind" in result) ||
    result.kind !== "mc_dist_export" ||
    !Array.isArray(result.files)
  )
    throw new Error("Missing distribution export files");
  const { files: manifest, ...info } = await parseApiResult<Manifest>(
    "mc_dist_export",
    result.metadata,
  );
  if (!manifest.length || manifest.length !== result.files.length)
    throw new Error("Incomplete distribution export");
  const names = new Set<string>();
  const files = manifest.map(({ name, byte_length }, i) => {
    const bytes = result.files[i];
    if (
      names.has(name) ||
      !name ||
      name === "." ||
      name === ".." ||
      /[\\/:\u0000]/.test(name) ||
      !(bytes instanceof Uint8Array) ||
      bytes.byteLength !== byte_length ||
      byte_length > MAX_ENGINE_INPUT_BYTES
    )
      throw new Error("Invalid distribution export file");
    names.add(name);
    return { name, bytes };
  });
  return { ...info, files, bytes: files[0].bytes };
}
