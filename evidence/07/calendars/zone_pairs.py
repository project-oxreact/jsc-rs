# SPDX-License-Identifier: BSD-3-Clause
"""Supplement the full upstream zone equality test with disjoint outer loops."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, "tools/parity/port3")
import runner

rust, output = sys.argv[1:]
native = os.environ["NATIVE_JSC_BIN"]
store = runner.BlobStore(os.environ["WEBKIT_SOURCE"])
store.prefetch_harness()
case = "test/intl402/Temporal/ZonedDateTime/prototype/equals/canonical-not-equal.js"
body = store.read(case)
meta = runner.parse_metadata(body)
probe = 'print(JSON.stringify(Intl.supportedValuesOf("timeZone")))'
ids = subprocess.check_output([native, "-e", probe])
assert ids == subprocess.check_output([rust, "-e", probe])
size = len(json.loads(ids))
assert len(set(json.loads(ids))) == size
header = b"let i = 0; i < array.length;"
assert body.count(header) == 1
with tempfile.TemporaryDirectory(dir=os.environ["CARGO_TARGET_DIR"]) as tmp, \
        Path(output).open("w") as log:
    for mode in runner.modes_for(meta):
        pairs = 0
        for begin in range(0, size, 64):
            end = min(size, begin + 64)
            chunk = body.replace(header, f"let i = {begin}; i < {end};".encode())
            script, missing = runner.assemble(store, chunk, meta, mode)
            assert missing is None
            results = {}
            for name, exe in (("native", native), ("rust", rust)):
                results[name] = runner.run_engine(exe, script, mode, False, Path(tmp), 15,
                                                  native_engine=name == "native")
            print(json.dumps(dict(mode=mode, start=begin, end=end, **results)), file=log)
            assert all(not r['exit'] and not r['timeout'] and not r['stdout'] and not r['stderr']
                       for r in results.values())
            pairs += sum(size - 1 - i for i in range(begin, end))
        assert pairs == size * (size - 1) // 2
        print(mode, size, pairs)
