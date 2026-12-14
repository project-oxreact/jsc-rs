# SPDX-License-Identifier: BSD-3-Clause
"""Join two replay.py outputs, from c805558e and the isolated agent branch."""
import csv
import sys


def dependency(path):
    area = path.split("/")[2]
    if area in ("Date", "BigInt", "String"):
        return "lead", area + ".prototype." + path.split("/")[4] + " dispatch"
    if "intl-legacy-constructed" in path:
        return "06", area + " legacy receiver wrapping and fallback symbol"
    if "proleptic-gregorian-calendar" in path:
        return "lead", "Number.prototype.toLocaleString for expected year"
    if area == "DateTimeFormat" and "temporal-" in path:
        if "monthday" in path or "yearmonth" in path:
            return "04+06", "partial date slots and component selection"
        if "zoneddatetime" in path:
            return "07+06", "reject ZonedDateTime by brand"
        return "07+06", "unified Temporal brand lookup, conversion and field selection"
    if area == "RelativeTimeFormat":
        return "lead", "integrated RelativeTimeFormat service"
    if area == "DurationFormat":
        return "04+07+06", "Intl.DurationFormat service and Duration slots"
    if area == "DisplayNames":
        return "06", "DisplayNames service and localized code names"
    if area == "PluralRules":
        return "06", "PluralRules service and rounded category selection"
    if area == "Segmenter":
        return "06", "Segmenter service and Unicode break iteration"
    raise ValueError(path)


def read(path):
    with open(path) as stream:
        return list(csv.DictReader(stream, delimiter="\t"))


out = csv.writer(sys.stdout, delimiter="\t", lineterminator="\n")
out.writerow(["path", "mode", "native", "before", "after", "exact_before",
              "exact_after", "owner", "dependency", "diagnostic"])
for a, b in zip(read(sys.argv[1]), read(sys.argv[2]), strict=True):
    assert all(a[k] == b[k] for k in ["path", "mode", "native"])
    owner, gap = ("06", "-") if b["exact"] == "1" else dependency(b["path"])
    out.writerow([b["path"], b["mode"], b["native"], a["candidate"], b["candidate"],
                  a["exact"], b["exact"], owner, gap, b["diagnostic"]])
