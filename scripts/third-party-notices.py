#!/usr/bin/env python3
"""Collect release notices from the locked, checksummed Rust source archives."""

import argparse
import hashlib
import io
import os
import re
import subprocess
import sys
import tarfile
import tomllib
import zipfile
from collections import defaultdict
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[1]
CARGO = Path(os.environ.get('CARGO_HOME', Path.home() / '.cargo'))
# These archives declare MIT but omit their primary MIT file. Keep the other
# notices, identify the listed authors and provide the permission text.
MIT_MANIFESTS = {
    'equator-0.2.2', 'faer-0.24.4', 'faer-traits-0.24.0', 'nano-gemm-0.2.2',
    'nano-gemm-c32-0.2.1', 'nano-gemm-c64-0.2.1', 'nano-gemm-core-0.2.1',
    'nano-gemm-f32-0.2.1', 'nano-gemm-f64-0.2.1', 'pulp-wasm-simd-flag-0.1.1',
}
NOTICE = re.compile(r'(licen[cs]es?|notices?|copyright|copying|authors|unlicense)([._-].*)?', re.I)


def graph(root, component, wheel_target):
    """Mirror the shipping features, excluding build tools and procedural macros."""
    if component == 'python':
        if not wheel_target:
            raise ValueError('Select the wheel target')
        project = tomllib.loads((root / 'pyproject.toml').read_text(encoding='utf-8'))
        package, target, features = 'tellegen-py', wheel_target, ','.join(project['tool']['maturin']['features'])
    else:
        package, target, features = {
            'engine': ('tellegen-wasm', 'wasm32-unknown-unknown',
                       'conic,synth,rms,rms-experimental,powerio-collections,contingency'),
            'acopf': ('tellegen-acopf-wasi', 'wasm32-wasip1', 'distribution-opf'),
            'water': ('tellegen-water-wasi', 'wasm32-wasip1', 'pounce'),
            'server': ('tellegen-server', None, None),
        }[component]
    command = ['cargo', 'tree', '--locked', '--package', package,
               '--edges', 'normal,no-proc-macro', '--prefix', 'none', '--format', '{p}']
    if target:
        command.extend(['--target', target])
    if features:
        command.extend(['--features', features])
    tree = subprocess.check_output(command, cwd=root, text=True, encoding='utf-8')
    nodes = {tuple(line.split()[:2]) for line in tree.splitlines()}
    names = {name for name, _ in nodes}
    if package not in names or len(names) < 2:
        raise ValueError(f'Incomplete graph for {component}')
    solver = {n for n in names if n.startswith('pounce-')}
    if component in {'engine', 'server'} and solver:
        raise ValueError(f'Unexpected POUNCE dependency in {component}')
    if component in {'acopf', 'water', 'python'} and 'pounce-rs' not in solver:
        raise ValueError(f'Missing POUNCE dependency in {component}')
    return {(name, version.removeprefix('v')) for name, version in nodes}


def dependencies(root, product, wheel_target=None):
    parts = ('engine', 'acopf', 'water', 'server') if product == 'site' else (product,)
    selected = set().union(*(graph(root, part, wheel_target) for part in parts))
    packages = tomllib.loads((root / 'Cargo.lock').read_text(encoding='utf-8'))['package']
    locked = defaultdict(list)
    for p in packages:
        locked[p['name'], p['version']].append(p)
    for name, version in sorted(selected):
        package, = locked[name, version]
        if 'source' not in package and (name == 'tellegen' or name.startswith('tellegen-')):
            continue
        if package.get('source') != 'registry+https://github.com/rust-lang/crates.io-index':
            raise ValueError(f'Unexpected dependency source for {name}')
        yield name, version, package['checksum']


def crate_notices(root, crate, checksum):
    for archive in sorted((CARGO / 'registry/cache').glob(f'*/{crate}.crate')):
        data = archive.read_bytes()
        if hashlib.sha256(data).hexdigest() == checksum:
            break
    else:
        raise ValueError(f'Missing verified archive for {crate}')
    notices = {}
    with tarfile.open(fileobj=io.BytesIO(data), mode='r:gz') as tar:
        meta = tomllib.loads(tar.extractfile(f'{crate}/Cargo.toml').read().decode())['package']
        if f"{meta['name']}-{meta['version']}" != crate:
            raise ValueError(f'Invalid archive identity for {crate}')
        for item in tar:
            path = PurePosixPath(item.name).relative_to(crate)
            if not item.isfile() or not NOTICE.fullmatch(path.name):
                continue
            if path.parts[0] in {'tests', 'examples'}:
                continue
            text = tar.extractfile(item).read().decode()
            if not text.strip():
                raise ValueError(f'Empty notice in {crate}: {path}')
            notices[str(path)] = text
    if crate in MIT_MANIFESTS:
        if meta['license'] != 'MIT':
            raise ValueError(f'Review the license for {crate}')
        mit = (root / 'LICENSE').read_text(encoding='utf-8')
        notices['MIT terms'] = mit[mit.index('Permission is hereby granted'):]
    elif crate.startswith('pounce-') and meta['license'] == 'EPL-2.0':
        notices['EPL-2.0'] = (root / 'licenses/POUNCE-EPL-2.0.txt').read_text(encoding='utf-8')
    elif not any(re.match(r'(licen[cs]e|copying)', file, re.I) for file in notices):
        raise ValueError(f'No primary license for {crate}')
    return meta, notices


def render(root, product, wheel_target=None):
    lines = ['Tellegen Rust dependencies', '',
             'The entries below identify the source archives and their declared licenses.',
             'Identical notices appear once with all matching packages. The MIT terms',
             'are included for crates that declare MIT without a primary license file.']
    blocks = defaultdict(list)
    for name, version, checksum in dependencies(root, product, wheel_target):
        crate = f'{name}-{version}'
        meta, files = crate_notices(root, crate, checksum)
        lines.extend(['', f'{name} {version}  {meta["license"]}',
                      f'https://static.crates.io/crates/{name}/{crate}.crate',
                      f'SHA-256 {checksum}'])
        if crate in MIT_MANIFESTS and meta.get('authors'):
            lines.append('Authors listed in Cargo.toml: ' + ', '.join(meta['authors']))
        for path, text in sorted(files.items()):
            blocks[text].append(f'{crate}  {path}')
    for text, packages in blocks.items():
        lines.extend(['', '=' * 72, *packages, '', text])
    return ('\n'.join(lines) + '\n').encode()


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('product', choices=('engine', 'python', 'site'))
    parser.add_argument('--wheel-target')
    parser.add_argument('--check-wheel', type=Path)
    options = parser.parse_args()
    if options.product != 'python' and (options.wheel_target or options.check_wheel):
        parser.error('Wheel options require the Python package')
    notices = render(ROOT, options.product, options.wheel_target)
    if options.check_wheel:
        path = 'tellegen/THIRD-PARTY-NOTICES.txt'
        with zipfile.ZipFile(options.check_wheel) as wheel:
            if wheel.namelist().count(path) != 1 or wheel.read(path) != notices:
                raise SystemExit('Wheel does not contain the target dependency notices')
    else:
        sys.stdout.buffer.write(notices)
