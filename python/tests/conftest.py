"""Shared PowerIO writer contract for release and candidate wheels."""

import os

import pytest


@pytest.fixture(scope="session")
def expected_ir_version() -> str:
    return os.environ.get("TELLEGEN_POWERIO_IR_VERSION", "0.12.10")
