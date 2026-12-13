// SPDX-License-Identifier: BSD-3-Clause
//! Streaming decoder tests: framing, chunk splits, truncation, cancellation
//! and reuse, using small hand-built modules.

use super::*;
use crate::wasm_module::Section;
use crate::wasm_validate::validate_bodies;

const HEADER: [u8; 8] = [0, b'a', b's', b'm', 1, 0, 0, 0];

fn leb(mut value: u32) -> Vec<u8> {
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

fn section(id: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![id];
    out.extend(leb(payload.len() as u32));
    out.extend_from_slice(payload);
    out
}

fn vector(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = leb(items.len() as u32);
    for item in items {
        out.extend_from_slice(item);
    }
    out
}

fn func_type(params: &[u8], results: &[u8]) -> Vec<u8> {
    let mut out = vec![0x60];
    out.extend(leb(params.len() as u32));
    out.extend_from_slice(params);
    out.extend(leb(results.len() as u32));
    out.extend_from_slice(results);
    out
}

fn body(locals: &[u8], code: &[u8]) -> Vec<u8> {
    let mut out = locals.to_vec();
    out.extend_from_slice(code);
    let mut sized = leb(out.len() as u32);
    sized.extend(out);
    sized
}

fn module(sections: &[Vec<u8>]) -> Vec<u8> {
    let mut out = HEADER.to_vec();
    for section in sections {
        out.extend_from_slice(section);
    }
    out
}

fn type_and_function_sections() -> [Vec<u8>; 2] {
    [
        section(1, &vector(&[func_type(&[], &[])])),
        section(3, &vector(&[vec![0]])),
    ]
}

fn one_function() -> Vec<u8> {
    let [types, functions] = type_and_function_sections();
    module(&[
        types,
        functions,
        section(10, &vector(&[body(&[0], &[0x0b])])),
    ])
}

fn two_functions() -> Vec<u8> {
    let [types, _] = type_and_function_sections();
    let functions = section(3, &vector(&[vec![0], vec![0]]));
    module(&[
        types,
        functions,
        section(10, &vector(&[body(&[0], &[0x0b]), body(&[0], &[0x0b])])),
    ])
}

/// A table of `(ref null 0)` and a `call_indirect` through it.
fn typed_table() -> Vec<u8> {
    let [types, functions] = type_and_function_sections();
    module(&[
        types,
        functions,
        section(4, &vector(&[vec![0x63, 0x00, 0, 1]])),
        section(10, &vector(&[body(&[0], &[0x41, 0, 0x11, 0, 0, 0x0b])])),
    ])
}

fn one_shot(bytes: &[u8]) -> Result<Validated, FinishError> {
    let module = wasm_module::parse(bytes).map_err(FinishError::Module)?;
    validate_bodies(&module, bytes).map_err(FinishError::Function)?;
    Ok(Validated {
        sections: module.sections.clone(),
        function_bodies: module.function_bodies.clone(),
        size: bytes.len(),
    })
}

/// Pushes the module in the given chunks and finishes. A push error is the
/// stream's result, as the parser would leave it failed.
fn run_chunks(bytes: &[u8], splits: &[usize]) -> Result<Validated, FinishError> {
    let mut parser = StreamingParser::new();
    let mut start = 0;
    for &end in splits {
        if let Err(error) = parser.push(&bytes[start..end]) {
            return Err(FinishError::Module(error));
        }
        start = end;
    }
    if start < bytes.len()
        && let Err(error) = parser.push(&bytes[start..])
    {
        return Err(FinishError::Module(error));
    }
    parser.finish()
}

/// Every two-way split and a byte-at-a-time push must agree with one-shot
/// parsing.
fn check_all_splits(bytes: &[u8]) -> Result<Validated, FinishError> {
    let expected = one_shot(bytes);
    for split in 0..=bytes.len() {
        let got = run_chunks(bytes, &[split]);
        assert_eq!(got, expected, "split at {split}");
    }
    let bytewise: Vec<usize> = (1..bytes.len()).collect();
    let got = run_chunks(bytes, &bytewise);
    assert_eq!(got, expected, "byte at a time");
    expected
}

fn section_events(validated: &Validated) -> Vec<Section> {
    validated.sections.iter().map(|info| info.section).collect()
}

#[test]
fn header_only_module_is_valid_at_every_split() {
    let bytes = HEADER.to_vec();
    let validated = check_all_splits(&bytes).expect("a header-only module is valid");
    assert!(validated.sections.is_empty());
    assert!(validated.function_bodies.is_empty());
    assert_eq!(validated.size, 8);
}

#[test]
fn one_function_module_yields_sections_and_a_body() {
    let bytes = one_function();
    let validated = check_all_splits(&bytes).expect("valid module");
    assert_eq!(
        section_events(&validated),
        [Section::Type, Section::Function, Section::Code]
    );
    assert_eq!(validated.function_bodies.len(), 1);
    let range = &validated.function_bodies[0];
    assert_eq!(&bytes[range.clone()], &[0, 0x0b]);
    assert_eq!(validated.size, bytes.len());
}

#[test]
fn function_bodies_are_emitted_as_they_complete() {
    let bytes = two_functions();
    let mut parser = StreamingParser::new();
    parser.push(&bytes).expect("valid module");
    let bodies: Vec<_> = parser
        .events()
        .iter()
        .filter_map(|event| match event {
            Event::FunctionBody { index, range } => Some((*index, range.clone())),
            Event::Section(_) => None,
        })
        .collect();
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0].0, 0);
    assert_eq!(bodies[1].0, 1);
    assert_eq!(&bytes[bodies[0].1.clone()], &[0, 0x0b]);
    assert_eq!(&bytes[bodies[1].1.clone()], &[0, 0x0b]);
}

#[test]
fn custom_sections_are_valid_anywhere_and_duplicable() {
    let [types, functions] = type_and_function_sections();
    let custom = section(0, &[1, b'x']);
    let bytes = module(&[
        custom.clone(),
        types,
        custom.clone(),
        functions,
        custom,
        section(10, &vector(&[body(&[0], &[0x0b])])),
    ]);
    let validated = check_all_splits(&bytes).expect("custom sections are allowed");
    assert_eq!(
        section_events(&validated),
        [
            Section::Custom,
            Section::Type,
            Section::Custom,
            Section::Function,
            Section::Custom,
            Section::Code
        ]
    );
}

#[test]
fn unknown_section_id_fails_immediately() {
    let mut bytes = HEADER.to_vec();
    bytes.extend([14, 0]);
    let mut parser = StreamingParser::new();
    let error = parser.push(&bytes).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Malformed);
    assert_eq!(error.offset, 8);
    assert_eq!(error.message, "invalid section");
    assert_eq!(parser.state(), State::FatalError);
    assert_eq!(one_shot(&bytes), Err(FinishError::Module(error)));
}

#[test]
fn section_id_with_the_continuation_bit_is_not_a_section_byte() {
    let mut bytes = HEADER.to_vec();
    bytes.push(0x80);
    let mut parser = StreamingParser::new();
    let error = parser.push(&bytes).unwrap_err();
    assert_eq!(error.offset, 8);
    assert_eq!(error.message, "can't get section byte");
}

#[test]
fn duplicate_and_out_of_order_sections_fail() {
    let duplicate = module(&[section(1, &[0]), section(1, &[0])]);
    let mut parser = StreamingParser::new();
    let error = parser.push(&duplicate).unwrap_err();
    assert_eq!(
        error.message,
        "invalid section order, Type followed by Type"
    );
    assert_eq!(error.offset, 11);

    let out_of_order = module(&[section(1, &[0]), section(3, &[0]), section(1, &[0])]);
    let mut parser = StreamingParser::new();
    let error = parser.push(&out_of_order).unwrap_err();
    assert_eq!(
        error.message,
        "invalid section order, Function followed by Type"
    );
    assert_eq!(error.offset, 14);
}

#[test]
fn rejected_modules_are_split_point_equivalent() {
    let mut unknown = HEADER.to_vec();
    unknown.extend([14, 0]);
    check_all_splits(&unknown).expect_err("unknown section");

    let duplicate = module(&[section(1, &[0]), section(1, &[0])]);
    check_all_splits(&duplicate).expect_err("duplicate section");

    let mut truncated = HEADER.to_vec();
    truncated.extend([1, 0x80]);
    check_all_splits(&truncated).expect_err("truncated size");

    let malformed = module(&[section(1, &[1, 0x60])]);
    check_all_splits(&malformed).expect_err("malformed type section");
}

#[test]
fn truncated_streams_report_the_one_shot_error() {
    assert_eq!(
        run_chunks(&HEADER[..4], &[]),
        Err(FinishError::Module(wasm_module::error(
            ErrorKind::Malformed,
            0,
            "expected a module of at least 8 bytes",
        )))
    );

    let mut short = HEADER.to_vec();
    short.push(1);
    short.extend(leb(10));
    short.extend([0, 0]);
    assert_eq!(run_chunks(&short, &[]), one_shot(&short));
}

#[test]
fn malformed_section_content_fails_on_the_completing_chunk() {
    // Type section: one function type whose argument count is missing.
    let bytes = module(&[section(1, &[1, 0x60])]);
    let expected = one_shot(&bytes);
    let split = bytes.len() - 1;
    let mut parser = StreamingParser::new();
    parser.push(&bytes[..split]).expect("payload incomplete");
    let error = parser.push(&bytes[split..]).unwrap_err();
    assert_eq!(error.kind, ErrorKind::Malformed);
    assert_eq!(Err(FinishError::Module(error)), expected);
}

#[test]
fn code_section_counts_and_sizes_are_checked() {
    let [types, functions] = type_and_function_sections();

    let empty_code = module(&[types.clone(), functions.clone(), section(10, &[])]);
    assert_eq!(run_chunks(&empty_code, &[]), one_shot(&empty_code));

    let zero_count = module(&[types.clone(), functions.clone(), section(10, &[0])]);
    assert_eq!(run_chunks(&zero_count, &[]), one_shot(&zero_count));

    let mut payload = vec![1];
    payload.extend(leb((wasm_module::MAX_FUNCTION_SIZE + 1) as u32));
    let huge = module(&[types, functions, section(10, &payload)]);
    let error = run_chunks(&huge, &[]).unwrap_err();
    assert!(
        matches!(&error, FinishError::Module(e) if e.message.contains("is too big")),
        "{error:?}"
    );
    assert_eq!(Err(error), one_shot(&huge));
}

#[test]
fn code_function_body_overflow_and_section_end_mismatch() {
    let [types, functions] = type_and_function_sections();

    // One function of size five but only two body bytes.
    let payload = vec![1, 5, 0, 0x0b];
    let short = module(&[types.clone(), functions.clone(), section(10, &payload)]);
    assert_eq!(run_chunks(&short, &[]), one_shot(&short));

    // The declared section size leaves one byte after the last body.
    let payload = vec![1, 1, 0x0b];
    let mut mismatch = module(&[types, functions, section(10, &payload)]);
    let size_offset = mismatch.len() - payload.len() - 1;
    mismatch[size_offset] = payload.len() as u8 + 1;
    assert_eq!(run_chunks(&mismatch, &[]), one_shot(&mismatch));
}

#[test]
fn noncanonical_section_size_splits_inside_the_leb() {
    // Type section with count zero, its size padded to two bytes.
    let mut bytes = HEADER.to_vec();
    bytes.push(1);
    bytes.extend([0x81, 0x00]);
    bytes.push(0);
    let validated = check_all_splits(&bytes).expect("valid empty type section");
    assert_eq!(section_events(&validated), [Section::Type]);
    assert_eq!(validated.sections[0].payload, 11..12);
}

#[test]
fn malformed_five_byte_section_size_is_rejected() {
    let mut bytes = HEADER.to_vec();
    bytes.push(1);
    bytes.extend([0x80, 0x80, 0x80, 0x80, 0x80]);
    let mut parser = StreamingParser::new();
    let error = parser.push(&bytes).unwrap_err();
    assert_eq!(error.offset, 9);
    assert_eq!(error.message, "can't get Type section's length");
}

#[test]
fn memory_limit_stops_growth() {
    let bytes = one_function();
    let mut parser = StreamingParser::with_limit(16);
    let error = parser.push(&bytes).unwrap_err();
    assert_eq!(error.offset, 0);
    assert_eq!(error.message, "module size is too large, maximum 16");

    // A declared size that cannot fit only makes the parser wait.
    let mut huge = HEADER.to_vec();
    huge.push(1);
    huge.extend(leb(u32::MAX));
    let mut parser = StreamingParser::with_limit(64);
    parser.push(&huge).expect("waits for the payload");
    assert_eq!(parser.state(), State::SectionPayload);
    assert_eq!(parser.bytes().len(), huge.len());
    assert_eq!(run_chunks(&huge, &[]), one_shot(&huge));
}

#[test]
fn cancellation_and_reset() {
    let bytes = one_function();
    let mut parser = StreamingParser::new();
    parser.push(&bytes[..5]).expect("header incomplete");
    parser.cancel();
    assert_eq!(parser.state(), State::Cancelled);
    assert_eq!(parser.push(&bytes[5..]), Ok(State::Cancelled));
    assert_eq!(parser.finish(), Err(FinishError::Cancelled));

    parser.reset();
    assert_eq!(parser.state(), State::ModuleHeader);
    assert!(parser.events().is_empty());
    assert_eq!(parser.push(&bytes), Ok(State::SectionID));
    assert!(parser.finish().is_ok());
}

#[test]
fn a_failed_stream_can_be_reset() {
    let mut parser = StreamingParser::new();
    parser.push(&HEADER).expect("header");
    parser.push(&[14]).expect_err("unknown section");
    assert_eq!(parser.state(), State::FatalError);
    parser.reset();
    let bytes = one_function();
    parser.push(&bytes).expect("valid module after reset");
    assert!(parser.finish().is_ok());
}

#[test]
fn typed_table_module_validates_through_the_stream() {
    let bytes = typed_table();
    let validated = check_all_splits(&bytes).expect("typed table is valid");
    assert_eq!(
        section_events(&validated),
        [
            Section::Type,
            Section::Function,
            Section::Table,
            Section::Code
        ]
    );
    assert_eq!(validated.sections[2].section, Section::Table);
}

#[test]
fn exception_sections_validate_across_chunk_boundaries() {
    let empty = check_all_splits(&module(&[section(13, &[0])])).unwrap();
    assert_eq!(empty.sections[0].section, Section::Exception);
    let [types, _] = type_and_function_sections();
    let tags = check_all_splits(&module(&[types, section(13, &[1, 0, 0])])).unwrap();
    assert_eq!(tags.sections[1].section, Section::Exception);
    assert!(matches!(
        check_all_splits(&module(&[section(13, &[])])),
        Err(FinishError::Module(error)) if error.kind == ErrorKind::Malformed
    ));
}

#[test]
fn finalize_checks_function_and_data_counts() {
    // One declared function, no code section.
    let [types, functions] = type_and_function_sections();
    let no_code = module(&[types.clone(), functions]);
    assert_eq!(run_chunks(&no_code, &[]), one_shot(&no_code));

    // A data count section with no matching data section.
    let data_count = module(&[types, section(12, &[1])]);
    assert_eq!(run_chunks(&data_count, &[]), one_shot(&data_count));
}

#[test]
fn a_framed_body_that_fails_validation_is_reported_at_finish() {
    // A body with no final `end` is framed by the code section but rejected by
    // the body validator.
    let [types, functions] = type_and_function_sections();
    let bytes = module(&[types, functions, section(10, &vector(&[body(&[0], &[])]))]);
    let mut parser = StreamingParser::new();
    parser.push(&bytes).expect("framing succeeds");
    assert!(
        parser
            .events()
            .iter()
            .any(|event| matches!(event, Event::FunctionBody { .. }))
    );
    let error = parser.finish().unwrap_err();
    assert!(matches!(error, FinishError::Function(_)), "{error:?}");
    assert_eq!(Err(error), one_shot(&bytes));
}

#[test]
fn imported_functions_count_toward_the_code_section() {
    let mut import = vec![1]; // one import
    import.extend([1, b'm']);
    import.extend([1, b'f']);
    import.extend([0, 0]); // function of type 0
    let bytes = module(&[
        section(1, &vector(&[func_type(&[], &[])])),
        section(2, &import),
        section(3, &vector(&[vec![0]])),
        section(10, &vector(&[body(&[0], &[0x0b])])),
    ]);
    let validated = check_all_splits(&bytes).expect("imports are valid");
    assert_eq!(validated.function_bodies.len(), 1);
    assert_eq!(validated.size, bytes.len());
}

#[test]
fn a_non_defaultable_typed_table_is_rejected_at_its_section() {
    let [types, functions] = type_and_function_sections();
    let bytes = module(&[
        types,
        functions,
        section(4, &vector(&[vec![0x64, 0x00, 0, 1]])),
        section(10, &vector(&[body(&[0], &[0x0b])])),
    ]);
    let expected = one_shot(&bytes);
    assert!(matches!(
        &expected,
        Err(FinishError::Module(error)) if error.message == "Table's type must be defaultable"
    ));
    let split = bytes.len() - 3;
    let mut parser = StreamingParser::new();
    let error = parser.push(&bytes[..split]).unwrap_err();
    assert_eq!(error.message, "Table's type must be defaultable");
}

#[test]
fn finish_is_idempotent_and_take_events_drains() {
    let bytes = one_function();
    let mut parser = StreamingParser::new();
    parser.push(&bytes).expect("valid");
    let first = parser.finish().expect("valid");
    let second = parser.finish().expect("valid");
    assert_eq!(first, second);
    let events = parser.take_events();
    assert!(!events.is_empty());
    assert!(parser.events().is_empty());
}

#[test]
fn a_custom_section_without_a_name_is_malformed() {
    let bytes = module(&[section(0, &[])]);
    assert_eq!(run_chunks(&bytes, &[]), one_shot(&bytes));
}

#[test]
fn data_sections_after_code_stream_correctly() {
    let [types, functions] = type_and_function_sections();
    let bytes = module(&[
        types,
        functions,
        section(5, &[1, 0, 1]), // one memory, minimum one page
        section(12, &[1]),      // data count one
        section(10, &vector(&[body(&[0], &[0x0b])])),
        section(11, &[1, 1, 3, 1, 2, 3]), // one passive data segment
    ]);
    let validated = check_all_splits(&bytes).expect("post-code data is valid");
    assert_eq!(
        section_events(&validated),
        [
            Section::Type,
            Section::Function,
            Section::Memory,
            Section::DataCount,
            Section::Code,
            Section::Data
        ]
    );
}

#[test]
fn start_section_is_framed_and_checked() {
    let [types, functions] = type_and_function_sections();
    let bytes = module(&[
        types,
        functions,
        section(8, &[0]),
        section(10, &vector(&[body(&[0], &[0x0b])])),
    ]);
    let validated = check_all_splits(&bytes).expect("start function is valid");
    assert_eq!(
        section_events(&validated),
        [
            Section::Type,
            Section::Function,
            Section::Start,
            Section::Code
        ]
    );
}

#[test]
fn exception_tag_imports_require_a_signature() {
    let [types, _] = type_and_function_sections();
    let import = [1, 1, b'm', 1, b't', 4, 0, 0];
    check_all_splits(&module(&[types.clone(), section(2, &import)])).unwrap();
    for end in [6, 7] {
        assert!(matches!(
            check_all_splits(&module(&[types.clone(), section(2, &import[..end])])),
            Err(FinishError::Module(error)) if error.kind == ErrorKind::Malformed
        ));
    }
}

#[test]
fn two_body_sizes_are_framed_independently() {
    let [types, _] = type_and_function_sections();
    let bytes = module(&[
        types,
        section(3, &vector(&[vec![0], vec![0]])),
        section(
            10,
            &vector(&[
                body(&[0], &[0x0b]),
                body(&[1, 1, 0x7f], &[0x41, 0, 0x1a, 0x0b]),
            ]),
        ),
    ]);
    let validated = check_all_splits(&bytes).expect("both bodies are valid");
    assert_eq!(validated.function_bodies.len(), 2);
    assert_eq!(&bytes[validated.function_bodies[0].clone()], &[0, 0x0b]);
    assert_eq!(
        &bytes[validated.function_bodies[1].clone()],
        &[1, 1, 0x7f, 0x41, 0, 0x1a, 0x0b]
    );
}

#[test]
fn truncated_function_body_is_split_point_equivalent() {
    let [types, functions] = type_and_function_sections();
    let payload = vec![1, 5, 0, 0x0b];
    let short = module(&[types, functions, section(10, &payload)]);
    check_all_splits(&short).expect_err("body overflows the module");
}

#[test]
fn empty_code_section_is_valid() {
    let bytes = module(&[section(1, &[0]), section(10, &[0])]);
    let validated = check_all_splits(&bytes).expect("empty code section");
    assert_eq!(section_events(&validated), [Section::Type, Section::Code]);
    assert!(validated.function_bodies.is_empty());
}

#[test]
fn malformed_function_size_leb_is_rejected() {
    let [types, functions] = type_and_function_sections();
    let payload = [1, 0x80, 0x80, 0x80, 0x80, 0x80];
    let bytes = module(&[types, functions, section(10, &payload)]);
    let mut parser = StreamingParser::new();
    let error = parser.push(&bytes).unwrap_err();
    assert_eq!(error.message, "can't get 0th Code function's size");
    assert_eq!(Err(FinishError::Module(error)), one_shot(&bytes));
}

#[test]
fn truncated_function_size_waits_for_the_end_of_stream() {
    let [types, functions] = type_and_function_sections();
    let payload = [1, 0x80];
    let bytes = module(&[types, functions, section(10, &payload)]);
    let mut parser = StreamingParser::new();
    parser.push(&bytes).expect("waits for more size bytes");
    assert_eq!(parser.state(), State::FunctionSize);
    let error = parser.finish().unwrap_err();
    assert_eq!(Err(error), one_shot(&bytes));
}

#[test]
fn finish_is_idempotent_after_a_failure() {
    let [types, functions] = type_and_function_sections();
    let bytes = module(&[types, functions, section(10, &[1, 5, 0, 0x0b])]);
    let mut parser = StreamingParser::new();
    parser.push(&bytes).expect("framed");
    let first = parser.finish().unwrap_err();
    let second = parser.finish().unwrap_err();
    assert_eq!(first, second);
}

#[test]
fn pushing_after_a_failure_returns_the_stored_error() {
    let mut parser = StreamingParser::new();
    parser.push(&HEADER).expect("header");
    let first = parser.push(&[14]).unwrap_err();
    assert_eq!(parser.error(), Some(&first));
    assert_eq!(parser.push(&[]).unwrap_err(), first);
}

#[test]
fn section_offsets_are_absolute() {
    let bytes = one_function();
    let validated = one_shot(&bytes).unwrap();
    let mut parser = StreamingParser::new();
    parser.push(&bytes).expect("valid");
    let events: Vec<_> = parser
        .events()
        .iter()
        .filter_map(|event| match event {
            Event::Section(info) => Some(info.clone()),
            Event::FunctionBody { .. } => None,
        })
        .collect();
    assert_eq!(events, validated.sections);
    assert_eq!(&bytes[events[0].offset..events[0].offset + 1], &[1]);
}
