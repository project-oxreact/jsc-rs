# SPDX-License-Identifier: BSD-3-Clause
"""Sparse ICU likely-subtag overrides and valid pattern-generator number IDs."""
import ctypes as c
from pathlib import Path


def generate(icu):
    keyword_aliases(icu)
    status = c.c_int32()
    error = c.byref(status)
    icu.unumsys_openAvailableNames_78.restype = c.c_void_p
    names = c.c_void_p(icu.unumsys_openAvailableNames_78(error))
    systems = set()
    while name := icu.uenum_next_78(names, None, error):
        systems.add(name.decode("ascii"))
    icu.uenum_close_78(names)
    if status.value > 0 or not systems:
        raise ValueError("missing numbering systems")
    Path("number_ids.tsv").write_text("\n".join(sorted(systems)) + "\n")

    icu.uscript_getShortName_78.restype = c.c_char_p
    scripts = set()
    index = 0
    while name := icu.uscript_getShortName_78(index):
        index += 1
        scripts.add(name.decode("ascii"))
    scripts.discard("Zzzz")
    regions = {line.split("\t")[0] for line in Path("regions.tsv").read_text().splitlines()}
    languages = {line.split("\t")[0].split("-")[0] for line in Path("locales.tsv").read_text().splitlines()}
    likely = dict(line.split("\t") for line in Path("likely.tsv").read_text().splitlines())
    buffer = c.create_string_buffer(128)

    def maximum(tag):
        icu.uloc_addLikelySubtags_78(tag.replace("-", "_").encode(), buffer, len(buffer), error)
        if status.value > 0:
            raise ValueError((tag, status.value))
        return buffer.value.decode("ascii").replace("_", "-")

    # Use the same supplemental region aliases for maximization. Minimize
    # preserves an explicit territory when it cannot be removed.
    regions.discard("ZZ")
    canonical = {maximum("und-" + region).split("-")[-1] for region in regions}
    regional = {region: maximum("und-" + region).split("-")[0] for region in canonical}
    for script in scripts:
        key = "und-" + script
        default = maximum(key)
        # Scripts without a likely language fall through to the region.
        if default == f"en-{script}-US":
            likely.pop(key, None)
        else:
            likely[key] = default
        for region in canonical:
            tag = key + "-" + region
            result = maximum(tag)
            inferred = default.split("-")[0] if key in likely else regional[region]
            if result != f"{inferred}-{script}-{region}":
                likely[tag] = result

    for language in languages:
        lang, script, region = maximum(language).split("-")
        for alt in scripts:
            tag = language + "-" + alt
            result = maximum(tag)
            if result != f"{lang}-{alt}-{region}":
                likely[tag] = result
        for alt in canonical:
            tag = language + "-" + alt
            result = maximum(tag)
            if result != f"{lang}-{script}-{alt}":
                likely[tag] = result

    Path("likely.tsv").write_text("".join(f"{k}\t{v}\n" for k, v in sorted(likely.items())))


def keyword_aliases(icu):
    """Read both legacy ICU and BCP 47 aliases that fit the Unicode type grammar."""
    import re

    for function in (icu.ures_openDirect_78, icu.ures_getByKey_78, icu.ures_getByIndex_78):
        function.restype = c.c_void_p
    icu.ures_getKey_78.restype = c.c_char_p
    icu.uloc_toUnicodeLocaleKey_78.restype = c.c_char_p
    icu.uloc_toUnicodeLocaleType_78.restype = c.c_char_p

    def keys(*path):
        status = c.c_int32()
        error = c.byref(status)
        bundle = c.c_void_p(icu.ures_openDirect_78(None, b"keyTypeData", error))
        try:
            for key in path:
                child = c.c_void_p(icu.ures_getByKey_78(bundle, key, None, error))
                icu.ures_close_78(bundle)
                bundle = child
            if status.value > 0:
                raise ValueError(path)
            result = []
            for index in range(icu.ures_getSize_78(bundle)):
                item = c.c_void_p(icu.ures_getByIndex_78(bundle, index, None, error))
                try:
                    if status.value > 0:
                        raise ValueError((path, index))
                    result.append(icu.ures_getKey_78(item))
                finally:
                    icu.ures_close_78(item)
            return result
        finally:
            icu.ures_close_78(bundle)

    aliases = {}
    for section in (b"typeMap", b"typeAlias", b"bcpTypeAlias"):
        for name in keys(section):
            key = icu.uloc_toUnicodeLocaleKey_78(name)
            if not key or not re.fullmatch(rb"[a-z0-9][a-z]", key):
                continue
            for value in keys(section, name):
                value = value.lower()
                if not re.fullmatch(rb"[a-z0-9]{3,8}(?:-[a-z0-9]{3,8})*", value):
                    continue
                target = icu.uloc_toUnicodeLocaleType_78(key, value)
                if target and target.lower() not in (b"true", value):
                    aliases[key + b"-" + value] = target.lower()
    Path("keyword_aliases.tsv").write_bytes(
        b"".join(k + b"\t" + v + b"\n" for k, v in sorted(aliases.items()))
    )
