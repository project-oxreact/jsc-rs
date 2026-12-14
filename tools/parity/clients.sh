#!/usr/bin/env bash
# SPDX-License-Identifier: BSD-3-Clause
# Link each client to exactly one engine per process. Never preload the other.
#
# The candidate library is selected once from $CARGO_TARGET_DIR/$PARITY_PROFILE
# (release by default), hashed and audited with tools/parity/profile.py. Every
# Rust client is compiled and run against that exact file; the loader result is
# checked so a stale debug library cannot satisfy the run.
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/../.." && pwd)
cd "$root"
release=${WEBKIT_RELEASE:?set WEBKIT_RELEASE to the JSCOnly build directory}
target=${CARGO_TARGET_DIR:-"$root/target"}
profile=${PARITY_PROFILE:-release}
profile_dir=$target/$profile
candidate_shell=${CANDIDATE_BINARY:-$profile_dir/jsc}
candidate_lib=$profile_dir/libjsc_rs.so
out=${EVIDENCE:-"$root/tools/parity/evidence"}/clients
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export TZ=UTC LC_ALL=C.UTF-8
ulimit -c 0

audit_args=(--root "$root" --native-release "$release")
if [[ -n ${WEBKIT_SOURCE:-} ]]; then
    audit_args+=(--source "$WEBKIT_SOURCE")
fi
python3 tools/parity/profile.py \
    --profile "$profile" \
    --shell "$candidate_shell" \
    --library "$candidate_lib" \
    "${audit_args[@]}" \
    --json "$out/profile.json" \
    --print library >"$work/library"
candidate_lib=$(cat "$work/library")

clients=(${CLIENTS:-live reentry deferred session constructors functions classes enumeration scripts external globals private client})
matched=0
for client in "${clients[@]}"; do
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
            lib=$profile_dir
            name=jsc_rs
        fi
        exe=$work/$client-$build
        cc -std=c11 -I"$release/JavaScriptCore/Headers" \
            -I"$release/JavaScriptCore/PrivateHeaders" "${sources[@]}" \
            -L"$lib" -Wl,-rpath,"$lib" -l"$name" -o "$exe"
        if [[ $build == rust ]]; then
            resolved=$(LD_LIBRARY_PATH="$lib" LD_TRACE_LOADED_OBJECTS=1 "$exe" |
                awk '/libjsc_rs\.so/ {print $3; exit}')
            if [[ -z $resolved ]] || [[ $(readlink -f "$resolved") != $(readlink -f "$candidate_lib") ]]; then
                echo "clients: $client loaded ${resolved:-nothing}, expected $candidate_lib" >&2
                exit 2
            fi
        fi
        LD_LIBRARY_PATH="$lib" timeout -k 2 30 "$exe" \
            >"$out/$client-$build.out" 2>"$out/$client-$build.err"
    done
    for stream in out err; do
        diff -u "$out/$client-native.$stream" "$out/$client-rust.$stream"
    done
    echo "$client matched"
    matched=$((matched + 1))
done

python3 - "$out" "$matched" "$profile" <<'PY'
import json, pathlib, sys
out, matched, profile = pathlib.Path(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
audit = json.loads((out / "profile.json").read_text())
record = {
    "kind": "clients",
    "clients_version": "1.0",
    "profile": profile,
    "clients": matched,
    "library_sha256": audit["candidate_library"]["sha256"],
    "library_size": audit["candidate_library"]["size"],
    "shell_sha256": audit["candidate_shell"]["sha256"],
    "source_revision": ((audit.get("source") or {}).get("repository") or {}).get("revision"),
    "source_tree": ((audit.get("source") or {}).get("repository") or {}).get("tree"),
    "cpu_model": audit.get("cpu", {}).get("model"),
    "compiler": audit.get("compiler", {}),
    "linked_libraries": audit.get("linked_libraries", []),
}
(out / "summary.json").write_text(json.dumps(record, indent=2) + "\n")
PY
echo "clients: $matched of ${#clients[@]} matched from $profile_dir" >&2
