#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Run Linux C API clients in separate processes, preserving both streams and status.

Supply the pinned bridge.c and a directory containing libjsc_rs.so. In sanitizer
mode use a Rust ASan cdylib with the same target architecture. The C executables
supply the sanitizer runtime. Native JSC is always the pinned, unchanged build.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess as sp
import tempfile

ROOT = Path(__file__).resolve().parents[2]
API = ROOT / 'tests/parity2_03/api'
CLIENTS = ('live reentry deferred session constructors functions classes enumeration '
           'scripts external globals private client').split()
BRIDGE = b"""same=1
writeException=0
C-to-JS=77
JS-to-C=88
threw line=41
sourceURL=case.js
namedClass=1
"""


def sources(bridge):
    yield 'bridge', [bridge]
    yield 'access', ['tests/parity2_03/access.c']
    yield 'boundary', ['tests/parity2_03/boundary.c']
    for name in CLIENTS:
        files = [f'src/embedding/{name}.c']
        if name == 'live':
            files = ['tools/parity/probes/live.c']
        elif name == 'constructors':
            files = ['tests/finish_03/constructors.c']
        elif name == 'client':
            files.extend(f'src/embedding/{stem}.c' for stem in
                         'objects compare values contexts keys dates typed'.split())
        yield name, files
    expected = set('contexts functions nullctx objects strings typed values'.split())
    clients = sorted(API.glob('*.c'))
    if {path.stem for path in clients} != expected:
        raise ValueError('unexpected API client set')
    for path in clients:
        yield 'api-' + path.stem, [path]
        if path.stem != 'nullctx':
            yield 'retained-' + path.stem, [path]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def execute(exe, folder, lib, output, trace):
    env = dict(os.environ, LD_LIBRARY_PATH=str(folder), TZ='UTC', LC_ALL='C.UTF-8')
    for key in ('LD_PRELOAD', 'LD_BIND_NOW', 'LD_DEBUG', 'LD_DEBUG_OUTPUT'):
        env.pop(key, None)
    # The stock reference retains process-global allocations. Compare access
    # violations, invalid lifetimes and undefined behavior, not leak totals.
    env.update(ASAN_OPTIONS='detect_leaks=0:halt_on_error=1',
               UBSAN_OPTIONS='halt_on_error=1:print_stacktrace=1')
    needed = sp.check_output(['ldd', exe], env=env, text=True)
    resolved = [Path(line.split()[2]).resolve() for line in needed.splitlines()
                if line.strip().startswith('lib' + lib + '.so') and '=>' in line]
    if resolved != [(folder / f'lib{lib}.so').resolve()]:
        raise RuntimeError(f'{exe.name} loaded {resolved}')
    if trace:
        env.update(LD_DEBUG='bindings', LD_DEBUG_OUTPUT=str(exe) + '.trace')
    result = sp.run(['timeout', '-k', '3', '180', exe], env=env, capture_output=True)
    (output / (exe.name + '.out')).write_bytes(result.stdout)
    (output / (exe.name + '.err')).write_bytes(result.stderr)
    (output / (exe.name + '.rc')).write_text(f'{result.returncode}\n')
    calls = set()
    if trace:
        for path in exe.parent.glob(exe.name + '.trace.*'):
            for line in path.read_text(errors='replace').splitlines():
                if f'binding file {exe} ' in line and 'libjsc_rs.so' in line:
                    match = re.search(r"symbol \`(k?JS\w+)'", line)
                    if match:
                        calls.add(match.group(1))
    return (result.returncode, result.stdout, result.stderr), calls


def check_coverage(lib, out, coverage):
    # Both signature tables also have compile-time function type checks.
    public, private = (set(re.findall(r'^    (JS\w+): fn\(', (ROOT / 'tests' / file).read_text(), re.M))
                       for file in ('finish_03_linkage.rs', 'parity2_03_api.rs'))
    public.add('kJSClassDefinitionEmpty')
    exported = {line.split()[2] for line in sp.check_output(
        ['nm', '-D', '--defined-only', lib / 'libjsc_rs.so'], text=True).splitlines()}
    if not exported or public & private or exported != public | private or exported != coverage.keys():
        raise ValueError(f'signature/export mismatch {exported ^ (public | private)}, '
                         f'client mismatch {exported ^ coverage.keys()}')
    nulls = set(re.findall(r'(JS\w+)\(NULL[,)]', (API / 'nullctx.c').read_text()))
    matrix = ['symbol\tsignature\tpositive\tnegative_or_boundary\tlifetime']
    for symbol in sorted(exported):
        clients = coverage[symbol]
        positive = [c for c in clients if c.startswith('api-') and c != 'api-nullctx']
        retained = [c for c in positive if c.replace('api-', 'retained-') in clients]
        if not retained:
            raise ValueError(f'{symbol} needs a positive and retained call')
        if symbol in nulls and 'api-nullctx' in clients:
            edge = 'api-nullctx (null context)'
        else:
            # No invalid/dangling handle is passed to the native library.
            # Retain/release and constant data have no defined failure return.
            client, case = boundary_case(symbol)
            edge = 'api-' + client
            if edge not in positive:
                raise ValueError(f'{symbol} lacks its boundary client {edge}')
            edge += ' (' + case + ')'
        table = 'finish_03_linkage' if symbol in public else 'parity2_03_api'
        matrix.append('\t'.join([symbol, table, ','.join(positive), edge,
                                  ','.join(c.replace('api-', 'retained-') for c in retained)]))
    (out / 'coverage.tsv').write_text('\n'.join(matrix) + '\n')
    print(f'{len(exported)} exports matched their signature, positive, edge and retained clients')


def boundary_case(symbol):
    if symbol.startswith('JSString'):
        return 'strings', 'malformed UTF-8, lone surrogates, empty and truncated buffers, balanced ownership'
    if symbol.startswith(('JSClass', 'kJSClass')):
        return 'objects', 'empty definition vs named class, retained class and finalization'
    if symbol.startswith(('JSContext', 'JSGlobalContext', 'JSScript')):
        return 'contexts', 'isolated group, early release, invalid source and throwing script'
    if symbol in ('JSObjectCallAsConstructor', 'JSObjectCallAsFunction',
                  'JSObjectIsConstructor', 'JSObjectIsFunction'):
        return 'functions', 'non-callable, non-constructible and throwing callees'
    if 'ArrayBuffer' in symbol or 'TypedArray' in symbol:
        return 'typed', 'wrong brand, detached view, empty or uneven storage, invalid extent'
    if symbol.startswith('JSPropertyName'):
        return 'objects', 'duplicate/empty names and borrowed name retained across array release'
    if 'Private' in symbol or symbol == 'JSObjectGetGlobalContext':
        return 'objects', 'absent key, classless object, null object and different realms'
    if symbol in ('JSValueProtect', 'JSValueUnprotect'):
        return 'values', 'null, repeated and unbalanced protections'
    raise ValueError('no boundary case for ' + symbol)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--library', type=Path, required=True)
    parser.add_argument('--bridge', type=Path, required=True)
    parser.add_argument('--out', type=Path, required=True)
    parser.add_argument('--sanitize', action='store_true')
    args = parser.parse_args()
    native = Path(os.environ['WEBKIT_RELEASE']).resolve()
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    lib = args.library.resolve()
    if args.sanitize:
        imports = sp.check_output(['nm', '-D', '--undefined-only', lib / 'libjsc_rs.so'],
                                  text=True)
        if '__asan_init' not in imports or '__asan_report_load' not in imports:
            parser.error('the Rust library must be built with -Zsanitizer=address')
    flags = ['-std=c11', '-g', '-O1', '-fno-omit-frame-pointer', '-Wl,-z,lazy']
    if args.sanitize:
        flags += ['-fsanitize=address,undefined', '-fno-sanitize-recover=all']
    for kind in ('Headers', 'PrivateHeaders'):
        flags.extend(['-I', native / 'JavaScriptCore' / kind])
    failures = []
    coverage = {}
    runs = {}
    for name, files in sources(args.bridge.resolve()):
        results = []
        with tempfile.TemporaryDirectory() as temp:
            for side, folder, library in [('native', native / 'lib', 'JavaScriptCore'),
                                          ('rust', lib, 'jsc_rs')]:
                exe = Path(temp) / f'{name}-{side}'
                options = ['-DPARITY_RETAINED'] if name.startswith('retained-') else []
                sp.run(['clang', *flags, *options, *files, '-L', folder, '-l' + library, '-lm', '-o', exe],
                       cwd=ROOT, check=True)
                result, calls = execute(exe, folder, library, out,
                                        side == 'rust' and not args.sanitize and name.startswith(('api-', 'retained-')))
                results.append(result)
                for symbol in calls:
                    coverage.setdefault(symbol, []).append(name)
        a, b = results
        ok = a == b and a[0] == 0 and not a[2] and (name != 'bridge' or a[1] == BRIDGE)
        if name.startswith('retained-'):
            # Retaining the context, collecting, and dropping the original
            # owner must also preserve the normal native transcript.
            before = out / (name.replace('retained-', 'api-') + '-native.out')
            ok = ok and a[1] == before.read_bytes()
        if not ok:
            failures.append(name)
        runs[name] = dict(native=a[0], rust=b[0], stdout=a[1] == b[1], stderr=a[2] == b[2])
        print(name, 'pass' if ok else 'FAIL', a[0], b[0], flush=True)
    summary = dict(native=digest(native / 'lib/libJavaScriptCore.so'),
                   rust=digest(lib / 'libjsc_rs.so'), bridge=digest(args.bridge),
                   sanitize=args.sanitize, runs=runs, failures=failures)
    (out / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
    if not args.sanitize:
        (out / 'bindings.json').write_text(json.dumps(coverage, indent=2, sort_keys=True) + '\n')
        check_coverage(lib, out, coverage)
    if failures:
        raise SystemExit('failed: ' + ', '.join(failures))


if __name__ == '__main__':
    main()
