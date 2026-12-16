import pytest
import tellegen
from tellegen.contingency import AcScreener, Monitoring


def test_explicit_monitor_limits_cannot_be_silently_overridden(triangle, named):
    study = AcScreener(triangle)
    deck = Monitoring(
        "MONITOR VOLTAGE RANGE BUS 3 .999 1.001 .999 1.001\nEND", dialect="tara"
    )
    assert study.screen(monitoring=deck).voltage_violations
    calls = (
        study.screen,
        lambda **opts: study.screen_list(named, **opts),
        lambda **opts: study.detail(1, **opts),
        lambda **opts: study.brute_force(named.cases[0], **opts),
        lambda **opts: study.continuation(named.cases[0], **opts),
    )
    for call in calls:
        for requested in (
            {"voltage": "emergency"},
            {"voltage": "off"},
            {"voltage": (0.9, 1.1)},
            {"max_voltage_change": 0.0},
        ):
            with pytest.raises(
                tellegen.TellegenInputError, match="monitoring"
            ) as error:
                call(monitoring=deck, **requested)
            assert error.value.code == "REQUEST.MALFORMED"
    # A minimum change filters existing violations. It supplies no new limit.
    report = study.screen(
        monitoring=deck, min_voltage_change=0.0, max_voltage_change=None
    )
    assert report.voltage_violations
    assert not study.screen(voltage="off").voltage_violations
