# SPDX-License-Identifier: BSD-3-Clause
"""Audit the original 06 screen and every metadata mode in separate processes."""
import argparse
from collections import Counter
import csv
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "tools/parity/port3"))
sys.path.insert(0, str(HERE.parent / "parity2_06_datetime"))
import runner
from verify import ENV, NATIVE, PINS, check, digest, library_hashes


def rows(file):
    with file.open(newline="") as stream:
        return list(csv.DictReader(stream, delimiter="\t"))


def original(shell, code):
    # Match the kit's sta/assert-only screen and four-second timeout. Retain
    # even undecodable output bytes via the reversible surrogateescape codec.
    try:
        p = subprocess.run([shell, "-e", code], capture_output=True, timeout=4, env=ENV)
        status, out, err = p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired as exc:
        status, out, err = 124, exc.stdout or b"", exc.stderr or b""
    return dict(exit=status, stdout=out.decode(errors="surrogateescape"),
                stderr=err.decode(errors="surrogateescape"), timeout=status == 124)


def dependency(path):
    if "/Segmenter/" in path:
        return "06", "system-icu break iterator"
    if "/localeCompare/" in path or "/getCollations/" in path:
        return "06", "system-icu Collator"
    if "/String/" in path:
        return "lead", "system-icu locale casing"
    if "chinese-calendar" in path or "related-year" in path:
        return "06", "ICU non-Gregorian calendar fields"
    if "/DateTimeFormat/" in path:
        return "05", "local Date operations without ICU"
    raise ValueError(f"unclassified disabled difference: {path}")


def main(args):
    sources = [r for r in rows(Path(ENV["KIT"]) / "backlog.tsv") if r["agent"] == "06"]
    paths = [r["path"] for r in sources]
    check(len(paths) == len(set(paths)) == 173, "expected 173 distinct paths")
    check(Counter(r["set"] for r in sources) == {"frozen": 93, "holdout": 80}, "kit sets")
    check(all(r["mode"] == "default" for r in sources), "unexpected original mode")
    history = {r["path"]: r for r in rows(HERE / "checkpoint.tsv")}
    check(set(paths) == set(history), "historical path mismatch")
    head = subprocess.check_output(["git", "-C", ENV["WEBKIT_SOURCE"], "rev-parse", "HEAD"],
                                   text=True).strip()
    check(runner.PIN == PINS["webkit"] == head, "WebKit pin mismatch")
    store = runner.BlobStore(ENV["WEBKIT_SOURCE"])
    store.prefetch_harness()
    store.prefetch_cases(paths)
    engines = dict(native=NATIVE, release=args.system, disabled=args.portable)
    out = args.out
    out.mkdir(parents=True, exist_ok=True)
    (out / "routed.paths").write_text("".join(path+"\n" for path in paths))
    harness = store.read("harness/sta.js") + b"\n" + store.read("harness/assert.js") + b"\n"
    binaries = {}
    with (out / "controls.jsonl").open("w") as log:
        for name, shell in engines.items():
            libs = library_hashes(shell)
            check(libs == ({} if name == "disabled" else PINS["libraries"]), name+" ICU mismatch")
            binaries[name] = dict(sha256=digest(Path(shell)), libraries=libs)
            for n in [1, 2]:
                result = original(shell, harness + f"assert.sameValue(1,{n})".encode())
                print(json.dumps([name, n, result]), file=log)
                check(not result["timeout"] and (result["exit"] == 0) == (n == 1),
                      f"{name} assertion control {n}")
    check(len({b["sha256"] for b in binaries.values()}) == len(engines), "need distinct binaries")
    (out / "binaries.json").write_text(json.dumps(binaries, indent=2)+"\n")
    totals = {key: Counter() for key in engines}
    unmatched = []
    with (tempfile.TemporaryDirectory(dir=ENV["CARGO_TARGET_DIR"]) as tmp,
          (out / "classified.tsv").open("w", newline="") as result,
          (out / "original.jsonl").open("w") as screen,
          (out / "variants.jsonl").open("w") as raw):
        writer = csv.writer(result, delimiter="\t", lineterminator="\n")
        writer.writerow(["set", "path", "mode", "c805558e_exit", "native_exit", "matched_exact",
                         "disabled_exact", "matched_sloppy", "matched_strict", "disabled_sloppy",
                         "disabled_strict", "disabled_owner", "disabled_dependency"])
        for row in sources:
            path = row["path"]
            source = store.read(path)
            meta = runner.parse_metadata(source)
            code = harness + source + b"\n"
            data = {k: original(shell, code) for k, shell in engines.items()}
            print(json.dumps(dict(path=path, **data)), file=screen)
            check(set(runner.modes_for(meta)) == {"sloppy", "strict"}, path)
            status = {}
            for mode in ["sloppy", "strict"]:
                code, missing = runner.assemble(store, source, meta, mode)
                check(not missing, f"{path} missing {missing}")
                runs = {k: runner.run_engine(str(shell), code, mode, meta["async"], Path(tmp),
                        10, links={}, native_engine=k == "native", entry_path=path)
                        for k, shell in engines.items()}
                print(json.dumps(dict(path=path, mode=mode, **runs)), file=raw)
                for key, actual in runs.items():
                    label = runner.classify(meta, mode, runs["native"], actual)["status"]
                    if label == "pass" and runs["native"] != actual:
                        label = "output-diff"
                    status[key, mode] = label
                    totals[key][label] += 1
                    if (actual["timeout"] or actual["exit"] < 0 or
                            (key != "disabled" and label != "pass")):
                        unmatched.append((path, mode, key, label))
            ref = data["native"]
            matched = ref == data["release"] and ref["exit"] == 0
            portable = ref == data["disabled"] and ref["exit"] == 0
            if not matched or any(v["timeout"] or v["exit"] < 0 for v in data.values()):
                unmatched.append((path, "default", "screen"))
            disabled = [status["disabled", m] for m in ("sloppy", "strict")]
            owner, gap = ("-", "-") if portable and disabled == ["pass"]*2 else dependency(path)
            writer.writerow([row["set"], path, row["mode"], history[path]["before"], ref["exit"],
                             int(matched), int(portable), status["release", "sloppy"],
                             status["release", "strict"], *disabled, owner, gap])
    for name, counts in totals.items():
        print(name, sum(counts.values()), dict(counts))
    check(not unmatched, f"unmatched rows or timeouts: {unmatched}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--system", required=True)
    parser.add_argument("--portable", required=True)
    parser.add_argument("--out", type=Path, required=True)
    main(parser.parse_args())
