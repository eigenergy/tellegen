import { expect, test } from "vitest";
import { solveResponseToSolution } from "../src/index.js";

test("compact results retain fallback provenance and accept legacy responses", () => {
  const initialization = {
    requested: "case" as const,
    used: "perturbed" as const,
    attempts: 4,
    restart: 2,
  };
  expect(solveResponseToSolution({ initialization }).initialization).toEqual(initialization);
  expect(solveResponseToSolution({}).initialization).toBeUndefined();
});

test("compact AC OPF results expose requested solver diagnostics", () => {
  const solver_log = "Solving";
  const pounce_options = { tol: "1e-8" };
  const result = solveResponseToSolution({ solver_log, pounce_options });
  expect(result.solver_log).toBe(solver_log);
  expect(result.pounce_options).toEqual(pounce_options);
  expect(solveResponseToSolution({})).not.toHaveProperty("solver_log");
});
