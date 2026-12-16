import { readFileSync } from "node:fs";
import { expect, it } from "vitest";
import { initSync, ingest_case, Study, study_document_create, study_document_import, study_document_run } from "../src/wasm-pkg/tellegen.js";
import type { StudyBundle, StudyOperationResult } from "../src/generated/study-types.js";
import { SavedStudyBackend } from "../src/saved-study-session.js";

initSync({module: readFileSync(new URL("../src/wasm-pkg/tellegen_bg.wasm", import.meta.url))});

it("allows another proposal in a retained direct session after a cooperative stop", async () => {
  const backend = new SavedStudyBackend();
  try {
    const initial = await backend.create({
      id: "cancel-retry",
      title: "Cancel and retry",
      formulation: "dcopf",
      input: readFileSync(
        new URL(
          "../../../validation/evidence/studies/native-webmcp/input.pio.json",
          import.meta.url,
        ),
        "utf8",
      ),
      objective: {
        kind: "weighted_observable",
        operand: { Price: "Active" },
        weights: [{ element: 2, weight: 1 }],
      },
      decisions: {
        variables: [
          {
            id: "line",
            element: 1,
            intervention: "branch_rating",
            lower: 0,
            upper: 10,
            increment: 1,
            budget_weight: 1,
          },
        ],
        total_budget: 10,
        max_changed_elements: 1,
      },
    });
    const propose = (bundle: StudyBundle, signal?: AbortSignal) =>
      backend.execute(
        bundle,
        {
          expected_revision: bundle.document.revision,
          operation: {
            kind: "propose",
            state: bundle.document.inspected_state!,
            goal: bundle.document.active_goal!,
            options: {
              max_solves: 4,
              beam_width: 2,
              max_iterations: 8,
              min_improvement: 1e-5,
            },
            rationale: "Evaluate the line upgrade",
          },
        },
        signal,
      );
    const cancel = new AbortController();
    const pending = propose(initial, cancel.signal);
    cancel.abort();
    const stopped = await pending;
    expect(
      stopped.bundle.document.experiments[stopped.result.experiment!]
        .termination,
    ).toBe("cancelled");
    const retried = await propose(stopped.bundle);
    expect(
      retried.bundle.document.experiments[retried.result.experiment!]
        .solve_count,
    ).toBeGreaterThan(0);
  } finally {
    backend.close();
  }
});

it("preserves declared objective kind through saved-study browser operations", async () => {
  const source = readFileSync(new URL("../../../validation/evidence/studies/case3.m", import.meta.url));
  const input = JSON.parse(ingest_case(source, "matpower")) as {module_json: string};
  const study = new Study(input.module_json, "dcopf");
  try {
    const view = JSON.parse(study.solution()) as {objective_kind?: string};
    delete view.objective_kind; // A result saved by an older version.
    const created = study_document_create(JSON.stringify({
      id: "kind-test", title: "Saved case", input: study.save_instance_module(),
      formulation: "dcopf", solution: study.save_solution_module(), view,
    }));
    const imported = study_document_import(created);
    const bundle = JSON.parse(imported) as StudyBundle;
    const state = bundle.document.inspected_state!;
    const response = JSON.parse(await study_document_run(imported, JSON.stringify({
      expected_revision: bundle.document.revision,
      operation: {kind: "compare", left: state, right: state},
    }), () => false)) as {result: StudyOperationResult};
    expect(response.result.inspected_view?.objective_kind).toBe("cost");
    expect(response.result.comparison?.left_view?.objective_kind).toBe("cost");
    expect(response.result.comparison?.right_view?.objective_kind).toBe("cost");
  } finally {
    study.free();
  }
});
