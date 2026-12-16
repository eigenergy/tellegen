"""Exercise source manifests in the Git-free Docker build context."""

import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class AcOpfReleaseTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        (self.root / 'scripts').mkdir()
        for name in ['Cargo.toml', 'Cargo.lock', 'scripts/acopf-release.py']:
            shutil.copyfile(ROOT / name, self.root / name)
        self.asset = self.root / 'tellegen_acopf_wasi.wasm'
        self.asset.write_bytes(b'\x00asm\x01\x00\x00\x00')

    def manifest(self, revision, **env):
        return subprocess.run(
            [sys.executable, str(self.root / 'scripts/acopf-release.py'),
             '--asset', str(self.asset)],
            env={**os.environ, 'TELLEGEN_SOURCE_REVISION': revision, **env},
            capture_output=True, text=True,
        )

    def test_container_records_supplied_revision_and_artifact_hash(self):
        revision = 'a' * 40
        result = self.manifest(revision)
        self.assertEqual(result.returncode, 0, result.stderr)
        source = json.loads((self.root / 'POUNCE-SOURCE.json').read_text())
        self.assertEqual(source['tellegen_source'],
                         f'https://github.com/eigenergy/tellegen/tree/{revision}')
        self.assertIsNone(source['tellegen_worktree_dirty'])
        self.assertFalse(source['development_only'])
        self.assertEqual(source['artifact_sha256'], hashlib.sha256(self.asset.read_bytes()).hexdigest())
        self.assertTrue(source['crates'])

    def test_water_names_only_its_own_pounce_crates(self):
        self.asset = self.asset.rename(self.root / "tellegen_water_wasi.wasm")
        result = self.manifest('d' * 40)
        self.assertEqual(result.returncode, 0, result.stderr)
        source = json.loads((self.root / 'POUNCE-SOURCE.json').read_text())
        self.assertEqual(source['abi'], 'tellegen-water-wasi/1')
        names = {p['name'] for p in source['crates']}
        self.assertIn('pounce-rs', names)
        self.assertNotIn('pounce-nl', names)

    def test_manual_container_does_not_invent_a_revision(self):
        result = self.manifest('')
        self.assertEqual(result.returncode, 0, result.stderr)
        source = json.loads((self.root / 'POUNCE-SOURCE.json').read_text())
        self.assertEqual(source['tellegen_source'], 'https://github.com/eigenergy/tellegen')
        self.assertIsNone(source['tellegen_worktree_dirty'])
        self.assertTrue(source['development_only'])

    def test_remapped_container_paths_are_portable(self):
        self.asset.write_bytes(b'\x00asm/cargo/registry/src/dependency/src/lib.rs\0/target/build/out.rs')
        result = self.manifest('a' * 40, CARGO_HOME='/cargo', CARGO_TARGET_DIR='/target')
        self.assertEqual(result.returncode, 0, result.stderr)
        source = json.loads((self.root / 'POUNCE-SOURCE.json').read_text())
        self.assertEqual(source['artifact_bytes'], self.asset.stat().st_size)

    def test_local_paths_rejected_before_writing_provenance(self):
        cargo = self.root.parent / 'custom cargo'
        target = self.root.parent / 'custom target'
        paths = {
            'checkout': self.root / 'crates/adapter/src/lib.rs',
            'default cache': Path.home() / '.cargo/registry/src/dependency/src/lib.rs',
            'custom cache': cargo / 'registry/src/dependency/src/lib.rs',
            'resolved cache': cargo.resolve() / 'git/checkouts/dependency/src/lib.rs',
            'target': target / 'build/dependency/out/lib.rs',
        }
        for reactor in ('acopf', 'water'):
            self.asset = self.root / f'tellegen_{reactor}_wasi.wasm'
            for kind, path in paths.items():
                with self.subTest(reactor=reactor, kind=kind):
                    self.asset.write_bytes(b'\x00asm' + os.fsencode(path))
                    result = self.manifest('a' * 40, CARGO_HOME=str(cargo), CARGO_TARGET_DIR=str(target))
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn('local build path', result.stderr)
                    self.assertNotIn(str(path), result.stderr)
                    self.assertFalse((self.root / 'POUNCE-SOURCE.json').exists())

    def test_invalid_revision_is_rejected(self):
        result = self.manifest('not-a-git-sha')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('must be a full Git commit SHA', result.stderr)


if __name__ == '__main__':
    unittest.main()
