#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# Resolve one audited profile and run the behaviour gate in single or matrix
# mode. Reusable by owners 02-10; extra arguments pass through to gate.py.
set -eu
mode=${1:?usage: run-gate.sh single|matrix|replay [gate.py args...]}
shift
root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
modes_arg=$mode
if [ "$mode" = replay ]; then
    modes_arg=matrix
    set -- --expected "$root/tools/parity/expected.jsonl" "$@"
fi
target=${CARGO_TARGET_DIR:-$root/target}
profile=${PARITY_PROFILE:-release}
profile_dir=$target/$profile
release=${WEBKIT_RELEASE:?set WEBKIT_RELEASE to the JSCOnly build directory}
source=${WEBKIT_SOURCE:?set WEBKIT_SOURCE to the WebKit checkout}
native_bin=${NATIVE_JSC_BIN:-$release/bin/jsc}
native=${NATIVE_JSC:-$root/tools/parity/native-jsc.sh}
work=$(mktemp -d "${TMPDIR:-/tmp}/jsc-gate.XXXXXX")
trap 'rm -rf "$work"' EXIT
python3 "$root/tools/parity/profile.py" \
    --profile "$profile" \
    --shell "$profile_dir/jsc" \
    --library "$profile_dir/libjsc_rs.so" \
    --native "$native_bin" \
    --native-release "$release" \
    --source "$source" \
    --pin "$root/tools/parity/webkit-pin.json" \
    --json "$work/profile.json" >/dev/null
exec python3 "$root/tools/parity/gate.py" \
    --cases "$root/tools/parity/cases.jsonl" \
    --native "$native" \
    --native-binary "$native_bin" \
    --native-library "$release/lib/libJavaScriptCore.so.1" \
    --candidate "$profile_dir/jsc" \
    --candidate-binary "$profile_dir/jsc" \
    --candidate-library "$profile_dir/libjsc_rs.so" \
    --modes "$modes_arg" "$@"
