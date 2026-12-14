#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# Link each client to exactly one engine per process. Never preload the other.
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
release=${WEBKIT_RELEASE:?set WEBKIT_RELEASE to the JSCOnly build directory}
candidate=${CARGO_TARGET_DIR:-"$root/target"}/debug
out=${EVIDENCE:-"$root/tools/parity/evidence"}/clients
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export TZ=UTC LC_ALL=C.UTF-8
ulimit -c 0
for client in live reentry deferred session constructors functions classes enumeration scripts external globals private client; do
    sources=("src/embedding/$client.c")
    case $client in
        live) sources=(tools/parity/probes/live.c) ;;
        constructors) sources=(tests/finish_03/constructors.c) ;;
        client) sources+=(src/embedding/{objects,compare,values,contexts,keys,dates,typed}.c) ;;
    esac
    for build in native rust; do
        lib=$release/lib
        name=JavaScriptCore
        if [[ $build == rust ]]; then
            lib=$candidate
            name=jsc_rs
        fi
        exe=$work/$client-$build
        cc -std=c11 -I"$release/JavaScriptCore/Headers" \
            -I"$release/JavaScriptCore/PrivateHeaders" "${sources[@]}" \
            -L"$lib" -Wl,-rpath,"$lib" -l"$name" -o "$exe"
        LD_LIBRARY_PATH="$lib" timeout -k 2 30 "$exe" \
            >"$out/$client-$build.out" 2>"$out/$client-$build.err"
    done
    for stream in out err; do
        diff -u "$out/$client-native.$stream" "$out/$client-rust.$stream"
    done
    echo "$client matched"
done
