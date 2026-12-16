"""Select one PowerIO case for a tool call and report its diagnostics."""

from __future__ import annotations

import io
import json
import os
from typing import Any, Dict, List, Optional, Tuple

from .._module import module_text

# Severities that are noise in a tool response rather than something the caller
# can act on.
_QUIET_SEVERITIES = frozenset({"debug", "trace"})

def diagnostic_messages(items: Any) -> Tuple[str, ...]:
    """Stable diagnostic codes beside their user-facing descriptions."""
    return tuple(
        f"{item.code}: {item.message}"
        for item in items
        if item.severity not in _QUIET_SEVERITIES
    )


def diagnostic_record(item: Any) -> Dict[str, Any]:
    """One diagnostic in the shape the powerio MCP server reports."""
    record: Dict[str, Any] = {
        "code": item.code,
        "severity": item.severity,
        "message": item.message,
        "target": item.target,
    }
    if item.id:
        record["id"] = item.id
    if item.suggested_action:
        record["suggested_action"] = item.suggested_action
    if item.related:
        record["related"] = list(item.related)
    if item.details is not None:
        record["details"] = item.details
    if item.spans:
        record["spans"] = [
            {
                "source": span.source,
                "byte_start": span.byte_start,
                "byte_end": span.byte_end,
            }
            for span in item.spans
        ]
    return record


def diagnostic_records(items: Any) -> List[Dict[str, Any]]:
    return [diagnostic_record(item) for item in items]


def check_diagnostics(items: Any) -> None:
    """Refuse a module PowerIO marked with an error, before the engine sees it."""
    failures = [item for item in items if item.severity == "error"]
    if failures:
        raise ValueError(
            "PowerIO input fails validation: "
            + "; ".join(diagnostic_messages(failures))
        )


def counts_by_severity(records: List[Dict[str, Any]]) -> Dict[str, int]:
    counts: Dict[str, int] = {}
    for record in records:
        counts[record["severity"]] = counts.get(record["severity"], 0) + 1
    return counts


def select_entry(module: Any, time_index: Optional[int], scenario_id: Optional[str]):
    """Resolve collection selectors to one entry and the module holding it.

    Each level rebuilds the module around the entry it selected, so the levels
    of a nested collection resolve outermost first. A selector naming an absent
    scenario, or an index past the end, says what the collection offers.
    """
    import powerio

    selection: Dict[str, Any] = {}
    value = module.value
    while isinstance(value, (powerio.TimeSeries, powerio.ScenarioSet)):
        if isinstance(value, powerio.ScenarioSet):
            available = list(value.keys())[:20]
            if scenario_id is None:
                raise ValueError(
                    "select scenario_id from the ScenarioSet before solving; "
                    f"scenarios: {available}"
                )
            if scenario_id not in value:
                raise ValueError(
                    f"scenario_id {scenario_id!r} names no entry of the ScenarioSet; "
                    f"scenarios: {available}"
                )
            value = value[scenario_id]
            selection["scenario_id"] = scenario_id
            scenario_id = None
        else:
            if time_index is None:
                raise ValueError(
                    "select time_index from the TimeSeries before solving; "
                    f"{len(value)} entries"
                )
            if (
                isinstance(time_index, bool)
                or not isinstance(time_index, int)
                or time_index < 0
            ):
                raise ValueError("time_index must be a nonnegative integer")
            if time_index >= len(value):
                raise ValueError(
                    f"time_index {time_index} is past the end of a TimeSeries of "
                    f"{len(value)} entries"
                )
            value = value[time_index]
            selection["time_index"] = time_index
            time_index = None
        module = powerio.PioModule.from_value(value)
        value = module.value
    return module, selection


def module_ir(
    powerio_ir: str,
    path: Optional[str],
    source_format: Optional[str],
    time_index: Optional[int],
    scenario_id: Optional[str],
    *,
    checked_path,
    checked_read_tree,
) -> Tuple[str, Dict[str, Any]]:
    """Validate the selected PowerIO input before handing it to the solver."""
    import powerio

    if bool(powerio_ir) == (path is not None):
        raise ValueError("provide exactly one of powerio_ir or path")
    if path is not None:
        path = checked_path(path, purpose="path")
        if os.path.isdir(path):
            path = checked_read_tree(path, purpose="path")
        module = powerio.parse(path, format=source_format)
    else:
        module = powerio.deserialize(io.StringIO(powerio_ir))

    check_diagnostics(module.diagnostics)
    diagnostics = list(module.diagnostics)

    selected, selection = select_entry(module, time_index, scenario_id)
    check_diagnostics(selected.diagnostics)
    if selected is not module:
        diagnostics.extend(selected.diagnostics)
    module = selected

    if isinstance(module.value, powerio.OperatingPoint):
        module = powerio.PioModule.from_value(module.value.network)
        diagnostics.extend(module.diagnostics)

    value_type = module.type_name
    if not isinstance(module.value, (
        powerio.BalancedNetwork, powerio.DcOpfInstance, powerio.AcPfInstance, powerio.AcOpfInstance,
    )):
        raise ValueError(
            "Tellegen tools take a balanced network or a calculation instance; "
            "lower a multiconductor network with a powerio adapter's "
            f"`to_balanced` first. This module states {value_type}."
        )

    records = diagnostic_records(diagnostics)
    tail = {
        "value_type": value_type,
        "selection": selection,
        "diagnostics": records,
        "warnings": list(dict.fromkeys(diagnostic_messages(diagnostics))),
    }
    return module_text(module), tail


def module_summary(ir_text: str) -> Dict[str, Any]:
    """Value type, diagnostics and solved status of a module the engine returned."""
    import powerio

    module = powerio.deserialize(io.StringIO(ir_text))
    records = diagnostic_records(module.diagnostics)
    summary: Dict[str, Any] = {
        "value_type": module.type_name,
        "diagnostics": records,
        "diagnostics_counts": counts_by_severity(records),
        "warnings": list(dict.fromkeys(diagnostic_messages(module.diagnostics))),
    }
    # DcOpfSolution exposes the instance. The result fields are in the saved module.
    data = json.loads(ir_text).get("value", {}).get("data")
    if isinstance(data, dict):
        termination = data.get("termination")
        if isinstance(termination, dict):
            termination = termination.get("kind")
        if isinstance(termination, str):
            summary["termination"] = termination
        objective = data.get("objective")
        if isinstance(objective, (int, float)):
            summary["objective"] = objective
    return summary


def over_input(tail: Dict[str, Any], summary: Dict[str, Any]) -> Dict[str, Any]:
    """Merge a returned module's summary over the input tail it came from.

    The summary's `value_type` deliberately wins: the response describes what
    came back, while the input's diagnostics are carried forward so a warning
    raised on the way in is not lost on the way out.
    """
    merged = {**tail, **summary}
    merged["diagnostics"] = list(tail.get("diagnostics", [])) + list(
        summary.get("diagnostics", [])
    )
    return merged


def bounded(payload: Any, max_elements: int) -> Any:
    """Truncate any array longer than `max_elements`, recursively.

    `{"truncated": true, "count": n, "head": [...]}` keeps the shape readable
    while telling the caller what it is not seeing — better than refusing the
    whole response, which is what the browser's flat character budget does.
    """
    if isinstance(payload, dict):
        return {key: bounded(value, max_elements) for key, value in payload.items()}
    if isinstance(payload, list):
        if len(payload) > max_elements:
            return {
                "truncated": True,
                "count": len(payload),
                "head": [
                    bounded(item, max_elements) for item in payload[:max_elements]
                ],
            }
        return [bounded(item, max_elements) for item in payload]
    return payload


def study_summary(value: Dict[str, Any]) -> Dict[str, Any]:
    """The Study summary a tool returns.

    Takes either a bare `StudySummary` or the `StudyOperationResult` that wraps
    one. Siblings of `summary` are dropped except `experiment`, `comparison`
    and `progress` — in particular `inspected_view`, a full SolveResponse, and
    `demand_changes` never reach the model.
    """
    summary = dict(value.get("summary", value))
    goal = summary.get("active_goal")
    if isinstance(goal, list) and len(goal) == 2:
        summary["active_goal"] = {
            "id": goal[0],
            "request": goal[1]["request"],
            "anchor_state": goal[1]["anchor_state"],
        }
    summary["recent_experiments"] = summary.get("recent_experiments", [])[:3]
    if "experiment" in value:
        summary["experiment"] = value["experiment"]
    comparison = value.get("comparison")
    if comparison:
        summary["comparison"] = {
            key: comparison[key]
            for key in (
                "goal",
                "left",
                "right",
                "left_value",
                "right_value",
                "improvement",
            )
        }
    if "progress" in value:
        summary["progress"] = value["progress"]
    return summary
