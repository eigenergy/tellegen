"""Restore saved study results through the native report schemas."""

import json

from .. import _tellegen
from .._guard import guard
from ._ac import AcScreenReport, PowerFlowResult
from ._report import ScreenReport


@guard
def read_report(text: str) -> ScreenReport | AcScreenReport | PowerFlowResult:
    """Read a full screen or power-flow report, checking slice dimensions."""
    metadata, buffer = _tellegen._contingency_report(text)
    data = json.loads(metadata)
    if "buses" in data:
        return PowerFlowResult(data, {})
    report = AcScreenReport if data["basis"] == "ac" else ScreenReport
    return report(data, buffer)
