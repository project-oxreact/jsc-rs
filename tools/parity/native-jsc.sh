#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# Bounded NATIVE_JSC wrapper around the pinned reference shell.
# NATIVE_JSC_BIN defaults to $WEBKIT_RELEASE/bin/jsc; set either variable.
set -eu
if [ -z "${NATIVE_JSC_BIN:-}" ]; then
    : "${WEBKIT_RELEASE:?set WEBKIT_RELEASE or NATIVE_JSC_BIN}"
    NATIVE_JSC_BIN=$WEBKIT_RELEASE/bin/jsc
fi
export NATIVE_JSC_BIN
exec "$(dirname "$0")/bounded.sh" "$NATIVE_JSC_BIN" "$@"
