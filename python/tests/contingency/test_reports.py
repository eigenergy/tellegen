import csv
import gc
import io
import json
import math
import subprocess
import sys

import pytest
import tellegen
from tellegen.contingency import (
    AcScreener,
    ContingencyList,
    Monitoring,
    PowerFlowOptions,
    Screener,
    power_flow,
    read_report,
)


def test_load_external_reports_uses_native_schemas(triangle, named):
    dc, ac = Screener(triangle), AcScreener(triangle)
    for report in (
        dc.screen(),
        dc.screen(flow_table=True, rating="b"),
        dc.screen(count=0, flow_table=True),
        dc.screen_list(named, start=1, count=2, flow_table=True),
        ac.screen(),
        ac.screen_list(named),
        ac.screen(prefilter=5.0),
        power_flow(triangle),
        power_flow(triangle, pf=PowerFlowOptions(max_iterations=0)),
    ):
        again = read_report(report.to_json())
        assert type(again) is type(report)
        assert again.raw == report.raw
        assert again.summary() == report.summary()
    original = dc.screen(flow_table=True).raw
    original["flow_table"][0]["post_mw"].pop()
    with pytest.raises(tellegen.TellegenInputError, match="dimension"):
        read_report(json.dumps(original))
    with pytest.raises(tellegen.TellegenInputError, match="rows"):
        read_report(json.dumps({**ac.screen().raw, "start": 100}))
    with pytest.raises(tellegen.TellegenInputError):
        read_report('{"basis":"dc","outages":[]}')


def test_zero_and_missing_rates_round_trip(triangle):
    source = json.loads(triangle.module_json)
    first, second, _ = source["value"]["data"]["branches"]
    first["rate_a"] = 0
    second["rate_a"] = "Infinity"
    text = json.dumps(source)
    for result in (
        Screener(text).screen(flow_table=True),
        AcScreener(text).screen(rating="a"),
        power_flow(text),
    ):
        assert read_report(result.to_json()).raw == result.raw
    normal, unlimited, _ = power_flow(text).branches
    assert normal["rate_mva"] == 0
    assert unlimited["rate_mva"] is None
    assert normal["loading"] is None and unlimited["loading"] is None


def test_dc_flow_table_normal_loading_and_selected_emergency_rating(triangle):
    report = Screener(triangle).screen(rating="b", flow_table=True)
    row = report.flow_table[0]
    assert row["pre_loading"] == pytest.approx(abs(row["pre_mw"]) / 100)
    assert row["post_loading"][1] == pytest.approx(20 / 120)
    assert report.lines[0]["pre_loading"] == pytest.approx(abs(row["pre_mw"]) / 120)


def test_csv_quotes_names_and_preserves_absolute_case_positions(triangle, named):
    deck = ContingencyList([{**case, "name": "N, west"} for case in named.cases])
    report = Screener(triangle).screen_list(deck, start=1, flow_table=True)
    buf = io.StringIO(newline="")
    assert report.to_csv(buf, table="flow_table") is None
    lines = list(csv.DictReader(io.StringIO(buf.getvalue())))
    assert list(lines[0]) == ["branch", "1 N, west", "2 N, west"]
    assert lines[0]["1 N, west"] == ""
    assert float(lines[0]["2 N, west"]) == pytest.approx(-20)
    cases = list(csv.DictReader(io.StringIO(report.to_csv(table="cases"))))
    assert [int(r["case"]) for r in cases] == [1, 2]
    assert json.loads(cases[1]["branches"]) == [2]
    generators = list(
        csv.DictReader(io.StringIO(power_flow(triangle).to_csv(table="generators")))
    )
    assert float(generators[1]["pg_mw"]) == 20
    with pytest.raises(ValueError, match="unknown table"):
        report.to_csv(table="unknown")


@pytest.mark.parametrize("screener", [Screener, AcScreener])
def test_tara_includes_require_an_exclusion_file(triangle, screener):
    study = screener(triangle)
    text = "MONITOR BRANCH FROM BUS 1 TO BUS 2\nMONITOR BRANCH FROM BUS 2 TO BUS 3\nEND"
    files = {"skip.exc": "EXCLUDE LINE FROM BUS 1 TO BUS 2 CKT 1"}
    with pytest.raises(tellegen.TellegenInputError) as error:
        study.screen(monitoring=Monitoring(text, dialect="tara", includes=files))
    assert str(error.value) == "include files require an exclusion file"
    assert error.value.engine_code == "invalid_request"
    monitor = Monitoring(
        text, dialect="tara", exc="%include 'skip.exc'", includes=files
    )
    assert [row["branch"] for row in study.screen(monitoring=monitor).lines] == [2]


@pytest.mark.parametrize("screener", [Screener, AcScreener])
@pytest.mark.parametrize(
    ("target", "message"),
    [
        ("missing.exc", "missing include parts/missing.exc"),
        ("drop.exc", "recursive include of parts/drop.exc"),
    ],
)
def test_tara_invalid_include_content(triangle, screener, target, message):
    monitor = Monitoring(
        "MONITOR BRANCH FROM BUS 1 TO BUS 2\nEND",
        dialect="tara",
        exc="%include 'parts/drop.exc'",
        includes={"parts/drop.exc": f"%include '{target}'"},
    )
    with pytest.raises(tellegen.TellegenInputError) as error:
        screener(triangle).screen(monitoring=monitor)
    assert str(error.value) == f"parts/drop.exc:1: {message}"
    assert error.value.code == "REQUEST.MALFORMED"
    assert error.value.engine_code == "invalid_input"


def test_tara_include_text_participates_in_monitor_cache_identity(triangle):
    study = Screener(triangle)
    text = "MONITOR BRANCH FROM BUS 1 TO BUS 2 CKT 1\nMONITOR BRANCH FROM BUS 2 TO BUS 3 CKT 1\nEND"
    files = {"drop.exc": "EXCLUDE LINE FROM BUS 1 TO BUS 2 CKT 1"}
    monitor = Monitoring(
        text, dialect="tara", exc="%include 'drop.exc'", includes=files
    )
    assert [x["branch"] for x in study.screen(monitoring=monitor).lines] == [2]
    files.clear()
    with pytest.raises(tellegen.TellegenInputError, match="missing include"):
        study.screen(monitoring=monitor)
    files["drop.exc"] = "EXCLUDE LINE FROM BUS 2 TO BUS 3 CKT 1"
    assert [x["branch"] for x in study.screen(monitoring=monitor).lines] == [1]


def test_pandas_is_optional_and_flow_frame_reuses_native_doubles(triangle, named):
    pytest.importorskip("pandas")
    np = pytest.importorskip("numpy")
    report = Screener(triangle).screen_list(named, flow_table=True)
    frame = report.to_dataframe("flow_table")
    assert frame.columns.tolist() == [(0, "N"), (1, "N"), (2, "S")]
    assert frame.index.tolist() == [1, 2, 3]
    assert np.shares_memory(
        frame.to_numpy(copy=False), np.frombuffer(report.flow_values, dtype="=f8")
    )
    del report
    gc.collect()
    assert math.isnan(frame.iloc[0, 0])
    assert frame.iloc[0, 2] == pytest.approx(-20)
    sliced = Screener(triangle).screen_list(named, start=1, flow_table=True)
    assert sliced.to_dataframe("flow_table").columns.tolist() == [(1, "N"), (2, "S")]
    assert sliced.to_dataframe("cases").index.tolist() == [1, 2]
    assert Screener(triangle).screen().to_dataframe("flow_table").shape == (0, 3)
    assert Screener(triangle).screen(count=0, flow_table=True).to_dataframe(
        "flow_table"
    ).shape == (3, 0)
    assert power_flow(triangle).to_dataframe().shape[0] == 3
    assert AcScreener(triangle).screen().to_dataframe("outages").shape[0] == 3


def test_base_import_keeps_optional_dependencies_lazy():
    subprocess.run(
        [
            sys.executable,
            "-I",
            "-B",
            "-c",
            "import sys, tellegen.contingency; assert not {'numpy','pandas','powerio'} & sys.modules.keys()",
        ],
        check=True,
    )


def test_powerio_module_and_fixed_dc_instance_have_identical_order(triangle):
    powerio = pytest.importorskip("powerio")
    module = powerio.deserialize(triangle.module_json.encode())
    instance = module.to_dc_pf_instance()
    active = Screener(module)
    supplied = Screener(instance)
    assert supplied.info["formula"] == "series_susceptance"
    assert supplied.operating_point() == active.operating_point()
    assert supplied.screen().outages == active.screen().outages
    assert AcScreener(instance).base().raw == power_flow(module).raw
