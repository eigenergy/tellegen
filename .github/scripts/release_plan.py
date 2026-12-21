#!/usr/bin/env python3
"""Create and verify the version manifest. No publishing credentials are used."""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import json
import os
import subprocess
import sys
import tempfile
import time
import tomllib
from pathlib import Path

from release_io import MANIFEST, PACKAGES, encode, output, require
from release_receipts import npm_targets, parse

BRANCH = "release-plz-main"
BOT = "tellegen-release[bot]"
VALIDATOR = Path(__file__).resolve().with_name("validate-version-changes.py")


def git(*args, data=None):
    return subprocess.check_output(["git", *args], input=data)


def rev(ref):
    return git("rev-parse", "--verify", ref).decode().strip()


def versions(ref):
    def read(path):
        return git("show", f"{ref}:{path}").decode()

    engine, binding = [
        tomllib.loads(read(f"crates/{name}/Cargo.toml"))["package"]["version"]
        for name in ("tellegen", "tellegen-py")
    ]
    require(engine == binding, "Python and Rust versions differ")
    values = {"tellegen": engine}
    for name in PACKAGES:
        item = parse(read(f"packages/{name}/package.json"))
        require(item["name"] == f"@tellegen/{name}", "unexpected npm package")
        values[item["name"]] = item["version"]
    return values


def manifest(base, tree):
    old = versions(base)
    new = versions(tree)
    changed = {k: v for k, v in new.items() if old[k] != v}
    require(changed, "release patch has no target versions")
    targets = {}
    if "tellegen" in changed:
        version = changed.pop("tellegen")
        targets["crates.io"] = [f"tellegen-{version}.crate"]
        targets["pypi"] = [
            f"tellegen-{version}.tar.gz",
            *(f"tellegen-{version}-cp311-abi3-{platform}.whl" for platform in (
                "*linux*x86_64", "*linux*aarch64", "macosx_*_x86_64", "macosx_*_arm64", "win_amd64"
            )),
        ]
        targets["github"] = [f"v{version}", "tellegen_acopf_wasi.wasm",
                             "ACOPF-SHA256SUMS.txt", "POUNCE-SOURCE.json",
                             "POUNCE-NOTICE.txt", "POUNCE-EPL-2.0.txt"]
        if git("ls-tree", "-z", tree, "--", "crates/tellegen-water-wasi/Cargo.toml"):
            targets["github"].extend([
                "tellegen_water_wasi.wasm", "POUNCE-WATER-EPL-2.0.txt",
                "POUNCE-WATER-NOTICE.txt", "POUNCE-WATER-SOURCE.json", "WATER-SHA256SUMS.txt",
            ])
    if changed:
        targets["npm"] = [f"{name}@{v}" for name, v in changed.items()]
    return {
        "base": base,
        "baseTree": rev(base + "^{tree}"),
        "versionTreeBeforeManifest": tree,
        "versions": {k: {"from": old[k], "to": v} for k, v in new.items() if old[k] != v},
        "artifacts": targets,
        "compatibility": "Review each affected changelog and the Rust API comparison before merging.",
        "recovery": "Verify source and archive digests first. Retry missing outputs only. "
                    "Stop on conflicting bytes. See docs/src/release-receipts.md.",
    }


def validate(mode="combined"):
    subprocess.run([sys.executable, str(VALIDATOR), mode], check=True)


def generate():
    if not git("status", "--porcelain", "--untracked-files=all"):
        output(changed="false")
        return
    validate()
    git("add", "-A", "--", ".")
    validate()
    git("diff", "--cached", "--check")
    tree = git("write-tree").decode().strip()
    plan = manifest(rev("HEAD"), tree)
    patch = git("diff", "--cached", "--binary", "--full-index", "--no-renames", "--no-ext-diff")
    Path(os.environ["RUNNER_TEMP"], "version.patch").write_bytes(patch)
    output(changed="true", sha256=hashlib.sha256(patch).hexdigest(),
           tree=tree, manifest=hashlib.sha256(encode(plan)).hexdigest())


def stage(patch, tree):
    require(not git("status", "--porcelain", "--untracked-files=all"), "dirty release checkout")
    git("apply", "--cached", "--binary", "--whitespace=error", "-", data=patch)
    require(git("write-tree").decode().strip() == tree, "version tree mismatch")
    validate("index")
    # Materialize only the verified index changes, including deletions.
    edits = git("diff", "--cached", "--binary", "--full-index", "--no-renames", "--no-ext-diff")
    git("apply", "--binary", "-", data=edits)
    git("diff", "--quiet")


def apply_patch(patch, tree, digest):
    stage(patch, tree)
    validate()
    plan = manifest(rev("HEAD"), tree)
    contents = encode(plan)
    require(hashlib.sha256(contents).hexdigest() == digest, "release manifest mismatch")
    path = Path(MANIFEST)
    require(not path.is_symlink(), "unsafe manifest")
    path.write_bytes(contents)
    git("add", "--", MANIFEST)
    git("diff", "--cached", "--check")
    return plan


def parent_pair(merge):
    parents = git("show", "-s", "--format=%P", merge).decode().split()
    require(len(parents) == 2, "release needs a two-parent merge")
    base, head = parents
    require(git("show", "-s", "--format=%P", head).decode().strip() == base, "stale release base")
    require(rev(merge + "^{tree}") == rev(head + "^{tree}"), "different merge tree")
    return base, head


def release_pr(pr, repo):
    return (pr["merged_at"] and pr["user"]["login"] == BOT
            and pr["head"]["ref"] == BRANCH and pr["base"]["ref"] == "main"
            and pr["head"]["repo"]["full_name"] == repo == pr["base"]["repo"]["full_name"])


def associated(revision):
    repo = os.environ["GITHUB_REPOSITORY"]
    return [p for p in read_prs(f"repos/{repo}/commits/{revision}/pulls") if release_pr(p, repo)]


def check_crate_source(merge, source):
    """release-plz selects the final commit of the first matching PR."""
    base, head = parent_pair(merge)
    require(head == source, "crate source differs from the reviewed head")
    repo = os.environ["GITHUB_REPOSITORY"]
    prs = read_prs(f"repos/{repo}/commits/{head}/pulls")
    matches = [p for p in prs if p["head"]["ref"].startswith("release-plz")]
    require(len(matches) == 1 and release_pr(matches[0], repo), "missing or ambiguous release PR")
    pr = matches[0]
    require(pr["merge_commit_sha"] == merge and pr["head"]["sha"] == head
            and pr["base"]["sha"] == base, "release PR source changed")
    commits = read_prs(f"repos/{repo}/pulls/{pr['number']}/commits")
    require([c["sha"] for c in commits] == [source], "unexpected release commit list")


def checkout_crate_source(merge, source):
    git("merge-base", "--is-ancestor", merge, "HEAD")
    require(rev(f"HEAD:{MANIFEST}") == rev(f"{merge}:{MANIFEST}"), "release manifest changed")
    check_crate_source(merge, source)
    # release-plz resolves @{upstream} before inspecting the release PR.
    # Keep the local branch on the reviewed commit even if main has advanced.
    git("switch", "--create", "publish-source", "--no-track", source)
    git("branch", "--set-upstream-to=origin/main")
    require(rev("HEAD") == source, "wrong crate checkout")


def verify(merge, prs):
    base, head = parent_pair(merge)
    require(len(prs) == 1 and prs[0]["merge_commit_sha"] == merge
            and prs[0]["head"]["sha"] == head and prs[0]["base"]["sha"] == base,
            "missing or ambiguous version pull request")
    return head, replay(base, head)


def replay(base, head, *, legacy=False):
    # The legacy branch has a crate-only patch and no release manifest.
    patch = git("diff", "--binary", "--full-index", "--no-renames", "--no-ext-diff",
                base, head, "--", ".", f":(exclude){MANIFEST}")
    with tempfile.TemporaryDirectory() as temp:
        work = Path(temp, "review")
        git("clone", "-q", "--shared", "--no-checkout", ".", str(work))
        with contextlib.chdir(work):
            git("checkout", "-q", "--detach", base)
            if legacy:
                stage(patch, rev(head + "^{tree}"))
                validate("legacy")
                return
            raw = git("show", f"{head}:{MANIFEST}")
            plan = apply_patch(patch, parse(raw)["versionTreeBeforeManifest"],
                               hashlib.sha256(raw).hexdigest())
            require(git("write-tree").decode().strip() == rev(head + "^{tree}"),
                    "unexpected files or modes in release tree")
    return plan


def classify():
    merge = rev("HEAD")
    resume = os.environ.get("RESUME_MERGE")
    if resume:
        require(os.environ.get("GITHUB_EVENT_NAME") == "workflow_dispatch"
                and merge == rev("origin/main"), "recovery requires current main")
        # Take the revision from main's history, never from an arbitrary ref
        # supplied to a privileged job. Replay and verify the bot PR below.
        merge = git("log", "-1", "--format=%H", "--first-parent", "HEAD", "--", MANIFEST).decode().strip()
        require(merge == resume, "expected the latest release manifest merge")
    elif not git("diff", "--name-only", "HEAD^1", "HEAD", "--", MANIFEST):
        output(publish="false", npm="false", release="false")
        return
    head, plan = verify(merge, associated(merge))
    targets = plan["artifacts"]
    tag = targets.get("github", [""])[0]
    require(not resume or tag, "the selected release has no crate")
    for candidate in ([tag] if tag else []) + targets.get("npm", []):
        if git("tag", "--list", candidate):
            require(rev(f"refs/tags/{candidate}^{{commit}}") in ({head} if candidate == tag else {head, merge}),
                    f"conflicting tag {candidate}")
    output(release="true", merge=merge, source=head, tag=tag, publish=str(bool(tag)).lower(),
           npm=str("npm" in targets).lower())


def verify_tag(tag):
    revision = rev(f"refs/tags/{tag}^{{commit}}")
    prs = associated(revision)
    require(len(prs) == 1, "tag has no unique release PR")
    merge = prs[0]["merge_commit_sha"]
    git("merge-base", "--is-ancestor", merge, "origin/main")
    head, plan = verify(merge, prs)
    require(revision == head and plan["artifacts"].get("github", [""])[0] == tag,
            "wrong release tag")


def plan_npm():
    """Compare Changesets' registry-aware plan with the reviewed version set.
    Repack even apparently published targets. Prove identity before retrying.
    """
    targets = npm_targets(parse(Path(MANIFEST).read_bytes()))
    expected = {item["name"]: item for item in targets.values()}
    graph = {}
    for name, item in expected.items():
        package = parse(Path("packages", name.split("/")[1], "package.json").read_bytes())
        require(package["name"] == name and package["version"] == item["version"]
                and not package.get("private") and package.get("publishConfig") == {"access": "public"},
                "wrong package or publish configuration")
        graph[name] = {dep for key in ("dependencies", "peerDependencies", "optionalDependencies")
                       for dep in package.get(key, {}) if dep in expected}
    path = Path(os.environ["RUNNER_TEMP"], "publish-plan.json")
    supplied = parse(path.read_bytes())
    require(set(supplied) == {"plan", "version"} and type(supplied["version"]) is int
            and supplied["version"] == 1, "unknown npm plan")
    seen = {}
    require(isinstance(supplied["plan"], list), "invalid npm plan")
    for i, group in enumerate(supplied["plan"]):
        require(isinstance(group, list) and group, "invalid npm group")
        for item in group:
            require(isinstance(item, dict) and isinstance(item.get("name"), str), "invalid npm item")
            name = item["name"]
            require(item == expected.get(name) and name not in seen, "unreviewed npm output")
            seen[name] = i
    for name, level in seen.items():
        require(all(seen.get(d, -1) < level for d in graph[name]), "unsafe npm publication order")
    groups = []
    while graph:
        batch = sorted(n for n, deps in graph.items() if not deps.intersection(graph))
        require(batch, "cyclic npm release")
        groups.append([expected[n] for n in batch])
        for name in batch:
            del graph[name]
    path.write_bytes(encode({"version": 1, "plan": groups}))


def read_prs(endpoint):
    pages = json.loads(subprocess.check_output(["gh", "api", "--paginate", "--slurp", endpoint]))
    return [pr for page in pages for pr in page]


def writer(repo, expected, prs):
    """Refresh a branch only when the exact tip belongs to our bot's pull request."""
    active = [p for p in prs if p["state"] == "open"]
    require(len(active) <= 1, "ambiguous open version PR")
    if not expected:
        require(not active, "open PR without version branch")
        return None, None
    matches = [p for p in (active or prs) if p["head"]["sha"] == expected
               and p["head"]["ref"] == BRANCH and p["base"]["ref"] == "main"
               and p["user"]["login"] == BOT and p["head"]["repo"]["full_name"] == repo
               and p["base"]["repo"]["full_name"] == repo and (active or p.get("merged_at"))]
    require(len(matches) == 1, "unrecognized version branch, refusing to overwrite")
    identity = "41898282+github-actions[bot]@users.noreply.github.com"
    require(git("show", "-s", "--format=%ae%n%ce", expected).decode().split() == [identity] * 2
            and len(git("show", "-s", "--format=%P", expected).split()) == 1,
            "unexpected commit on version branch")
    git("merge-base", "--is-ancestor", expected + "^", "HEAD")
    if not active:
        git("merge-base", "--is-ancestor", expected, "HEAD")
    legacy = not git("ls-tree", "-z", expected, "--", MANIFEST)
    plan = replay(rev(expected + "^"), expected, legacy=legacy)
    return (matches[0], plan) if active else (None, None)


def check_writer():
    repo = os.environ["GITHUB_REPOSITORY"]
    prs = read_prs(f"repos/{repo}/pulls?state=all&base=main&head={repo.split('/')[0]}:{BRANCH}")
    ref = f"refs/remotes/origin/{BRANCH}"
    expected = rev(ref) if git("for-each-ref", "--format=%(refname)", ref) else ""
    pr, plan = writer(repo, expected, prs)
    current = bool(pr and plan and matches_text(pr, *pr_text(repo, expected, plan)))
    output(expected=expected, number=pr["number"] if pr else "", current=str(current).lower())


def changesets():
    root = Path(".changeset")
    state = root / "pre.json"
    exiting = state.is_file() and parse(state.read_bytes())["mode"] == "exit"
    ordinary = any(path.name != "README.md" for path in root.glob("*.md"))
    pending = ordinary or (exiting and any((root / "pre").glob("*.md")))
    output(pending=str(pending).lower())


def pr_text(repo, head, plan):
    changes = "\n".join(f"- {name} from {v['from']} to {v['to']}" for name, v in sorted(plan["versions"].items()))
    body = (
        "Review the following version updates before publication.\n\n" + changes
        + "\n\nThe [release manifest](https://github.com/" + repo + "/blob/" + head + "/.github/release.json) lists the source, "
        "expected artifacts and recovery steps. Merging this PR with a merge commit starts publication."
    )
    return "Release tellegen", body


def matches_text(pr, title, body):
    return pr["title"] == title and (pr["body"] or "").replace("\r\n", "\n") == body


def version_tip(repo):
    ref = f"heads/{BRANCH}"
    result = parse(subprocess.check_output(["gh", "api", f"repos/{repo}/git/ref/{ref}"]))
    require(result["ref"] == "refs/" + ref and result["object"]["type"] == "commit",
            "unexpected version ref")
    return result["object"]["sha"]


def update_pr():
    repo = os.environ["GITHUB_REPOSITORY"]
    owner = repo.split("/")[0]
    previous = os.environ["EXPECTED"]
    endpoint = f"repos/{repo}/pulls"
    head = rev("HEAD")
    plan = parse(Path(MANIFEST).read_bytes())
    require(plan["base"] == os.environ["GITHUB_SHA"] == rev("HEAD^"), "stale source")
    title, body = pr_text(repo, head, plan)
    args = ["-f", "title=" + title, "-f", "body=" + body]

    # The verified old version commit has exactly one parent. GitHub can
    # still show that base even after the PR head has caught up to the push.
    previous_base = rev(previous + "^") if previous else None

    def expected(pr, *, allow_lag=False):
        return (pr["state"] == "open" and pr["user"]["login"] == BOT
                and pr["head"]["ref"] == BRANCH and pr["base"]["ref"] == "main"
                and (pr["head"]["sha"] == head or (allow_lag and previous and pr["head"]["sha"] == previous))
                and (pr["base"]["sha"] == plan["base"]
                     or (allow_lag and previous_base and pr["base"]["sha"] == previous_base))
                and pr["head"]["repo"]["full_name"] == pr["base"]["repo"]["full_name"] == repo)

    # The ref and PR can lag the push independently. Only the verified lease
    # may still be visible. Never retry the push or the PR mutation.
    for delay in (0, 1, 2, 4, 8):
        if delay:
            print(f"Waiting {delay}s for the version branch and PR to reach the GitHub API", flush=True)
            time.sleep(delay)
        tip = version_tip(repo)
        require(tip and tip in (head, previous), "version branch changed during refresh")
        prs = read_prs(f"{endpoint}?state=open&base=main&head={owner}:{BRANCH}")
        require(len(prs) <= 1, "ambiguous open version PR")
        require((str(prs[0]["number"]) if prs else "") == os.environ["EXPECTED_PR"],
                "version PR changed during refresh")
        if prs:
            require(expected(prs[0], allow_lag=True), "unexpected version PR")
        if tip == head and (not prs or expected(prs[0])):
            break
    else:
        raise SystemExit("version ref and PR did not converge on the pushed commit")

    # Refuse a competing push or newer main even if REST still shows our head.
    refs = {"refs/heads/main": plan["base"], f"refs/heads/{BRANCH}": head}
    live = git("ls-remote", "--heads", "origin", *refs).decode().splitlines()
    require(sorted(live) == sorted(f"{sha}\t{ref}" for ref, sha in refs.items()),
            "release refs changed during refresh")
    if prs:
        endpoint += "/" + str(prs[0]["number"])
        method = "PATCH"
    else:
        args += ["-f", "base=main", "-f", "head=" + BRANCH]
        method = "POST"
    pr = parse(subprocess.check_output(["gh", "api", endpoint, "-X", method, *args]))
    require(expected(pr) and matches_text(pr, title, body)
            and (not prs or pr["number"] == prs[0]["number"]),
            "could not confirm version PR")


def npm_tags():
    repo = os.environ["GITHUB_REPOSITORY"]
    merge = os.environ["MERGE"]
    head = rev("HEAD")
    require(parent_pair(merge)[1] == head, "tag source changed")
    planned = npm_targets(parse(Path(MANIFEST).read_bytes()))
    tags = [f"{item['name']}@{item['version']}" for item in planned.values()]
    missing = []
    for tag in tags:
        if git("tag", "--list", tag):
            require(rev(f"refs/tags/{tag}^{{commit}}") in {merge, head}, f"conflicting tag {tag}")
        else:
            missing.append(tag)
    for tag in missing:
        response = parse(subprocess.check_output(
            ["gh", "api", f"repos/{repo}/git/refs", "-X", "POST",
             "-f", "ref=refs/tags/" + tag, "-f", "sha=" + head]))
        require(response["object"]["sha"] == head and response["ref"] == "refs/tags/" + tag,
                "unexpected package tag")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=(
        "generate", "apply", "classify", "verify-tag", "npm", "writer",
        "update-pr", "changesets", "npm-tags", "crate-source",
    ))
    command = parser.parse_args().command
    if command == "changesets":
        changesets()
    elif command == "update-pr":
        update_pr()
    elif command == "npm-tags":
        npm_tags()
    elif command == "npm":
        plan_npm()
    elif command == "writer":
        check_writer()
    elif command == "generate":
        generate()
    elif command == "apply":
        patch = Path(os.environ["PATCH"]).read_bytes()
        require(hashlib.sha256(patch).hexdigest() == os.environ["EXPECTED_SHA256"],
                "version patch checksum mismatch")
        apply_patch(patch, os.environ["EXPECTED_TREE"], os.environ["EXPECTED_MANIFEST"])
    elif command == "crate-source":
        checkout_crate_source(os.environ["MERGE"], os.environ["SOURCE"])
    elif command == "verify-tag":
        verify_tag(os.environ["TAG"])
    else:
        classify()


if __name__ == "__main__":
    main()
