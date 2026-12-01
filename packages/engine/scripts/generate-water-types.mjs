// TypeScript types of the water records the browser engine exchanges, from
// the JSON Schema the Rust types derive (`cargo run -p tellegen-water
// --example water_schema --features schema`). `--check` fails when the types
// are stale against the schema; `scripts/schemas.sh --check` compares the
// schema with the Rust records.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { schemaDefinitions } from "./schema-to-ts.mjs";

const root = join(dirname(fileURLToPath(import.meta.url)), "../../..");
const output = join(root, "packages/engine/src/generated/water-types.ts");
const schemaPath = join(root, "packages/engine/src/generated/water.schema.json");
const schema = JSON.parse(readFileSync(schemaPath, "utf8"));

const definitions = schemaDefinitions(schema, "water");
const generated = `// Generated from Rust by water_schema and generate-water-types.mjs.\n\n${definitions.join("\n\n")}\n`;
if (process.argv.includes("--check")) {
  if (readFileSync(output, "utf8") !== generated) throw new Error("Water TypeScript types are stale; run npm run types");
} else writeFileSync(output, generated);
