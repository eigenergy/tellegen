import pytest
from tellegen.contingency import ContingencyList, load_bytes

# Lossless triangle. With equal reactances, each directed flow is
# (source injection - destination injection) / 3 in the intact network.
TRIANGLE = b"""function mpc = triangle
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
1 3   0  0 0 0 1 1 0 230 1 1.1 .9;
2 2   0  0 0 0 1 1 0 230 1 1.1 .9;
3 1 110 20 0 0 1 1 0 115 1 1.1 .9;
];
mpc.gen = [
1 90 0 200 -200 1 100 1 200 0;
2 20 0 200 -200 1 100 1 200 0;
];
mpc.branch = [
1 2 0 .1 0 100 120 130 0 0 1 -90 90;
2 3 0 .1 0 100 120 130 0 0 1 -90 90;
1 3 0 .1 0 100 120 130 0 0 1 -90 90;
];
mpc.gencost = [
2 0 0 2 1 0;
2 0 0 2 2 0;
];
"""


@pytest.fixture
def triangle():
    return load_bytes(TRIANGLE, format="matpower")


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
