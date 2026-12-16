import pytest
import tellegen
from tellegen.contingency import ContingencyList, Monitoring, Preparation, Screener


def active(study):
    return [row["pre_mw"] for row in study.operating_point()["branches"]]


def test_factor_reuse_and_dispatch_rollback(triangle):
    study = Screener(triangle)
    assert (study.n_buses, study.n_branches, study.n_generators, study.base_mva) == (
        3,
        3,
        2,
        100,
    )
    assert study.contingencies == 3
    assert study.factor
    base = active(study)
    assert base == pytest.approx([70 / 3, 130 / 3, 200 / 3], abs=1e-6)
    study.set_dispatch({2: 35})
    assert active(study) == pytest.approx([40 / 3, 145 / 3, 185 / 3], abs=1e-6)
    before = study.operating_point()
    with pytest.raises(tellegen.TellegenInputError) as error:
        study.set_dispatch({4: 10})
    assert error.value.code == "EDIT.UNKNOWN_ELEMENT"
    assert error.value.engine_code == "unknown_element"
    assert study.operating_point() == before
    study.set_dispatch()
    assert active(study) == base
    with pytest.raises(tellegen.TellegenInputError):
        study.set_dispatch({1: float("nan")})


def test_edits_are_snapshotted_before_grid_preparation(triangle):
    original = Screener(triangle)
    triangle.update(demand={3: 15}, ratings={3: -20})
    edits = triangle.edits
    changed = Screener(triangle, prepare=Preparation(island=3))
    assert triangle.edits == edits
    triangle.reset()
    assert active(original) == active(Screener(triangle.module_json))
    assert active(changed) == pytest.approx([85 / 3, 145 / 3, 230 / 3], abs=1e-6)
    assert changed.operating_point()["branches"][-1]["rate_mw"] == 80
    assert original.operating_point()["branches"][-1]["rate_mw"] == 100
    triangle.branch_susceptance_formula = "reactance_only"
    with pytest.raises(tellegen.TellegenInputError, match="formula|reactance"):
        Screener(triangle)


def test_one_outage_by_branch_or_named_case(triangle):
    study = Screener(triangle)
    deck = ContingencyList(
        "CONTINGENCY 'North'\nOPEN LINE FROM BUS 1 TO BUS 2\nEND\nEND\n"
    )
    assert len(deck) == 1
    named = ContingencyList(deck.cases)
    assert named.cases == deck.cases
    for target in (1, "1-2", named.cases[0]):
        detail = study.detail(target)
        assert detail["status"] == "screened"
        for rows in (detail["flows"], study.brute_force(target)):
            assert {r["branch"]: r["post_mw"] for r in rows} == pytest.approx(
                {2: 20, 3: 90}, abs=1e-6
            )
    assert study.restrict_outages(kv=(220, 240)) == 1
    assert study.restrict_outages() == 3
    with pytest.raises(tellegen.TellegenInputError):
        study.detail(0)


def test_automatic_cases_expand_on_source_buses_and_monitor_files_refresh(
    triangle, tmp_path
):
    study = Screener(triangle)
    sub = tmp_path / "all.sub"
    sub.write_text("SUBSYSTEM 'All'\nBUS 1\nBUS 2\nBUS 3\nEND\nEND\n")
    automatic = ContingencyList("SINGLE BRANCH IN SUBSYSTEM 'All'\nEND\n", sub=sub)
    assert len(automatic) == 0
    assert len(study.expand(automatic)) == 3
    monitor = Monitoring("MONITOR BRANCHES IN SUBSYSTEM 'All'\nEND\n", sub)
    first = study.operating_point(monitoring=monitor)
    assert len(first["branches"]) == 3
    sub.write_text("SUBSYSTEM 'All'\nBUS 1\nBUS 2\nEND\nEND\n")
    assert len(study.operating_point(monitoring=monitor)["branches"]) == 1
    with pytest.raises(tellegen.TellegenInputError):
        study.operating_point(monitoring=Monitoring("", exc="END"))
    assert len(study.operating_point(monitoring=monitor)["branches"]) == 1
