#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# Capture the parity ledger, both live.c probes and the native Proxy results.
#
# Required environment:
#   WEBKIT_RELEASE   native build directory (headers, libjsc, bin/jsc)
#   WEBKIT_SOURCE    WebKit checkout, verified against the pin
# Optional:
#   NATIVE_JSC_BIN   pinned native jsc executable; defaults to
#                    $WEBKIT_RELEASE/bin/jsc
#   CARGO_TARGET_DIR directory holding debug/jsc and libjsc_rs.so
#   NATIVE_JSC       bounded reference wrapper (default tools/parity/native-jsc.sh)
#   EVIDENCE         raw, machine-specific output directory (git-ignored)
#   PARITY_RESULTS   portable results directory (committed)
#
# The native shell, the native C probe and the candidate each run in their own
# process. A failing case is recorded as red; capture still writes every
# artifact and then exits nonzero so a red list cannot be mistaken for a pass.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
PARITY=$ROOT/tools/parity
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
RELEASE=${WEBKIT_RELEASE:?set WEBKIT_RELEASE to the native build directory}
SOURCE=${WEBKIT_SOURCE:?set WEBKIT_SOURCE to the WebKit checkout}
NATIVE=${NATIVE_JSC:-$PARITY/native-jsc.sh}
NATIVE_BIN=${NATIVE_JSC_BIN:-$RELEASE/bin/jsc}
CANDIDATE=${RUST_SHELL_BIN:-$TARGET/debug/jsc}
OUT=${EVIDENCE:-$PARITY/evidence}
RESULTS=${PARITY_RESULTS:-$PARITY/results}

export WEBKIT_RELEASE=$RELEASE WEBKIT_SOURCE=$SOURCE NATIVE_JSC_BIN=$NATIVE_BIN
export TZ=UTC LANG=C.UTF-8 LC_ALL=C.UTF-8 LANGUAGE=
unset LC_NUMERIC LC_TIME LC_COLLATE LC_CTYPE LC_MONETARY LC_MESSAGES 2>/dev/null || true

if [ ! -x "$CANDIDATE" ]; then
    echo "capture: candidate shell not executable: $CANDIDATE" >&2
    exit 2
fi
if [ ! -x "$NATIVE_BIN" ]; then
    echo "capture: pinned native shell not executable: $NATIVE_BIN" >&2
    exit 2
fi
mkdir -p "$OUT" "$RESULTS"
WORK=$(mktemp -d "${TMPDIR:-/tmp}/jsc-parity.XXXXXX") || exit 2
trap 'rm -rf "$WORK"' EXIT

gate_status=0
python3 "$PARITY/gate.py" \
    --cases "$PARITY/cases.jsonl" \
    --native "$NATIVE" \
    --native-binary "$NATIVE_BIN" \
    --candidate "$CANDIDATE" \
    --ledger "$OUT/gate-ledger.jsonl" \
    --summary "$OUT/gate-summary.json" \
    >"$OUT/pairs.jsonl" 2>"$WORK/gate.err" || gate_status=$?
cat "$WORK/gate.err" >&2
cp "$OUT/pairs.jsonl" "$RESULTS/pairs.jsonl"

# The C probe is compiled twice and each binary runs alone. Reusing the same
# source keeps the observed sequence identical across libraries.
INCLUDE=$RELEASE/JavaScriptCore/Headers
LIB=$RELEASE/lib
cc -std=c11 -I"$INCLUDE" "$PARITY/probes/live.c" \
    -L"$LIB" -lJavaScriptCore -Wl,-rpath,"$LIB" -o "$WORK/live-native" || exit 2
cc -std=c11 -I"$INCLUDE" "$PARITY/probes/live.c" \
    -L"$TARGET/debug" -ljsc_rs -Wl,-rpath,"$TARGET/debug" -o "$WORK/live-rust" || exit 2

native_status=0
rust_status=0
LD_LIBRARY_PATH=$LIB timeout -k 2 30 "$WORK/live-native" >"$RESULTS/live-native.txt" 2>"$OUT/live-native.stderr" ||
    native_status=$?
LD_LIBRARY_PATH=$TARGET/debug timeout -k 2 30 "$WORK/live-rust" >"$RESULTS/live-rust.txt" 2>"$OUT/live-rust.stderr" ||
    rust_status=$?
live_status=$((native_status || rust_status))
if diff -u --label live-native.txt --label live-rust.txt \
    "$RESULTS/live-native.txt" "$RESULTS/live-rust.txt" >"$RESULTS/live.diff"; then
    live_diff=0
else
    live_diff=1
fi
printf '{"native":%d,"candidate":%d,"diff":%d}\n' \
    "$native_status" "$rust_status" "$live_diff" >"$OUT/live-status.json"

# Six native Proxy coercion results requested by agent 05.
python3 - "$NATIVE" "$RESULTS/proxy-native.jsonl" <<'PY'
import json, os, subprocess, sys
wrapper, out = sys.argv[1], sys.argv[2]
exprs = [
    "new Proxy({}, {}) + 1",
    "2 / new Proxy({}, {})",
    "2 & new Proxy({}, {})",
    "new Proxy({}, {}) == 'x'",
    "'x' > new Proxy({}, {})",
    "-new Proxy({}, {})",
]
env = {**os.environ, "TZ": "UTC", "LANG": "C.UTF-8", "LC_ALL": "C.UTF-8"}
with open(out, "w", encoding="utf-8") as handle:
    for expr in exprs:
        source = f"print({expr})"
        run = subprocess.run(
            [wrapper, "-e", source],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=30,
            env=env,
        )
        handle.write(
            json.dumps(
                {
                    "expr": expr,
                    "source": source,
                    "status": run.returncode,
                    "stdout": run.stdout.decode("utf-8", "backslashreplace"),
                    "stderr": run.stderr.decode("utf-8", "backslashreplace"),
                },
                ensure_ascii=False,
            )
            + "\n"
        )
PY

# Raw, machine-specific environment record stays in the ignored directory.
python3 - "$OUT" "$PARITY" <<'PY'
import json, platform, pathlib, sys
out = pathlib.Path(sys.argv[1])
parity = pathlib.Path(sys.argv[2])
summary = json.loads((out / "gate-summary.json").read_text())
ledger = [json.loads(line) for line in (out / "gate-ledger.jsonl").read_text().splitlines() if line.strip()]
environment = {
    "summary": summary,
    "case_environment": summary.get("environment"),
    "pin": json.loads((parity / "webkit-pin.json").read_text()),
    "python": platform.python_version(),
    "uname": " ".join([platform.system(), platform.machine(), platform.release()]),
    "icu": summary.get("icu"),
    "records": [
        {
            "case": row["case"],
            "flags": row["flags"],
            "source": row["source"],
            "normalization": row["normalization"],
            "reference": row["reference"],
            "candidate": row["candidate"],
            "ok": row["ok"],
        }
        for row in ledger
    ],
}
(out / "env.json").write_text(json.dumps(environment, indent=2) + "\n")
PY

# Portable summary: hashes and counts, no absolute paths.
python3 - "$OUT/gate-summary.json" "$RESULTS/summary.json" <<'PY'
import json, sys
summary = json.load(open(sys.argv[1]))
summary["binaries"] = {
    role: {key: value for key, value in record.items() if key in ("sha256", "size", "exists")}
    if isinstance(record, dict)
    else record
    for role, record in summary.get("binaries", {}).items()
}
summary["native_binary"] = "$WEBKIT_RELEASE/bin/jsc"
json.dump(summary, open(sys.argv[2], "w"), indent=2)
open(sys.argv[2], "a").write("\n")
PY

# Portable red list: gate summary plus the ignored-test prerequisites that
# keep native comparisons out of the default run.
{
    echo "# Parity red list"
    echo
    echo "Generated by tools/parity/capture.sh. Reference pin:"
    echo
    python3 - "$PARITY/webkit-pin.json" <<'PY'
import json, sys
pin = json.load(open(sys.argv[1]))
print(f"- WebKit `{pin['webkit_revision']}`")
print(f"- native sha256 `{pin['native_binary_sha256']}`")
PY
    echo
    echo "## Gate cases"
    echo
    echo "| case | result | reference | candidate |"
    echo "| --- | --- | --- | --- |"
    python3 - "$RESULTS/pairs.jsonl" <<'PY'
import json, sys
for line in open(sys.argv[1], encoding="utf-8"):
    if not line.strip():
        continue
    row = json.loads(line)
    status = "green" if row["ok"] else "RED"
    print(
        f"| {row['case']} | {status} | {row['ref'][0]} {row['ref'][1]} | "
        f"{row['got'][0]} {row['got'][1]} |"
    )
PY
    echo
    echo "## live.c"
    echo
    if [ "$live_diff" -eq 0 ] && [ "$live_status" -eq 0 ]; then
        echo "Native and candidate output match."
    else
        echo "Native and candidate output differ; see results/live.diff."
    fi
    echo
    echo "## Ignored-test prerequisites"
    echo
    echo '```'
    grep -rhoP '#\[ignore = "[^"]*"\]' "$ROOT/tests" 2>/dev/null |
        sed 's/^#\[ignore = "//; s/"\]$//' |
        sort | uniq -c | sort -rn
    echo '```'
    echo
    cat "$PARITY/red-list-notes.md"
} >"$RESULTS/red-list.md"

echo "capture: raw evidence in $OUT; portable results in $RESULTS" >&2
echo "capture: live diff=$live_diff gate=$gate_status live=$live_status" >&2
if [ "$gate_status" -ne 0 ] || [ "$live_status" -ne 0 ] || [ "$live_diff" -ne 0 ]; then
    exit 1
fi
exit 0
