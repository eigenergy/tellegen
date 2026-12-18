import { snapshot } from "./guard.js";
import { schemaErrors } from "./output.js";
import { TellegenToolError } from "./types.js";

type Band = { low: number; high: number };
type Rating = "a" | "b" | "c";

interface Selection {
  case_id: string;
  expected_revision: string;
  deck_revision?: string;
  mode: "dc" | "ac";
  rating?: Rating;
  base_rating?: Rating;
  base_start?: "auto" | "case" | "flat" | "solved";
  islands?: "drop" | "report";
  threshold?: number;
  prefilter?: number;
  outage_kv?: Band;
  outage_areas?: number[];
  monitor_kv?: Band;
  monitor_areas?: number[];
  offset: number;
  limit: number;
}

/** These two reads never accept files, filenames, network text or edits. */
export type ContingencyInput = Selection &
  (
    | {
        action: "screen";
        start: number;
        length?: number;
        rank_by: "violations" | "loading" | "position";
        filter: "all" | "violations" | "incomplete";
      }
    | ({
        action: "detail";
        verify: boolean;
        section: "flows" | "voltages";
      } & ({ branch: number } | { case: number }))
  );

const id = { type: "string", minLength: 1, maxLength: 128 };
const index = { type: "integer", minimum: 0, maximum: 0xffff_ffff };
const nonnegative = { type: "number", minimum: 0 };
const band = {
  type: "object",
  properties: { low: nonnegative, high: nonnegative },
  required: ["low", "high"],
  additionalProperties: false,
};
const areas = { type: "array", minItems: 1, maxItems: 32, items: index };
const rating = { enum: ["a", "b", "c"] };

const common = {
  case_id: { ...id, description: "Active balanced case ID from inspect_case." },
  expected_revision: {
    ...id,
    description: "Required current case revision from inspect_case.",
  },
  deck_revision: {
    ...id,
    description:
      "Use only the local files the person attached and granted at this revision. Omit for a branch sweep without files.",
  },
  mode: { enum: ["dc", "ac"] },
  rating: {
    ...rating,
    description:
      "Post-contingency rating set. Defaults to A for DC and B for AC.",
  },
  base_rating: { ...rating, description: "AC base rating set. Defaults to A." },
  threshold: {
    ...nonnegative,
    description:
      "Minimum loading multiple. A binding zero limit uses physical units.",
  },
  islands: { enum: ["report", "drop"] },
  base_start: {
    enum: ["auto", "case", "flat", "solved"],
    description:
      "Initial voltages for the AC base solve. Use solved for a case with a stored solution.",
  },
  prefilter: {
    ...nonnegative,
    description:
      "Optional DC loading estimate below which AC contingencies may be skipped.",
  },
  outage_kv: {
    ...band,
    description:
      "Select automatic outages with both ends in this inclusive kV range.",
  },
  outage_areas: {
    ...areas,
    description: "Select automatic outages with either end in these areas.",
  },
  monitor_kv: {
    ...band,
    description:
      "Monitor this inclusive kV range independently of outage selection.",
  },
  monitor_areas: { ...areas, description: "Monitor these areas." },
  offset: {
    ...index,
    description: "Use next_offset with the same request to read more rows.",
  },
  limit: {
    type: "integer",
    minimum: 1,
    maximum: 6,
    description: "Maximum returned rows. Defaults to 3.",
  },
};
const required = ["case_id", "expected_revision", "mode"];

export const contingencyTools = [
  {
    name: "screen_contingencies",
    title: "Screen contingencies",
    description:
      "Screen a bounded range of branch outages or attached cases. Rank or filter within this range. Read coverage before interpreting violations. Skips, split networks and partial ranges are incomplete. Pass the same study choices to inspect_contingency.",
    inputSchema: {
      type: "object",
      properties: {
        ...common,
        start: {
          ...index,
          description:
            "Zero-based position. Use next_start for the next range.",
        },
        length: {
          type: "integer",
          minimum: 1,
          maximum: 512,
          description:
            "Cases to check. Defaults to 256 and is capped by the prepared grid.",
        },
        rank_by: {
          enum: ["violations", "loading", "position"],
          description:
            "Order by violation count, loading multiple or original position. Ties keep the original order.",
        },
        filter: { enum: ["all", "violations", "incomplete"] },
      },
      required,
      additionalProperties: false,
    },
  },
  {
    name: "inspect_contingency",
    title: "Inspect one contingency",
    description:
      "Check one contingency using the same case, revision and study choices. Use the one-based study branch from a sweep or the absolute zero-based case position of an attached list. Set verify for an independent rebuild. Results include base and post-contingency measurements when available.",
    inputSchema: {
      type: "object",
      properties: {
        ...common,
        branch: {
          ...index,
          minimum: 1,
          description: "Study branch returned by screen_contingencies.",
        },
        case: {
          ...index,
          description: "Absolute case position from an attached list.",
        },
        verify: {
          type: "boolean",
          description:
            "Rebuild and compare with the original contingency solution.",
        },
        section: {
          enum: ["flows", "voltages"],
          description: "Select branch flows or AC bus voltages.",
        },
      },
      required,
      oneOf: [{ required: ["branch"] }, { required: ["case"] }],
      additionalProperties: false,
    },
  },
] as const;

export function contingencyInput(
  tool: (typeof contingencyTools)[number],
  value: unknown,
): ContingencyInput {
  const read = snapshot(value, "INVALID_INPUT");
  const invalid = (message: string): never => {
    throw new TellegenToolError("INVALID_INPUT", message);
  };
  if (schemaErrors(tool.inputSchema, read).length)
    invalid(
      "Provide the current case, revision, mode and valid contingency choices.",
    );
  const input = read as Partial<Selection>;
  for (const band of [input.outage_kv, input.monitor_kv])
    if (band && band.low > band.high)
      invalid("The upper kV limit must be at least the lower limit.");
  for (const areas of [input.monitor_areas, input.outage_areas])
    if (areas && new Set(areas).size !== areas.length)
      invalid("List each area only once.");
  if (
    input.mode === "dc" &&
    (input.prefilter !== undefined ||
      input.base_rating !== undefined ||
      input.base_start !== undefined ||
      ("section" in input && input.section === "voltages"))
  )
    invalid(
      "DC screening has no AC base start, base rating, prefilter or voltage results.",
    );
  if (
    tool.name === "inspect_contingency" &&
    "case" in input &&
    !input.deck_revision
  )
    invalid("A case position requires the attached file revision.");
  const defaults =
    tool.name === "screen_contingencies"
      ? { action: "screen", start: 0, rank_by: "violations", filter: "all" }
      : { action: "detail", verify: false, section: "flows" };
  return Object.freeze({
    ...defaults,
    offset: 0,
    limit: 3,
    ...input,
  }) as ContingencyInput;
}
