// SPDX-License-Identifier: BSD-3-Clause
//! Tests of instantiation in two steps: linking, then segments and start.

use super::builder::{Code, Module, op};
use super::*;

fn memory_module(start_writes: bool) -> Vec<u8> {
    let mut m = Module::new();
    m.import_memory_limits("env", "mem", 1, None);
    m.data(0, b"data");
    if start_writes {
        let ty = m.ty(&[], &[]);
        let start = m.func(ty, &[], Code::new().i32(8).i32(7).mem(op::I32_STORE8, 0, 0));
        m.start(start);
    }
    m.export_func("noop", &[], &[], &[], Code::new());
    m.build()
}

fn limits() -> Limits {
    Limits::default()
}

fn imports_of(memory: &Memory) -> Imports {
    let mut imports = Imports::new();
    imports.memory("env", "mem", memory);
    imports
}

#[test]
fn preparing_links_but_writes_nothing_and_runs_no_code() {
    let bytes = memory_module(true);
    let memory = Memory::new(1, None).unwrap();
    let prepared = Instance::prepare(&bytes, imports_of(&memory), limits()).unwrap();
    assert_eq!(memory.read(0, 4).unwrap(), vec![0; 4]);
    assert_eq!(memory.read(8, 1).unwrap(), vec![0]);
    let instance = prepared.finish(&bytes, limits().fuel).unwrap();
    assert_eq!(memory.read(0, 4).unwrap(), b"data".to_vec());
    assert_eq!(memory.read(8, 1).unwrap(), vec![7]);
    assert!(instance.exports().any(|(name, _)| name == "noop"));
}

#[test]
fn a_link_failure_is_reported_when_preparing() {
    let bytes = memory_module(false);
    let result = Instance::prepare(&bytes, Imports::new(), limits());
    assert!(matches!(result, Err(InstantiateError::Link(_))));
}

#[test]
fn a_segment_failure_is_reported_when_finishing() {
    let mut m = Module::new();
    m.import_memory_limits("env", "mem", 1, None);
    m.data(65536, b"x");
    m.export_func("noop", &[], &[], &[], Code::new());
    let bytes = m.build();
    let memory = Memory::new(1, None).unwrap();
    let prepared = Instance::prepare(&bytes, imports_of(&memory), limits()).unwrap();
    assert!(matches!(
        prepared.finish(&bytes, limits().fuel),
        Err(InstantiateError::Segment(_))
    ));
}

#[test]
fn finishing_runs_on_the_fuel_it_is_given() {
    let bytes = memory_module(true);
    let memory = Memory::new(1, None).unwrap();
    let prepared = Instance::prepare(&bytes, imports_of(&memory), limits()).unwrap();
    assert!(matches!(
        prepared.finish(&bytes, 0),
        Err(InstantiateError::Start(Trap::OutOfFuel))
    ));
}

#[test]
fn prepared_metadata_cannot_be_reused_with_different_bytes() {
    let memory = Memory::new(1, None).unwrap();
    let bytes = memory_module(false);
    let prepared = Instance::prepare(&bytes, imports_of(&memory), limits()).unwrap();
    assert!(prepared.finish(&memory_module(true), 10).is_err());
}

#[test]
fn widened_reference_contracts_do_not_reach_rust_hosts() {
    for section in [
        &[1, 9, 2, 96, 0, 0, 96, 1, 99, 0, 0][..],
        &[1, 4, 1, 96, 0, 0, 4, 5, 1, 99, 0, 0, 1],
    ] {
        let bytes = [b"\0asm\x01\0\0\0".as_slice(), section].concat();
        wasm_validate::validate(&bytes).unwrap();
        assert!(matches!(
            Instance::prepare(&bytes, Imports::new(), limits()),
            Err(InstantiateError::Unsupported(_))
        ));
    }
}

#[test]
fn vm_preparation_rejects_stale_or_erased_import_contracts() {
    let mut m = Module::new();
    let ty = m.ty(&[], &[]);
    m.import_func("env", "f", ty);
    let bytes = m.build();
    let module = wasm_module::parse(&bytes).unwrap();
    let valid = Signatures::new(&module);
    let make_imports = || {
        let mut imports = Imports::new();
        imports
            .vm_functions
            .insert(0, HostFunction::suspending(&[], &[], 0));
        imports
    };
    for plan in [Signatures::default(), valid] {
        assert!(matches!(
            Instance::prepare_vm(&bytes, make_imports(), limits(), plan, Default::default()),
            Err(InstantiateError::Unsupported(_))
        ));
    }
}

#[test]
fn exception_handles_in_tag_payloads_do_not_reach_rust_hosts() {
    let bytes = [
        b"\0asm\x01\0\0\0".as_slice(),
        &[1, 5, 1, 96, 1, 105, 0, 13, 3, 1, 0, 0],
    ]
    .concat();
    wasm_validate::validate(&bytes).unwrap();
    let module = wasm_module::parse(&bytes).unwrap();
    // The interpreter's payloads keep them, and tags link by precise type.
    assert!(check_boundary(&module, true).is_ok());
    assert!(matches!(
        check_boundary(&module, false),
        Err(InstantiateError::Unsupported(_))
    ));
    assert!(matches!(
        Instance::new(&bytes),
        Err(InstantiateError::Unsupported(_))
    ));
}
