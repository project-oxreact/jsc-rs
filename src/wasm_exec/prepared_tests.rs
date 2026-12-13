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
