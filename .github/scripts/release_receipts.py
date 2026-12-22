#!/usr/bin/env python3
"""Validate release archives, filter identical uploads and verify published bytes."""

from __future__ import annotations

import argparse
import hashlib
import http.client
import json
import os
import re
import shutil
import stat
import tarfile
import time
import tomllib
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from base64 import b64encode
from email import policy
from email.parser import BytesHeaderParser
from pathlib import Path, PurePosixPath, PureWindowsPath

from release_io import MANIFEST, PACKAGES, encode, output, require

# Delays before reads. Immutable mismatches fail on the first observation.
DELAYS = (0, 2, 5, 10, 20, 30)
# npm can accept a tarball minutes before its version or dist-tag is visible.
# Poll read-only endpoints for about five minutes, never retry the upload.
NPM_DELAYS = DELAYS + (30,) * 8
PLATFORMS = {"linux-x86_64", "linux-aarch64", "macos-x86_64", "macos-arm64", "windows-x64"}
PLAN = "publish-plan.json"


def unique_object(pairs):
    value = dict(pairs)
    require(len(value) == len(pairs), "duplicate JSON key")
    return value


def parse(data):
    obj = json.loads(data, object_pairs_hook=unique_object)
    require(isinstance(obj, dict), "expected a JSON object")
    return obj


def registry(url):
    request = urllib.request.Request(url, headers={
        "User-Agent": "Tellegen-release-check (https://github.com/eigenergy/tellegen)",
        "Cache-Control": "no-cache",
    })
    try:
        with urllib.request.urlopen(request, timeout=15) as response:
            require(response.status == 200, "registry unavailable")
            return parse(response.read())
    except urllib.error.HTTPError as error:
        error.close()
        if error.code != 404:
            raise
        return None


def integrity(archive, algorithm):
    return algorithm + "-" + b64encode(hashlib.new(algorithm, archive).digest()).decode()


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def directory(folder, children=()):
    require(folder.is_dir() and not folder.is_symlink(), f"unsafe or missing directory {folder}")
    files = set()
    for entry in folder.iterdir():
        is_child = entry.name in children
        require(not entry.is_symlink() and (entry.is_dir() if is_child else entry.is_file()),
                f"unexpected artifact {entry}")
        if not is_child:
            files.add(entry.name)
    return files


def member(path, seen):
    clean = path.removesuffix("/")
    require(clean and "\\" not in clean and clean == str(PurePosixPath(clean))
            and not clean.startswith("/") and not PureWindowsPath(clean).drive
            and ".." not in clean.split("/") and clean not in seen,
            f"unsafe or duplicate archive member {path}")
    seen.add(clean)


def tar_metadata(path, root, names):
    seen, found = set(), {}
    with tarfile.open(path, "r:gz") as archive:
        for entry in archive:
            member(entry.name, seen)
            if entry.isdir() and entry.name == root:
                continue
            require(entry.name.startswith(root + "/") and (entry.isfile() or entry.isdir()),
                    f"unexpected entry in {path.name}")
            relative = entry.name[len(root) + 1:]
            if relative in names:
                require(entry.isfile(), f"invalid {relative}")
                found[relative] = archive.extractfile(entry).read()
        # Tar ends at the zero blocks, before gzip has checked its footer.
        while tail := archive.fileobj.read(1024 * 1024):
            require(not tail.strip(b"\0"), f"unexpected trailing data in {path.name}")
    return found


def check_identity(metadata, name, version):
    require(metadata.get("name") == name and metadata.get("version") == version,
            f"wrong identity for {name}@{version}")


def cargo_identity(data, name, version):
    check_identity(tomllib.loads(data.decode())["package"], name, version)


def crate_digest(folder, name):
    require(directory(folder, {"tmp-crate"}) == {name}, "expected just the planned crate")
    path = folder / name
    digest = sha256(path)
    # cargo package --no-verify also leaves a staging copy on recent Cargo.
    staging = folder / "tmp-crate"
    if staging.exists():
        require(directory(staging) == {name} and sha256(staging / name) == digest,
                "unexpected Cargo staging contents")
    return digest


def crate(folder, version):
    root = f"tellegen-{version}"
    name = root + ".crate"
    digest = crate_digest(folder, name)
    found = tar_metadata(folder / name, root, {"Cargo.toml", "Cargo.toml.orig", ".cargo_vcs_info.json"})
    if vcs := found.pop(".cargo_vcs_info.json", None):
        source = parse(vcs)
        require(source.get("path_in_vcs") == "crates/tellegen"
                and source["git"].get("dirty", False) is False, "unexpected crate source")
    require("Cargo.toml" in found, "missing Cargo.toml")
    for data in found.values():
        cargo_identity(data, "tellegen", version)
    return {name: digest}


def headers(data):
    parsed = BytesHeaderParser(policy=policy.default).parsebytes(data)
    require(not parsed.defects, "malformed package metadata")
    return parsed


def python_identity(data, version):
    info = headers(data)
    require(info.get_all("Name") == ["tellegen"] and info.get_all("Version") == [version],
            "wrong Python distribution identity")


def sdist(path, version):
    manifests = {f"crates/{pkg}/Cargo.toml": pkg for pkg in ("tellegen", "tellegen-py")}
    found = tar_metadata(path, f"tellegen-{version}", {"PKG-INFO", "pyproject.toml", *manifests})
    require("PKG-INFO" in found, "missing sdist PKG-INFO")
    python_identity(found["PKG-INFO"], version)
    for filename, package in manifests.items():
        if filename in found:
            cargo_identity(found[filename], package, version)
    require("crates/tellegen-py/Cargo.toml" in found and "pyproject.toml" in found,
            "missing Python build manifest")
    project = tomllib.loads(found["pyproject.toml"].decode())["project"]
    require(project.get("name") == "tellegen"
            and (project.get("version") == version or
                 ("version" not in project and "version" in project.get("dynamic", []))),
            "wrong sdist project identity")


def wheel_tags(name, version):
    prefix = f"tellegen-{version}-cp311-abi3-"
    require(name.startswith(prefix) and name.endswith(".whl"), f"unexpected wheel {name}")
    tags = name[len(prefix):-4].split(".")
    first = tags[0]
    if match := re.fullmatch(r"manylinux(?:2014|_2_[0-9]+)_(x86_64|aarch64)", first):
        arch = match[1]
        aliases = {f"manylinux2014_{arch}", f"manylinux_2_17_{arch}"}
        require(len(tags) == 1 or len(tags) == 2 and set(tags) == aliases,
                "ambiguous manylinux tags")
        platform = "linux-" + arch
    elif match := re.fullmatch(r"macosx_[0-9]+_[0-9]+_(x86_64|arm64)", first):
        require(len(tags) == 1, "ambiguous macOS tags")
        platform = "macos-" + match[1]
    else:
        require(tags == ["win_amd64"], f"unsupported wheel platform in {name}")
        platform = "windows-x64"
    return platform, sorted(f"cp311-abi3-{tag}" for tag in tags)


def check_python_files(files, version):
    source = f"tellegen-{version}.tar.gz"
    require(len(files) == 6 and source in files, "expected one sdist and five wheels")
    platforms = {wheel_tags(name, version)[0] for name in files if name != source}
    require(platforms == PLATFORMS, "missing or duplicate wheel platform")


def wheel(path, version):
    _, tags = wheel_tags(path.name, version)
    info = f"tellegen-{version}.dist-info"
    seen = set()
    with zipfile.ZipFile(path) as archive:
        for entry in archive.infolist():
            member(entry.filename, seen)
            require(not stat.S_ISLNK(entry.external_attr >> 16), "linked wheel entry")
            first = entry.filename.split("/")[0]
            require(not first.endswith(".dist-info") or first == info, "wrong dist-info directory")
        require({info + "/METADATA", info + "/WHEEL"} <= seen, "missing wheel metadata")
        python_identity(archive.read(info + "/METADATA"), version)
        details = headers(archive.read(info + "/WHEEL"))
        require(sorted(details.get_all("Tag", [])) == tags, "wheel tags disagree with filename")
        require(details.get_all("Wheel-Version") == ["1.0"], "unsupported wheel version")
        require(archive.testzip() is None, f"damaged wheel {path.name}")


def pypi(folder, version):
    names = directory(folder)
    check_python_files(names, version)
    for name in names:
        if name.endswith(".whl"):
            wheel(folder / name, version)
        else:
            sdist(folder / name, version)
    return {name: sha256(folder / name) for name in names}


def npm_targets(review):
    pre = Path(".changeset/pre.json")
    tag = "latest"
    if pre.exists():
        state = parse(pre.read_bytes())
        tag = state["tag"]
        require(state.get("mode") == "pre" and tag != "latest"
                and re.fullmatch(r"[A-Za-z][A-Za-z0-9-]*", tag), "bad npm prerelease state")
    targets = {}
    for name, change in review["versions"].items():
        if name == "tellegen":
            continue
        require(name in {f"@tellegen/{pkg}" for pkg in PACKAGES}, "unknown npm package")
        version = change["to"]
        suffix = "" if tag == "latest" else rf"-{re.escape(tag)}\.(0|[1-9][0-9]*)"
        require(re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}" + suffix, version),
                "bad npm version")
        filename = f"{name[1:].replace('/', '-')}-{version}.tgz"
        targets[filename] = dict(name=name, version=version, access="public", kind="publish", tag=tag)
    require(targets, "no npm targets")
    return targets


def npm_files(folder):
    require(directory(folder, {"packages"}) == {PLAN}, "extra or missing npm plan files")
    return directory(folder / "packages")


def npm(folder, targets):
    require(npm_files(folder) == targets.keys(), "extra or missing npm tarballs")
    packed = parse((folder / PLAN).read_bytes())
    source_path = folder.parent / PLAN
    require(source_path.is_file() and not source_path.is_symlink(), "missing or unsafe npm plan")
    source = parse(source_path.read_bytes())
    require(set(packed) == {"version", "plan"} and type(packed["version"]) is int
            and packed["version"] == 1,
            "unexpected packed npm plan")
    original = [[{k: v for k, v in item.items() if k != "tarball"} for item in group]
                for group in packed["plan"]]
    require(source == {"version": 1, "plan": original}, "pack changed the npm plan")
    files = {}
    batches = {item["name"]: i for i, group in enumerate(original) for item in group}
    for group in packed["plan"]:
        for item in group:
            tar = item["tarball"]
            name = tar["path"].removeprefix("packages/")
            require(name in targets and name not in files and tar["path"] == f"packages/{name}"
                    and set(tar) == {"path", "integrity"} and item == {**targets[name], "tarball": tar},
                    "duplicate or unplanned npm tarball")
            path = folder / tar["path"]
            data = path.read_bytes()
            require(integrity(data, "sha256") == tar["integrity"], "pack checksum mismatch")
            found = tar_metadata(path, "package", {"package.json"})
            require("package.json" in found, "missing package/package.json")
            package = parse(found["package.json"])
            check_identity(package, item["name"], item["version"])
            require(not package.get("private") and package.get("publishConfig") == {"access": "public"},
                    "unexpected npm publish settings")
            reviewed = parse(Path("packages", item["name"].split("/")[1], "package.json").read_bytes())
            for key in ("dependencies", "peerDependencies", "optionalDependencies"):
                deps = package.get(key, {})
                require(deps == reviewed.get(key, {}), f"changed npm {key} for {item['name']}")
                require(all(batches[d] < batches[item["name"]] for d in deps if d in batches),
                        "unsafe npm publication order")
            files[name] = integrity(data, "sha512")
    require(files.keys() == targets.keys(), "incomplete npm pack plan")
    return files, packed


def npm_version_order(version, tag):
    stable, _, pre = version.partition("-")
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", stable)
            and (not pre and tag == "latest" or tag != "latest"
                 and re.fullmatch(rf"{re.escape(tag)}\.[0-9]+", pre)), "unexpected npm dist-tag version")
    return (*map(int, stable.split(".")), int(pre.split(".")[-1]) if pre else 0)


def missing_npm(targets, files, verify):
    pending = set()
    for filename, item in targets.items():
        name, version = item["name"], item["version"]
        package = urllib.parse.quote(name, safe="@")
        record = registry(f"https://registry.npmjs.org/{package}/{version}")
        tag = item["tag"]
        url = f"https://registry.npmjs.org/-/package/{package}/dist-tags"
        if record is None:
            if not verify:
                tags = registry(url) or {}
                require(tag == "latest" or tags.get("latest") != version,
                        f"prerelease already owns latest for {name}")
                if tag in tags:
                    current = tags[tag]
                    require(isinstance(current, str)
                            and npm_version_order(current, tag) < npm_version_order(version, tag),
                            f"ambiguous or newer npm dist-tag for {name}")
            pending.add(filename)
            continue
        check_identity(record, name, version)
        require(record["dist"]["integrity"] == files[filename], f"npm checksum mismatch for {name}")
        tags = registry(url)
        if not tags or tags.get(tag) != version or tag != "latest" and tags.get("latest") == version:
            require(verify, f"check npm dist-tags for {name} before publishing, expected {tag}={version}")
            pending.add(f"{name} dist-tag {tag}={version}")
    return pending


def missing_pypi(version, files):
    pending = set(files)
    record = registry(f"https://pypi.org/pypi/tellegen/{version}/json")
    if record is not None:
        check_identity(record["info"], "tellegen", version)
        require(isinstance(record["urls"], list) and record["info"].get("yanked", False) is False,
                "invalid or yanked PyPI release")
        for item in record["urls"]:
            name = item["filename"]
            require(name in pending, f"unexpected or duplicate PyPI file {name}")
            require(item["yanked"] is False and item["digests"]["sha256"] == files[name],
                    f"PyPI checksum mismatch or yanked file {name}")
            pending.remove(name)
    return pending


def missing_crate(version, files):
    record = registry(f"https://crates.io/api/v1/crates/tellegen/{version}")
    if record is None:
        return set(files)
    item = record["version"]
    require(item["crate"] == "tellegen" and item["num"] == version,
            "wrong crates.io package or version")
    require(item["yanked"] is False and item["checksum"] == files[f"tellegen-{version}.crate"],
            "crates.io checksum mismatch or yanked version")
    return set()


def outstanding(target, expected, files, verify=False):
    if target == "npm":
        return missing_npm(expected, files, verify)
    if target == "pypi":
        return missing_pypi(expected, files)
    return missing_crate(expected, files)


def upload_plan(packed, pending):
    groups = [[item for item in group if Path(item["tarball"]["path"]).name in pending]
              for group in packed["plan"]]
    return encode({"version": 1, "plan": [group for group in groups if group]})


def prepare(target, expected, folder, receipt):
    if target == "npm":
        files, packed = npm(folder, expected)
    elif target == "pypi":
        files = pypi(folder, expected)
    else:
        files = crate(folder, expected)
    for name, digest in sorted(files.items()):
        print(name, digest)

    # Finish every identity and registry check before removing a single file.
    pending = outstanding(target, expected, files)
    prepared = set(files) if target == "crate" else pending
    if target == "npm":
        path = folder / PLAN
        path.write_bytes(upload_plan(packed, pending))
        receipt["plan_sha256"] = sha256(path)
        folder = folder / "packages"
    for name in files.keys() - prepared:
        (folder / name).unlink()
    receipt.update(files=files, prepared=sorted(prepared))
    output(missing=str(bool(pending)).lower(),
           receipts=json.dumps(receipt, sort_keys=True, separators=(",", ":")))


def check_prepared(target, folder, receipt):
    names = set(receipt["prepared"])
    if target == "npm":
        require(npm_files(folder) == names and sha256(folder / PLAN) == receipt["plan_sha256"],
                "prepared npm plan or files changed")
        folder = folder / "packages"
    elif target == "crate":
        name, = receipt["files"]
        require(names == {name} and crate_digest(folder, name) == receipt["files"][name],
                "prepared archive changed")
        return
    else:
        require(directory(folder) == names, "prepared files changed")
    for name in names:
        path = folder / name
        digest = integrity(path.read_bytes(), "sha512") if target == "npm" else sha256(path)
        require(digest == receipt["files"][name], f"prepared archive changed: {name}")


def read_receipt(target, expected, folder, identity, check_files):
    require(os.environ.get("RECEIPTS"), "missing trusted RECEIPTS output")
    receipt = parse(os.environ["RECEIPTS"])
    require(all(receipt.get(k) == v for k, v in identity.items()), "receipt for another release")
    files = receipt["files"]
    require(isinstance(files, dict), "invalid file receipts")
    if target == "npm":
        require(files.keys() == expected.keys(), "incomplete npm receipts")
        require(re.fullmatch(r"[0-9a-f]{64}", receipt.get("plan_sha256", "")),
                "invalid npm plan checksum")
    elif target == "pypi":
        check_python_files(files, expected)
    else:
        require(set(files) == {f"tellegen-{expected}.crate"}, "invalid crate receipt")
    for digest in files.values():
        pattern = r"sha512-[A-Za-z0-9+/]{86}==" if target == "npm" else r"[0-9a-f]{64}"
        require(re.fullmatch(pattern, digest), "invalid receipt checksum")
    prepared = receipt["prepared"]
    require(sorted(set(prepared)) == prepared and set(prepared) <= files.keys(), "invalid upload set")
    if check_files or folder.exists() or folder.is_symlink():
        check_prepared(target, folder, receipt)
    return receipt


def preflight(target, expected, folder, receipt):
    """A retry can narrow the prepared set but must never expand it."""
    pending = outstanding(target, expected, receipt["files"])
    require(pending <= set(receipt["prepared"]), "previously published file disappeared")
    if pending and target != "crate":
        # Keep the download intact for the final check against the original job output.
        stage = folder.parent / "release-upload"
        stage.mkdir()
        staged = {**receipt, "prepared": sorted(pending)}
        destination = stage
        if target == "npm":
            packed = (folder / PLAN).read_bytes()
            require(hashlib.sha256(packed).hexdigest() == receipt["plan_sha256"],
                    "prepared npm plan changed during preflight")
            plan = upload_plan(parse(packed), pending)
            (stage / PLAN).write_bytes(plan)
            staged["plan_sha256"] = hashlib.sha256(plan).hexdigest()
            folder = folder / "packages"
            destination = stage / "packages"
            destination.mkdir()
        for name in pending:
            shutil.copyfile(folder / name, destination / name)
        check_prepared(target, stage, staged)
    output(missing=str(bool(pending)).lower())


def verify(target, expected, files):
    delays = NPM_DELAYS if target == "npm" else DELAYS
    for attempt, delay in enumerate(delays, 1):
        if delay:
            time.sleep(delay)
        try:
            pending = outstanding(target, expected, files, verify=True)
        except urllib.error.HTTPError as error:
            if error.code != 429 and not 500 <= error.code < 600:
                raise
            pending = {str(error)}
        except (urllib.error.URLError, TimeoutError, ConnectionError, http.client.IncompleteRead) as error:
            pending = {str(error)}
        if not pending:
            for name, digest in sorted(files.items()):
                print("Verified", name, digest)
            return
        print(f"{target} read {attempt}/{len(delays)} waiting for {sorted(pending)}", flush=True)
    raise SystemExit(f"{target} publication incomplete after {len(delays)} reads")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target", choices=("npm", "pypi", "crate"))
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check-prepared", action="store_true", help="verify files before upload")
    mode.add_argument("--preflight", action="store_true", help="select still missing uploads for this attempt")
    mode.add_argument("--verify", action="store_true", help="only read registries and RECEIPTS")
    parser.add_argument("--check-files", action="store_true", help="require prepared files in verify mode")
    parser.add_argument("--npm-file", help="verify a single just-uploaded npm archive")
    args = parser.parse_args()
    target = args.target
    require(args.verify or not args.check_files, "--check-files requires --verify")
    require(args.npm_file is None or target == "npm" and args.verify,
            "--npm-file requires npm --verify")
    temp = Path(os.environ["RUNNER_TEMP"])
    folder = {"npm": temp / "packages", "pypi": temp / "dist", "crate": Path("target/package")}[target]
    manifest = Path(MANIFEST).read_bytes()
    review = parse(manifest)
    identity = {"target": target, "manifest_sha256": hashlib.sha256(manifest).hexdigest()}
    if target == "npm":
        expected = npm_targets(review)
        identity["tag"] = next(iter(expected.values()))["tag"]
    else:
        expected = review["versions"]["tellegen"]["to"]
        require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", expected), "bad stable version")
    if not (args.verify or args.check_prepared or args.preflight):
        prepare(target, expected, folder, identity)
        return
    check_files = args.check_files or args.check_prepared or (args.preflight and target != "crate")
    receipt = read_receipt(target, expected, folder, identity, check_files)
    if args.preflight:
        preflight(target, expected, folder, receipt)
    elif args.npm_file is not None:
        name = args.npm_file
        require(name in receipt["prepared"], "unprepared npm upload")
        verify(target, {name: expected[name]}, {name: receipt["files"][name]})
    elif args.verify:
        verify(target, expected, receipt["files"])


if __name__ == "__main__":
    main()
