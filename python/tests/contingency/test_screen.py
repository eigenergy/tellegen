import gc
import json
import math
from concurrent.futures import ThreadPoolExecutor

import pytest
import tellegen
from tellegen.contingency import ContingencyList, Monitoring, Screener


@pytest.fixture
def named():
    return ContingencyList("""CONTINGENCY 'N'
OPEN LINE FROM BUS 1 TO BUS 2
END
CONTINGENCY 'N'
OPEN LINE FROM BUS 2 TO BUS 9
END
CONTINGENCY 'S'
OPEN LINE FROM BUS 2 TO BUS 3
END
END
""")


def test_dc_matrix_owns_native_f64_and_row_edits_are_local(triangle):
    study = Screener(triangle)
    assert study.screen().flow_shape == (0, 3)
    report = study.screen(flow_table=True)
    assert report.flow_shape == (3, 3)
    rows = report.flow_table
    for row, want in zip(
        rows, [[None, -20, 90], [20, None, 110], [90, 110, None]], strict=True
    ):
        for got, value in zip(row["post_mw"], want, strict=True):
            if value is None:
                assert got is None
            else:
                assert got == pytest.approx(value, abs=1e-6)
    assert json.loads(report.to_json()) == report.raw
    rows[0]["post_mw"][0] = 9999
    assert report.flow_table[0]["post_mw"][0] is None
    view = report.flow_values
    assert (view.readonly, view.format, view.shape) == (True, "d", (9,))
    with pytest.raises(TypeError):
        view[0] = 1
    study.set_dispatch({2: 45})
    assert study.screen(flow_table=True).flow_values[3] == pytest.approx(45)
    del report, study
    gc.collect()
    assert math.isnan(view[0])
    assert view[3] == pytest.approx(20)


def test_chunk_parallel_range_and_unresolved_positions(triangle, named):
    study = Screener(triangle)
    for operation in (study.screen, lambda **opts: study.screen_list(named, **opts)):
        expected = operation(flow_table=True)
        for threads, chunk in [(1, 1), (1, 2), (2, 1), (0, 3)]:
            report = operation(threads=threads, chunk=chunk, flow_table=True)
            assert report.raw == expected.raw
        empty = operation(start=99, count=1, flow_table=True)
        assert empty.flow_shape == (3, 0)
        assert empty.summary()["start"] == 3
        assert empty.total == 3
        subset = operation(start=1, count=2, flow_table=True)
        assert subset.cases == expected.cases[1:]
        assert subset.outages == expected.outages[1:]
        assert subset.flow_shape == (3, 2)
        for row, base in zip(subset.flow_table, expected.flow_table, strict=True):
            assert row["post_mw"] == base["post_mw"][1:]
        assert subset.violations == expected.violations
    assert [x["name"] for x in expected.cases] == ["N", "N", "S"]
    assert expected.summary()["unresolved"] == 1
    assert "no_such_branch" in expected.cases[1]["unresolved"]
    assert all(r["post_mw"][1] is None for r in expected.flow_table)
    study.restrict_outages(kv=(220, 240))
    with pytest.raises(tellegen.TellegenInputError, match="restrict_outages"):
        study.screen_list(named)
    study.restrict_outages()
    assert study.screen_list(named).total == 3


def test_batch_stopping_and_python_errors_leave_study_usable(triangle, named):
    study = Screener(triangle)
    visits = []

    def stop(done, total):
        visits.append((done, total))
        return done < 2

    with pytest.raises(tellegen.TellegenSolveError) as error:
        study.screen_list(named, chunk=1, progress=stop)
    assert (error.value.code, error.value.engine_code) == (
        "SOLVE.CANCELLED",
        "cancelled",
    )
    assert visits == [(0, 3), (1, 3), (2, 3)]

    def broken(_done, _total):
        raise RuntimeError("callback failed")

    def finished(_done, _total):
        raise StopIteration

    with pytest.raises(RuntimeError, match="callback failed"):
        study.screen(progress=broken)
    with pytest.raises(tellegen.TellegenSolveError, match="cancelled"):
        study.screen(progress=finished)
    visits.clear()
    study.screen(chunk=2, progress=lambda i, n: visits.append((i, n)))
    assert visits == [(0, 3), (2, 3), (3, 3)]


def test_nested_monitor_cache_resolution_and_shared_reads(triangle):
    study = Screener(triangle)
    all_lines = Monitoring(
        "MONITOR BRANCHES IN SUBSYSTEM 'All'\nEND",
        "SUBSYSTEM 'All'\nBUS 1\nBUS 2\nBUS 3\nEND\nEND",
    )
    one_line = Monitoring(all_lines.mon, "SUBSYSTEM 'All'\nBUS 1\nBUS 2\nEND\nEND")

    def nested(done, _total):
        if done:
            assert len(study.operating_point(monitoring=one_line)["branches"]) == 1

    report = study.screen(monitoring=all_lines, progress=nested, chunk=1)
    assert len(report.lines) == 3
    assert report.flow_shape == (0, 3)

    def run(index):
        return len(study.screen(monitoring=one_line if index % 2 else all_lines).lines)

    with ThreadPoolExecutor(max_workers=3) as pool:
        assert list(pool.map(run, range(16))) == [3, 1] * 8


@pytest.mark.parametrize(
    "invalid",
    [
        {"threads": 257},
        {"threads": 2, "progress": lambda *_: None},
        {"chunk": 0},
        {"start": -1},
        {"count": 1, "threads": 0},
        {"threshold": float("inf")},
        {"block": 0},
    ],
)
def test_invalid_schedule_or_settings(triangle, invalid):
    with pytest.raises(tellegen.TellegenInputError):
        Screener(triangle).screen(**invalid)


def test_exact_threshold_neighbors_and_rating_choice(triangle):
    study = Screener(triangle)
    peak = max(x["worst_loading"] for x in study.screen().outages)
    assert not study.screen(threshold=peak).violations
    assert not study.screen(threshold=math.nextafter(peak, math.inf)).violations
    assert study.screen(threshold=math.nextafter(peak, 0)).violations
    assert not study.screen(rating="b").violations
    assert study.screen().summary()["lines_above_threshold"] == 2


@pytest.mark.parametrize("limit", [0, "Infinity"])
def test_zero_is_binding_and_unlimited_is_unrated(triangle, limit):
    module = json.loads(triangle.module_json)
    module["value"]["data"]["branches"][0]["rate_a"] = limit
    report = Screener(json.dumps(module)).screen(flow_table=True)
    row = json.loads(report.to_json())["flow_table"][0]
    assert row["rate_mw"] == (0 if limit == 0 else None)
    assert row["post_loading"] == [None, None, None]
    assert row["post_mw"][1] == pytest.approx(-20)
    assert sum(v["line"] == 1 for v in report.violations) == (2 if limit == 0 else 0)
