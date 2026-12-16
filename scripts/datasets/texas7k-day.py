"""Extract one day of bus-level demand from the Texas7k PGLearn benchmark."""

import argparse
import gzip
import hashlib
import json
from pathlib import Path

import h5py

DAY = '2020-07-15'
SOURCE_FILES = {
    'texas7k_case.json': '92c54c3b94907c2936afba9639a2ec14477134646088126c582325e400d5c6cb',
    'texas7k_demand_2020-07.h5': 'b32517ee6967ee76de58a781f82687c364ae15715facb086871b462d8b0745cc',
}


def extract(source, output):
    for filename, expected in SOURCE_FILES.items():
        if hashlib.sha256((source / filename).read_bytes()).hexdigest() != expected:
            raise ValueError(f'Unexpected Texas7k input digest for {filename}')
    loads = json.loads((source / 'texas7k_case.json').read_text())['load']
    # The HDF5 load axis follows the source load index, before PowerModels bus renumbering.
    bus_ids = [loads[str(i)]['source_id'][1] for i in range(1, len(loads) + 1)]
    with h5py.File(source / 'texas7k_demand_2020-07.h5') as f:
        timestamps = [t.decode() for t in f['datetime'][:]]
        start = timestamps.index(DAY + 'T00:00:00')
        assert timestamps[start:start + 24] == [f'{DAY}T{h:02}:00:00' for h in range(24)]
        assert f['pd'].shape[0] == len(set(bus_ids)) == len(bus_ids)
        demand = f['pd'][:, start:start + 24].T
    data = {
        'date': DAY, 'caseId': 'case7000', 'busIds': bus_ids,
        # add_load accepts nonnegative final withdrawals. Floor the rare negative samples.
        'clippedSamples': int((demand < 0).sum()),
        'clippedMwh': round(-float(demand[demand < 0].sum()), 6),
        'mw': [[round(max(0., float(v)), 6) for v in hour] for hour in demand],
    }
    output.write_bytes(gzip.compress(json.dumps(data, separators=(',', ':')).encode(), mtime=0))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path, help='directory containing the two PGLearn source files')
    parser.add_argument('output', type=Path)
    args = parser.parse_args()
    extract(args.source, args.output)
