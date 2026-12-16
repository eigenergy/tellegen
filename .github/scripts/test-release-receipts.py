#!/usr/bin/env python3
"""Exercise the publisher CLI with synthetic archives and an in-memory registry."""

from __future__ import annotations

import contextlib
import hashlib
import http.client
import io
import json
import os
import sys
import tarfile
import tempfile
import unittest
import urllib.error
import warnings
import zipfile
from pathlib import Path
from unittest.mock import patch

import release_receipts as checks

VERSION = "1.2.4"
ROOT = f"tellegen-{VERSION}"
PYPI = f"https://pypi.org/pypi/tellegen/{VERSION}/json"
CRATE = f"https://crates.io/api/v1/crates/tellegen/{VERSION}"
PLATFORMS = (
    "manylinux2014_x86_64.manylinux_2_17_x86_64",
    "manylinux_2_28_aarch64",
    "macosx_10_12_x86_64",
    "macosx_11_0_arm64",
    "win_amd64",
)


def write_json(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(checks.encode(data))


def archive(path, members):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(path, "w:gz") as tar:
        for name, contents in members:
            entry = tarfile.TarInfo(name)
            entry.size = len(contents)
            tar.addfile(entry, io.BytesIO(contents))


def cargo(name="tellegen", version=VERSION):
    return f'[package]\nname = "{name}"\nversion = "{version}"\n'.encode()


def metadata(version=VERSION):
    return f"Metadata-Version: 2.4\nName: tellegen\nVersion: {version}\n".encode()


def wheel(folder, platform, version=VERSION, tag=None, duplicate=False):
    path = folder / f"{ROOT}-cp311-abi3-{platform}.whl"
    info = ROOT + ".dist-info/"
    with zipfile.ZipFile(path, "w") as zipped:
        zipped.writestr(info + "METADATA", metadata(version))
        if duplicate:
            with warnings.catch_warnings():
                warnings.simplefilter("ignore", UserWarning)
                zipped.writestr(info + "METADATA", metadata())
        entries = "".join(f"Tag: cp311-abi3-{item}\n" for item in (tag or platform).split("."))
        zipped.writestr(info + "WHEEL", "Wheel-Version: 1.0\n" + entries)
    return path


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def npm_url(package, version=VERSION):
    return f"https://registry.npmjs.org/@tellegen%2F{package}/{version}"


def tags_url(package):
    return f"https://registry.npmjs.org/-/package/@tellegen%2F{package}/dist-tags"


class Receipts(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.enterContext(contextlib.chdir(root))
        self.temp = root / "runner"
        self.temp.mkdir()
        self.output = root / "outputs"
        self.enterContext(patch.dict(os.environ, RUNNER_TEMP=str(self.temp),
                                     GITHUB_OUTPUT=str(self.output)))
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))
        self.records = {}
        self.http = self.enterContext(patch("urllib.request.urlopen", side_effect=self.request))
        self.sleep = self.enterContext(patch("time.sleep"))
        self.dist = self.temp / "dist"
        self.pack = self.temp / "packages"
        self.plan = self.pack / "publish-plan.json"
        self.crate = Path("target/package") / (ROOT + ".crate")
        self.manifest = Path(checks.MANIFEST)
        write_json(self.manifest, {"versions": {"tellegen": {"to": VERSION}}})

    def request(self, req, timeout):
        self.assertEqual(req.get_method(), "GET")
        self.assertGreater(timeout, 0)
        url = req.full_url
        item = self.records.get(url, 404)
        if isinstance(item, int):
            raise urllib.error.HTTPError(url, item, "synthetic error", {}, None)
        response = io.BytesIO(item if isinstance(item, bytes) else json.dumps(item).encode())
        response.status = 200
        return response

    def invoke(self, target, *options):
        with patch.object(sys, "argv", ["release_receipts.py", target, *options]):
            checks.main()
        if not options:
            values = dict(line.split("=", 1) for line in self.output.read_text().splitlines())
            os.environ["RECEIPTS"] = values["receipts"]
            self.receipt = json.loads(values["receipts"])
            return values["missing"]

    def invalid(self, target, reason):
        with self.assertRaisesRegex(SystemExit, reason):
            self.invoke(target)
        self.http.assert_not_called()
        self.assertFalse(self.output.exists())

    def npm(self, tag="latest"):
        version = VERSION if tag == "latest" else f"{VERSION}-{tag}.0"
        if tag != "latest":
            write_json(Path(".changeset/pre.json"), {"mode": "pre", "tag": tag})
        versions, plain, packed = {}, [], []
        self.npm_records = {}
        for pkg in ("engine", "svelte"):
            name = f"@tellegen/{pkg}"
            versions[name] = {"to": version}
            item = dict(name=name, version=version, kind="publish", access="public", tag=tag)
            plain.append([item])
            path = self.pack / "packages" / f"tellegen-{pkg}-{version}.tgz"
            data = dict(name=name, version=version, publishConfig={"access": "public"})
            if pkg == "svelte":
                data["dependencies"] = {"@tellegen/engine": "^" + version}
            write_json(Path("packages", pkg, "package.json"), data)
            archive(path, [("package/package.json", checks.encode(data))])
            sha = checks.integrity(path.read_bytes(), "sha256")
            tarball = dict(path=f"packages/{path.name}", integrity=sha)
            packed.append([{**item, "tarball": tarball}])
            dist = {"integrity": checks.integrity(path.read_bytes(), "sha512")}
            self.npm_records[npm_url(pkg, version)] = dict(name=name, version=version, dist=dist)
            self.npm_records[tags_url(pkg)] = {tag: version}
        write_json(self.manifest, {"versions": versions})
        write_json(self.temp / self.plan.name, {"version": 1, "plan": plain})
        self.packed = {"version": 1, "plan": packed}
        write_json(self.plan, self.packed)
        self.engine = self.pack / packed[0][0]["tarball"]["path"]
        self.svelte = self.pack / packed[1][0]["tarball"]["path"]

    def test_npm_partial_upload_and_verify_all_from_clean_job(self):
        self.npm()
        self.records[npm_url("engine")] = self.npm_records[npm_url("engine")]
        self.records[tags_url("engine")] = self.npm_records[tags_url("engine")]
        self.assertEqual(self.invoke("npm"), "true")
        self.assertFalse(self.engine.exists())
        self.assertTrue(self.svelte.exists())
        self.assertEqual(json.loads(self.plan.read_bytes())["plan"], self.packed["plan"][1:])
        self.assertEqual(len(self.receipt["files"]), 2)
        self.records.update(self.npm_records)
        self.invoke("npm", "--verify", "--check-files")
        self.pack.rename(self.temp / "uploaded")
        self.invoke("npm", "--verify")
        self.records[npm_url("engine")]["dist"]["integrity"] = "wrong"
        with self.assertRaisesRegex(SystemExit, "checksum"):
            self.invoke("npm", "--verify")
        self.sleep.assert_not_called()

    def test_npm_dist_tag_must_converge_even_after_identical_retry(self):
        self.npm("beta")
        self.records.update(self.npm_records)
        self.assertEqual(self.invoke("npm"), "false")
        self.assertEqual(json.loads(self.plan.read_bytes())["plan"], [])
        self.records[tags_url("svelte")] = {"latest": VERSION + "-beta.0", "beta": VERSION}
        with self.assertRaisesRegex(SystemExit, "incomplete"):
            self.invoke("npm", "--verify")
        self.assertEqual([call.args[0] for call in self.sleep.call_args_list], list(checks.DELAYS[1:]))

    def test_npm_package_inside_tarball_must_match_even_with_fresh_integrity(self):
        self.npm()
        wrong = {"name": "@tellegen/webmcp", "version": "2.0.0"}
        for members, reason in [
            ([("package/package.json", checks.encode(wrong))], "wrong identity"),
            ([("package/package.json", b"{}")] * 2, "duplicate"),
            ([("package/package.json", b'{"name":"x","name":"y"}')], "duplicate"),
            ([("package/../package.json", b"{}")], "unsafe"),
        ]:
            with self.subTest(reason=reason):
                archive(self.engine, members)
                tar = self.packed["plan"][0][0]["tarball"]
                tar["integrity"] = checks.integrity(self.engine.read_bytes(), "sha256")
                write_json(self.plan, self.packed)
                self.invalid("npm", reason)

    def test_npm_no_extras_aliases_duplicate_bindings_or_changed_plan(self):
        self.npm()
        extra = self.pack / "extra"
        extra.touch()
        self.invalid("npm", "extra")
        extra.unlink()
        first, second = self.packed["plan"]
        first[0]["tarball"] = second[0]["tarball"]
        write_json(self.plan, self.packed)
        self.invalid("npm", "unplanned")
        first[0]["tag"] = "other"
        write_json(self.plan, self.packed)
        self.invalid("npm", "changed the npm plan")

    def test_npm_hash_and_prepared_plan_are_checked(self):
        self.npm()
        self.engine.write_bytes(b"broken")
        self.invalid("npm", "checksum")
        self.npm()
        self.assertEqual(self.invoke("npm"), "true")
        write_json(self.plan, {"version": 1, "plan": []})
        with self.assertRaisesRegex(SystemExit, "prepared npm"):
            self.invoke("npm", "--verify")

    def test_npm_conflict_in_last_group_preserves_all_tarballs(self):
        self.npm()
        self.records.update(self.npm_records)
        self.records[npm_url("svelte")]["version"] = "0.0.0"
        with self.assertRaisesRegex(SystemExit, "wrong identity"):
            self.invoke("npm")
        self.assertTrue(self.engine.exists())
        self.assertTrue(self.svelte.exists())
        self.assertEqual(json.loads(self.plan.read_bytes()), self.packed)

    def python(self):
        self.dist.mkdir()
        self.source = self.dist / (ROOT + ".tar.gz")
        archive(self.source, [(ROOT + "/PKG-INFO", metadata()),
                              (ROOT + "/pyproject.toml", b'[project]\nname="tellegen"\ndynamic=["version"]\n'),
                              (ROOT + "/crates/tellegen-py/Cargo.toml", cargo("tellegen-py"))])
        self.wheels = [wheel(self.dist, platform) for platform in PLATFORMS]
        self.urls = [dict(filename=p.name, yanked=False, digests={"sha256": digest(p)})
                     for p in [self.source, *self.wheels]]
        self.pypi = dict(info={"name": "tellegen", "version": VERSION}, urls=self.urls)

    def test_pypi_validate_six_upload_only_missing_recheck_skips(self):
        self.python()
        self.records[PYPI] = {**self.pypi, "urls": self.urls[:2]}
        self.assertEqual(self.invoke("pypi"), "true")
        self.assertEqual(set(self.dist.iterdir()), set(self.wheels[1:]))
        self.assertEqual(len(self.receipt["files"]), 6)
        self.sleep.side_effect = lambda _: self.records.update({PYPI: self.pypi})
        self.invoke("pypi", "--verify", "--check-files")
        self.sleep.assert_called_once()
        self.assertEqual(set(self.dist.iterdir()), set(self.wheels[1:]))
        self.urls[0]["yanked"] = True
        with self.assertRaisesRegex(SystemExit, "yanked"):
            self.invoke("pypi", "--verify")

    def test_pypi_identical_release_skips_publisher(self):
        self.python()
        self.records[PYPI] = self.pypi
        self.assertEqual(self.invoke("pypi"), "false")
        self.assertEqual(list(self.dist.iterdir()), [])
        self.invoke("pypi", "--verify")

    def test_pypi_five_linux_wheels_and_ambiguous_platforms_rejected(self):
        self.python()
        for path in self.wheels:
            path.unlink()
        for index in range(5):
            wheel(self.dist, f"manylinux_2_{28+index}_x86_64")
        self.invalid("pypi", "duplicate wheel platform")
        with self.assertRaisesRegex(SystemExit, "ambiguous"):
            checks.wheel_tags(f"{ROOT}-cp311-abi3-manylinux2014_x86_64.win_amd64.whl", VERSION)

    def test_pypi_embedded_metadata_and_duplicate_members(self):
        self.python()
        wheel(self.dist, PLATFORMS[0], version="1.2.3")
        self.invalid("pypi", "wrong Python")
        wheel(self.dist, PLATFORMS[0], tag="win_amd64")
        self.invalid("pypi", "wheel tags")
        wheel(self.dist, PLATFORMS[0], duplicate=True)
        self.invalid("pypi", "duplicate archive member")
        wheel(self.dist, PLATFORMS[0])
        archive(self.source, [(ROOT + "/PKG-INFO", metadata("0.0.0"))])
        self.invalid("pypi", "wrong Python")
        archive(self.source, [(ROOT + "/PKG-INFO", metadata()),
                              (ROOT + "/crates/tellegen/Cargo.toml", cargo(version="2.0.0"))])
        self.invalid("pypi", "wrong identity")

    def test_pypi_unexpected_file_or_symlink(self):
        self.python()
        (self.dist / ".unexpected").touch()
        self.invalid("pypi", "one sdist and five wheels")
        self.wheels[1].unlink()
        self.wheels[1].symlink_to(self.wheels[0])
        self.invalid("pypi", "unexpected artifact")

    def test_pypi_malformed_conflicting_or_duplicate_release_changes_nothing(self):
        self.python()
        for record, reason in [
            ({**self.pypi, "info": {"name": "other", "version": VERSION}}, "wrong identity"),
            ({**self.pypi, "urls": self.urls * 2}, "duplicate"),
            ({**self.pypi, "urls": [*self.urls, {"filename": "other"}]}, "unexpected"),
            ({**self.pypi, "urls": [*self.urls[:-1], {**self.urls[-1], "digests": {"sha256": "wrong"}}]},
             "checksum"),
            (b"null", "expected a JSON object"),
        ]:
            with self.subTest(reason=reason):
                self.records[PYPI] = record
                with self.assertRaisesRegex(SystemExit, reason):
                    self.invoke("pypi")
                self.assertEqual(len(list(self.dist.iterdir())), 6)
                self.assertFalse(self.output.exists())

    def rust(self):
        archive(self.crate, [(ROOT + "/Cargo.toml", cargo())])
        self.staging = self.crate.parent / "tmp-crate" / self.crate.name
        self.staging.parent.mkdir()
        self.staging.write_bytes(self.crate.read_bytes())
        self.rust_record = {"version": dict(crate="tellegen", num=VERSION, yanked=False,
                                            checksum=digest(self.crate))}

    def test_crate_absent_then_visible_and_identical_skip(self):
        self.rust()
        self.assertEqual(self.invoke("crate"), "true")
        self.records[CRATE] = 503
        self.sleep.side_effect = lambda _: self.records.update({CRATE: self.rust_record})
        self.invoke("crate", "--verify")
        self.sleep.assert_called_once()
        self.assertEqual(self.invoke("crate"), "false")
        self.invoke("crate", "--verify", "--check-files")

    def test_crate_staging_archive_extras_and_wrong_identity(self):
        self.rust()
        extra = self.crate.with_name("other.crate")
        extra.touch()
        self.invalid("crate", "planned crate")
        extra.unlink()
        self.staging.write_bytes(b"different")
        self.invalid("crate", "staging")
        archive(self.crate, [(ROOT + "/Cargo.toml", cargo("other"))])
        self.staging.write_bytes(self.crate.read_bytes())
        self.invalid("crate", "wrong identity")

    def test_crate_yank_or_wrong_remote_identity_or_digest_fails_immediately(self):
        self.rust()
        self.assertEqual(self.invoke("crate"), "true")
        for field, value in [("num", "2.0.0"), ("crate", "other"), ("yanked", True), ("checksum", "a"*64)]:
            with self.subTest(field=field):
                self.records[CRATE] = {"version": {**self.rust_record["version"], field: value}}
                with self.assertRaises(SystemExit):
                    self.invoke("crate")
                with self.assertRaises(SystemExit):
                    self.invoke("crate", "--verify")
        self.sleep.assert_not_called()

    def test_verify_checks_receipt_scope_and_prepared_bytes_before_any_reads(self):
        self.rust()
        self.invoke("crate")
        self.http.reset_mock()
        with self.assertRaisesRegex(SystemExit, "another release"):
            self.invoke("pypi", "--verify")
        self.crate.write_bytes(b"new")
        self.staging.write_bytes(b"new")
        with self.assertRaisesRegex(SystemExit, "prepared archive changed"):
            self.invoke("crate", "--verify")
        self.crate.parent.rename("elsewhere")
        with self.assertRaisesRegex(SystemExit, "missing directory"):
            self.invoke("crate", "--verify", "--check-files")
        self.manifest.write_bytes(self.manifest.read_bytes() + b"\n")
        with self.assertRaisesRegex(SystemExit, "another release"):
            self.invoke("crate", "--verify")
        self.http.assert_not_called()

    def test_partial_receipt_and_permanent_errors_fail_closed(self):
        self.python()
        self.records[PYPI] = 403
        with self.assertRaises(urllib.error.HTTPError):
            self.invoke("pypi")
        self.assertFalse(self.output.exists())
        self.records.clear()
        self.assertEqual(self.invoke("pypi"), "true")
        self.receipt["files"].pop(self.source.name)
        os.environ["RECEIPTS"] = json.dumps(self.receipt)
        with self.assertRaisesRegex(SystemExit, "one sdist"):
            self.invoke("pypi", "--verify")
        self.sleep.assert_not_called()

    def test_gzip_and_wheel_payload_checksums_cover_non_metadata_bytes(self):
        self.rust()
        data = self.crate.read_bytes()
        corrupted = data[:-8] + bytes([data[-8] ^ 1]) + data[-7:]
        self.crate.write_bytes(corrupted)
        self.staging.write_bytes(corrupted)
        with self.assertRaises(OSError):
            self.invoke("crate")

        self.python()
        path = self.wheels[0]
        with zipfile.ZipFile(path, "a") as zipped:
            zipped.writestr("tellegen/_tellegen.abi3.so", b"compiled-engine")
        path.write_bytes(path.read_bytes().replace(b"compiled-engine", b"compiled-Engine"))
        self.invalid("pypi", "damaged wheel")

    def test_sdist_requires_build_manifests_and_matching_project(self):
        self.python()
        archive(self.source, [(ROOT + "/PKG-INFO", metadata())])
        self.invalid("pypi", "missing Python build")
        archive(self.source, [(ROOT + "/PKG-INFO", metadata()),
                              (ROOT + "/crates/tellegen-py/Cargo.toml", cargo("tellegen-py")),
                              (ROOT + "/pyproject.toml", b'[project]\nname="other"\nversion="0.0.0"\n')])
        self.invalid("pypi", "sdist project")

    def test_npm_order_must_match_dependencies_in_both_plans(self):
        self.npm()
        for path in [self.temp / self.plan.name, self.plan]:
            plan = json.loads(path.read_bytes())
            plan["plan"].reverse()
            write_json(path, plan)
        self.invalid("npm", "publication order")

    def test_npm_changed_dependency_range_in_tarball(self):
        self.npm()
        data = json.loads(Path("packages/svelte/package.json").read_bytes())
        data["dependencies"]["@tellegen/engine"] = "^9.9.9"
        archive(self.svelte, [("package/package.json", checks.encode(data))])
        tar = self.packed["plan"][1][0]["tarball"]
        tar["integrity"] = checks.integrity(self.svelte.read_bytes(), "sha256")
        write_json(self.plan, self.packed)
        self.invalid("npm", "changed npm dependencies")

    def test_npm_404_does_not_override_current_or_newer_dist_tag(self):
        self.npm()
        for version in [VERSION, "1.2.10"]:
            self.records[tags_url("engine")] = {"latest": version}
            with self.assertRaisesRegex(SystemExit, "ambiguous or newer"):
                self.invoke("npm")
            self.assertEqual(json.loads(self.plan.read_bytes()), self.packed)
            self.assertFalse(self.output.exists())
        self.records[tags_url("engine")] = {"latest": "1.2.3"}
        self.assertEqual(self.invoke("npm"), "true")

    def test_npm_prerelease_must_not_own_latest(self):
        self.npm("beta")
        self.records.update(self.npm_records)
        self.assertEqual(self.invoke("npm"), "false")
        self.records[tags_url("engine")]["latest"] = VERSION + "-beta.0"
        with self.assertRaisesRegex(SystemExit, "incomplete"):
            self.invoke("npm", "--verify")

    def test_npm_prerelease_requires_matching_pre_state(self):
        self.npm("beta")
        Path(".changeset/pre.json").unlink()
        self.invalid("npm", "bad npm version")

    def test_registry_body_interruption_is_retried(self):
        self.rust()
        self.invoke("crate")
        for error in [ConnectionResetError(), http.client.IncompleteRead(b"partial")]:
            with self.subTest(error=error), patch("urllib.request.urlopen") as fetch:
                response = fetch.return_value.__enter__.return_value
                response.status = 200
                response.read.side_effect = [error, checks.encode(self.rust_record)]
                self.invoke("crate", "--verify")
                self.assertEqual(fetch.call_count, 2)


if __name__ == "__main__":
    unittest.main()
