# SPDX-License-Identifier: BSD-3-Clause
"""Check the data in the actual ICU handle used by the Intl generators."""
import ctypes as c
import json
from pathlib import Path

PINS = json.loads(Path(__file__).with_name("versions.json").read_text())


def load_icu():
    major = PINS["icu"].split(".")[0]
    lib = c.CDLL("libicui18n.so." + major)
    version = c.c_uint8 * 4
    status = c.c_int32()
    versions = {}
    for key, symbol in [("icu", "u_getVersion"), ("unicode", "u_getUnicodeVersion"),
                        ("cldr", "ulocdata_getCLDRVersion")]:
        read = getattr(lib, f"{symbol}_{major}")
        read.restype = None
        value = version()
        if key == "cldr":
            read(value, c.byref(status))
        else:
            read(value)
        fields = list(value)
        while len(fields) > 2 and not fields[-1]:
            fields.pop()
        versions[key] = ".".join(map(str, fields))
    tz = getattr(lib, "ucal_getTZDataVersion_" + major)
    tz.restype = c.c_char_p
    raw = tz(c.byref(status))
    if status.value > 0 or not raw:
        raise RuntimeError(f"ICU version lookup failed with status {status.value}")
    versions["tzdb"] = raw.decode("ascii")
    for key, actual in versions.items():
        if actual != PINS[key]:
            raise ValueError(f"expected {key} {PINS[key]}, got {actual}")
    return lib
