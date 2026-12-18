import { schemaErrors } from "./output.js";
import { TellegenToolError } from "./types.js";
const id = { type: "string", minLength: 1, maxLength: 128 };
const number = { type: "number" };
const strings = { type: "array", items: id };
const offset = { type: "integer", minimum: 0 };
const object = (properties: Record<string, unknown>, required: string[]) => ({
  type: "object",
  properties,
  required,
  additionalProperties: false,
});
const edits = (key: string) => ({
  type: "array",
  items: object({ [key]: id, delta_mw: number }, [key, "delta_mw"]),
});
const point = { type: "array", items: number, minItems: 2, maxItems: 2 };
const spec = object(
  {
    scenarios: {
      type: "array",
      minItems: 1,
      items: object(
        { id, demand: edits("bus_id"), ratings: edits("branch_id") },
        ["id"],
      ),
    },
    sweep: object(
      {
        kind: { enum: ["bus", "branch"] },
        delta_mw: number,
        ids: strings,
        area: { type: "integer" },
        polygon: { type: "array", items: point, minItems: 3 },
        region: id,
      },
      ["kind", "delta_mw"],
    ),
    rank_by: { enum: ["generation_cost", "min_voltage", "max_loading"] },
    max_lmp_stddev_ratio: { type: "number", minimum: 0 },
  },
  [],
);
const context = { case_id: id, expected_revision: id };
export const comparisons = {
  compare_scenarios: {
    title: "Compare scenarios",
    description:
      "Solve independent scenarios with additive edits or sweep one edit. Bus changes use MW. Branch ratings use MW in DC OPF and MVA in SOCWR and AC OPF. Query scenario_results for rankings and progress. A nonnegative ratio caps whole-network population LMP standard deviation relative to baseline.",
    schema: object(
      {
        ...context,
        spec: {
          ...spec,
          oneOf: [{ required: ["scenarios"] }, { required: ["sweep"] }],
        },
      },
      ["case_id", "expected_revision", "spec"],
    ),
    readOnly: true,
  },
  scenario_results: {
    title: "Read scenario results",
    description:
      "Ranked results and progress. Use next_offset for another page. For stable pages wait until the run finishes. Use limit 0 for the baseline, units and run failure when a page reports summary_omitted.",
    schema: object(
      {
        job_id: id,
        offset,
        limit: { type: "integer", minimum: 0, maximum: 50 },
      },
      ["job_id"],
    ),
    readOnly: true,
  },
  control_comparison: {
    title: "Apply, undo or cancel a scenario",
    description:
      "Apply a solved scenario or undo its changes with the current case revision. Cancel stops outstanding trials and keeps completed results.",
    schema: object(
      {
        action: { enum: ["apply", "undo", "cancel"] },
        ...context,
        job_id: id,
        scenario_id: id,
      },
      ["action", "job_id"],
    ),
    readOnly: false,
  },
  diagnose_scenario: {
    title: "Diagnose unserved load",
    description:
      "Solve for the least unserved MW using the trial's controls. Returns a qualified result and the affected buses in pages.",
    schema: object(
      {
        job_id: id,
        scenario_id: id,
        section: { enum: ["buses", "diagnostics"] },
        cost_per_mwh: {
          type: "number",
          exclusiveMinimum: 0,
          description:
            "Optional positive value of lost load for an economic OPF. Omit to minimize unserved MW.",
        },
        offset,
      },
      [],
    ),
    readOnly: true,
  },
  save_analysis: {
    title: "Save selected comparison results",
    description:
      "Save selected trials, baseline, edits and results in this browser. Returns the ID of the saved comparison.",
    schema: object({ job_id: id, scenario_ids: strings, title: id }, [
      "job_id",
      "scenario_ids",
      "title",
    ]),
    readOnly: false,
  },
} as const;
export type ComparisonToolName = keyof typeof comparisons;
export function comparisonInput(
  name: ComparisonToolName,
  input: unknown,
): Record<string, unknown> {
  const errors = schemaErrors(comparisons[name].schema, input);
  if (errors.length) throw new TellegenToolError("INVALID_INPUT", errors[0]);
  const args = input as Record<string, unknown>;
  if (name === "diagnose_scenario" && !!args.job_id !== !!args.scenario_id)
    throw new TellegenToolError(
      "INVALID_INPUT",
      "Provide both job_id and scenario_id, or omit both to diagnose the live case.",
    );
  if (
    name === "control_comparison" &&
    args.action !== "cancel" &&
    (!args.case_id ||
      !args.expected_revision ||
      (args.action === "apply" && !args.scenario_id))
  )
    throw new TellegenToolError(
      "INVALID_INPUT",
      "Apply and Undo require the case ID and revision. Apply also requires a scenario ID.",
    );
  return input as Record<string, unknown>;
}
