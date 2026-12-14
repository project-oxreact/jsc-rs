#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# Bounded RUST_SHELL wrapper. The first argument is the candidate jsc
# executable; the remaining arguments go to it. This matches the calling
# convention in tests/ftl_cli.rs and tests/dfg_tier.rs.
set -eu
if [ "$#" -lt 1 ]; then
    echo "usage: rust-shell.sh CANDIDATE [ARG...]" >&2
    exit 2
fi
candidate=$1
shift
exec "$(dirname "$0")/bounded.sh" "$candidate" "$@"
