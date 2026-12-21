#!/usr/bin/env python3
"""Exercise the release planner with temporary repositories and fake pull requests."""

import contextlib
import hashlib
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import release_plan as planner

REPO = "example/project"
ENGINE = "@tellegen/engine"
SVELTE = "@tellegen/svelte"


def write(path, contents):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(planner.encode(contents) if isinstance(contents, dict) else contents.encode())


def pull(sha, state="open"):
    return {
        "state": state, "merged_at": None, "user": {"login": planner.BOT},
        "head": {"ref": planner.BRANCH, "sha": sha, "repo": {"full_name": REPO}},
        "base": {"ref": "main", "repo": {"full_name": REPO}},
    }


def remote_heads(base="base", head="head"):
    return f"{base}\trefs/heads/main\n{head}\trefs/heads/{planner.BRANCH}\n".encode()


def commit(tree, *parents, message="fixture"):
    arguments = [arg for parent in parents for arg in ("-p", parent)]
    return planner.git("-c", "user.name=fixture", "-c", "user.email=test@example.invalid",
                       "commit-tree", tree, *arguments, "-m", message).decode().strip()


def crate(version, history=""):
    lock = ""
    for name in ("tellegen", "tellegen-py"):
        package = f'name = "{name}"\nversion = "{version}"\n'
        write(f"crates/{name}/Cargo.toml", "[package]\n" + package)
        lock += "[[package]]\n" + package
    write("Cargo.lock", lock)
    write("crates/tellegen/CHANGELOG.md", f"# History\n\n## [{version}]\n\n- Notes.\n{history}")


class Planner(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.runner = root / "runner"
        self.runner.mkdir()
        self.output = root / "outputs"
        self.enterContext(patch.dict(os.environ, RUNNER_TEMP=str(self.runner),
                                     GITHUB_OUTPUT=str(self.output), GITHUB_REPOSITORY=REPO))
        self.repo = root / "source"
        self.repo.mkdir()
        self.enterContext(contextlib.chdir(self.repo))

    def outputs(self):
        return dict(line.split("=", 1) for line in self.output.read_text().splitlines())

    def repository(self, version="1.2.3"):
        planner.git("init", "-q", "--initial-branch=main")
        write(".github/README.md", "Local fixture.\n")
        write("crates/tellegen-water-wasi/Cargo.toml", "[package]\n")
        crate(version)
        for name in planner.PACKAGES:
            write(f"packages/{name}/package.json", {"name": f"@tellegen/{name}", "version": "1.0.0"})
        planner.git("add", "--all")
        base = commit(planner.git("write-tree").decode().strip())
        planner.git("checkout", "-q", "--detach", base)
        planner.git("tag", f"v{version}", base)
        return base

    def test_verified_merge_and_no_op(self):
        base = self.repository()
        planner.generate()
        self.assertEqual(self.outputs(), {"changed": "false"})
        writer = self.runner / "writer"
        planner.git("clone", "-q", "--shared", "--no-checkout", ".", str(writer))
        crate("1.2.4", "\n## [1.2.3]\n\n- Notes.\n")
        planner.generate()
        out = self.outputs()
        delta = (self.runner / "version.patch").read_bytes()
        self.assertEqual(out["sha256"], hashlib.sha256(delta).hexdigest())
        with contextlib.chdir(writer):
            planner.git("checkout", "-q", "--detach", base)
            plan = planner.apply_patch(delta, out["tree"], out["manifest"])
            self.assertEqual(plan["base"], base)
            self.assertEqual(plan["versions"], {"tellegen": {"from": "1.2.3", "to": "1.2.4"}})
            targets = plan["artifacts"]
            self.assertEqual(set(targets), {"crates.io", "pypi", "github"})
            self.assertEqual(len(targets["pypi"]), 6)
            self.assertIn("tellegen_acopf_wasi.wasm", targets["github"])
            self.assertEqual(targets["github"][-5:], [
                "tellegen_water_wasi.wasm", "POUNCE-WATER-EPL-2.0.txt",
                "POUNCE-WATER-NOTICE.txt", "POUNCE-WATER-SOURCE.json", "WATER-SHA256SUMS.txt",
            ])
            tree = planner.git("write-tree").decode().strip()
            head = commit(tree, base)
            merge = commit(tree, base, head)
            pr = dict(base=dict(sha=base), head=dict(sha=head), merge_commit_sha=merge)
            self.assertEqual(planner.verify(merge, [pr]), (head, plan))
            for prs in ([], [pr, pr], [{**pr, "head": {"sha": base}}]):
                with self.assertRaisesRegex(SystemExit, "pull request"):
                    planner.verify(merge, prs)
            original = planner.rev(base + "^{tree}")
            for changed in (commit(original, base, head), commit(tree, commit(original, base), head)):
                with self.assertRaisesRegex(SystemExit, "different merge tree|stale release base"):
                    planner.parent_pair(changed)

    def test_minor_release_replays_from_the_tagged_base(self):
        previous = self.repository("0.3.1")
        write("crates/tellegen/src/lib.rs", "pub struct Updated;\n")
        planner.git("add", "--all")
        tree = planner.git("write-tree").decode().strip()
        base = commit(tree, previous, message="feat: revise API\n\nBREAKING CHANGE: renamed type")
        planner.git("checkout", "-q", "--detach", base)
        crate("0.4.0", "\n## [0.3.1]\n\n- Notes.\n")
        planner.generate()
        out = self.outputs()
        plan = planner.manifest(base, out["tree"])
        self.assertEqual(plan["versions"], {"tellegen": {"from": "0.3.1", "to": "0.4.0"}})
        write(planner.MANIFEST, plan)
        planner.git("add", planner.MANIFEST)
        head = commit(planner.git("write-tree").decode().strip(), base)
        self.assertEqual(planner.replay(base, head), plan)

    def test_reject_unrelated_package_before_materialization(self):
        base = self.repository()
        path = "extra/package.json"
        write(path, {"name": "unexpected"})
        planner.git("add", path)
        tree = planner.git("write-tree").decode().strip()
        delta = planner.git("diff", "--cached", "--binary", "--full-index")
        planner.git("restore", "--staged", "--source", base, path)
        Path(path).unlink()
        with self.assertRaises(subprocess.CalledProcessError):
            planner.stage(delta, tree)
        self.assertFalse(Path(path).exists())

    def test_wrong_checksum_precedes_apply(self):
        file = self.runner / "version.patch"
        file.write_text("changed")
        with patch.dict(os.environ, PATCH=str(file), EXPECTED_SHA256="0" * 64), \
                patch("sys.argv", ["release_plan.py", "apply"]):
            with self.assertRaisesRegex(SystemExit, "checksum mismatch"):
                planner.main()

    def test_bot_owns_only_the_reviewed_tip(self):
        head = "1" * 40
        pr = pull(head)
        planner.writer(REPO, "", [])
        for expected, prs in (("", [pr]), (head, []), (head, [pr, pr]), (head, [pull("2" * 40)]),
                              (head, [{**pr, "user": {"login": "other"}}]),
                              (head, [pull(head, "closed")])):
            with self.assertRaises(SystemExit):
                planner.writer(REPO, expected, prs)
        email = b"41898282+github-actions[bot]@users.noreply.github.com\n"
        for legacy in (False, True):
            with patch.object(planner, "git", side_effect=[
                    2 * email, b"parent", b"", b"" if legacy else b"manifest", b"parent",
            ]), patch.object(planner, "replay") as replay:
                planner.writer(REPO, head, [pr])
                replay.assert_called_once_with("parent", head, legacy=legacy)
        with patch.object(planner, "git", return_value=b"other@example.invalid\n" + email):
            with self.assertRaisesRegex(SystemExit, "unexpected commit"):
                planner.writer(REPO, head, [pr])

    def test_only_matching_merged_pr(self):
        merged = dict(pull("head", "closed"), merged_at="today")
        fork = {**merged, "head": {**merged["head"], "repo": {"full_name": "fork/project"}}}
        other = {**merged, "user": {"login": "other"}}
        with patch.object(planner, "read_prs", return_value=[merged, fork, other, pull("head")]):
            self.assertEqual(planner.associated("merge"), [merged])

    def test_only_the_reviewed_commit_can_be_selected_for_the_crate(self):
        base = self.repository()
        tree = planner.rev(base + "^{tree}")
        head = commit(tree, base)
        merge = commit(tree, base, head)
        pr = dict(pull(head, "closed"), merged_at="now", merge_commit_sha=merge, number=17)
        pr["base"]["sha"] = base
        competing = {**pr, "head": {**pr["head"], "ref": "release-plz-other"}}
        unrelated = {**pr, "head": {**pr["head"], "ref": "feature"}}
        commits = [{"sha": head}]
        with patch.object(planner, "read_prs", side_effect=[[unrelated, pr], commits]) as api:
            planner.check_crate_source(merge, head)
            self.assertEqual([call.args[0] for call in api.call_args_list],
                             [f"repos/{REPO}/commits/{head}/pulls", f"repos/{REPO}/pulls/17/commits"])
        for prs in ([], [competing, pr], [{**pr, "merge_commit_sha": base}],
                    [{**pr, "user": {"login": "other"}}], [pull(head)]):
            with patch.object(planner, "read_prs", return_value=prs), self.assertRaises(SystemExit):
                planner.check_crate_source(merge, head)
        for wrong in ([], [{"sha": base}], commits * 2):
            with patch.object(planner, "read_prs", side_effect=[[pr], wrong]), self.assertRaises(SystemExit):
                planner.check_crate_source(merge, head)
        with self.assertRaises(SystemExit):
            planner.check_crate_source(merge, base)

    def test_recovery_replays_only_the_latest_release_on_main(self):
        base = self.repository()
        write(planner.MANIFEST, {"versions": {}})
        planner.git("add", planner.MANIFEST)
        tree = planner.git("write-tree").decode().strip()
        head = commit(tree, base)
        merge = commit(tree, base, head)
        later = commit(tree, merge)
        planner.git("checkout", "-q", "--detach", later)
        planner.git("update-ref", "refs/remotes/origin/main", later)
        plan = {"artifacts": {"github": ["v1.2.4"]}}
        with patch.dict(os.environ, GITHUB_EVENT_NAME="workflow_dispatch", RESUME_MERGE=merge), \
                patch.object(planner, "associated", return_value=["bot"]) as lookup, \
                patch.object(planner, "verify", return_value=(head, plan)) as verify:
            planner.classify()
            lookup.assert_called_once_with(merge)
            verify.assert_called_once_with(merge, ["bot"])
            self.assertEqual(self.outputs()["source"], head)
            self.assertEqual(self.outputs()["merge"], merge)
            for value in (base, head, later, "HEAD^", "refs/heads/main"):
                with patch.dict(os.environ, RESUME_MERGE=value), self.assertRaisesRegex(SystemExit, "latest"):
                    planner.classify()
            with patch.dict(os.environ, GITHUB_EVENT_NAME="push"), self.assertRaisesRegex(SystemExit, "main"):
                planner.classify()
            verify.assert_called_once()
            plan["artifacts"].clear()
            with self.assertRaisesRegex(SystemExit, "no crate"):
                planner.classify()
            planner.git("update-ref", "refs/remotes/origin/main", merge)
            with self.assertRaisesRegex(SystemExit, "current main"):
                planner.classify()

    def test_crate_publisher_has_an_upstream_at_the_exact_reviewed_commit(self):
        base = self.repository()
        write(planner.MANIFEST, {"versions": {}})
        planner.git("add", planner.MANIFEST)
        tree = planner.git("write-tree").decode().strip()
        head = commit(tree, base)
        merge = commit(tree, base, head)
        later = commit(tree, merge)
        planner.git("remote", "add", "origin", ".")
        planner.git("update-ref", "refs/remotes/origin/main", later)
        planner.git("checkout", "-q", "--detach", later)
        pr = dict(pull(head, "closed"), merged_at="now", merge_commit_sha=merge, number=17)
        pr["base"]["sha"] = base
        with patch.object(planner, "read_prs", side_effect=[[pr], [{"sha": head}]]):
            planner.checkout_crate_source(merge, head)
        self.assertEqual(planner.rev("HEAD"), head)
        self.assertEqual(planner.git("rev-parse", "--abbrev-ref", "--symbolic-full-name",
                                     "@{upstream}").strip(), b"origin/main")
        self.assertEqual(planner.rev("origin/main"), later)

    def test_no_manifest_change_has_no_publish_consequence(self):
        with patch.object(planner, "git", side_effect=[b"merge", b""]), \
                patch.object(planner, "associated") as associated:
            planner.classify()
            associated.assert_not_called()
        self.assertEqual(self.outputs(), dict(release="false", npm="false", publish="false"))

    def test_conflicting_existing_tag(self):
        plan = {"artifacts": {"github": ["v1.2.4"], "npm": [ENGINE + "@1.0.1"]}}
        with patch.object(planner, "associated", return_value=[]), \
                patch.object(planner, "verify", return_value=("head", plan)):
            for revision in (b"other", b"merge"):
                with patch.object(planner, "git", side_effect=[b"merge", b"changed", b"tag", revision]):
                    with self.assertRaisesRegex(SystemExit, "conflicting tag"):
                        planner.classify()
            with patch.object(planner, "git", side_effect=[b"merge", b"changed", b"", b""]):
                planner.classify()
        self.assertEqual(self.outputs(), dict(release="true", merge="merge", source="head", tag="v1.2.4",
                                              publish="true", npm="true"))

    def packages(self, version="1.0.1", tag="latest"):
        write(planner.MANIFEST, {"versions": {name: {"to": version} for name in (ENGINE, SVELTE)}})
        items = []
        for name in (ENGINE, SVELTE):
            package = dict(name=name, version=version, publishConfig={"access": "public"})
            if name == SVELTE:
                package["dependencies"] = {ENGINE: "^" + version}
            write(f"packages/{name.split('/')[1]}/package.json", package)
            items.append(dict(name=name, version=version, tag=tag, access="public", kind="publish"))
        self.plan = self.runner / "publish-plan.json"
        return items

    def test_partial_npm_retries_repack_all_in_dependency_order(self):
        engine, svelte = self.packages()
        for groups in ([], [[engine]], [[svelte]], [[engine], [svelte]]):
            write(self.plan, dict(version=1, plan=groups))
            planner.plan_npm()
            self.assertEqual(json.loads(self.plan.read_bytes()), dict(version=1, plan=[[engine], [svelte]]))
        for groups in ([[svelte], [engine]], [[engine, svelte]], [[engine], [engine]],
                       [[{**engine, "version": "1.1.0"}]], [[{**engine, "extra": 1}]]):
            write(self.plan, dict(version=1, plan=groups))
            with self.assertRaises(SystemExit):
                planner.plan_npm()
        write(self.plan, '{"version":1,"plan":[[]],"plan":[]}')
        with self.assertRaisesRegex(SystemExit, "duplicate JSON key"):
            planner.plan_npm()

    def test_pending_changesets_and_prerelease_exit(self):
        write(".changeset/README.md", "Instructions")
        for mode, pending in [("pre", "false"), ("exit", "true")]:
            write(".changeset/pre.json", {"mode": mode, "tag": "next"})
            write(".changeset/pre/first.md", "Previous change")
            planner.changesets()
            self.assertEqual(self.outputs(), {"pending": pending})
        Path(".changeset/pre.json").unlink()
        planner.changesets()
        self.assertEqual(self.outputs(), {"pending": "false"})
        write(".changeset/next.md", "Next change")
        planner.changesets()
        self.assertEqual(self.outputs(), {"pending": "true"})

    def test_current_version_pr_includes_the_replayed_description(self):
        plan = {"versions": {SVELTE: {"from": "1", "to": "2"}, ENGINE: {"from": "2", "to": "3"}}}
        title, body = planner.pr_text(REPO, "head", plan)
        self.assertLess(body.index(ENGINE), body.index(SVELTE))
        pr = dict(pull("head"), number=123, title=title, body=body.replace("\n", "\r\n"))
        with patch.object(planner, "read_prs", return_value=[pr]), \
                patch.object(planner, "git", return_value=b"ref"), \
                patch.object(planner, "rev", return_value="head"), \
                patch.object(planner, "writer", return_value=(pr, plan)):
            for edits, current in (({}, "true"), ({"body": None}, "false"),
                                   ({"body": "old"}, "false"), ({"body": body, "title": "old"}, "false")):
                pr.update(edits)
                planner.check_writer()
                self.assertEqual(self.outputs(), dict(expected="head", number="123", current=current))

    def test_version_pr_refresh_requires_the_same_bot_and_source(self):
        plan = {"base": "base", "versions": {ENGINE: {"from": "1.0.0", "to": "1.0.1"}}}
        write(planner.MANIFEST, plan)
        title, body = planner.pr_text(REPO, "head", plan)
        pr = dict(pull("head"), number=123, title=title, body=body)
        pr["base"]["sha"] = "base"
        with patch.dict(os.environ, GITHUB_SHA="base", EXPECTED_PR="123", EXPECTED="before"), \
                patch.object(planner, "version_tip", return_value="head"), \
                patch.object(planner, "git", return_value=remote_heads()), \
                patch.object(planner, "rev", side_effect={"HEAD": "head", "HEAD^": "base",
                                                          "before^": "old-main"}.__getitem__), \
                patch.object(planner, "read_prs") as read, \
                patch.object(subprocess, "check_output", return_value=planner.encode(pr)) as api:
            for method, prs in [("POST", []), ("PATCH", [dict(pr, body="old")])]:
                read.return_value = prs
                with patch.dict(os.environ, EXPECTED_PR="123" if prs else ""):
                    planner.update_pr()
                args = api.call_args.args[0]
                self.assertEqual(args[2], f"repos/{REPO}/pulls" + ("/123" if prs else ""))
                self.assertEqual(args[4], method)
                body = next(arg for arg in args if arg.startswith("body="))
                self.assertIn("\n\n- @tellegen/engine from 1.0.0 to 1.0.1\n\n", body)
                self.assertIn(f"https://github.com/{REPO}/blob/head/{planner.MANIFEST}", body)
            api.reset_mock()
            for prs in ([], [pr, pr], [dict(pr, number=456)], [dict(pr, head=pull("old")["head"])],
                        [dict(pr, user={"login": "someone"})],
                        [dict(pr, base=dict(pr["base"], sha="newer"))],
                        [dict(pr, base={"ref": "other", "repo": {"full_name": REPO}})]):
                read.return_value = prs
                with self.assertRaises(SystemExit):
                    planner.update_pr()
            read.return_value = [pr]
            with patch.dict(os.environ, GITHUB_SHA="another"):
                with self.assertRaisesRegex(SystemExit, "stale source"):
                    planner.update_pr()
            api.assert_not_called()
            api.return_value = planner.encode(dict(pr, body="old"))
            with self.assertRaisesRegex(SystemExit, "could not confirm"):
                planner.update_pr()
            api.assert_called_once()
            api.reset_mock()
            api.side_effect = subprocess.CalledProcessError(1, ["gh", "api"])
            with self.assertRaises(subprocess.CalledProcessError):
                planner.update_pr()
            api.assert_called_once()

    def test_version_pr_waits_only_for_the_leased_tip(self):
        plan = {"base": "base", "versions": {}}
        write(planner.MANIFEST, plan)
        title, body = planner.pr_text(REPO, "head", plan)
        pr = dict(pull("head"), number=123, title=title, body=body)
        pr["base"]["sha"] = "base"
        stale = dict(pr, head=dict(pr["head"], sha="before"))
        old_base = dict(pr["base"], sha="old-main")
        fork = dict(stale["head"], repo={"full_name": "fork/project"})

        def ref(sha, branch=planner.BRANCH):
            return planner.encode(dict(ref=f"refs/heads/{branch}", object=dict(type="commit", sha=sha)))

        def listing(row):
            return planner.encode([[row]])

        with patch.dict(os.environ, GITHUB_SHA="base", EXPECTED_PR="123", EXPECTED="before"), \
                patch.object(planner, "rev", side_effect={"HEAD": "head", "HEAD^": "base",
                                                          "before^": "old-main"}.__getitem__), \
                patch("time.sleep") as sleep, patch.object(subprocess, "check_output") as api:
            api.side_effect = [ref("before"), listing(dict(stale, base=old_base)),
                               ref("head"), listing(stale), ref("head"), listing(dict(pr, base=old_base)),
                               ref("head"), listing(pr), remote_heads(), planner.encode(pr)]
            planner.update_pr()
            self.assertEqual(sleep.call_count, 3)
            self.assertEqual([c.args[0][4] for c in api.call_args_list if "-X" in c.args[0]], ["PATCH"])

            for reads in ([ref("other")], [ref("before", "other")],
                          [ref("head"), listing(dict(stale, number=124))],
                          [ref("head"), listing(dict(stale, user={"login": "other"}))],
                          [ref("head"), listing(dict(stale, head=dict(stale["head"], ref="other")))],
                          [ref("head"), listing(dict(stale, head=fork))],
                          [ref("head"), listing(dict(pr, base=dict(old_base, sha="unrelated")))],
                          [ref("head"), listing(dict(pr, base=dict(old_base, ref="other")))],
                          [ref("head"), listing(pr), remote_heads(head="other")],
                          [ref("head"), listing(pr), remote_heads(base="other")]):
                api.reset_mock()
                sleep.reset_mock()
                api.side_effect = reads
                with self.assertRaises(SystemExit):
                    planner.update_pr()
                sleep.assert_not_called()
                self.assertFalse(any("-X" in c.args[0] for c in api.call_args_list))

            for delayed in (stale, dict(pr, base=old_base)):
                api.reset_mock()
                sleep.reset_mock()
                api.side_effect = [ref("head"), listing(delayed)] * 5
                with self.assertRaisesRegex(SystemExit, "did not converge"):
                    planner.update_pr()
                self.assertEqual([c.args[0] for c in sleep.call_args_list], [1, 2, 4, 8])
                self.assertFalse(any("-X" in c.args[0] for c in api.call_args_list))

    def test_package_tags_validate_all_existing_targets_before_writing(self):
        self.packages()
        existing = SVELTE + "@1.0.1"
        ref = "refs/tags/" + ENGINE + "@1.0.1"
        response = {"ref": ref, "object": {"sha": "head"}}
        with patch.dict(os.environ, MERGE="merge"), \
                patch.object(planner, "parent_pair", return_value=("base", "head")), \
                patch.object(planner, "git", side_effect=lambda *args: args[-1] == existing), \
                patch.object(planner, "rev") as rev, \
                patch.object(subprocess, "check_output", return_value=planner.encode(response)) as api:
            rev.side_effect = ["head", "unrelated"]
            with self.assertRaisesRegex(SystemExit, "conflicting tag"):
                planner.npm_tags()
            api.assert_not_called()
            rev.side_effect = ["head", "merge"]
            planner.npm_tags()
            api.assert_called_once()
            args = api.call_args.args[0]
            self.assertIn("ref=" + ref, args)
            self.assertIn("sha=head", args)

    def test_npm_prerelease_matches_receipts(self):
        engine, svelte = self.packages("1.0.1-next.0", "next")
        write(self.plan, dict(version=1, plan=[[engine], [svelte]]))
        for mode, tag in (("exit", "next"), ("pre", "latest"), ("pre", "other")):
            write(".changeset/pre.json", dict(mode=mode, tag=tag))
            with self.assertRaises(SystemExit):
                planner.plan_npm()
        write(".changeset/pre.json", dict(mode="pre", tag="next"))
        planner.plan_npm()


if __name__ == "__main__":
    unittest.main()
