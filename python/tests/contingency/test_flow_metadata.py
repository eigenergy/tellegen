import json
import math

from tellegen.contingency import AcScreener, Screener, read_report


def test_flow_metadata_is_detached_even_for_nested_equipment_keys(triangle):
    data = Screener(triangle).screen(flow_table=True).raw
    data["flow_table"][0].update(
        three_winding_buses=[1, 2, 3], three_winding_circuit="T"
    )
    report = read_report(json.dumps(data))
    original = report.to_json()
    report.flow_table[0]["three_winding_buses"].reverse()
    assert report.to_json() == original
    report.raw["flow_table"][0]["three_winding_buses"][1] = 10
    assert report.to_json() == original


def test_unrepresentable_loading_preserves_finite_mw_and_round_trips(triangle):
    source = json.loads(triangle.module_json)
    source["value"]["data"]["branches"][0]["rate_a"] = 1e-307
    report = Screener(json.dumps(source)).screen(flow_table=True)
    row = report.flow_table[0]
    assert row["rate_mw"] > 0
    assert math.isfinite(row["post_mw"][1])
    assert row["post_loading"][1] is None
    assert read_report(report.to_json()).raw == report.raw


def test_zero_limit_violations_count_each_affected_line_once(triangle, named):
    source = json.loads(triangle.module_json)
    for line in source["value"]["data"]["branches"]:
        line.update(rate_a=0, rate_b=0)
    for kind in (Screener, AcScreener):
        study = kind(json.dumps(source))
        for report in (study.screen(), study.screen_list(named)):
            lines = {v["line"] for v in report.violations}
            assert lines and all(v["post_loading"] is None for v in report.violations)
            assert report.summary()["lines_above_threshold"] == len(lines)
