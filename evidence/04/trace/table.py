# SPDX-License-Identifier: BSD-3-Clause
"""Join raw frame and full interpreter counters, checking conservation at every step."""
from collections import Counter
from pathlib import Path
import csv
import os
import re

WIDTHS = (8, 16, 32)
OUTCOMES = ("completed", "transfer", "threw", "unsupported", "other_error")
PREFIX = {"op_wide16": 16, "op_wide32": 32}


def schema():
    source = Path("src/bytecode/schema.rs").read_text()
    ops = re.findall(r"opcode!\((\d+), (op_\w+), (\d+)", source)
    assert len(ops) == 195
    header = Path(os.environ["WEBKIT_RELEASE"]) / "JavaScriptCore/DerivedSources/BytecodeStructs.h"
    native = re.findall(r"^struct \w+ : public JSInstruction \{\s+static constexpr OpcodeID opcodeID = (\w+);(.*?)^};",
                        header.read_text(), re.S | re.M)
    assert len(native) == len(ops)
    for index, ((code, name, size), (op, body)) in enumerate(zip(ops, native)):
        assert name == op and index == int(code)
        steps = re.search(r"enum Checkpoints : uint8_t \{(.*?)numberOfCheckpoints,", body, re.S)
        labels = re.findall(r"(\w+),", steps.group(1)) if steps else ["entry"]
        assert len(labels) == int(size)
        yield index, name, [] if name in PREFIX else labels


def validate(events, labels):
    for code, width, phase, event in events:
        assert width in WIDTHS and 0 <= code < len(labels)
        assert 0 <= phase < len(labels[code])
        assert event in (*OUTCOMES, labels[code][phase]) or (phase == 0 and event == "emitted")
    for code, steps in labels.items():
        for w in WIDTHS:
            next_count = 0
            for i in reversed(range(len(steps))):
                n = events[code, w, i, steps[i]]
                finished = sum(events[code, w, i, k] for k in OUTCOMES)
                assert n == finished + next_count, (code, w, i, n, finished, next_count)
                next_count = n


def tsv(file):
    return csv.writer(file, delimiter="\t", lineterminator="\n")


def summarize(root):
    ops = list(schema())
    names = {code: labels for code, _, labels in ops}
    raw, auto, full = Counter(), Counter(), Counter()
    with (root / "events.tsv").open() as f:
        for r in csv.DictReader(f, delimiter="\t"):
            k = int(r["id"]), int(r["width"]), int(r["step"]), r["event"]
            n = int(r["count"])
            if r["case"] == "scalar":
                raw[k] += n
            else:
                full[k] += n
                if r["minimum"] == "8":
                    auto[k] += n
                assert k[1] >= int(r["minimum"])
    for events in (raw, auto, full):
        validate(events, names)

    # Each wide encoding has exactly one leading byte, consumed by the
    # decoder. Prefixes do not enter the opcode dispatch match.
    def prefixes(data, width):
        emitted = sum(data[code, width, 0, "emitted"] for code in names)
        decoded = sum(data[code, width, 0, steps[0]] for code, steps in names.items() if steps)
        return emitted, decoded

    with (root / "scalar.tsv").open() as f:
        scalar = {int(row[0]): row[1:] for row in csv.reader(f, delimiter="\t")}
    assert len(scalar) == 193
    totals = Counter()
    with (root / "opcodes.tsv").open("w") as f, (root / "checkpoints.tsv").open("w") as g:
        table, detail = tsv(f), tsv(g)
        fields = ["emit_auto", "dispatch_auto", "emitted", "decoded", "executed",
                  "transfer", "threw", "unsupported", "other_error", "step_hits",
                  "frame_emit", "frame_decode", "frame_result", "frame_steps"]
        table.writerow(["id", "opcode", "steps", *[f"{k}{w}" for w in WIDTHS for k in fields], "status"])
        detail.writerow(["id", "opcode", "width", "step", "name", "stream", "hits", "advanced", *OUTCOMES])
        for code, name, steps in ops:
            row = [code, name, "/".join(steps) or "prefix"]
            emitted = executed = transfer = thrown = 0
            for col, w in enumerate(WIDTHS):
                if not steps:
                    if w == PREFIX[name]:
                        assert prefixes(raw, w) == (193, 193)
                        row.extend([*prefixes(auto, w), *prefixes(full, w), *["-"] * 6,
                                    *prefixes(raw, w), "prefix", "-"])
                    else:
                        row.extend(["-"] * len(fields))
                    continue
                def hits(data):
                    return [data[code, w, i, label] for i, label in enumerate(steps)]

                def outcomes(data, i):
                    return [data[code, w, i, k] for k in OUTCOMES]

                for source, data in [("auto", auto), ("all_width_runs", full), ("scalar", raw)]:
                    counts = hits(data) + [0]
                    for i, label in enumerate(steps):
                        detail.writerow([code, name, w, i, label, source, counts[i],
                                         counts[i+1], *outcomes(data, i)])
                actual, frame = hits(full), hits(raw)
                assert raw[code, w, 0, "emitted"] == frame[0] == 1
                finished = [sum(x) for x in zip(*(outcomes(full, i) for i in range(len(steps))))]
                emit = full[code, w, 0, "emitted"]
                assert emit or not actual[0]
                assert not finished[3] and not finished[4], (code, w, finished)
                row.extend([auto[code, w, 0, "emitted"], hits(auto)[0], emit, actual[0],
                            *finished, "/".join(map(str, actual)), raw[code, w, 0, "emitted"],
                            frame[0], scalar[code][col], "/".join(map(str, frame))])
                emitted += emit
                executed += finished[0]
                transfer += finished[1]
                thrown += finished[2]
            if not steps:
                status = "prefix"
            elif executed:
                status = "completed"
            elif transfer:
                status = "transfer"
            elif thrown:
                status = "threw"
            elif emitted:
                status = "emitted-only"
            elif set(scalar[code]) == {"unsupported"}:
                status = "frame-unsupported"
            else:
                status = "frame-only"
            assert len(row) == 3 + len(fields) * len(WIDTHS)
            table.writerow([*row, status])
            totals[status] += 1
    print("opcodes", dict(totals))
    for w in WIDTHS:
        print(w, "full", dict(count_by_event(full, w)), "auto", dict(count_by_event(auto, w)))
    assert sum(totals.values()) == 195
    for code in (1, 3, 4, 5, 6, 8):
        for w in WIDTHS:
            for i, step in enumerate(names[code]):
                assert full[code, w, i, step], (code, w, i, step)
    # A decoded opcode that immediately refuses the frame never reaches
    # its second checkpoint. A working call transfers at makeCall instead.
    for w in WIDTHS:
        for code in (0, 2, 7):
            assert raw[code, w, 0, "unsupported"] == 1
            assert not raw[code, w, 1, names[code][1]]
            assert scalar[code][WIDTHS.index(w)] == "unsupported"
        for code in (1, 4, 5):
            assert full[code, w, 1, "makeCall"] == full[code, w, 1, "transfer"] > 0


def count_by_event(events, width):
    counts = Counter()
    for (_, w, _, label), n in events.items():
        if w == width:
            counts[label] += n
    return sorted(counts.items())
