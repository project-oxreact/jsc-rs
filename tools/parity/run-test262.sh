#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# Replay the frozen Test262 screen with the selected candidate profile.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
target=${CARGO_TARGET_DIR:-$root/target}
profile=${PARITY_PROFILE:-release}
screen=${PARITY_TEST262_SCREEN:-${KIT:?set KIT or PARITY_TEST262_SCREEN}/evidence/test262-screen.tsv}
native=${NATIVE_JSC:-$root/tools/parity/native-jsc.sh}
candidate=$target/$profile/jsc
if [ ! -x "$candidate" ]; then
    echo "run-test262: candidate shell is missing: $candidate" >&2
    exit 2
fi
exec python3 "$root/tools/parity/replay262.py" "$screen" "$candidate" "$native" "$@"
