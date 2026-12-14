# SPDX-License-Identifier: BSD-3-Clause
"""Generate the portable IANA offset and transition tables from the pinned ICU.

Times and offsets are integral seconds. Retain the entire history through
2099. ICU's recurring Gregorian final rules repeat every 400 years. Check
the next two complete cycles before interning the first in the snapshot.
Unicode data is distributed under src/interpreter/object/intl/LICENSE-UNICODE.
"""
import ctypes as c
from pathlib import Path

from pinned import load_icu

icu = load_icu()
status = c.c_int32()
error = c.byref(status)
CYCLE = 146097 * 86400
START = 4102444800  # 2100-01-01T00:00:00Z
END = START + 2 * CYCLE
icu.ucal_open_78.restype = c.c_void_p
icu.ucal_getTimeZoneTransitionDate_78.restype = c.c_int8
icu.ucal_setMillis_78.restype = None
icu.ucal_close_78.restype = None


def check(zone):
    if status.value > 0:
        raise RuntimeError(f"{zone} ICU error {status.value}")


def timeline(zone):
    cal = c.c_void_p(icu.ucal_open_78(zone.encode("utf-16-le"), len(zone),
                                     b"en_US", 1, error))
    check(zone)
    if not cal:
        raise RuntimeError(zone)

    def offset(t):
        icu.ucal_setMillis_78(cal, c.c_double(t), error)
        total = icu.ucal_get_78(cal, 15, error) + icu.ucal_get_78(cal, 16, error)
        check(zone)
        if total % 1000:
            raise ValueError((zone, total))
        return total // 1000

    try:
        cursor = -8640000000000000
        initial = offset(cursor)
        events = []
        transition = c.c_double()
        while icu.ucal_getTimeZoneTransitionDate_78(cal, 0, c.byref(transition), error):
            t = transition.value
            if t >= END * 1000:
                break
            if t <= cursor or t % 1000:
                raise ValueError((zone, cursor, t))
            # ICU also reports changes between standard time and DST with
            # an unchanged total offset. Only offset changes are observable.
            current = offset(t)
            if current != (events[-1][1] if events else initial):
                events.append((int(t) // 1000, current))
            cursor = t
        check(zone)
        history = [(t, o) for t, o in events if t < START]
        cycle = [(t - START, o) for t, o in events if START <= t < START + CYCLE]
        repeat = [(t - START - CYCLE, o) for t, o in events if t >= START + CYCLE]
        if cycle != repeat or offset(START * 1000 - 1) != offset((START + CYCLE) * 1000 - 1):
            raise ValueError(f"{zone} final rules do not repeat")
        return initial, history, cycle
    finally:
        icu.ucal_close_78(cal)


def encode(records):
    return ",".join(f"{t}:{o}" for t, o in records) or "-"


zones = (row.split("\t") for row in Path("zones.tsv").read_text().splitlines())
cycles = {}
rows = []
for name, primary in zones:
    if name != primary:
        continue
    initial, history, cycle = timeline(name)
    index = cycles.setdefault(encode(cycle), len(cycles))
    rows.append(f"{name}\t{initial}\t{index}\t{encode(history)}")
Path("transitions.tsv").write_text("\n".join(rows) + "\n")
Path("cycles.tsv").write_text("\n".join(cycles) + "\n")
