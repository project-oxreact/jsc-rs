#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# Compile (and optionally run) the default and affected feature sets at one
# revision. The script records the revision before and after every set and
# fails if the tree moves, a feature set fails to build, or a targeted test
# fails. It never builds unrelated integration targets.
#
# Usage:
#   tools/parity/feature_matrix.sh --check      # cargo check per feature set
#   tools/parity/feature_matrix.sh --test       # targeted tests per feature set
# Environment:
#   PARITY_FEATURES  space-separated sets (default: default no-default-features baseline-jit
#                    dfg-tier wasm-b3 system-icu all-features)
#   PARITY_REPORT    JSONL output (default: tools/parity/evidence/feature-matrix.jsonl)
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
mode=${1:---check}
case $mode in
    --check|--test) ;;
    *) echo "feature_matrix: usage: $0 [--check|--test]" >&2; exit 2 ;;
esac
sets=${PARITY_FEATURES:-"default no-default-features baseline-jit dfg-tier wasm-b3 system-icu all-features"}
report=${PARITY_REPORT:-"$root/tools/parity/evidence/feature-matrix.jsonl"}
mkdir -p "$(dirname "$report")"
revision=$(git rev-parse HEAD)
: >"$report"
status=0
for set in $sets; do
    if [[ $set == default ]]; then
        features=()
    elif [[ $set == no-default-features ]]; then
        features=(--no-default-features)
    elif [[ $set == all-features ]]; then
        features=(--all-features)
    else
        features=(--no-default-features --features "$set")
    fi
    started=$(date +%s%N)
    if [[ $mode == --check ]]; then
        cargo check --locked --offline "${features[@]}" >/tmp/feature-check.out 2>/tmp/feature-check.err
        code=$?
    else
        cargo test --locked --offline --no-run "${features[@]}" \
            --test finish_01_parity --test shell >/tmp/feature-check.out 2>/tmp/feature-check.err
        code=$?
        if [[ $code -eq 0 ]]; then
            cargo test --locked --offline "${features[@]}" \
                --test finish_01_parity --test shell >/tmp/feature-test.out 2>/tmp/feature-test.err
            code=$?
        fi
    fi
    elapsed=$(( ($(date +%s%N) - started) / 1000000 ))
    after=$(git rev-parse HEAD)
    if [[ $after != "$revision" ]]; then
        echo "feature_matrix: revision moved from $revision to $after" >&2
        exit 2
    fi
    sha=$(sha256sum /tmp/feature-check.out /tmp/feature-check.err 2>/dev/null | sha256sum | cut -d' ' -f1)
    python3 - "$report" "$revision" "$set" "$mode" "$code" "$elapsed" "$sha" <<'PY'
import json, sys
path, revision, features, mode, code, elapsed, sha = sys.argv[1:]
with open(path, "a", encoding="utf-8") as handle:
    handle.write(json.dumps({
        "kind": "feature-matrix",
        "revision": revision,
        "features": features,
        "mode": mode,
        "exit": int(code),
        "seconds": int(elapsed) / 1000,
        "streams_sha256": sha,
    }) + "\n")
PY
    if [[ $code -ne 0 ]]; then
        echo "feature_matrix: $set FAILED ($mode)" >&2
        cat /tmp/feature-check.err >&2
        [[ -f /tmp/feature-test.err ]] && cat /tmp/feature-test.err >&2
        status=1
    else
        echo "feature_matrix: $set ok ($mode, ${elapsed}ms)"
    fi
done
if [[ $status -ne 0 ]]; then
    exit 1
fi
echo "feature_matrix: $revision all sets ok" >&2
