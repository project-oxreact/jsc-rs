#!/usr/bin/env python3
# SPDX-License-Identifier: BSD-3-Clause
"""Metadata-driven offline Test262 runner for the pinned JSC and the Rust port.

The runner reads test sources, harness files and includes directly from the
pinned WebKit Git object store, so no Test262 checkout or network access is
required. It derives strict/sloppy modes from the test frontmatter, handles
``includes``, ``raw``, ``async`` and negative parse/early/resolution/runtime
expectations, and runs each case in separate native and Rust processes.

Every feature is attempted by default, including Temporal, unknown proposals
and partially implemented features. Module tests run with the harness
prepended to the entry and to linked fixtures; relative fixtures are read from
the pinned tree and a bounded graph is materialized for native disk loading and
the Rust virtual module map. Bare or out-of-suite specifiers, non-literal
dynamic imports and graph-bound collisions are explicit ``unsupported`` host
gaps. Use ``--exclude-feature`` or ``--exclude-known`` only for triage:
excluded rows are reported as ``excluded`` and are never counted as passes.
Missing blobs and structural unsupported rows are named, never counted as
passes.

Exit status: 0 the runner completed (individual Rust failures are evidence),
2 unusable input or harness control failure.
"""

from __future__ import annotations

import argparse
import collections
import concurrent.futures
import json
import os
import pathlib
import posixpath
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import uuid

PIN = "6468bf53e0a3a1fb364fc0bd894b35dbc50af01b"
HERE = pathlib.Path(__file__).resolve().parent
FRONTMATTER = re.compile(rb"/\*---(.*?)---\*/", re.S)
CLASS_RE = re.compile(r"(?:Exception:\s*)?([A-Za-z][A-Za-z0-9_]*Error)\b")
UNSUPPORTED_RE = re.compile(r"\bUnsupported\b|\bnot implemented\b", re.I)
MODULE_ERROR_RE = re.compile(r"\bModule error:", re.I)
MODULE_PARSE_RE = re.compile(
    r"Module error:\s*(?:cannot parse|.*duplicate export|.*lexical error)", re.I
)
MODULE_RESOLUTION_RE = re.compile(
    r"Module error:\s*(?:ambiguous export|cannot resolve|circular\b|unresolved|failed to resolve)"
    r"|Indirectly exported binding.*(?:cannot be resolved|ambiguous|not found)"
    r"|Module error:.*has no export"
    r"|Cannot find module|module not found",
    re.I,
)
FAILURE_MARKERS = ("Test262Error", "Test262:AsyncTestFailure", "Test262: This statement")
STARTED = "Test262:Port3EnteredRuntime"
ASYNC_OK = "Test262:AsyncTestComplete"
ASYNC_FAIL = "Test262:AsyncTestFailure"

# Optional triage exclusions. The default run attempts every feature,
# including Temporal and partially implemented proposals, so a skip cannot
# hide a regression. Passing `--exclude-known` opts into this list for a
# focused triage run; excluded rows are reported as `excluded`, never `pass`.
TRIAGE_EXCLUSIONS = {
    "Temporal",
    "Intl.DateTimeFormat",
    "Intl.Locale",
    "Intl.DurationFormat",
    "Intl.ListFormat",
    "Intl.RelativeTimeFormat",
    "iterator-helpers",
    "Iterator.prototype.join",
    "Iterator.prototype.includes",
    "Iterator.zip",
    "Iterator.zipKeyed",
    "Iterator.concat",
    "Iterator.prototype.chunks",
    "decorators",
    "explicit-resource-management",
    "ShadowRealm",
    "source-phase-imports",
    "import-attributes",
    "import-defer",
    "regexp-duplicate-named-groups",
    "regexp-modifiers",
    "Array.fromAsync",
    "Promise.withResolvers",
    "Set.prototype.union",
    "Set.prototype.intersection",
    "Set.prototype.difference",
    "Set.prototype.symmetricDifference",
    "Uint8Array.prototype.toBase64",
    "Uint8Array.prototype.toHex",
    "Float16Array",
    "Atomics.pause",
    "change-array-by-copy",
    "json-parse-with-source",
    "String.prototype.isWellFormed",
    "String.prototype.toWellFormed",
    "ArrayBuffer.prototype.transfer",
    "Symbols-as-weakmap-keys",
}

SAMPLE = (
    "test/language/expressions/addition/S11.6.1_A1.js",
    "test/built-ins/Object/assign/assign-descriptor.js",
    "test/language/statements/labeled/value-yield-non-strict.js",
    "test/language/statements/try/scope-catch-param-lex-open.js",
    "test/language/asi/S7.9.2_A1_T1.js",
    "test/language/identifier-resolution/assign-to-global-undefined.js",
)


class BlobError(RuntimeError):
    pass


class ModuleLinkError(RuntimeError):
    def __init__(self, kind: str, detail: str):
        super().__init__(detail)
        self.kind = kind
        self.detail = detail


class BlobStore:
    """Bounded, offline reader over the pinned Test262 Git tree.

    A single `git cat-file --batch` process serves every requested path in one
    call. Lazy promisor fetches are disabled, missing objects are remembered so
    a later read cannot be confused with a neighbouring blob, and the cache is
    bounded with an LRU that keeps the small harness files pinned.
    """

    GIT_FLAGS = ("--no-lazy-fetch",)
    HARNESS = ("harness/sta.js", "harness/assert.js", "harness/doneprintHandle.js")

    def __init__(
        self,
        checkout: str,
        revision: str = PIN,
        max_bytes: int = 64 * 1024 * 1024,
        max_entries: int = 4096,
    ):
        self.checkout = checkout
        self.revision = revision
        self.max_bytes = max_bytes
        self.max_entries = max_entries
        self.cache: collections.OrderedDict[str, bytes] = collections.OrderedDict()
        self.cache_bytes = 0
        self.missing: set[str] = set()
        self.pinned: set[str] = set()
        self.batch_calls = 0
        self.lock = threading.RLock()

    @staticmethod
    def normalize(relative: str) -> str:
        return relative.removeprefix("JSTests/test262/")

    def _batch(self, names: list[str]) -> dict[str, bytes]:
        if not names:
            return {}
        request = "".join(
            f"{self.revision}:JSTests/test262/{name}\n" for name in names
        ).encode()
        env = {
            **os.environ,
            "GIT_NO_LAZY_FETCH": "1",
            "GIT_OPTIONAL_LOCKS": "0",
            "GIT_TERMINAL_PROMPT": "0",
        }
        try:
            process = subprocess.run(
                ["git", *self.GIT_FLAGS, "-C", self.checkout, "cat-file", "--batch"],
                input=request,
                capture_output=True,
                timeout=120,
                env=env,
            )
        except (OSError, subprocess.TimeoutExpired) as error:
            raise BlobError(f"git cat-file failed: {error}") from error
        if process.returncode != 0:
            raise BlobError(
                "git cat-file failed: "
                + process.stderr.decode("utf-8", "replace").strip()[:240]
            )
        self.batch_calls += 1
        data = process.stdout
        position = 0
        found: dict[str, bytes] = {}
        for name in names:
            end = data.find(b"\n", position)
            if end < 0:
                raise BlobError(f"truncated git cat-file response for {name}")
            header = data[position:end]
            position = end + 1
            fields = header.split()
            if not fields:
                raise BlobError(f"empty git cat-file response for {name}")
            if fields[-1] == b"missing":
                self.missing.add(name)
                continue
            if fields[-1] == b"ambiguous":
                raise BlobError(f"ambiguous git object for {name}")
            try:
                size = int(fields[-1])
            except ValueError as error:
                raise BlobError(f"bad git cat-file header for {name}: {header!r}") from error
            if position + size + 1 > len(data):
                raise BlobError(f"truncated git cat-file body for {name}")
            blob = data[position : position + size]
            position += size
            if data[position : position + 1] != b"\n":
                raise BlobError(f"missing git cat-file terminator for {name}")
            position += 1
            found[name] = blob
        if position != len(data):
            raise BlobError(
                f"unexpected trailing git cat-file data for {len(names)} requests"
            )
        return found

    def _insert(self, name: str, blob: bytes, pin: bool = False) -> None:
        previous = self.cache.pop(name, None)
        if previous is not None:
            self.cache_bytes -= len(previous)
        self.cache[name] = blob
        self.cache_bytes += len(blob)
        if pin:
            self.pinned.add(name)
        self._evict()

    def _evict(self) -> None:
        while (
            self.cache_bytes > self.max_bytes or len(self.cache) > self.max_entries
        ):
            for name in list(self.cache):
                if name not in self.pinned:
                    self.cache_bytes -= len(self.cache.pop(name))
                    break
            else:
                return

    def prefetch(self, relatives, pin: bool = False) -> set[str]:
        names = []
        already_missing: set[str] = set()
        with self.lock:
            for relative in relatives:
                name = self.normalize(relative)
                if name in self.missing:
                    already_missing.add(name)
                    continue
                if name in self.cache:
                    continue
                if name not in names:
                    names.append(name)
            if names:
                found = self._batch(names)
                for name, blob in found.items():
                    self._insert(name, blob, pin=pin)
            return already_missing | {
                name for name in names if name in self.missing
            }

    def read(self, relative: str) -> bytes:
        name = self.normalize(relative)
        with self.lock:
            if name in self.cache:
                blob = self.cache.pop(name)
                self.cache[name] = blob
                return blob
            if name in self.missing:
                raise BlobError(name)
            found = self._batch([name])
            if name not in found:
                raise BlobError(name)
            self._insert(name, found[name])
            return found[name]

    def prefetch_cases(self, relatives) -> set[str]:
        """Fetch test sources, then every include named by their metadata."""
        missing = self.prefetch(relatives)
        includes: list[str] = []
        for relative in relatives:
            name = self.normalize(relative)
            if name in self.missing or name not in self.cache:
                continue
            try:
                meta = parse_metadata(self.cache[name])
            except Exception:
                continue
            for include in meta["includes"]:
                include = include.removeprefix("harness/")
                if include not in ("sta.js", "assert.js"):
                    includes.append(f"harness/{include}")
        if includes:
            missing |= self.prefetch(includes)
        return missing

    def prefetch_harness(self) -> set[str]:
        return self.prefetch(self.HARNESS, pin=True)


def parse_list(value: str) -> list[str]:
    value = value.strip()
    if value.startswith("[") and value.endswith("]"):
        value = value[1:-1]
    if not value:
        return []
    return [item.strip().strip("'\"") for item in value.split(",") if item.strip()]


def parse_metadata(source: bytes) -> dict:
    match = FRONTMATTER.search(source)
    if not match:
        return {
            "includes": [],
            "flags": [],
            "features": [],
            "negative": None,
            "raw": False,
            "module": False,
            "async": False,
        }
    text = match.group(1).decode("utf-8", "replace")
    includes: list[str] = []
    flags: list[str] = []
    features: list[str] = []
    negative: dict | None = None
    current: str | None = None
    for raw_line in text.splitlines():
        if not raw_line.strip() or raw_line.lstrip().startswith("#"):
            continue
        indent = len(raw_line) - len(raw_line.lstrip(" "))
        line = raw_line.strip()
        if indent == 0:
            key, _, value = line.partition(":")
            key = key.strip()
            value = value.strip()
            current = key
            if key == "includes":
                includes = parse_list(value)
            elif key == "flags":
                flags = parse_list(value)
            elif key == "features":
                features = parse_list(value)
            elif key == "negative":
                negative = {"phase": "runtime", "type": None}
            continue
        if current in ("includes", "flags", "features") and line.startswith("-"):
            item = line[1:].strip().strip("'\"")
            if item:
                {"includes": includes, "flags": flags, "features": features}[current].append(item)
        elif current == "negative" and negative is not None:
            key, _, value = line.partition(":")
            key = key.strip()
            value = value.strip().strip("'\"")
            if key in ("phase", "type") and value:
                negative[key] = value
    return {
        "includes": includes,
        "flags": flags,
        "features": features,
        "negative": negative,
        "raw": "raw" in flags,
        "module": "module" in flags,
        "async": "async" in flags,
    }


def modes_for(meta: dict) -> list[str]:
    if meta["module"]:
        return ["module"]
    if meta["raw"]:
        return ["raw"]
    if "onlyStrict" in meta["flags"]:
        return ["strict"]
    if "noStrict" in meta["flags"]:
        return ["sloppy"]
    return ["sloppy", "strict"]


def unsupported_reason(meta: dict, excluded_features: set[str] | None = None) -> str | None:
    if meta["raw"] and meta["negative"] and meta["negative"].get("phase") not in ("parse", "early"):
        return "cannot instrument a raw negative for phase"
    for feature in meta["features"]:
        if feature in (excluded_features or set()):
            return f"excluded feature {feature}"
    return None


def exclusion_status(reason: str) -> str:
    return "excluded" if reason.startswith("excluded feature ") else "unsupported"


def harness_prefix(store: BlobStore, meta: dict, started: bool = False) -> bytes:
    parts = []
    # SyntaxError is also a valid runtime exception. A marker in the
    # same script distinguishes evaluation from early/parse rejection.
    if started:
        parts.append(f'print("{STARTED}");\n'.encode())
    parts.append(store.read("harness/sta.js"))
    parts.append(b"\n")
    parts.append(store.read("harness/assert.js"))
    parts.append(b"\n")
    names = list(meta["includes"])
    if meta["async"]:
        names.append("doneprintHandle.js")
    seen = {"sta.js", "assert.js"}
    for name in names:
        name = name.removeprefix("harness/")
        if name in seen:
            continue
        seen.add(name)
        parts.append(store.read(f"harness/{name}"))
        parts.append(b"\n")
    return b"".join(parts)


def assemble(store: BlobStore, source: bytes, meta: dict, mode: str) -> tuple[bytes, str | None]:
    if meta["raw"]:
        return source, None
    parts = []
    if mode == "strict":
        parts.append(b'"use strict";\n')
    try:
        parts.append(
            harness_prefix(
                store,
                meta,
                started=bool(meta["negative"]) or (mode == "module" and not meta["raw"]),
            )
        )
    except BlobError as error:
        return b"", str(error)
    parts.append(source)
    parts.append(b"\n")
    return b"".join(parts), None


def _js_tokens(text: str) -> list[tuple[str, str]]:
    tokens: list[tuple[str, str]] = []
    index = 0
    length = len(text)

    def regex_allowed() -> bool:
        if not tokens:
            return True
        kind, value = tokens[-1]
        if kind == "punct":
            return value in "=(:, [!&|?{};+-*%<>~^"
        return kind == "id" and value in {
            "return", "case", "throw", "else", "do", "typeof", "void", "delete",
            "in", "of", "yield", "await", "new", "instanceof",
        }

    while index < length:
        char = text[index]
        if char in " \t\r\n":
            index += 1
            continue
        if text.startswith("//", index):
            end = text.find("\n", index)
            index = length if end < 0 else end + 1
            continue
        if text.startswith("/*", index):
            end = text.find("*/", index + 2)
            index = length if end < 0 else end + 2
            continue
        if char in "'\"":
            quote = char
            index += 1
            value = []
            while index < length:
                char = text[index]
                if char == "\\":
                    index += 1
                    if index < length:
                        value.append(text[index])
                        index += 1
                    continue
                if char == quote:
                    index += 1
                    break
                value.append(char)
                index += 1
            tokens.append(("string", "".join(value)))
            continue
        if char == "`":
            index += 1
            while index < length:
                char = text[index]
                if char == "\\":
                    index += 2
                    continue
                if char == "`":
                    index += 1
                    break
                index += 1
            tokens.append(("template", ""))
            continue
        if char == "/" and regex_allowed():
            index += 1
            in_class = False
            while index < length:
                char = text[index]
                if char == "\\":
                    index += 2
                    continue
                if char == "[":
                    in_class = True
                elif char == "]":
                    in_class = False
                elif char == "/" and not in_class:
                    index += 1
                    break
                index += 1
            while index < length and text[index].isalpha():
                index += 1
            tokens.append(("regex", ""))
            continue
        if char.isalpha() or char in "_$":
            end = index + 1
            while end < length and (text[end].isalnum() or text[end] in "_$"):
                end += 1
            tokens.append(("id", text[index:end]))
            index = end
            continue
        if char.isdigit():
            end = index + 1
            while end < length and (text[end].isalnum() or text[end] in "._"):
                end += 1
            tokens.append(("number", text[index:end]))
            index = end
            continue
        tokens.append(("punct", char))
        index += 1
    return tokens


def module_specifiers(source: bytes) -> list[str]:
    """Return only specifiers from real import/export syntax.

    Comments, strings, templates and regex literals are tokenized away, so
    text resembling an import cannot create a dependency. Non-literal dynamic
    imports fail closed.
    """
    tokens = _js_tokens(source.decode("utf-8", "replace"))
    found: list[str] = []
    for index, (kind, value) in enumerate(tokens):
        if kind != "id" or value not in ("import", "export"):
            continue
        if index and tokens[index - 1][0] == "punct" and tokens[index - 1][1] in (".", "?"):
            continue
        cursor = index + 1
        if value == "import" and cursor < len(tokens) and tokens[cursor] == ("punct", "."):
            continue
        if value == "import" and cursor < len(tokens) and tokens[cursor] == ("punct", "("):
            cursor += 1
            if cursor < len(tokens) and tokens[cursor][0] == "string":
                found.append(tokens[cursor][1])
                continue
            raise ModuleLinkError(
                "unsupported", "dynamic import specifier is not a literal"
            )
        if cursor < len(tokens) and tokens[cursor][0] == "string":
            found.append(tokens[cursor][1])
            continue
        while cursor < len(tokens):
            token = tokens[cursor]
            if token == ("id", "from"):
                if cursor + 1 < len(tokens) and tokens[cursor + 1][0] == "string":
                    found.append(tokens[cursor + 1][1])
                break
            if token[0] == "punct" and token[1] == ";":
                break
            cursor += 1
    return sorted(set(found))


def module_links(
    store: BlobStore,
    source: bytes,
    entry_path: str,
    harness: bytes = b"",
    max_modules: int = 256,
    max_depth: int = 32,
) -> dict[str, bytes]:
    """Load relative module dependencies from the pinned tree.

    IDs are relative to the entry directory. Dependencies outside that
    directory or bare specifiers are host gaps; missing files are missing
    blobs. Harness files are assembled separately, not linked here.
    """
    base = posixpath.dirname(entry_path)
    pending: list[tuple[str, bytes, int]] = [(base, source, 0)]
    found: dict[str, bytes] = {}
    scanned = {entry_path}
    while pending:
        directory, data, depth = pending.pop()
        if depth > max_depth:
            raise ModuleLinkError("unsupported", "module graph exceeds depth bound")
        for specifier in module_specifiers(data):
            if not (specifier.startswith("./") or specifier.startswith("../")):
                raise ModuleLinkError(
                    "unsupported", f"module specifier {specifier} has no offline fixture"
                )
            resolved = posixpath.normpath(posixpath.join(directory, specifier))
            if resolved == ".." or resolved.startswith("../"):
                raise ModuleLinkError(
                    "unsupported", f"module dependency outside entry directory: {specifier}"
                )
            if not resolved.startswith("test/"):
                raise ModuleLinkError(
                    "unsupported", f"module dependency outside pinned suite: {specifier}"
                )
            if resolved in found:
                continue
            if len(found) >= max_modules:
                raise ModuleLinkError("unsupported", "module graph exceeds module bound")
            candidates = [resolved]
            if "." not in posixpath.basename(resolved):
                candidates.append(resolved + ".js")
            blob = None
            chosen = None
            for candidate in candidates:
                try:
                    blob = store.read(candidate)
                    chosen = candidate
                    break
                except BlobError:
                    continue
            if blob is None:
                raise ModuleLinkError("missing-blob", f"module dependency {resolved}")
            relative = posixpath.relpath(chosen, base)
            found[chosen] = (harness + b"\n" + blob) if harness else blob
            if chosen not in scanned:
                scanned.add(chosen)
                pending.append((posixpath.dirname(chosen), blob, depth + 1))
    links = {}
    for path, blob in found.items():
        relative = posixpath.relpath(path, base)
        if relative == ".." or relative.startswith("../"):
            raise ModuleLinkError(
                "unsupported", f"module dependency outside entry directory: {path}"
            )
        links[relative] = blob
    return links

def error_class(text: str) -> str | None:
    match = CLASS_RE.search(text)
    if match:
        return match.group(1)
    if MODULE_ERROR_RE.search(text):
        return "SyntaxError"
    return None


def has_failure(text: str) -> bool:
    return any(marker in text for marker in FAILURE_MARKERS)


def rewrite_entry_refs(
    data: bytes, file_path: str, entry_path: str, relative_id: str
) -> bytes:
    """Rust stdin entry is main.js; rewrite imports that target the entry."""
    directory = posixpath.dirname(relative_id)
    target = "main.js" if not directory else posixpath.relpath("main.js", directory)
    replacement = f'"./{target}"'
    try:
        specifiers = module_specifiers(data)
    except ModuleLinkError:
        return data
    for specifier in specifiers:
        resolved = posixpath.normpath(
            posixpath.join(posixpath.dirname(file_path), specifier)
        )
        if resolved == entry_path or resolved + ".js" == entry_path:
            data = data.replace(f'"{specifier}"'.encode(), replacement.encode())
            data = data.replace(f"'{specifier}'".encode(), replacement.encode())
    return data


def run_engine(
    engine: str,
    code: bytes,
    mode: str,
    async_case: bool,
    work: pathlib.Path,
    timeout: int,
    links: dict[str, bytes] | None = None,
    native_engine: bool = False,
    entry_path: str = "",
) -> dict:
    safe = re.sub(r"[^A-Za-z0-9_.-]", "_", pathlib.Path(engine).name)
    input_data = None
    if mode == "module":
        module_dir = work / f"{safe}-modules-{uuid.uuid4().hex}"
        module_dir.mkdir()
        base = posixpath.dirname(entry_path)
        self_id = posixpath.basename(entry_path)
        if native_engine:
            entry = module_dir / entry_path
        else:
            entry = module_dir / self_id
        entry.parent.mkdir(parents=True, exist_ok=True)
        entry.write_bytes(code)
        rust_code = code
        for relative, blob in (links or {}).items():
            if native_engine:
                if relative == self_id:
                    # The entry file already has this identity.
                    continue
                target = module_dir / base / relative
            else:
                target = module_dir / relative
                blob = rewrite_entry_refs(
                    blob, posixpath.join(base, relative), entry_path, relative
                )
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(blob)
        if not native_engine:
            rust_code = rewrite_entry_refs(code, entry_path, entry_path, self_id)
        if native_engine:
            argv = [f"--module-file={entry}"]
            stdin = subprocess.DEVNULL
        else:
            argv = ["-m"]
            for relative in sorted(links or {}):
                if relative == self_id:
                    continue
                argv.extend(["--module-source", f"{relative}={module_dir / relative}"])
            stdin = None
            input_data = rust_code
    else:
        path = work / f"{safe}-{os.getpid()}-{uuid.uuid4().hex}.js"
        path.write_bytes(code)
        argv = [str(path)]
        stdin = subprocess.DEVNULL
    try:
        process = subprocess.run(
            [engine, *argv],
            stdin=stdin,
            input=input_data,
            capture_output=True,
            timeout=timeout,
            env={
                **os.environ,
                "TZ": "UTC",
                "LANG": "C.UTF-8",
                "LC_ALL": "C.UTF-8",
                "LANGUAGE": "",
            },
        )
        return {
            "exit": process.returncode,
            "stdout": process.stdout.decode("utf-8", "replace"),
            "stderr": process.stderr.decode("utf-8", "replace"),
            "timeout": False,
        }
    except subprocess.TimeoutExpired as expired:
        return {
            "exit": 124,
            "stdout": (expired.stdout or b"").decode("utf-8", "replace"),
            "stderr": (expired.stderr or b"").decode("utf-8", "replace"),
            "timeout": True,
        }
    finally:
        if mode == "module":
            shutil.rmtree(module_dir, ignore_errors=True)
        else:
            path.unlink(missing_ok=True)


def observed_phase(meta: dict, result: dict) -> str:
    if result["timeout"]:
        return "timeout"
    cls = error_class(result["stderr"] + "\n" + result["stdout"])
    if result["exit"] == 0:
        return "none"
    if STARTED in result["stdout"].splitlines():
        return "runtime"
    text = result["stderr"] + "\n" + result["stdout"]
    if cls == "SyntaxError" and MODULE_PARSE_RE.search(text):
        return "parse"
    if cls == "SyntaxError" and (
        MODULE_ERROR_RE.search(text)
        or "Indirectly exported binding" in text
        or "Cannot find module" in text
        or "module not found" in text.lower()
    ) and MODULE_RESOLUTION_RE.search(text):
        return "resolution"
    if cls == "SyntaxError":
        return "parse"
    return "unknown" if meta.get("negative") else "runtime"


def positive_ok(result: dict, async_case: bool, require_started: bool = False) -> bool:
    if result["timeout"] or result["exit"] != 0:
        return False
    combined = result["stdout"] + result["stderr"]
    if has_failure(combined):
        return False
    if require_started and STARTED not in result["stdout"].splitlines():
        return False
    if async_case:
        return ASYNC_OK in combined and ASYNC_FAIL not in combined
    return True


def negative_ok(meta: dict, result: dict) -> bool:
    negative = meta.get("negative")
    if not negative:
        return False
    if result["timeout"] or result["exit"] == 0:
        return False
    expected_type = negative.get("type") or "SyntaxError"
    cls = error_class(result["stderr"] + "\n" + result["stdout"])
    expected_phase = negative.get("phase")
    if expected_phase == "early":
        expected_phase = "parse"
    return cls == expected_type and observed_phase(meta, result) == expected_phase


def classify(meta: dict, mode: str, native: dict, rust: dict) -> dict:
    if meta.get("negative"):
        n_ok = negative_ok(meta, native)
        r_ok = negative_ok(meta, rust)
        expected = f"{meta['negative'].get('phase')}:{meta['negative'].get('type')}"
    else:
        require_started = mode == "module" and not meta["raw"]
        n_ok = positive_ok(native, meta["async"], require_started)
        r_ok = positive_ok(rust, meta["async"], require_started)
        expected = "pass"
    rust_unsupported = bool(UNSUPPORTED_RE.search(rust["stderr"]))
    if native["timeout"] or rust["timeout"]:
        status = "timeout"
    elif n_ok and r_ok:
        status = "pass"
    elif n_ok and rust_unsupported:
        status = "rust-unsupported"
    elif n_ok:
        status = "rust-fail"
    elif r_ok:
        status = "native-disagreement"
    else:
        status = "both-fail"
    return {
        "expected": expected,
        "status": status,
        "native_ok": n_ok,
        "rust_ok": r_ok,
        "native_phase": observed_phase(meta, native),
        "rust_phase": observed_phase(meta, rust),
        "native_class": error_class(native["stderr"] + "\n" + native["stdout"]),
        "rust_class": error_class(rust["stderr"] + "\n" + rust["stdout"]),
        "native_exit": native["exit"],
        "rust_exit": rust["exit"],
    }


def harness_control(engine: str, native_engine: str, store: BlobStore, work: pathlib.Path, timeout: int) -> str | None:
    sta = store.read("harness/sta.js")
    assert_js = store.read("harness/assert.js")
    good = sta + b"\n" + assert_js + b"\nassert.sameValue(1, 1);\n"
    bad = sta + b"\n" + assert_js + b"\nassert.sameValue(1, 2);\n"
    first = run_engine(
        engine, good, "sloppy", False, work, timeout, native_engine=engine == native_engine
    )
    if first["timeout"] or first["exit"] != 0:
        return f"{engine} harness control failed to pass: exit={first['exit']} {first['stderr'][:160]}"
    second = run_engine(
        engine, bad, "sloppy", False, work, timeout, native_engine=engine == native_engine
    )
    combined = second["stdout"] + second["stderr"]
    if second["timeout"] or second["exit"] == 0:
        return f"{engine} harness control failed to fail: exit={second['exit']} {combined[:160]}"
    # The Rust shell currently renders a thrown Test262Error as
    # `Exception: [object Object]`; require the native shell to preserve the
    # class name, but accept any nonzero failure from the Rust candidate.
    if engine == native_engine and "Test262Error" not in combined:
        return f"{engine} harness control lost Test262Error: {combined[:160]}"
    return None


def run_case(store: BlobStore, relative: str, native: str, rust: str, work: pathlib.Path, timeout: int, excluded_features: set[str]) -> list[dict]:
    def blank() -> dict:
        return {
            "path": relative,
            "mode": "",
            "flags": "",
            "features": "",
            "expected": "",
            "status": "",
            "native_exit": None,
            "rust_exit": None,
            "native_class": "",
            "rust_class": "",
            "native_phase": "",
            "rust_phase": "",
            "detail": "",
        }

    try:
        source = store.read(relative)
    except BlobError:
        row = blank()
        row.update(status="missing-blob", detail="test source")
        return [row]
    meta = parse_metadata(source)
    flags = ",".join(meta["flags"])
    features = ",".join(meta["features"])
    reason = unsupported_reason(meta, excluded_features)
    if reason:
        row = blank()
        row.update(
            mode=",".join(modes_for(meta)),
            flags=flags,
            features=features,
            status=exclusion_status(reason),
            detail=reason,
        )
        return [row]
    rows = []
    for mode in modes_for(meta):
        row = blank()
        row.update(mode=mode, flags=flags, features=features)
        code, missing = assemble(store, source, meta, mode)
        if missing:
            row.update(status="missing-blob", detail=f"include {missing}")
            rows.append(row)
            continue
        links: dict[str, bytes] = {}
        if mode == "module":
            try:
                links = module_links(
                    store,
                    source,
                    relative,
                    harness=harness_prefix(store, meta),
                )
            except ModuleLinkError as error:
                phase = (meta.get("negative") or {}).get("phase")
                if phase in ("parse", "early"):
                    # Parse/early errors precede module resolution. Let the
                    # engines prove the syntax failure; a missing link alone
                    # is classified as resolution and will not pass.
                    links = {}
                else:
                    row.update(status=error.kind, detail=error.detail)
                    rows.append(row)
                    continue
        native_result = run_engine(
            native,
            code,
            mode,
            meta["async"],
            work,
            timeout,
            links=links,
            native_engine=True,
            entry_path=relative,
        )
        rust_result = run_engine(
            rust,
            code,
            mode,
            meta["async"],
            work,
            timeout,
            links=links,
            native_engine=False,
            entry_path=relative,
        )
        result = classify(meta, mode, native_result, rust_result)
        row.update(**result)
        if result["status"] != "pass":
            detail = (rust_result["stderr"] or rust_result["stdout"] or "").strip().splitlines()[:2]
            row["detail"] = " | ".join(detail)[:240]
        rows.append(row)
    return rows


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native", default=os.environ.get("NATIVE_JSC_BIN", ""))
    parser.add_argument(
        "--rust",
        default=os.environ.get(
            "PARITY_RUST_SHELL", str(pathlib.Path(os.environ.get("CARGO_TARGET_DIR", HERE.parents[2] / "target")) / "release" / "jsc")
        ),
    )
    parser.add_argument("--webkit", default=os.environ.get("WEBKIT_SOURCE", ""))
    parser.add_argument("--paths", nargs="*", default=None)
    parser.add_argument("--sample", type=int, default=0, help="first N built-in sample paths")
    parser.add_argument("--limit", type=int, default=0)
    parser.add_argument("--timeout", type=int, default=10)
    parser.add_argument("--workers", type=int, default=1)
    parser.add_argument("--cache-bytes", type=int, default=64 * 1024 * 1024)
    parser.add_argument("--cache-entries", type=int, default=4096)
    parser.add_argument(
        "--exclude-feature",
        action="append",
        default=[],
        metavar="FEATURE",
        help="opt out of a feature for triage (repeatable, comma-separated); rows are excluded, not passes",
    )
    parser.add_argument(
        "--exclude-known",
        action="store_true",
        help="opt into the built-in triage exclusion list",
    )
    parser.add_argument(
        "--include-unsupported",
        action="store_true",
        help="deprecated: all features are attempted by default",
    )
    parser.add_argument("--out", default="")
    parser.add_argument("--json", default="")
    options = parser.parse_args()

    native = options.native or ""
    rust = options.rust
    webkit = options.webkit or os.environ.get("WEBKIT_SOURCE", "")
    if not native or not pathlib.Path(native).is_file():
        print("runner: --native or NATIVE_JSC_BIN must name the pinned shell", file=sys.stderr)
        return 2
    if not pathlib.Path(rust).is_file():
        print(f"runner: Rust shell not found: {rust}", file=sys.stderr)
        return 2
    if not webkit or not pathlib.Path(webkit).is_dir():
        print("runner: --webkit or WEBKIT_SOURCE must name the WebKit checkout", file=sys.stderr)
        return 2
    if os.path.samefile(native, rust):
        print("runner: native and Rust shells must be distinct", file=sys.stderr)
        return 2
    if options.workers < 1:
        print("runner: workers must be positive", file=sys.stderr)
        return 2
    if options.cache_bytes <= 0 or options.cache_entries <= 0:
        print("runner: cache bounds must be positive", file=sys.stderr)
        return 2

    excluded = set(TRIAGE_EXCLUSIONS) if options.exclude_known else set()
    for value in options.exclude_feature:
        excluded.update(part.strip() for part in value.split(",") if part.strip())

    store = BlobStore(
        webkit, max_bytes=options.cache_bytes, max_entries=options.cache_entries
    )
    with tempfile.TemporaryDirectory(prefix="t262-port3-") as tmp:
        work = pathlib.Path(tmp)
        store.prefetch_harness()
        for engine in (native, rust):
            failure = harness_control(engine, native, store, work, options.timeout)
            if failure:
                print(f"runner: {failure}", file=sys.stderr)
                return 2

        if options.paths is not None:
            paths = options.paths
        else:
            count = options.sample or len(SAMPLE)
            paths = list(SAMPLE[:count])
        if options.limit:
            paths = paths[: options.limit]

        if not paths or len(paths) != len(set(paths)):
            parser.error("expected a nonempty list of distinct test paths")
        store.prefetch_cases(paths)
        rows = []
        if options.workers == 1:
            rows = [
                row
                for path in paths
                for row in run_case(
                    store, path, native, rust, work, options.timeout, excluded
                )
            ]
        else:
            with concurrent.futures.ThreadPoolExecutor(options.workers) as pool:
                batches = list(
                    pool.map(
                        lambda path: run_case(
                            store, path, native, rust, work, options.timeout, excluded
                        ),
                        paths,
                    )
                )
            rows = [row for batch in batches for row in batch]

    columns = [
        "path",
        "mode",
        "flags",
        "features",
        "expected",
        "status",
        "native_exit",
        "rust_exit",
        "native_class",
        "rust_class",
        "native_phase",
        "rust_phase",
        "detail",
    ]
    if options.out:
        with open(options.out, "w", encoding="utf-8", newline="") as handle:
            import csv

            writer = csv.DictWriter(handle, fieldnames=columns, delimiter="\t", lineterminator="\n", extrasaction="ignore")
            writer.writeheader()
            writer.writerows(rows)
    else:
        import csv

        writer = csv.DictWriter(sys.stdout, fieldnames=columns, delimiter="\t", lineterminator="\n", extrasaction="ignore")
        writer.writeheader()
        writer.writerows(rows)

    counts: dict[str, int] = {}
    for row in rows:
        counts[row["status"]] = counts.get(row["status"], 0) + 1
    summary = {
        "kind": "test262-runner",
        "pin": PIN,
        "native": native,
        "rust": rust,
        "cases": len(rows),
        "status_counts": counts,
        "excluded_features": sorted(excluded),
        "blob_batch_calls": store.batch_calls,
        "blob_cache_bytes": store.cache_bytes,
        "blob_cache_entries": len(store.cache),
        "rows": rows,
    }
    if options.json:
        pathlib.Path(options.json).write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    print(
        f"runner: cases={len(rows)} "
        + " ".join(f"{key}={value}" for key, value in sorted(counts.items())),
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
