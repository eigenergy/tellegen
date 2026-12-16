import { spawnSync } from 'node:child_process';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// Compatibility checks can add feature aliases. Collections ship in the normal
// build using the released PowerIO dependency.
const optional = (process.env.TELLEGEN_POWERIO_FEATURES ?? '').split(',').filter(Boolean);
for (const feature of optional) {
  if (!['powerio-012', 'powerio-collections'].includes(feature))
    throw new Error(`Unsupported PowerIO build feature: ${feature}`);
}

// Rust embeds source locations in panic messages even in release builds.
// Cargo's encoded form keeps each flag intact when a path contains spaces.
const { env } = process;
const root = resolve(fileURLToPath(new URL('../../../', import.meta.url)));
const target = resolve(env.CARGO_TARGET_DIR || join(root, 'target'));
const cargo = resolve(env.CARGO_HOME || join(homedir(), '.cargo'));
const flags = env.CARGO_ENCODED_RUSTFLAGS?.split('\x1f') ??
  (env.RUSTFLAGS ?? env.CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS ?? '').split(/\s+/);
flags.push(
  `--remap-path-prefix=${root}=.`,
  `--remap-path-prefix=${target}=target`,
  `--remap-path-prefix=${join(cargo, 'registry', 'src')}=registry`,
  `--remap-path-prefix=${join(cargo, 'git', 'checkouts')}=git`,
);

const built = spawnSync('wasm-pack', [
  'build', '../../crates/tellegen-wasm', '--target', 'web',
  '--out-dir', '../../packages/engine/src/wasm-pkg', '--out-name', 'tellegen',
  // Include the experimental RMS models so the app can enable them at runtime.
  '--', '--config', 'browser.toml', '--features', ['conic', 'synth', 'rms', 'rms-experimental', 'powerio-collections', 'contingency', ...optional].join(',')
], {
  stdio: 'inherit',
  env: { ...env, CARGO_ENCODED_RUSTFLAGS: flags.filter(Boolean).join('\x1f') },
});
if (built.error) throw built.error;
if (built.status !== 0) process.exit(built.status ?? 1);
await import('./copy-synth-places.mjs');
