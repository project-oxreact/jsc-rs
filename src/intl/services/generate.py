# SPDX-License-Identifier: BSD-3-Clause
"""Run here with NATIVE_JSC set to JSCOnly 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
Generated TSVs contain Unicode data, see ../../interpreter/object/intl/LICENSE-UNICODE.
ICU 78.3, Unicode 17.0, CLDR 48.0, tzdb 2026a. No runtime Python dependency.
"""
import ctypes as c
import json
import os
from pathlib import Path
import subprocess
import re

versions = dict(re.findall(r'<param name="([^"]+)">([^<]+)</param>', subprocess.check_output(["icuinfo"], text=True)))
for key, expected in [("version","78.3"),("version.unicode","17.0"),
                      ("cldr.version","48.0"),("tz.version","2026a")]:
    if versions[key] != expected:
        raise ValueError(key)
icu = c.CDLL("libicui18n.so.78")
icu.ucal_openTimeZones_78.restype = c.c_void_p
icu.uenum_next_78.restype = c.c_char_p
status = c.c_int()
zones = c.c_void_p(icu.ucal_openTimeZones_78(c.byref(status)))
names = {}
while name := icu.uenum_next_78(zones, None, c.byref(status)):
    buf = (c.c_uint16 * 128)()
    size = icu.ucal_getIanaTimeZoneID_78(name.decode().encode("utf-16-le"), len(name),
                                       buf, len(buf), c.byref(status))
    if status.value > 0:
        raise ValueError(name)
    names[name.decode()] = bytes(buf)[:size * 2].decode("utf-16-le")
if status.value > 0:
    raise ValueError(status)
icu.uenum_close_78(zones)
icu.udat_getAvailable_78.restype = c.c_char_p
locales = [icu.udat_getAvailable_78(i).decode().replace("_","-")
           for i in range(icu.udat_countAvailable_78())]
script = "const names=" + json.dumps(names) + ", locales=" + json.dumps(locales) + ";"
script += Path("generate.js").read_text()
output = subprocess.check_output([os.environ["NATIVE_JSC"], "-e", script], text=True)
for file in ["zones", "values", "locales", "regions", "clocks", "likely", "aliases"]:
    rows = [s.split("\t",1)[1] for s in output.splitlines() if s.startswith(file+"\t")]
    if not rows or len(set(rows)) != len(rows):
        raise ValueError(file)
    Path(file+".tsv").write_text("\n".join(rows)+"\n")
