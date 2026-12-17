"""Shared manifest and output format for the Tellegen release workflows."""

import json
import os
import re
import subprocess

MANIFEST = ".github/release.json"
PACKAGES = ("analytics", "webmcp", "engine", "svelte")

BREAKING_SUBJECT = re.compile(r"^[A-Za-z]+(\([^)]*\))?!:")
BREAKING_FOOTER = re.compile(r"^BREAKING[ -]CHANGE:", re.MULTILINE)


def commit_messages(span: str, *paths: str) -> list[tuple[str, str, str]]:
    # Read identical, unwrapped messages in PR checks and release replay.
    log = subprocess.check_output([
        "git", "log", "--no-merges", "-z", "--format=%h%x00%B", span, "--", *paths,
    ])
    fields = log.decode(errors="replace").split("\0")[:-1]
    commits = []
    for sha, message in zip(fields[::2], fields[1::2], strict=True):
        subject, _, body = message.partition("\n")
        commits.append((sha, subject, body))
    return commits


def is_breaking(subject: str, body: str = "") -> bool:
    return bool(BREAKING_SUBJECT.match(subject) or BREAKING_FOOTER.search(body))


def require(condition, reason):
    if not condition:
        raise SystemExit(reason)


def output(**values):
    with open(os.environ["GITHUB_OUTPUT"], "a") as f:
        for key, value in values.items():
            print(f"{key}={value}", file=f)


def encode(value):
    return (json.dumps(value, indent=2, sort_keys=True) + "\n").encode()
