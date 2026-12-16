"""Shared manifest and output format for the Tellegen release workflows."""

import json
import os


MANIFEST = ".github/release.json"
PACKAGES = ("analytics", "webmcp", "engine", "svelte")


def require(condition, reason):
    if not condition:
        raise SystemExit(reason)


def output(**values):
    with open(os.environ["GITHUB_OUTPUT"], "a") as f:
        for key, value in values.items():
            print(f"{key}={value}", file=f)


def encode(value):
    return (json.dumps(value, indent=2, sort_keys=True) + "\n").encode()
