// SPDX-License-Identifier: BSD-3-Clause
//! Unit tests and the shared corpus.
//!
//! The corpus is also what [`super::differential`] runs through the native
//! shell, so every entry here is a module that has been (or can be) compared
//! with `WebAssembly.validate`.

use super::*;

// --- Building modules -------------------------------------------------------

pub(super) const HEADER: [u8; 8] = [0, b'a', b's', b'm', 1, 0, 0, 0];

pub(super) fn leb(mut value: u32) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return out;
        }
        out.push(byte | 0x80);
    }
}

/// `count` followed by the concatenated `items`.
pub(super) fn vector(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = leb(items.len() as u32);
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

pub(super) fn name(text: &str) -> Vec<u8> {
    let mut out = leb(text.len() as u32);
    out.extend_from_slice(text.as_bytes());
    out
}

pub(super) fn section(id: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![id];
    out.extend(leb(payload.len() as u32));
    out.extend_from_slice(payload);
    out
}

pub(super) fn module(sections: &[Vec<u8>]) -> Vec<u8> {
    let mut out = HEADER.to_vec();
    for section in sections {
        out.extend_from_slice(section);
    }
    out
}

pub(super) fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// A function body with no locals that does nothing.
pub(super) const EMPTY_BODY: [u8; 3] = [2, 0, 0x0b];

pub(super) const I32: u8 = 0x7f;
pub(super) const I64: u8 = 0x7e;
pub(super) const F32: u8 = 0x7d;
pub(super) const F64: u8 = 0x7c;
pub(super) const FUNCREF: u8 = 0x70;
pub(super) const EXTERNREF: u8 = 0x6f;

pub(super) fn func_type(params: &[u8], results: &[u8]) -> Vec<u8> {
    let mut out = vec![0x60];
    out.extend(leb(params.len() as u32));
    out.extend_from_slice(params);
    out.extend(leb(results.len() as u32));
    out.extend_from_slice(results);
    out
}

pub(super) fn i32_const(value: u8) -> Vec<u8> {
    vec![0x41, value, 0x0b]
}

/// `() -> ()` with one function and its (empty) body.
pub(super) fn one_function() -> Vec<Vec<u8>> {
    vec![
        section(1, &vector(&[func_type(&[], &[])])),
        section(3, &vector(&[vec![0]])),
    ]
}

pub(super) fn with_code(mut sections: Vec<Vec<u8>>, bodies: &[Vec<u8>]) -> Vec<u8> {
    sections.push(section(10, &vector(bodies)));
    module(&sections)
}

/// A module that uses every section and every segment form this parser
/// supports, with function bodies the engine accepts.
pub(super) fn kitchen_sink() -> Vec<u8> {
    let types = vector(&[
        func_type(&[], &[]),
        func_type(&[I32, I64], &[F32, F64]),
        func_type(&[FUNCREF, EXTERNREF], &[I32]),
    ]);
    let imports = vector(&[
        cat(&[&name("env"), &name("f"), &[0, 0]]),
        cat(&[&name("env"), &name("t"), &[1, FUNCREF, 0, 1]]),
        cat(&[&name("env"), &name("g"), &[3, I32, 0]]),
    ]);
    let functions = vector(&[vec![0], vec![0], vec![2]]);
    let tables = vector(&[vec![EXTERNREF, 1, 0, 5]]);
    let memories = vector(&[vec![1, 1, 2]]);
    let globals = vector(&[
        cat(&[&[I32, 1], &i32_const(7)]),
        cat(&[&[I64, 0, 0x42, 0x7f, 0x0b]]),
        cat(&[&[F32, 0, 0x43, 0, 0, 0x80, 0x3f, 0x0b]]),
        cat(&[&[F64, 0, 0x44, 0, 0, 0, 0, 0, 0, 0xf0, 0x3f, 0x0b]]),
        cat(&[&[FUNCREF, 0, 0xd2, 1, 0x0b]]),
        cat(&[&[EXTERNREF, 0, 0xd0, EXTERNREF, 0x0b]]),
        cat(&[&[I32, 0, 0x23, 0, 0x0b]]),
    ]);
    let exports = vector(&[
        cat(&[&name("run"), &[0, 1]]),
        cat(&[&name("tab"), &[1, 0]]),
        cat(&[&name("mem"), &[2, 0]]),
        cat(&[&name("g"), &[3, 1]]),
    ]);
    let start = leb(2);
    let elements = vector(&[
        cat(&[&[0], &i32_const(0), &vector(&[vec![1], vec![2]])]),
        cat(&[&[1, 0], &vector(&[vec![1]])]),
        cat(&[&[2, 0], &i32_const(2), &[0], &vector(&[vec![3]])]),
        cat(&[&[3, 0], &vector(&[vec![2]])]),
        cat(&[
            &[4],
            &i32_const(4),
            &vector(&[vec![0xd2, 1, 0x0b], vec![0xd0, FUNCREF, 0x0b]]),
        ]),
        cat(&[&[5, EXTERNREF], &vector(&[vec![0xd0, EXTERNREF, 0x0b]])]),
        cat(&[
            &[6, 1],
            &i32_const(0),
            &[EXTERNREF],
            &vector(&[vec![0xd0, EXTERNREF, 0x0b]]),
        ]),
        cat(&[&[7, FUNCREF], &vector(&[vec![0xd2, 3, 0x0b]])]),
    ]);
    let results_body = [4, 0, 0x41, 0, 0x0b];
    let data = vector(&[
        cat(&[&[0], &i32_const(0), &name("hi")]),
        cat(&[&[1], &name("x")]),
        cat(&[&[2, 0], &i32_const(8), &name("")]),
    ]);
    module(&[
        section(0, &cat(&[&name("before"), &[1, 2, 3]])),
        section(1, &types),
        section(2, &imports),
        section(3, &functions),
        section(4, &tables),
        section(5, &memories),
        section(6, &globals),
        section(7, &exports),
        section(8, &start),
        section(9, &elements),
        section(12, &leb(3)),
        section(
            10,
            &vector(&[
                EMPTY_BODY.to_vec(),
                EMPTY_BODY.to_vec(),
                results_body.to_vec(),
            ]),
        ),
        section(11, &data),
        section(0, &name("after")),
    ])
}

// --- The corpus ---------------------------------------------------------------

/// What parsing a corpus entry should produce.
#[derive(Clone, Debug)]
pub(super) enum Expect {
    /// Parses; the engine accepts it too.
    Ok,
    /// Malformed with this message (without the offset prefix).
    Malformed(String),
    /// Unsupported; the engine accepts it.
    Unsupported,
    /// Unsupported, and the engine may reject it: it goes through the
    /// engine's extended constant expression parser, which is not modelled.
    Unclaimed,
}

pub(super) struct Case {
    pub name: String,
    pub bytes: Vec<u8>,
    pub expect: Expect,
}

fn ok(name: &str, bytes: Vec<u8>) -> Case {
    Case {
        name: name.into(),
        bytes,
        expect: Expect::Ok,
    }
}

fn unclaimed(name: &str, bytes: Vec<u8>) -> Case {
    Case {
        name: name.into(),
        bytes,
        expect: Expect::Unclaimed,
    }
}

fn bad(name: &str, bytes: Vec<u8>, message: &str) -> Case {
    Case {
        name: name.into(),
        bytes,
        expect: Expect::Malformed(message.into()),
    }
}

fn unsupported(name: &str, bytes: Vec<u8>) -> Case {
    Case {
        name: name.into(),
        bytes,
        expect: Expect::Unsupported,
    }
}

/// Wraps one section payload as the only section of a module.
fn only(id: u8, payload: &[u8]) -> Vec<u8> {
    module(&[section(id, payload)])
}

/// A type section with one `() -> ()` type, followed by `more`.
fn typed(more: &[Vec<u8>]) -> Vec<u8> {
    let mut sections = vec![section(1, &vector(&[func_type(&[], &[])]))];
    sections.extend_from_slice(more);
    module(&sections)
}

pub(super) fn corpus() -> Vec<Case> {
    let mut cases = Vec::new();
    header_cases(&mut cases);
    framing_cases(&mut cases);
    code_cases(&mut cases);
    type_cases(&mut cases);
    import_cases(&mut cases);
    function_table_memory_cases(&mut cases);
    global_cases(&mut cases);
    export_start_cases(&mut cases);
    element_cases(&mut cases);
    data_cases(&mut cases);
    custom_cases(&mut cases);
    cases
}

fn header_cases(cases: &mut Vec<Case>) {
    cases.push(bad(
        "empty",
        vec![],
        "expected a module of at least 8 bytes",
    ));
    cases.push(bad(
        "short header",
        HEADER[..7].to_vec(),
        "expected a module of at least 8 bytes",
    ));
    cases.push(bad(
        "bad magic",
        vec![0, b'a', b's', b'n', 1, 0, 0, 0],
        "module doesn't start with '\\0asm'",
    ));
    cases.push(bad(
        "magic without nul",
        vec![1, b'a', b's', b'm', 1, 0, 0, 0],
        "module doesn't start with '\\0asm'",
    ));
    cases.push(bad(
        "version 2",
        vec![0, b'a', b's', b'm', 2, 0, 0, 0],
        "unexpected version number 2 expected 1",
    ));
    cases.push(bad(
        "version 0",
        vec![0, b'a', b's', b'm', 0, 0, 0, 0],
        "unexpected version number 0 expected 1",
    ));
    cases.push(bad(
        "version big endian",
        vec![0, b'a', b's', b'm', 0, 0, 0, 1],
        "unexpected version number 16777216 expected 1",
    ));
    cases.push(ok("header only", HEADER.to_vec()));
}

fn framing_cases(cases: &mut Vec<Case>) {
    cases.push(bad(
        "section id with high bit",
        cat(&[&HEADER, &[0x80]]),
        "can't get section byte",
    ));
    cases.push(bad(
        "unknown section id 14",
        cat(&[&HEADER, &[14, 0]]),
        "invalid section",
    ));
    cases.push(bad(
        "unknown section id 127",
        cat(&[&HEADER, &[0x7f, 0]]),
        "invalid section",
    ));
    cases.push(bad(
        "section id without size",
        cat(&[&HEADER, &[1]]),
        "can't get Type section's length",
    ));
    cases.push(bad(
        "truncated size",
        cat(&[&HEADER, &[1, 0x80]]),
        "can't get Type section's length",
    ));
    cases.push(bad(
        "overlong size",
        cat(&[&HEADER, &[1, 0x80, 0x80, 0x80, 0x80, 0x80, 0]]),
        "can't get Type section's length",
    ));
    cases.push(bad(
        "size overflows u32",
        cat(&[&HEADER, &[1, 0xff, 0xff, 0xff, 0xff, 0x1f]]),
        "can't get Type section's length",
    ));
    cases.push(bad(
        "section overflows module",
        cat(&[&HEADER, &[1, 5, 0]]),
        "Type section of size 5 would overflow Module's size",
    ));
    cases.push(bad(
        "huge section size",
        cat(&[&HEADER, &[1, 0xff, 0xff, 0xff, 0xff, 0x0f, 0]]),
        "Type section of size 4294967295 would overflow Module's size",
    ));
    cases.push(ok(
        "noncanonical section size",
        cat(&[&HEADER, &[1, 0x84, 0x80, 0x00, 1, 0x60, 0, 0]]),
    ));
    cases.push(ok(
        "noncanonical count",
        cat(&[&HEADER, &[1, 8, 0x81, 0x80, 0x80, 0x80, 0, 0x60, 0, 0]]),
    ));
    cases.push(bad(
        "duplicate type section",
        cat(&[&HEADER, &[1, 1, 0, 1, 1, 0]]),
        "invalid section order, Type followed by Type",
    ));
    cases.push(bad(
        "type after function",
        cat(&[&HEADER, &[3, 1, 0, 1, 1, 0]]),
        "invalid section order, Function followed by Type",
    ));
    cases.push(bad(
        "data before data count",
        cat(&[&HEADER, &[11, 1, 0, 12, 1, 0]]),
        "invalid section order, Data followed by DataCount",
    ));
    cases.push(bad(
        "code before element",
        cat(&[&HEADER, &[10, 1, 0, 9, 1, 0]]),
        "invalid section order, Code followed by Element",
    ));
    cases.push(bad(
        "data count after code",
        cat(&[&HEADER, &[10, 1, 0, 12, 1, 0]]),
        "invalid section order, Code followed by DataCount",
    ));
    cases.push(ok(
        "data count between element and code",
        cat(&[&HEADER, &[9, 1, 0, 12, 1, 0, 10, 1, 0]]),
    ));
    cases.push(ok("empty sections in order", {
        cat(&[
            &HEADER,
            &[
                1, 1, 0, 2, 1, 0, 3, 1, 0, 4, 1, 0, 5, 1, 0, 6, 1, 0, 7, 1, 0, 9, 1, 0,
            ],
            &[12, 1, 0, 10, 1, 0, 11, 1, 0],
        ])
    }));
    cases.push(bad(
        "payload longer than contents",
        cat(&[&HEADER, &[1, 2, 0, 0]]),
        "parsing ended before the end of Type section",
    ));
    cases.push(bad(
        "empty payload",
        cat(&[&HEADER, &[1, 0]]),
        "can't get Type section's count",
    ));
    cases.push(ok("exception section", cat(&[&HEADER, &[13, 1, 0]])));
    cases.push(ok(
        "custom sections anywhere",
        cat(&[
            &HEADER,
            &[
                0, 2, 1, b'a', 1, 1, 0, 0, 2, 1, b'b', 3, 1, 0, 0, 2, 1, b'c',
            ],
        ]),
    ));
}

fn code_cases(cases: &mut Vec<Case>) {
    let sections = one_function();
    cases.push(ok(
        "one function",
        with_code(sections.clone(), &[EMPTY_BODY.to_vec()]),
    ));
    cases.push(bad(
        "functions without code section",
        module(&sections),
        "Number of functions parsed (0) does not match the number of declared functions (1)",
    ));
    cases.push(bad(
        "code section with too few bodies",
        with_code(sections.clone(), &[]),
        "Code section count 0 exceeds the declared number of functions 1",
    ));
    cases.push(bad(
        "code section with too many bodies",
        with_code(
            sections.clone(),
            &[EMPTY_BODY.to_vec(), EMPTY_BODY.to_vec()],
        ),
        "Code section count 2 exceeds the declared number of functions 1",
    ));
    cases.push(bad(
        "code without declared functions",
        module(&[section(10, &vector(&[EMPTY_BODY.to_vec()]))]),
        "Code section count 1 exceeds the declared number of functions 0",
    ));
    cases.push(ok("empty code section", module(&[section(10, &[0])])));
    cases.push(bad(
        "empty code section with trailing byte",
        module(&[section(10, &[0, 0])]),
        "parsing ended before the end of Code section",
    ));
    cases.push(bad(
        "code section of size zero",
        cat(&[&HEADER, &[10, 0]]),
        "can't get Code section's count",
    ));
    cases.push(bad(
        "code count 2^32-1",
        module(&[section(10, &[0xff, 0xff, 0xff, 0xff, 0x0f])]),
        "Code section's count is too big 4294967295",
    ));
    cases.push(bad(
        "truncated code count",
        cat(&[&HEADER, &[10, 1, 0x80]]),
        "can't get Code section's count",
    ));
    cases.push(bad(
        "body size missing",
        cat(&[&module(&sections), &[10, 1, 1]]),
        "can't get 0th Code function's size",
    ));
    cases.push(bad(
        "body past the end of the module",
        cat(&[&module(&sections), &[10, 4, 1, 9, 0, 0x0b]]),
        "Code function's size 9 exceeds the module's remaining size",
    ));
    cases.push(bad(
        "body shorter than section",
        cat(&[&module(&sections), &[10, 5, 1, 2, 0, 0x0b, 0]]),
        "parsing ended before the end of Code section",
    ));
    cases.push(bad(
        "body longer than section",
        cat(&[&module(&sections), &[10, 3, 1, 2, 0, 0x0b]]),
        "parsing ended before the end of Code section",
    ));
    cases.push(bad(
        "function too big",
        cat(&[&module(&sections), &[10, 7, 1], &leb(7_654_322), &[0, 0x0b]]),
        "Code function's size 7654322 is too big",
    ));
    cases.push(ok(
        "noncanonical count and sizes",
        cat(&[
            &module(&sections),
            &[10, 7, 0x81, 0x80, 0x00, 0x82, 0x00, 0, 0x0b],
        ]),
    ));
    cases.push(bad(
        "second body size missing",
        cat(&[
            &module(&[
                section(1, &vector(&[func_type(&[], &[])])),
                section(3, &vector(&[vec![0], vec![0]])),
            ]),
            &[10, 5, 2, 2, 0, 0x0b, 0x80],
        ]),
        "can't get 1th Code function's size",
    ));
    cases.push(ok(
        "two bodies",
        with_code(
            vec![
                section(1, &vector(&[func_type(&[], &[])])),
                section(3, &vector(&[vec![0], vec![0]])),
            ],
            &[EMPTY_BODY.to_vec(), EMPTY_BODY.to_vec()],
        ),
    ));
}

fn type_cases(cases: &mut Vec<Case>) {
    cases.push(ok("no types", only(1, &[0])));
    cases.push(ok(
        "all value types",
        only(
            1,
            &vector(&[
                func_type(&[I32, I64, F32, F64, FUNCREF, EXTERNREF], &[]),
                func_type(&[], &[I32, I64, F32, F64, FUNCREF, EXTERNREF]),
            ]),
        ),
    ));
    cases.push(bad(
        "type count too big",
        only(1, &leb(1_000_001)),
        "Type section's count is too big 1000001 maximum 1000000",
    ));
    cases.push(bad(
        "type count without types",
        only(1, &[5]),
        "can't get 0th Type's type",
    ));
    cases.push(bad(
        "type kind with high bit",
        only(1, &[1, 0xe0]),
        "can't get 0th Type's type",
    ));
    cases.push(bad(
        "unknown type kind",
        only(1, &[1, 0x61]),
        "0th Type is non-Func, non-Struct, and non-Array -31",
    ));
    cases.push(bad(
        "value type as type kind",
        only(1, &[1, I32]),
        "0th Type is non-Func, non-Struct, and non-Array -1",
    ));
    cases.push(bad(
        "truncated argument count",
        only(1, &[1, 0x60]),
        "can't get Type's argument count at index 0",
    ));
    cases.push(bad(
        "too many parameters",
        only(1, &cat(&[&[1, 0x60], &leb(1001)])),
        "argument count of Type at index 0 is too big 1001 maximum 1000",
    ));
    cases.push(bad(
        "invalid parameter type",
        only(1, &[1, 0x60, 1, 0x40, 0]),
        "can't get 0th argument Type",
    ));
    cases.push(bad(
        "parameter type with high bit",
        only(1, &[1, 0x60, 1, 0xff, 0]),
        "can't get 0th argument Type",
    ));
    cases.push(bad(
        "missing return count",
        only(1, &[1, 0x60, 0]),
        "can't get Type's return count at index 0",
    ));
    cases.push(bad(
        "too many results",
        only(1, &cat(&[&[1, 0x60, 0], &leb(1001)])),
        "return count of Type at index 0 is too big 1001 maximum 1000",
    ));
    cases.push(bad(
        "invalid result type",
        only(1, &[1, 0x60, 0, 1, 0x00]),
        "can't get 0th Type's return value",
    ));
    cases.push(bad(
        "second parameter invalid",
        only(1, &[1, 0x60, 2, I32, 0x01, 0]),
        "can't get 1th argument Type",
    ));
    cases.push(ok(
        "thousand parameters",
        only(1, &cat(&[&[1, 0x60], &leb(1000), &vec![I32; 1000], &[0]])),
    ));
    for (label, definition) in [
        ("struct", vec![1, 0x5f, 0]),
        ("array", vec![1, 0x5e, I32, 0]),
        ("rec", vec![1, 0x4e, 0]),
        ("sub", vec![1, 0x50, 0, 0x5f, 0]),
        ("sub final", vec![1, 0x4f, 0, 0x5f, 0]),
    ] {
        cases.push(unsupported(
            &format!("gc type {label}"),
            only(1, &definition),
        ));
    }
    cases.push(unsupported(
        "v128 parameter",
        only(1, &[1, 0x60, 1, 0x7b, 0]),
    ));
    cases.push(unsupported(
        "anyref parameter",
        only(1, &[1, 0x60, 1, 0x6e, 0]),
    ));
    cases.push(ok("exnref result", only(1, &[1, 0x60, 0, 1, 0x69])));
    cases.push(ok(
        "typed reference parameter",
        only(1, &[1, 0x60, 1, 0x64, 0x70, 0]),
    ));
    cases.push(ok(
        "nullable func reference parameter",
        only(1, &[1, 0x60, 1, 0x63, 0x70, 0]),
    ));
    cases.push(ok(
        "typed reference parameter to an earlier type",
        only(1, &[2, 0x60, 0, 0, 0x60, 1, 0x63, 0x00, 0]),
    ));
    cases.push(ok(
        "duplicate function types",
        only(1, &[2, 0x60, 0, 0, 0x60, 0, 0]),
    ));
    cases.push(bad(
        "typed heap type out of range",
        only(1, &[1, 0x60, 1, 0x63, 0x01, 0]),
        "can't get 0th argument Type",
    ));
    cases.push(bad(
        "self-referential typed heap type",
        only(1, &[1, 0x60, 1, 0x63, 0x00, 0]),
        "can't get 0th argument Type",
    ));
    cases.push(bad(
        "truncated typed heap type",
        only(1, &[1, 0x60, 1, 0x63]),
        "can't get 0th argument Type",
    ));
    cases.push(unsupported(
        "anyref heap type",
        only(1, &[1, 0x60, 1, 0x63, 0x6e, 0]),
    ));
    cases.push(unsupported(
        "typed reference global",
        typed(&[section(
            6,
            &vector(&[vec![0x63, 0x00, 0, 0xd0, FUNCREF, 0x0b]]),
        )]),
    ));
}

fn import_cases(cases: &mut Vec<Case>) {
    let import = |body: &[u8]| typed(&[section(2, &cat(&[&[1], &name("m"), &name("f"), body]))]);
    cases.push(ok("import function", import(&[0, 0])));
    cases.push(ok("import table", import(&[1, FUNCREF, 0, 1])));
    cases.push(ok(
        "import table with maximum",
        import(&[1, EXTERNREF, 1, 1, 9]),
    ));
    cases.push(ok("import memory", import(&[2, 0, 1])));
    cases.push(ok("import memory with maximum", import(&[2, 1, 1, 2])));
    cases.push(ok("import immutable global", import(&[3, I32, 0])));
    cases.push(ok("import mutable global", import(&[3, F64, 1])));
    cases.push(ok(
        "import with empty names",
        typed(&[section(2, &cat(&[&[1], &name(""), &name(""), &[0, 0]]))]),
    ));
    cases.push(ok(
        "import with utf-8 names",
        typed(&[section(
            2,
            &cat(&[&[1], &name("héllo"), &name("wörld😀"), &[0, 0]]),
        )]),
    ));
    cases.push(bad(
        "import count too big",
        only(2, &leb(1_000_001)),
        "Import section's count is too big 1000001 maximum 1000000",
    ));
    cases.push(bad(
        "import module name length missing",
        only(2, &[1]),
        "can't get 0th Import's module name length",
    ));
    cases.push(bad(
        "import module name too long",
        only(2, &[1, 5, b'a']),
        "can't get 0th Import's module name of length 5",
    ));
    cases.push(bad(
        "import module name not utf-8",
        only(2, &[1, 1, 0xff, 0, 0]),
        "can't get 0th Import's module name of length 1",
    ));
    cases.push(bad(
        "import field name length missing",
        only(2, &[1, 1, b'm']),
        "can't get 0th Import's field name length in module 'm'",
    ));
    cases.push(bad(
        "import field name not utf-8",
        only(2, &[1, 1, b'm', 2, 0xc0, 0x80, 0]),
        "can't get 0th Import's field name of length 1 in module 'm'",
    ));
    cases.push(bad(
        "import kind missing",
        only(2, &[1, 1, b'm', 1, b'f']),
        "can't get 0th Import's kind in module 'm' field 'f'",
    ));
    cases.push(bad(
        "import kind 5",
        import(&[5]),
        "can't get 0th Import's kind in module 'm' field 'f'",
    ));
    cases.push(bad(
        "import kind with high bit",
        import(&[0x80]),
        "can't get 0th Import's kind in module 'm' field 'f'",
    ));
    cases.push(bad(
        "import function type missing",
        only(2, &[1, 1, b'm', 1, b'f', 0]),
        "can't get 0th Import's function signature in module 'm' field 'f'",
    ));
    cases.push(bad(
        "import function type out of range",
        import(&[0, 1]),
        "invalid function signature for 0th Import, 1 is out of range of 1 in module 'm' field 'f'",
    ));
    cases.push(bad(
        "import table of i32",
        import(&[1, I32, 0, 1]),
        "Table type should be a ref type, got I32",
    ));
    cases.push(bad(
        "import table of v128",
        import(&[1, 0x7b, 0, 1]),
        "Table type should be a ref type, got V128",
    ));
    cases.push(bad(
        "import table of void",
        import(&[1, 0x40, 0, 1]),
        "can't parse Table type",
    ));
    cases.push(bad(
        "import table without type",
        only(2, &[1, 1, b'm', 1, b'f', 1]),
        "can't parse Table information",
    ));
    cases.push(bad(
        "import memory limits missing",
        only(2, &[1, 1, b'm', 1, b'f', 2]),
        "can't parse resizable limits flags",
    ));
    cases.push(bad(
        "import global type invalid",
        import(&[3, 0x01, 0]),
        "can't get Global's value type",
    ));
    cases.push(bad(
        "import global mutability missing",
        only(2, &[1, 1, b'm', 1, b'f', 3, I32]),
        "can't get Global type's mutability",
    ));
    cases.push(bad(
        "import global mutability 2",
        import(&[3, I32, 2]),
        "invalid Global's mutability: 0x02",
    ));
    cases.push(ok("import exception tag", import(&[4, 0, 0])));
    cases.push(bad(
        "tag with bad attribute",
        typed(&[section(13, &[1, 1, 0])]),
        "0th Exception has tag type 1 but the only supported tag type is 0",
    ));
    cases.push(bad(
        "tag with missing type",
        typed(&[section(13, &[1, 0, 3])]),
        "0th Exception type number is invalid 3",
    ));
    cases.push(bad(
        "tag with results",
        module(&[
            section(1, &vector(&[func_type(&[], &[I32])])),
            section(13, &[1, 0, 0]),
        ]),
        "0th Exception type cannot have a non-void return type 0",
    ));
    cases.push(ok("import shared memory", import(&[2, 3, 1, 1])));
    cases.push(unsupported("import memory64", import(&[2, 4, 1])));
    cases.push(unsupported(
        "import memory and memory section",
        typed(&[
            section(2, &cat(&[&[1], &name("m"), &name("f"), &[2, 0, 1]])),
            section(5, &[1, 0, 1]),
        ]),
    ));
    cases.push(unsupported(
        "import table of anyref",
        import(&[1, 0x6e, 0, 1]),
    ));
}

fn function_table_memory_cases(cases: &mut Vec<Case>) {
    cases.push(bad(
        "function count too big",
        only(3, &leb(1_000_001)),
        "Function section's count is too big 1000001 maximum 1000000",
    ));
    cases.push(bad(
        "function type missing",
        typed(&[section(3, &[1])]),
        "can't get 0th Function's type number",
    ));
    cases.push(bad(
        "function type out of range",
        typed(&[section(3, &[1, 1])]),
        "0th Function type number is invalid 1",
    ));
    cases.push(bad(
        "function without any types",
        only(3, &[1, 0]),
        "0th Function type number is invalid 0",
    ));

    cases.push(ok("table funcref", only(4, &[1, FUNCREF, 0, 1])));
    cases.push(ok(
        "table externref with maximum",
        only(4, &[1, EXTERNREF, 1, 1, 2]),
    ));
    cases.push(ok("no tables", only(4, &[0])));
    cases.push(ok(
        "table minimum 2^32-1",
        only(4, &[1, FUNCREF, 0, 0xff, 0xff, 0xff, 0xff, 0x0f]),
    ));
    cases.push(bad(
        "table count missing",
        only(4, &[]),
        "can't get Table's count",
    ));
    cases.push(bad(
        "table type missing",
        only(4, &[1]),
        "can't parse Table information",
    ));
    cases.push(bad(
        "table of i32",
        only(4, &[1, I32, 0, 1]),
        "Table type should be a ref type, got I32",
    ));
    cases.push(bad(
        "table type with high bit",
        only(4, &[1, 0xf0, 0, 1]),
        "can't parse Table information",
    ));
    cases.push(bad(
        "shared table",
        only(4, &[1, FUNCREF, 2, 1]),
        "can't use shared limits for non memory",
    ));
    cases.push(bad(
        "table limits flag 8",
        only(4, &[1, FUNCREF, 8, 1]),
        "resizable limits flag are not valid 08",
    ));
    cases.push(bad(
        "table limits flag ff",
        only(4, &[1, FUNCREF, 0xff, 1]),
        "resizable limits flag are not valid ff",
    ));
    cases.push(bad(
        "table limits missing",
        only(4, &[1, FUNCREF]),
        "can't parse resizable limits flags",
    ));
    cases.push(bad(
        "table minimum missing",
        only(4, &[1, FUNCREF, 0]),
        "can't parse resizable limits initial page count",
    ));
    cases.push(bad(
        "table maximum missing",
        only(4, &[1, FUNCREF, 1, 1]),
        "can't parse resizable limits maximum page count",
    ));
    cases.push(bad(
        "table minimum above maximum",
        only(4, &[1, FUNCREF, 1, 2, 1]),
        "resizable limits has an initial page count of 2 which is greater than its maximum 1",
    ));
    cases.push(unsupported("table64", only(4, &[1, FUNCREF, 4, 1])));
    cases.push(unsupported(
        "table with initializer",
        only(4, &[1, 0x40, 0, FUNCREF, 0, 1, 0xd0, FUNCREF, 0x0b]),
    ));
    cases.push(unsupported("table of eqref", only(4, &[1, 0x6d, 0, 1])));

    cases.push(ok("no memories", only(5, &[0])));
    cases.push(ok("memory", only(5, &[1, 0, 1])));
    cases.push(ok("memory with maximum", only(5, &[1, 1, 1, 2])));
    cases.push(ok(
        "memory of 65536 pages",
        only(5, &[1, 0, 0x80, 0x80, 0x04]),
    ));
    cases.push(ok("memory of zero pages", only(5, &[1, 1, 0, 0])));
    cases.push(bad(
        "memory of 65537 pages",
        only(5, &[1, 0, 0x81, 0x80, 0x04]),
        "Memory's initial page count of 65537 is invalid",
    ));
    cases.push(bad(
        "memory maximum of 65537 pages",
        only(5, &[1, 1, 1, 0x81, 0x80, 0x04]),
        "Memory's maximum page count of 65537 is invalid",
    ));
    cases.push(bad(
        "memory minimum above maximum",
        only(5, &[1, 1, 3, 2]),
        "resizable limits has an initial page count of 3 which is greater than its maximum 2",
    ));
    cases.push(bad(
        "memory count missing",
        only(5, &[]),
        "can't parse Memory section's count",
    ));
    cases.push(bad(
        "memory limits missing",
        only(5, &[1]),
        "can't parse resizable limits flags",
    ));
    cases.push(bad(
        "memory limits flag 8",
        only(5, &[1, 8, 1]),
        "resizable limits flag are not valid 08",
    ));
    cases.push(unsupported("two memories", only(5, &[2, 0, 1, 0, 1])));
    cases.push(ok("shared memory", only(5, &[1, 3, 1, 2])));
    cases.push(bad(
        "shared memory without maximum",
        only(5, &[1, 2, 1]),
        "shared memory must have a maximum size",
    ));
    cases.push(unsupported("memory64", only(5, &[1, 4, 1])));
    cases.push(unsupported("memory64 with maximum", only(5, &[1, 5, 1, 2])));
}

fn global_cases(cases: &mut Vec<Case>) {
    let global = |body: &[u8]| only(6, &cat(&[&[1], body]));
    cases.push(ok("global i32", global(&[I32, 0, 0x41, 0, 0x0b])));
    cases.push(ok(
        "global mutable i64",
        global(&[I64, 1, 0x42, 0x7f, 0x0b]),
    ));
    cases.push(ok(
        "global i32 noncanonical constant",
        global(&[I32, 0, 0x41, 0xff, 0xff, 0xff, 0xff, 0x7f, 0x0b]),
    ));
    cases.push(ok(
        "global i64 ten byte constant",
        global(&[
            I64, 0, 0x42, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x7f, 0x0b,
        ]),
    ));
    cases.push(ok("global f32", global(&[F32, 0, 0x43, 0, 0, 0, 0, 0x0b])));
    cases.push(ok(
        "global f64",
        global(&[F64, 0, 0x44, 0, 0, 0, 0, 0, 0, 0, 0, 0x0b]),
    ));
    cases.push(ok(
        "global funcref null",
        global(&[FUNCREF, 0, 0xd0, FUNCREF, 0x0b]),
    ));
    cases.push(ok(
        "global externref null",
        global(&[EXTERNREF, 0, 0xd0, EXTERNREF, 0x0b]),
    ));
    cases.push(ok(
        "global funcref from ref.func",
        typed(&[
            section(3, &[1, 0]),
            section(6, &[1, FUNCREF, 0, 0xd2, 0, 0x0b]),
            section(10, &cat(&[&[1], &EMPTY_BODY])),
        ]),
    ));
    cases.push(ok(
        "global from imported global",
        module(&[
            section(2, &cat(&[&[1], &name("m"), &name("g"), &[3, I32, 0]])),
            section(6, &[1, I32, 0, 0x23, 0, 0x0b]),
        ]),
    ));
    cases.push(ok(
        "global from an earlier global",
        only(6, &[2, I32, 0, 0x41, 1, 0x0b, I32, 0, 0x23, 0, 0x0b]),
    ));
    cases.push(bad(
        "global count too big",
        only(6, &leb(1_000_001)),
        "Global section's count is too big 1000001 maximum 1000000",
    ));
    cases.push(bad(
        "global type missing",
        only(6, &[1]),
        "can't get Global's value type",
    ));
    cases.push(bad(
        "global mutability missing",
        only(6, &[1, I32]),
        "can't get Global type's mutability",
    ));
    cases.push(bad(
        "global mutability 2",
        global(&[I32, 2, 0x41, 0, 0x0b]),
        "invalid Global's mutability: 0x02",
    ));
    cases.push(bad(
        "global init missing",
        global(&[I32, 0]),
        "can't get init_expr's opcode",
    ));
    cases.push(bad(
        "global init unknown opcode",
        global(&[I32, 0, 0x01, 0, 0x0b]),
        "unknown init_expr opcode 1",
    ));
    cases.push(bad(
        "global init i32.const missing value",
        global(&[I32, 0, 0x41]),
        "can't get constant value for init_expr's i32.const",
    ));
    cases.push(bad(
        "global init i32.const overflow",
        global(&[I32, 0, 0x41, 0xff, 0xff, 0xff, 0xff, 0x10, 0x0b]),
        "can't get constant value for init_expr's i32.const",
    ));
    cases.push(bad(
        "global init i64.const truncated",
        global(&[I64, 0, 0x42, 0x80]),
        "can't get constant value for init_expr's i64.const",
    ));
    cases.push(bad(
        "global init f32.const truncated",
        global(&[F32, 0, 0x43, 0, 0, 0]),
        "can't get constant value for init_expr's f32.const",
    ));
    cases.push(bad(
        "global init f64.const truncated",
        global(&[F64, 0, 0x44, 0, 0, 0, 0, 0, 0, 0]),
        "can't get constant value for init_expr's f64.const",
    ));
    cases.push(bad(
        "global init without end",
        global(&[I32, 0, 0x41, 0]),
        "can't get init_expr's end opcode",
    ));
    cases.push(unclaimed(
        "global init followed by unreachable",
        global(&[I32, 0, 0x41, 0, 0x00, 0x0b]),
    ));
    cases.push(unclaimed(
        "global init followed by i32.add",
        global(&[I32, 0, 0x41, 1, 0x6a, 0x0b]),
    ));
    cases.push(bad(
        "global type mismatch",
        global(&[I64, 0, 0x41, 0, 0x0b]),
        "Global init_expr opcode of type I32 doesn't match global's type I64",
    ));
    cases.push(bad(
        "global f32 from f64",
        global(&[F32, 0, 0x44, 0, 0, 0, 0, 0, 0, 0, 0, 0x0b]),
        "Global init_expr opcode of type F64 doesn't match global's type F32",
    ));
    cases.push(bad(
        "externref from funcref null",
        global(&[EXTERNREF, 0, 0xd0, FUNCREF, 0x0b]),
        "Global init_expr opcode of type RefNull doesn't match global's type RefNull",
    ));
    cases.push(bad(
        "externref from ref.func",
        typed(&[
            section(3, &[1, 0]),
            section(6, &[1, EXTERNREF, 0, 0xd2, 0, 0x0b]),
            section(10, &cat(&[&[1], &EMPTY_BODY])),
        ]),
        "Global init_expr opcode of type Ref doesn't match global's type RefNull",
    ));
    cases.push(bad(
        "global.get of nothing",
        global(&[I32, 0, 0x23, 0, 0x0b]),
        "get_global's index 0 exceeds the number of globals 0",
    ));
    cases.push(bad(
        "global.get index missing",
        global(&[I32, 0, 0x23]),
        "can't get get_global's index",
    ));
    cases.push(bad(
        "global.get of mutable global",
        module(&[
            section(2, &cat(&[&[1], &name("m"), &name("g"), &[3, I32, 1]])),
            section(6, &[1, I32, 0, 0x23, 0, 0x0b]),
        ]),
        "get_global import kind index 0 is mutable ",
    ));
    cases.push(bad(
        "global.get of itself",
        global(&[I32, 0, 0x23, 0, 0x0b]),
        "get_global's index 0 exceeds the number of globals 0",
    ));
    cases.push(bad(
        "ref.null with i32",
        global(&[FUNCREF, 0, 0xd0, 0x7f, 0x0b]),
        "ref.null heaptype must be funcref, externref or type_idx",
    ));
    cases.push(bad(
        "ref.null without heap type",
        global(&[FUNCREF, 0, 0xd0]),
        "ref.null heaptype must be funcref, externref or type_idx",
    ));
    cases.push(bad(
        "ref.null with undefined type index",
        global(&[FUNCREF, 0, 0xd0, 5, 0x0b]),
        "ref.null heaptype must be funcref, externref or type_idx",
    ));
    cases.push(bad(
        "ref.func without index",
        global(&[FUNCREF, 0, 0xd2]),
        "can't get ref.func index",
    ));
    cases.push(bad(
        "ref.func out of range",
        global(&[FUNCREF, 0, 0xd2, 0, 0x0b]),
        "ref.func index 0 exceeds the number of functions 0",
    ));
    cases.push(unsupported(
        "global extended constant expression",
        global(&[I32, 0, 0x41, 1, 0x41, 2, 0x6a, 0x0b]),
    ));
    cases.push(unsupported(
        "global v128",
        global(&[
            0x7b, 0, 0xfd, 0x0c, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x0b,
        ]),
    ));
    cases.push(unsupported(
        "global anyref",
        global(&[0x6e, 0, 0xd0, 0x6e, 0x0b]),
    ));
    cases.push(unsupported(
        "ref.null of a defined type",
        typed(&[section(6, &[1, FUNCREF, 0, 0xd0, 0, 0x0b])]),
    ));
    cases.push(unsupported(
        "ref.null of eq",
        global(&[0x6d, 0, 0xd0, 0x6d, 0x0b]),
    ));
}

fn export_start_cases(cases: &mut Vec<Case>) {
    let one_fn = |extra: Vec<Vec<u8>>| {
        let mut sections = one_function();
        sections.extend(extra);
        sections.push(section(10, &cat(&[&[1], &EMPTY_BODY])));
        module(&sections)
    };
    let export = |entry: &[u8]| one_fn(vec![section(7, &cat(&[&[1], entry]))]);
    cases.push(ok("export function", export(&cat(&[&name("a"), &[0, 0]]))));
    cases.push(ok(
        "export with empty name",
        export(&cat(&[&name(""), &[0, 0]])),
    ));
    cases.push(ok(
        "export same name different case",
        one_fn(vec![section(
            7,
            &cat(&[&[2], &name("a"), &[0, 0], &name("A"), &[0, 0]]),
        )]),
    ));
    cases.push(ok(
        "export function twice under different names",
        one_fn(vec![section(
            7,
            &cat(&[&[2], &name("a"), &[0, 0], &name("b"), &[0, 0]]),
        )]),
    ));
    cases.push(ok(
        "export every kind",
        module(&[
            section(1, &vector(&[func_type(&[], &[])])),
            section(3, &[1, 0]),
            section(4, &[1, FUNCREF, 0, 1]),
            section(5, &[1, 0, 1]),
            section(6, &[1, I32, 0, 0x41, 0, 0x0b]),
            section(
                7,
                &vector(&[
                    cat(&[&name("f"), &[0, 0]]),
                    cat(&[&name("t"), &[1, 0]]),
                    cat(&[&name("m"), &[2, 0]]),
                    cat(&[&name("g"), &[3, 0]]),
                ]),
            ),
            section(10, &cat(&[&[1], &EMPTY_BODY])),
        ]),
    ));
    cases.push(bad(
        "export count too big",
        only(7, &leb(1_000_001)),
        "Export section's count is too big 1000001 maximum 1000000",
    ));
    cases.push(bad(
        "duplicate export",
        one_fn(vec![section(
            7,
            &cat(&[&[2], &name("a"), &[0, 0], &name("a"), &[0, 0]]),
        )]),
        "duplicate export: 'a'",
    ));
    cases.push(bad(
        "duplicate export of different kinds",
        module(&[
            section(5, &[1, 0, 1]),
            section(7, &cat(&[&[2], &name("a"), &[2, 0], &name("a"), &[2, 0]])),
        ]),
        "duplicate export: 'a'",
    ));
    cases.push(bad(
        "export name length missing",
        only(7, &[1]),
        "can't get 0th Export's field name length",
    ));
    cases.push(bad(
        "export name not utf-8",
        only(7, &[1, 1, 0xff, 0, 0]),
        "can't get 0th Export's field name of length 1",
    ));
    cases.push(bad(
        "export kind missing",
        only(7, &[1, 1, b'a']),
        "can't get 0th Export's kind, named 'a'",
    ));
    cases.push(bad(
        "export kind 5",
        only(7, &[1, 1, b'a', 5, 0]),
        "can't get 0th Export's kind, named 'a'",
    ));
    cases.push(bad(
        "export index missing",
        only(7, &[1, 1, b'a', 0]),
        "can't get 0th Export's kind index, named 'a'",
    ));
    cases.push(bad(
        "export function out of range",
        only(7, &[1, 1, b'a', 0, 0]),
        "0th Export has invalid function number 0 it exceeds the function index space 0, named 'a'",
    ));
    cases.push(bad(
        "export table out of range",
        only(7, &[1, 1, b'a', 1, 0]),
        "can't export Table 0 there are 0 Tables",
    ));
    cases.push(bad(
        "export memory out of range",
        only(7, &[1, 1, b'a', 2, 0]),
        "can't export Memory 0 there are 0 Memories",
    ));
    cases.push(bad(
        "export global out of range",
        only(7, &[1, 1, b'a', 3, 0]),
        "0th Export has invalid global number 0 it exceeds the globals count 0, named 'a'",
    ));
    cases.push(ok(
        "exception section and tag export",
        module(&[
            section(1, &vector(&[func_type(&[], &[])])),
            section(13, &[1, 0, 0]),
            section(7, &[1, 1, b'a', 4, 0]),
        ]),
    ));

    cases.push(ok("start", one_fn(vec![section(8, &[0])])));
    cases.push(ok(
        "start noncanonical index",
        one_fn(vec![section(8, &[0x80, 0])]),
    ));
    cases.push(bad(
        "start index missing",
        only(8, &[]),
        "can't get Start index",
    ));
    cases.push(bad(
        "start out of range",
        one_fn(vec![section(8, &[1])]),
        "Start index 1 exceeds function index space 1",
    ));
    cases.push(bad(
        "start with parameter",
        module(&[
            section(1, &vector(&[func_type(&[I32], &[])])),
            section(3, &[1, 0]),
            section(8, &[0]),
            section(10, &cat(&[&[1], &EMPTY_BODY])),
        ]),
        "Start function can't have arguments",
    ));
    cases.push(bad(
        "start with result",
        module(&[
            section(1, &vector(&[func_type(&[], &[I32])])),
            section(3, &[1, 0]),
            section(8, &[0]),
            section(10, &cat(&[&[1], &[4, 0, 0x41, 0, 0x0b]])),
        ]),
        "Start function can't return a value",
    ));
    cases.push(ok(
        "start an imported function",
        module(&[
            section(1, &vector(&[func_type(&[], &[])])),
            section(2, &cat(&[&[1], &name("m"), &name("f"), &[0, 0]])),
            section(8, &[0]),
        ]),
    ));
}

fn element_cases(cases: &mut Vec<Case>) {
    // A funcref table, one function, and `elements` as the element section.
    let with = |table: &[u8], elements: &[u8]| {
        module(&[
            section(1, &vector(&[func_type(&[], &[])])),
            section(3, &[1, 0]),
            section(4, table),
            section(9, elements),
            section(10, &cat(&[&[1], &EMPTY_BODY])),
        ])
    };
    let funcref_table = [1, FUNCREF, 0, 4];
    let externref_table = [1, EXTERNREF, 0, 4];
    let offset = i32_const(0);
    for flags in 0u8..=7 {
        let segment = match flags {
            0 => cat(&[&[0], &offset, &[1, 0]]),
            1 => cat(&[&[1, 0], &[1, 0]]),
            2 => cat(&[&[2, 0], &offset, &[0], &[1, 0]]),
            3 => cat(&[&[3, 0], &[1, 0]]),
            4 => cat(&[&[4], &offset, &[1, 0xd2, 0, 0x0b]]),
            5 => cat(&[&[5, FUNCREF], &[1, 0xd0, FUNCREF, 0x0b]]),
            6 => cat(&[&[6, 0], &offset, &[FUNCREF], &[1, 0xd2, 0, 0x0b]]),
            _ => cat(&[&[7, FUNCREF], &[1, 0xd2, 0, 0x0b]]),
        };
        cases.push(ok(
            &format!("element flags {flags}"),
            with(&funcref_table, &cat(&[&[1], &segment])),
        ));
    }
    cases.push(ok("no elements", with(&funcref_table, &[0])));
    cases.push(ok(
        "element with no items",
        with(&funcref_table, &cat(&[&[1, 0], &offset, &[0]])),
    ));
    cases.push(ok(
        "element offset from imported global",
        module(&[
            section(1, &vector(&[func_type(&[], &[])])),
            section(2, &cat(&[&[1], &name("m"), &name("g"), &[3, I32, 0]])),
            section(3, &[1, 0]),
            section(4, &funcref_table),
            section(9, &cat(&[&[1, 0, 0x23, 0, 0x0b, 1, 0]])),
            section(10, &cat(&[&[1], &EMPTY_BODY])),
        ]),
    ));
    cases.push(ok(
        "externref elements",
        with(
            &externref_table,
            &cat(&[
                &[1, 6, 0],
                &offset,
                &[EXTERNREF],
                &[1, 0xd0, EXTERNREF, 0x0b],
            ]),
        ),
    ));
    cases.push(ok(
        "noncanonical element flags",
        with(&funcref_table, &cat(&[&[1, 0x80, 0], &offset, &[1, 0]])),
    ));
    cases.push(bad(
        "element count too big",
        only(9, &leb(10_000_001)),
        "Element section's count is too big 10000001 maximum 10000000",
    ));
    cases.push(bad(
        "element flags missing",
        only(9, &[1]),
        "can't get 0th Element reserved byte, which should be element flags",
    ));
    cases.push(bad(
        "element flags 8",
        with(&funcref_table, &[1, 8]),
        "can't get 0th Element reserved byte",
    ));
    cases.push(bad(
        "element without tables",
        only(9, &cat(&[&[1, 0], &offset, &[0]])),
        "Element section for Table 0 exceeds available Table 0",
    ));
    cases.push(bad(
        "element table out of range",
        with(&funcref_table, &cat(&[&[1, 2, 1], &offset, &[0, 0]])),
        "Element section for Table 1 exceeds available Table 1",
    ));
    cases.push(bad(
        "element table index missing",
        with(&funcref_table, &[1, 2]),
        "can't get 0th Element table index",
    ));
    cases.push(bad(
        "element flags 6 table out of range",
        with(&funcref_table, &cat(&[&[1, 6, 1], &offset, &[FUNCREF, 0]])),
        "Element section for Table 1 exceeds available Table 1",
    ));
    cases.push(bad(
        "function elements in externref table",
        with(&externref_table, &cat(&[&[1, 0], &offset, &[0]])),
        "Table 0 must have type 'Funcref' to have an element section",
    ));
    cases.push(bad(
        "funcref expressions in externref table",
        with(&externref_table, &cat(&[&[1, 4], &offset, &[0]])),
        "Table 0 must have type 'Funcref' to have an element section",
    ));
    cases.push(bad(
        "externref segment in funcref table",
        with(
            &funcref_table,
            &cat(&[&[1, 6, 0], &offset, &[EXTERNREF], &[0]]),
        ),
        "Table 0 must have type 'Externref' to have an element section",
    ));
    cases.push(bad(
        "element offset of wrong type",
        with(&funcref_table, &cat(&[&[1, 0], &[0x42, 0, 0x0b], &[0]])),
        "Element init_expr must produce an i32",
    ));
    cases.push(bad(
        "element offset missing",
        with(&funcref_table, &[1, 0]),
        "can't get init_expr's opcode",
    ));
    cases.push(bad(
        "element kind missing",
        with(&funcref_table, &cat(&[&[1, 2, 0], &offset])),
        "can't get element kind",
    ));
    cases.push(bad(
        "element kind not zero",
        with(&funcref_table, &cat(&[&[1, 1, 1], &[0]])),
        "element kind must be zero",
    ));
    cases.push(bad(
        "element index count missing",
        with(&funcref_table, &cat(&[&[1, 0], &offset])),
        "can't get 0th index count for Element section",
    ));
    cases.push(bad(
        "element index count too big",
        with(&funcref_table, &cat(&[&[1, 0], &offset, &leb(10_000_001)])),
        "Element section's 0th index count of 10000001 is too big, maximum 10000000",
    ));
    cases.push(bad(
        "element index missing",
        with(&funcref_table, &cat(&[&[1, 0], &offset, &[2, 0]])),
        "can't get Element section's 0th element's 1th index",
    ));
    cases.push(bad(
        "element function out of range",
        with(&funcref_table, &cat(&[&[1, 0], &offset, &[1, 1]])),
        "Element section's 0th element's 0th index is 1 which exceeds the function index space size of 1",
    ));
    cases.push(bad(
        "element reftype invalid",
        with(&funcref_table, &[1, 5, I32, 0]),
        "can't parse reftype in elem section",
    ));
    cases.push(bad(
        "element reftype missing",
        with(&funcref_table, &[1, 5]),
        "can't parse reftype in elem section",
    ));
    cases.push(bad(
        "element expression of wrong type",
        with(
            &funcref_table,
            &cat(&[&[1, 5, FUNCREF], &[1, 0xd0, EXTERNREF, 0x0b]]),
        ),
        "Element section's 0th element's init_expr opcode of type RefNull doesn't match element's type RefNull",
    ));
    cases.push(bad(
        "element expression i32",
        with(&funcref_table, &cat(&[&[1, 5, FUNCREF], &[1, 0x41, 0, 0x0b]])),
        "Element section's 0th element's init_expr opcode of type I32 doesn't match element's type RefNull",
    ));
    cases.push(bad(
        "element ref.func out of range",
        with(
            &funcref_table,
            &cat(&[&[1, 5, FUNCREF], &[1, 0xd2, 3, 0x0b]]),
        ),
        "ref.func index 3 exceeds the number of functions 1",
    ));
    cases.push(bad(
        "ref.func in externref segment",
        with(&funcref_table, &cat(&[&[1, 5, EXTERNREF], &[1, 0xd2, 0, 0x0b]])),
        "Element section's 0th element's init_expr opcode of type Ref doesn't match element's type RefNull",
    ));
    cases.push(unsupported(
        "element extended constant expression",
        with(
            &funcref_table,
            &cat(&[&[1, 0], &[0x41, 1, 0x41, 2, 0x6a, 0x0b], &[0]]),
        ),
    ));
    cases.push(unsupported(
        "element of anyref",
        with(&funcref_table, &[1, 5, 0x6e, 0]),
    ));
    cases.push(ok(
        "element of typed function reference",
        with(&funcref_table, &[1, 5, 0x64, 0, 0]),
    ));
    cases.push(bad(
        "typed element expression mismatch",
        with(&funcref_table, &[1, 5, 0x63, 0, 1, 0xd0, FUNCREF, 0x0b]),
        "Element section's 0th element's init_expr opcode of type RefNull doesn't match element's type RefNull",
    ));
    cases.push(bad(
        "non-defaultable table element",
        module(&[
            section(1, &vector(&[func_type(&[], &[])])),
            section(4, &[1, 0x64, 0, 0, 4]),
        ]),
        "Table's type must be defaultable",
    ));
    cases.push(ok(
        "nullable typed table element",
        module(&[
            section(1, &vector(&[func_type(&[], &[])])),
            section(4, &[1, 0x63, 0, 0, 4]),
        ]),
    ));
    let typed_table = [1, 0x63, 0, 0, 4];
    cases.push(bad(
        "function indexes into a typed table",
        with(&typed_table, &cat(&[&[1, 0], &offset, &[1, 0]])),
        "Table 0 must have type 'Funcref' to have an element section",
    ));
}

fn data_cases(cases: &mut Vec<Case>) {
    let memory = section(5, &[1, 0, 1]);
    let with_memory = |data: &[u8]| module(&[memory.clone(), section(11, data)]);
    let offset = i32_const(0);
    cases.push(ok("no data", only(11, &[0])));
    cases.push(ok(
        "active data",
        with_memory(&cat(&[&[1, 0], &offset, &[3, 1, 2, 3]])),
    ));
    cases.push(ok(
        "active data with memory index",
        with_memory(&cat(&[&[1, 2, 0], &offset, &[1, 9]])),
    ));
    cases.push(ok("passive data", only(11, &[1, 1, 2, 7, 7])));
    cases.push(ok("empty passive data", only(11, &[1, 1, 0])));
    cases.push(ok(
        "data offset from global",
        module(&[
            section(2, &cat(&[&[1], &name("m"), &name("g"), &[3, I32, 0]])),
            memory.clone(),
            section(11, &cat(&[&[1, 0], &[0x23, 0, 0x0b], &[0]])),
        ]),
    ));
    cases.push(ok(
        "noncanonical data flag and length",
        with_memory(&cat(&[&[1, 0x80, 0], &offset, &[0x82, 0, 5, 6]])),
    ));
    cases.push(ok(
        "data count then data",
        module(&[
            memory.clone(),
            section(12, &[1]),
            section(11, &cat(&[&[1, 0], &offset, &[0]])),
        ]),
    ));
    cases.push(ok("data count zero", only(12, &[0])));
    cases.push(bad(
        "data count too big",
        only(12, &leb(100_001)),
        "Data Count section's count is too big 100001 maximum 100000",
    ));
    cases.push(bad(
        "data count missing",
        only(12, &[]),
        "can't get Data Count section's count",
    ));
    cases.push(bad(
        "data count without data",
        only(12, &[1]),
        "Data section's count 0 is different from Data Count section's count 1",
    ));
    cases.push(bad(
        "data count mismatch",
        module(&[section(12, &[2]), section(11, &[1, 1, 0])]),
        "Data section's count 1 is different from Data Count section's count 2",
    ));
    cases.push(bad(
        "data count mismatch the other way",
        module(&[section(12, &[0]), section(11, &[1, 1, 0])]),
        "Data section's count 1 is different from Data Count section's count 0",
    ));
    cases.push(bad(
        "data segment count too big",
        only(11, &leb(100_001)),
        "Data section's count is too big 100001 maximum 100000",
    ));
    cases.push(bad(
        "data count missing in data",
        only(11, &[]),
        "can't get Data section's count",
    ));
    cases.push(bad(
        "data flag missing",
        only(11, &[1]),
        "can't get 0th Data segment's flag",
    ));
    cases.push(bad(
        "data flag 3",
        only(11, &[1, 3]),
        "unknown 0th Data segment's flag",
    ));
    cases.push(bad(
        "data without memory",
        only(11, &cat(&[&[1, 0], &offset, &[0]])),
        "0th Data segment has index 0 which exceeds the number of Memories 0",
    ));
    cases.push(bad(
        "data memory index out of range",
        with_memory(&cat(&[&[1, 2, 1], &offset, &[0]])),
        "0th Data segment has index 1 which exceeds the number of Memories 1",
    ));
    cases.push(bad(
        "data memory index missing",
        with_memory(&[1, 2]),
        "can't get 0th Data segment's index",
    ));
    cases.push(bad(
        "data offset missing",
        with_memory(&[1, 0]),
        "can't get init_expr's opcode",
    ));
    cases.push(bad(
        "data offset of wrong type",
        with_memory(&cat(&[&[1, 0], &[0x42, 0, 0x0b], &[0]])),
        "Data init_expr must produce an i32",
    ));
    cases.push(bad(
        "data length missing",
        with_memory(&cat(&[&[1, 0], &offset])),
        "can't get 0th Data segment's data byte length",
    ));
    cases.push(bad(
        "passive data length missing",
        only(11, &[1, 1]),
        "can't get 0th Data segment's data byte length",
    ));
    cases.push(bad(
        "data bytes truncated",
        with_memory(&cat(&[&[1, 0], &offset, &[4, 1, 2, 3]])),
        "can't get data bytes from 0th Data segment",
    ));
    cases.push(bad(
        "data length past the module",
        only(11, &[1, 1, 0xff, 0xff, 0xff, 0xff, 0x0f]),
        "0th Data segment's data byte length is too big 4294967295 maximum 1073741824",
    ));
    cases.push(bad(
        "data length past the section",
        only(11, &cat(&[&[1, 1], &leb(1_000_000)])),
        "can't get data bytes from 0th Data segment",
    ));
    cases.push(bad(
        "second data segment truncated",
        only(11, &[2, 1, 1, 7, 1, 5]),
        "can't get data bytes from 1th Data segment",
    ));
    cases.push(unsupported(
        "data extended constant expression",
        with_memory(&cat(&[&[1, 0], &[0x41, 1, 0x41, 2, 0x6a, 0x0b], &[0]])),
    ));
}

fn custom_cases(cases: &mut Vec<Case>) {
    cases.push(ok(
        "custom section",
        only(0, &cat(&[&name("x"), &[1, 2, 3]])),
    ));
    cases.push(ok("custom section empty name", only(0, &name(""))));
    cases.push(ok(
        "custom section noncanonical name length",
        only(0, &[0x81, 0x00, b'a', 9, 9]),
    ));
    cases.push(ok("custom section utf-8 name", only(0, &name("héllo😀"))));
    cases.push(ok(
        "name section with garbage",
        only(0, &cat(&[&name("name"), &[0xff, 0xff, 0xff]])),
    ));
    cases.push(ok(
        "branch hint section with garbage",
        only(
            0,
            &cat(&[&name("metadata.code.branch_hint"), &[0xff, 0xff]]),
        ),
    ));
    cases.push(ok(
        "source mapping section with garbage",
        only(0, &cat(&[&name("sourceMappingURL"), &[0xff]])),
    ));
    cases.push(bad(
        "custom section without name",
        only(0, &[]),
        "can't get 1th custom section's name length",
    ));
    cases.push(bad(
        "custom section name too long",
        only(0, &[4, b'a']),
        "nameLen get 1th custom section's name of length 4",
    ));
    cases.push(bad(
        "custom section name not utf-8",
        only(0, &[1, 0xff]),
        "nameLen get 1th custom section's name of length 1",
    ));
    cases.push(bad(
        "custom section name surrogate",
        only(0, &[3, 0xed, 0xa0, 0x80]),
        "nameLen get 1th custom section's name of length 3",
    ));
    cases.push(bad(
        "second custom section numbered",
        module(&[section(0, &name("a")), section(0, &[])]),
        "can't get 2th custom section's name length",
    ));
    cases.push(bad(
        "custom section name length overflow",
        only(0, &[0xff, 0xff, 0xff, 0xff, 0x1f]),
        "can't get 1th custom section's name length",
    ));
}

// --- Unit tests -------------------------------------------------------------

fn run(case: &Case) -> Result<Module<'_>, Error> {
    parse(&case.bytes)
}

#[test]
fn corpus_agrees_with_expectations() {
    let cases = corpus();
    assert!(cases.len() > 280, "corpus shrank to {}", cases.len());
    let mut failures = Vec::new();
    for case in &cases {
        let result = run(case);
        let agrees = match (&case.expect, &result) {
            (Expect::Ok, Ok(_)) => true,
            (Expect::Malformed(message), Err(error)) => {
                error.kind == ErrorKind::Malformed && error.message == *message
            }
            (Expect::Unsupported | Expect::Unclaimed, Err(error)) => {
                error.kind == ErrorKind::Unsupported
            }
            _ => false,
        };
        if !agrees {
            failures.push(format!(
                "{}: expected {:?}, got {:?}",
                case.name,
                case.expect,
                result.map(|_| "a module")
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn duplicate_function_types_share_a_canonical_index() {
    // Types 0 and 1 are identical. Types 2 and 3 both take `(ref null 0)` and
    // are identical too.
    let bytes = only(
        1,
        &[
            4, 0x60, 0, 0, 0x60, 0, 0, 0x60, 1, 0x63, 0x00, 0, 0x60, 1, 0x63, 0x00, 0,
        ],
    );
    let module = parse(&bytes).unwrap();
    assert_eq!(module.canonical_types, [0, 0, 2, 2]);
    assert_eq!(
        module.type_signatures[2].params,
        [ValType::NullableFuncRef(0)]
    );
    assert_eq!(
        module.type_signatures[3].params,
        [ValType::NullableFuncRef(0)]
    );
}

#[test]
fn corpus_names_are_unique() {
    let cases = corpus();
    let mut names: Vec<&str> = cases.iter().map(|case| case.name.as_str()).collect();
    names.sort_unstable();
    let before = names.len();
    names.dedup();
    assert_eq!(before, names.len());
}

#[test]
fn kitchen_sink_is_fully_parsed() {
    let bytes = kitchen_sink();
    let module = parse(&bytes).unwrap();
    assert_eq!(module.types.len(), 3);
    assert_eq!(
        module.types[1],
        FuncType {
            params: vec![ValueType::I32, ValueType::I64],
            results: vec![ValueType::F32, ValueType::F64],
        }
    );
    assert_eq!(module.imports.len(), 3);
    assert_eq!(module.imports[0].module, "env");
    assert_eq!(module.imports[0].name, "f");
    assert_eq!(module.imports[0].desc, ImportDesc::Func(0));
    assert_eq!(module.function_types, [0, 0, 0, 2]);
    assert_eq!(module.imported_function_count, 1);
    assert_eq!(module.function_bodies.len(), 3);
    assert_eq!(module.tables.len(), 2);
    assert_eq!(module.imported_table_count, 1);
    assert_eq!(module.tables[1].element, RefType::ExternRef);
    assert_eq!(
        module.tables[1].limits,
        Limits {
            initial: 0,
            maximum: Some(5),
            shared: false
        }
    );
    assert_eq!(
        module.memories,
        [Limits {
            initial: 1,
            maximum: Some(2),
            shared: false
        }]
    );
    assert_eq!(module.globals.len(), 8);
    assert_eq!(module.imported_global_count, 1);
    assert_eq!(module.globals[0].init, None);
    assert_eq!(module.globals[1].init, Some(ConstExpr::I32(7)));
    assert_eq!(module.globals[2].init, Some(ConstExpr::I64(-1)));
    assert_eq!(module.globals[3].init, Some(ConstExpr::F32(0x3f80_0000)));
    assert_eq!(
        module.globals[4].init,
        Some(ConstExpr::F64(0x3ff0_0000_0000_0000))
    );
    assert_eq!(module.globals[5].init, Some(ConstExpr::RefFunc(1)));
    assert_eq!(
        module.globals[6].init,
        Some(ConstExpr::RefNull(RefType::ExternRef))
    );
    assert_eq!(module.globals[7].init, Some(ConstExpr::GlobalGet(0)));
    assert_eq!(
        module
            .exports
            .iter()
            .map(|e| (e.name, e.kind, e.index))
            .collect::<Vec<_>>(),
        [
            ("run", ExternalKind::Func, 1),
            ("tab", ExternalKind::Table, 0),
            ("mem", ExternalKind::Memory, 0),
            ("g", ExternalKind::Global, 1),
        ]
    );
    assert_eq!(module.start, Some(2));
    assert_eq!(module.elements.len(), 8);
    assert_eq!(
        module.elements[0].mode,
        ElementMode::Active {
            table: 0,
            offset: ConstExpr::I32(0)
        }
    );
    assert_eq!(
        module.elements[0].items,
        [ConstExpr::RefFunc(1), ConstExpr::RefFunc(2)]
    );
    assert_eq!(module.elements[1].mode, ElementMode::Passive);
    assert_eq!(module.elements[3].mode, ElementMode::Declarative);
    assert_eq!(
        module.elements[4].items[1],
        ConstExpr::RefNull(RefType::FuncRef)
    );
    assert_eq!(module.elements[5].element, RefType::ExternRef);
    assert_eq!(
        module.elements[6].mode,
        ElementMode::Active {
            table: 1,
            offset: ConstExpr::I32(0)
        }
    );
    assert_eq!(module.elements[7].mode, ElementMode::Declarative);
    assert_eq!(module.data_count, Some(3));
    assert_eq!(module.data.len(), 3);
    assert_eq!(&bytes[module.data[0].bytes.clone()], b"hi");
    assert_eq!(&bytes[module.data[1].bytes.clone()], b"x");
    assert_eq!(module.data[1].mode, DataMode::Passive);
    assert_eq!(module.data[2].bytes.len(), 0);
    assert_eq!(
        module
            .custom_sections
            .iter()
            .map(|c| c.name)
            .collect::<Vec<_>>(),
        ["before", "after"]
    );
    assert_eq!(&bytes[module.custom_sections[0].payload.clone()], [1, 2, 3]);
}

#[test]
fn section_offsets_and_bodies_point_into_the_input() {
    let bytes = kitchen_sink();
    let module = parse(&bytes).unwrap();
    let ids: Vec<_> = module.sections.iter().map(|s| s.section).collect();
    assert_eq!(
        ids,
        [
            Section::Custom,
            Section::Type,
            Section::Import,
            Section::Function,
            Section::Table,
            Section::Memory,
            Section::Global,
            Section::Export,
            Section::Start,
            Section::Element,
            Section::DataCount,
            Section::Code,
            Section::Data,
            Section::Custom,
        ]
    );
    assert_eq!(module.sections[0].offset, 8);
    for info in &module.sections {
        let id = match info.section {
            Section::Custom => 0,
            other => (0..=13u8)
                .find(|&id| Section::from_id(id) == Some(other))
                .unwrap(),
        };
        assert_eq!(bytes[info.offset], id);
        assert!(info.payload.end <= bytes.len());
        assert!(info.payload.start > info.offset);
    }
    for body in &module.function_bodies {
        let size = body.end - body.start;
        assert!(size >= 2);
        // Bodies start with the locals count, and the last byte is `end`.
        assert_eq!(bytes[body.end - 1], 0x0b);
        assert_eq!(bytes[body.start], 0);
    }
    let code = module
        .sections
        .iter()
        .find(|s| s.section == Section::Code)
        .unwrap();
    assert_eq!(code.payload.end, module.function_bodies.last().unwrap().end);
}

#[test]
fn error_offsets_are_absolute() {
    let expectations: [(&str, Vec<u8>, usize); 14] = [
        ("empty", vec![], 0),
        ("magic", vec![1, b'a', b's', b'm', 1, 0, 0, 0], 0),
        ("section byte", cat(&[&HEADER, &[0x80]]), 8),
        ("invalid section", cat(&[&HEADER, &[14, 0]]), 8),
        ("size", cat(&[&HEADER, &[1, 0x80]]), 9),
        ("overflow", cat(&[&HEADER, &[1, 5, 0]]), 10),
        ("order", cat(&[&HEADER, &[1, 1, 0, 1, 1, 0]]), 11),
        ("payload end", cat(&[&HEADER, &[1, 2, 0, 0]]), 10),
        ("type kind", only(1, &[1, 0x61]), 12),
        (
            "second section",
            cat(&[&HEADER, &[1, 1, 0, 3, 1, 0x7f]]),
            14,
        ),
        ("code count", cat(&[&HEADER, &[10, 0]]), 10),
        (
            "missing code",
            module(&one_function()),
            module(&one_function()).len(),
        ),
        ("data count at end", cat(&[&HEADER, &[12, 1, 1]]), 11),
        (
            "body",
            cat(&[&module(&one_function()), &[10, 4, 1, 9, 0, 0x0b]]),
            module(&one_function()).len() + 4,
        ),
    ];
    for (label, bytes, offset) in expectations {
        let error = parse(&bytes).expect_err(label);
        assert_eq!(error.offset, offset, "{label}: {error}");
    }
}

#[test]
fn display_matches_the_engine_wording() {
    let error = parse(&cat(&[&HEADER, &[14, 0]])).unwrap_err();
    assert_eq!(
        error.to_string(),
        "WebAssembly.Module doesn't parse at byte 8: invalid section"
    );
    let error = parse(&cat(&[&HEADER, &[13, 0]])).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Malformed);
    assert!(error.to_string().contains("Exception section's count"));
    // A v128 parameter still requires SIMD support.
    let error = parse(&cat(&[&HEADER, &[1, 5, 1, 0x60, 1, 0x7b, 0]])).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Unsupported);
    assert!(
        error
            .to_string()
            .starts_with("unsupported WebAssembly feature at byte")
    );
}

#[test]
fn lying_counts_do_not_allocate() {
    // Counts of up to a million entries in a handful of bytes: parsing must
    // fail on the missing entries rather than reserve memory for the count.
    for id in [1u8, 2, 3, 6, 7, 9, 11] {
        let bytes = only(id, &leb(999_999));
        let error = parse(&bytes).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Malformed, "section {id}");
    }
    // A code section that claims four billion functions.
    let error = parse(&module(&[section(10, &[0xfe, 0xff, 0xff, 0xff, 0x0f])])).unwrap_err();
    assert!(
        error
            .message
            .contains("exceeds the declared number of functions")
    );
}

#[test]
fn large_valid_modules_stay_linear() {
    // 100,000 functions, exports and data segments in a module of a few
    // hundred kilobytes.
    let n: u32 = 50_000;
    let mut exports = leb(n);
    for i in 0..n {
        exports.extend(name(&format!("f{i}")));
        exports.extend([0]);
        exports.extend(leb(i));
    }
    let mut functions = leb(n);
    functions.extend(std::iter::repeat_n(0, n as usize));
    let mut code = leb(n);
    for _ in 0..n {
        code.extend(EMPTY_BODY);
    }
    let bytes = module(&[
        section(1, &vector(&[func_type(&[], &[])])),
        section(3, &functions),
        section(7, &exports),
        section(10, &code),
    ]);
    let parsed = parse(&bytes).unwrap();
    assert_eq!(parsed.function_bodies.len(), n as usize);
    assert_eq!(parsed.exports.len(), n as usize);
    assert_eq!(parsed.exports[49_999].name, "f49999");
    // Duplicate detection still works at this size.
    let mut duplicate = exports.clone();
    let tail = name("f49999");
    let at = duplicate.len() - (tail.len() + 1 + leb(n - 1).len());
    duplicate.splice(at..at + tail.len(), name("f0"));
    let bytes = module(&[
        section(1, &vector(&[func_type(&[], &[])])),
        section(3, &functions),
        section(7, &duplicate),
        section(10, &code),
    ]);
    assert_eq!(parse(&bytes).unwrap_err().message, "duplicate export: 'f0'");
}

#[test]
fn every_truncation_of_the_kitchen_sink_fails_cleanly() {
    let bytes = kitchen_sink();
    let full = parse(&bytes).unwrap();
    // Cutting a module between sections leaves a well-formed prefix as long as
    // the sections that remain are consistent with each other.
    let boundaries: Vec<usize> = std::iter::once(MODULE_HEADER_SIZE)
        .chain(full.sections.iter().map(|s| s.payload.end))
        .collect();
    let mut accepted = Vec::new();
    for len in 0..bytes.len() {
        match parse(&bytes[..len]) {
            Ok(_) => accepted.push(len),
            Err(error) => assert!(error.offset <= len, "truncated to {len}: {error}"),
        }
    }
    for len in &accepted {
        assert!(
            boundaries.contains(len),
            "accepted a cut inside a section: {len}"
        );
    }
    // The header alone and the cut before the function section are accepted;
    // cuts after it need the code section to follow.
    assert!(accepted.contains(&MODULE_HEADER_SIZE));
    let function_section = full
        .sections
        .iter()
        .find(|s| s.section == Section::Function)
        .unwrap();
    assert!(!accepted.contains(&function_section.payload.end));
}

#[test]
fn every_single_byte_mutation_of_the_kitchen_sink_is_handled() {
    // No panics, and any error offset lies within the input.
    let bytes = kitchen_sink();
    for at in 0..bytes.len() {
        for value in [0x00, 0x01, 0x0b, 0x7f, 0x80, 0xff] {
            let mut mutated = bytes.clone();
            mutated[at] = value;
            if let Err(error) = parse(&mutated) {
                assert!(error.offset <= mutated.len(), "{at}={value:#x}: {error}");
            }
        }
    }
}

#[test]
fn section_ids_round_trip() {
    for id in 0..=13u8 {
        assert!(Section::from_id(id).is_some());
    }
    assert_eq!(Section::from_id(14), None);
    assert_eq!(Section::from_id(0xff), None);
    assert!(Section::Type.ordering() < Section::Import.ordering());
    assert!(Section::Memory.ordering() < Section::Exception.ordering());
    assert!(Section::Exception.ordering() < Section::Global.ordering());
    assert!(Section::Element.ordering() < Section::DataCount.ordering());
    assert!(Section::DataCount.ordering() < Section::Code.ordering());
    assert!(Section::Code.ordering() < Section::Data.ordering());
    assert_eq!(Section::DataCount.name(), "DataCount");
}
