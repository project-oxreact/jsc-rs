#!/bin/sh
# SPDX-License-Identifier: BSD-3-Clause
# Run one command under a wall-clock, CPU, address-space, core and descriptor
# bound. Both reference and candidate processes use this wrapper so a hang,
# runaway allocation or crash is reported as a red case instead of stalling
# the gate. Override the defaults with BOUND_SECONDS, BOUND_CPU, BOUND_AS.
set -eu
if [ "$#" -lt 1 ]; then
    echo "usage: bounded.sh COMMAND [ARG...]" >&2
    exit 2
fi
seconds=${BOUND_SECONDS:-30}
cpu=${BOUND_CPU:-25}
address_space=${BOUND_AS:-4294967296}
exec timeout -k 2s "${seconds}s" \
    prlimit --as="${address_space}" --cpu="${cpu}" --core=0 --nofile=256 -- "$@"
