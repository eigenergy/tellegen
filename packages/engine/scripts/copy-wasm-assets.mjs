import { cpSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const packageDir = join(dirname(fileURLToPath(import.meta.url)), "..");
const sourceDir = join(packageDir, "src");
const distDir = join(packageDir, "dist");

// Start each build with only the current assets. tsc leaves files for deleted
// or excluded sources in its output directory.
rmSync(distDir, { force: true, recursive: true });
mkdirSync(distDir, { recursive: true });

const targetDir = join(distDir, "wasm-pkg");
cpSync(join(sourceDir, "wasm-pkg"), targetDir, { recursive: true });
writeFileSync(
  join(targetDir, ".npmignore"),
  "# Include wasm-pack output in the @tellegen/engine tarball.\n",
);

// The synthetic generator's places table, fetched beside the module.
cpSync(join(sourceDir, "data"), join(distDir, "data"), { recursive: true });
