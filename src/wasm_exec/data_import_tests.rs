// SPDX-License-Identifier: BSD-3-Clause
//! Tests of imported numeric globals and imported linear memory.

use super::builder::{Code, F32, F64, I32, I64, Module, op};
use super::*;

fn link_error(result: Result<Instance, InstantiateError>) -> LinkError {
    match result {
        Err(InstantiateError::Link(error)) => error,
        other => panic!("expected a link error, got {:?}", other.err()),
    }
}

fn value_type(byte: u8) -> ValueType {
    match byte {
        I32 => ValueType::I32,
        I64 => ValueType::I64,
        F32 => ValueType::F32,
        _ => ValueType::F64,
    }
}

/// A module importing `env.g` of type `ty` and exporting `get` and, when
/// mutable, `bump` (adds one to an i32 global) as well as the global itself.
fn global_module(ty: u8, mutable: bool) -> Vec<u8> {
    let mut m = Module::new();
    let g = m.import_global("env", "g", ty, mutable);
    m.export_func("get", &[], &[ty], &[], Code::new().global_get(g));
    if mutable && ty == I32 {
        m.export_func(
            "bump",
            &[],
            &[],
            &[],
            Code::new()
                .global_get(g)
                .i32(1)
                .op(op::I32_ADD)
                .global_set(g),
        );
    }
    m.export("g", 3, g);
    m.build()
}

fn instantiate_with(bytes: &[u8], global: &Global) -> Instance {
    let mut imports = Imports::new();
    imports.global("env", "g", global);
    Instance::with_imports(bytes, imports).unwrap()
}

#[test]
fn immutable_globals_take_plain_values_of_each_type() {
    for (ty, value) in [
        (I32, Value::I32(-7)),
        (I64, Value::I64(i64::MIN)),
        (F32, Value::F32(1.5)),
        (F64, Value::F64(-0.0)),
    ] {
        let mut imports = Imports::new();
        imports.global_value("env", "g", value);
        let mut instance = Instance::with_imports(&global_module(ty, false), imports).unwrap();
        assert_eq!(instance.call("get", &[]).unwrap(), vec![value]);
        match (instance.global("g").unwrap(), value) {
            (Value::F64(a), Value::F64(b)) => assert_eq!(a.to_bits(), b.to_bits()),
            (a, b) => assert_eq!(a, b),
        }
    }
}

#[test]
fn an_immutable_global_object_is_shared_not_copied() {
    let global = Global::new(Value::I64(5), false);
    let mut instance = instantiate_with(&global_module(I64, false), &global);
    assert_eq!(instance.call("get", &[]).unwrap(), vec![Value::I64(5)]);
    // The instance's export is the same object.
    let exported = instance.exported_global("g").unwrap();
    assert!(exported.same(&global));
    assert!(!exported.is_mutable());
    assert_eq!(exported.ty(), ValueType::I64);
    // An immutable global cannot be set by the host either.
    assert_eq!(global.set(Value::I64(6)), Err(GlobalError::Immutable));
    assert_eq!(global.get(), Value::I64(5));
}

#[test]
fn a_plain_value_is_a_copy() {
    let mut m = Module::new();
    let g = m.import_global("env", "g", I32, false);
    m.export_func("get", &[], &[I32], &[], Code::new().global_get(g));
    m.export("g", 3, g);
    let bytes = m.build();
    let mut imports = Imports::new();
    imports.global_value("env", "g", Value::I32(9));
    let instance = Instance::with_imports(&bytes, imports).unwrap();
    // The exported global is a fresh object holding the copy.
    let exported = instance.exported_global("g").unwrap();
    assert_eq!(exported.get(), Value::I32(9));
}

#[test]
fn mutable_globals_alias_with_the_host() {
    let global = Global::new(Value::I32(10), true);
    let mut instance = instantiate_with(&global_module(I32, true), &global);
    instance.call("bump", &[]).unwrap();
    instance.call("bump", &[]).unwrap();
    assert_eq!(global.get(), Value::I32(12));
    global.set(Value::I32(100)).unwrap();
    assert_eq!(instance.call("get", &[]).unwrap(), vec![Value::I32(100)]);
    assert_eq!(instance.global("g"), Some(Value::I32(100)));
    assert_eq!(global.set(Value::I64(1)), Err(GlobalError::Type));
    assert_eq!(global.get(), Value::I32(100));
}

#[test]
fn two_instances_share_a_mutable_global() {
    let global = Global::new(Value::I32(0), true);
    let bytes = global_module(I32, true);
    let mut first = instantiate_with(&bytes, &global);
    let mut second = instantiate_with(&bytes, &global);
    first.call("bump", &[]).unwrap();
    second.call("bump", &[]).unwrap();
    first.call("bump", &[]).unwrap();
    assert_eq!(global.get(), Value::I32(3));
    assert_eq!(second.call("get", &[]).unwrap(), vec![Value::I32(3)]);
}

#[test]
fn a_global_defined_by_one_module_can_be_imported_by_another() {
    let mut definer = Module::new();
    let g = definer.global(I32, true, Code::new().i32(41));
    definer.export("counter", 3, g);
    definer.export_func(
        "bump",
        &[],
        &[],
        &[],
        Code::new()
            .global_get(g)
            .i32(1)
            .op(op::I32_ADD)
            .global_set(g),
    );
    let mut definer = Instance::new(&definer.build()).unwrap();
    let counter = definer.exported_global("counter").unwrap();
    assert!(counter.is_mutable());
    let mut user = instantiate_with(&global_module(I32, true), &counter);
    user.call("bump", &[]).unwrap();
    assert_eq!(definer.global("counter"), Some(Value::I32(42)));
    definer.call("bump", &[]).unwrap();
    assert_eq!(user.call("get", &[]).unwrap(), vec![Value::I32(43)]);
}

#[test]
fn global_link_checks_match_the_engines_order_and_messages() {
    let object = |ty: ValueType, mutable: bool| {
        let value = match ty {
            ValueType::I32 => Value::I32(0),
            ValueType::I64 => Value::I64(0),
            ValueType::F32 => Value::F32(0.0),
            _ => Value::F64(0.0),
        };
        Global::new(value, mutable)
    };
    // (module type, module mutable, supplied) -> message
    let bytes_for = |ty, mutable| global_module(ty, mutable);
    let attempt = |ty: u8, mutable: bool, supply: &dyn Fn(&mut Imports)| {
        let mut imports = Imports::new();
        supply(&mut imports);
        link_error(Instance::with_imports(&bytes_for(ty, mutable), imports))
    };

    // A mutable import needs a global object of the same type and mutability.
    let e = attempt(I32, true, &|i| {
        i.global_value("env", "g", Value::I32(0));
    });
    assert_eq!(e.kind, LinkErrorKind::Global);
    assert_eq!(
        e.message,
        "imported global env:g must be a WebAssembly.Global object since it is mutable"
    );
    let e = attempt(I32, true, &|i| {
        i.module("env");
    });
    assert_eq!(
        e.message,
        "imported global env:g must be a WebAssembly.Global object since it is mutable"
    );
    let e = attempt(I32, true, &|i| {
        i.global("env", "g", &object(ValueType::F32, true));
    });
    assert_eq!(e.message, "imported global env:g must be a same type");
    let e = attempt(I32, true, &|i| {
        i.global("env", "g", &object(ValueType::I32, false));
    });
    assert_eq!(e.message, "imported global env:g must be a same mutability");

    // An immutable import takes an immutable object or a plain value.
    let e = attempt(F64, false, &|i| {
        i.global("env", "g", &object(ValueType::F32, false));
    });
    assert_eq!(e.message, "imported global env:g must be a same type");
    let e = attempt(F64, false, &|i| {
        i.global("env", "g", &object(ValueType::F64, true));
    });
    assert_eq!(e.message, "imported global env:g must be a same mutability");
    let e = attempt(I64, false, &|i| {
        i.global_value("env", "g", Value::I32(1));
    });
    assert_eq!(e.message, "imported global env:g must be a BigInt");
    let e = attempt(I32, false, &|i| {
        i.global_value("env", "g", Value::I64(1));
    });
    assert_eq!(e.message, "imported global env:g must be a number");
    let e = attempt(I32, false, &|i| {
        i.module("env");
    });
    assert_eq!(e.message, "imported global env:g must be a number");
    let e = attempt(I64, false, &|i| {
        i.module("env");
    });
    assert_eq!(e.message, "imported global env:g must be a BigInt");
    // A function or memory under the name is not a global.
    let e = attempt(I32, false, &|i| {
        i.function("env", "g", HostFunction::new(&[], &[], |_, _| Ok(vec![])));
    });
    assert_eq!(e.message, "imported global env:g must be a number");
    let e = attempt(I32, false, &|i| {
        i.memory("env", "g", &Memory::new(1, None).unwrap());
    });
    assert_eq!(e.message, "imported global env:g must be a number");

    // A missing module is the engine's TypeError, not a link failure.
    let e = attempt(I32, false, &|_| {});
    assert_eq!(e.kind, LinkErrorKind::MissingModule);
    assert_eq!(e.message, "import env:g must be an object");
}

#[test]
fn a_plain_value_of_another_numeric_type_is_refused() {
    let e = link_error({
        let mut imports = Imports::new();
        imports.global_value("env", "g", Value::F64(1.0));
        Instance::with_imports(&global_module(I32, false), imports)
    });
    assert_eq!(e.message, "imported global env:g must be a same type");
}

#[test]
fn imported_globals_with_reference_types_are_refused() {
    let mut m = Module::new();
    m.import_global("env", "g", 0x70, false);
    m.export_func("f", &[], &[], &[], Code::new());
    let mut imports = Imports::new();
    imports.module("env");
    match Instance::with_imports(&m.build(), imports) {
        Err(InstantiateError::Unsupported(what)) => assert!(what.contains("reference"), "{what}"),
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn imported_globals_come_first_in_the_index_space() {
    let mut m = Module::new();
    let a = m.import_global("env", "a", I32, false);
    let b = m.import_global("env", "b", I32, true);
    let own = m.global(I32, false, Code::new().global_get(a));
    assert_eq!((a, b, own), (0, 1, 2));
    m.export_func(
        "sum",
        &[],
        &[I32],
        &[],
        Code::new()
            .global_get(a)
            .global_get(b)
            .op(op::I32_ADD)
            .global_get(own)
            .op(op::I32_ADD),
    );
    m.export("own", 3, own);
    let bytes = m.build();
    let b_object = Global::new(Value::I32(20), true);
    let mut imports = Imports::new();
    imports
        .global_value("env", "a", Value::I32(3))
        .global("env", "b", &b_object);
    let mut instance = Instance::with_imports(&bytes, imports).unwrap();
    // The initialiser of an own global read an imported one.
    assert_eq!(instance.global("own"), Some(Value::I32(3)));
    assert_eq!(instance.call("sum", &[]).unwrap(), vec![Value::I32(26)]);
    b_object.set(Value::I32(0)).unwrap();
    assert_eq!(instance.call("sum", &[]).unwrap(), vec![Value::I32(6)]);
}

#[test]
fn an_imported_global_is_a_data_segment_offset() {
    let mut m = Module::new();
    let base = m.import_global("env", "base", I32, false);
    m.import_memory("env", "mem", 1);
    m.data_at_global(base, b"hi");
    m.export_func("noop", &[], &[], &[], Code::new());
    let bytes = m.build();
    let memory = Memory::new(1, None).unwrap();
    let mut imports = Imports::new();
    imports
        .global_value("env", "base", Value::I32(100))
        .memory("env", "mem", &memory);
    Instance::with_imports(&bytes, imports).unwrap();
    assert_eq!(memory.read(98, 6).unwrap(), vec![0, 0, b'h', b'i', 0, 0]);
}

// ----- memory -----

/// A module importing `env.mem` (with the given limits) and exporting loads,
/// stores, size and grow.
fn memory_module(min: u32, max: Option<u32>) -> Vec<u8> {
    let mut m = Module::new();
    m.import_memory_limits("env", "mem", min, max);
    m.export_func(
        "load",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).mem(op::I32_LOAD8_U, 0, 0),
    );
    m.export_func(
        "store",
        &[I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).mem(op::I32_STORE8, 0, 0),
    );
    m.export_func("size", &[], &[I32], &[], Code::new().memory_size());
    m.export_func(
        "grow",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).memory_grow(),
    );
    m.export("mem", 2, 0);
    m.build()
}

fn instantiate_memory(bytes: &[u8], memory: &Memory) -> Instance {
    let mut imports = Imports::new();
    imports.memory("env", "mem", memory);
    Instance::with_imports(bytes, imports).unwrap()
}

#[test]
fn memory_is_shared_in_both_directions() {
    let memory = Memory::new(1, Some(4)).unwrap();
    let mut instance = instantiate_memory(&memory_module(1, Some(4)), &memory);
    assert!(memory.write(10, &[1, 2, 3]));
    assert_eq!(
        instance.call("load", &[Value::I32(11)]).unwrap(),
        vec![Value::I32(2)]
    );
    instance
        .call("store", &[Value::I32(12), Value::I32(0xee)])
        .unwrap();
    assert_eq!(memory.read(10, 3).unwrap(), vec![1, 2, 0xee]);
    assert!(instance.exported_memory("mem").unwrap().same(&memory));
    assert_eq!(instance.memory("mem").unwrap()[12], 0xee);
}

#[test]
fn growth_is_visible_on_both_sides() {
    let memory = Memory::new(1, Some(4)).unwrap();
    let mut instance = instantiate_memory(&memory_module(1, Some(4)), &memory);
    assert_eq!(
        instance.call("grow", &[Value::I32(1)]).unwrap(),
        vec![Value::I32(1)]
    );
    assert_eq!(memory.pages(), 2);
    assert_eq!(memory.grow(1), Some(2));
    assert_eq!(instance.call("size", &[]).unwrap(), vec![Value::I32(3)]);
    // The memory's own maximum stops both.
    assert_eq!(memory.grow(2), None);
    assert_eq!(
        instance.call("grow", &[Value::I32(2)]).unwrap(),
        vec![Value::I32(-1)]
    );
    assert_eq!(
        instance.call("grow", &[Value::I32(1)]).unwrap(),
        vec![Value::I32(3)]
    );
    assert_eq!(memory.pages(), 4);
    // Data survives growth.
    assert!(memory.write(5, &[7]));
    memory.grow(0);
    assert_eq!(memory.read(5, 1).unwrap(), vec![7]);
    // A load past the old end works after growth and traps before.
    assert_eq!(
        instance.call("load", &[Value::I32(4 * 65536)]),
        Err(CallError::Trap(Trap::OutOfBoundsMemory))
    );
    assert_eq!(
        instance.call("load", &[Value::I32(4 * 65536 - 1)]).unwrap(),
        vec![Value::I32(0)]
    );
}

#[test]
fn growth_without_a_maximum_is_bounded_by_the_instances_limit() {
    let memory = Memory::new(1, None).unwrap();
    let limits = Limits {
        max_memory_pages: 3,
        ..Limits::default()
    };
    let mut imports = Imports::new();
    imports.memory("env", "mem", &memory);
    let mut instance =
        Instance::with_imports_and_limits(&memory_module(1, None), imports, limits).unwrap();
    assert_eq!(
        instance.call("grow", &[Value::I32(2)]).unwrap(),
        vec![Value::I32(1)]
    );
    assert_eq!(
        instance.call("grow", &[Value::I32(1)]).unwrap(),
        vec![Value::I32(-1)]
    );
    // The limit bounds what the instance does; the host's own handle is not
    // bound by it.
    assert_eq!(memory.grow(1), Some(3));
    assert_eq!(instance.call("size", &[]).unwrap(), vec![Value::I32(4)]);
}

#[test]
fn memory_link_checks_match_the_engines_messages() {
    let attempt = |declared: (u32, Option<u32>), supply: &dyn Fn(&mut Imports)| {
        let mut imports = Imports::new();
        supply(&mut imports);
        link_error(Instance::with_imports(
            &memory_module(declared.0, declared.1),
            imports,
        ))
    };
    let with = |memory: Memory| {
        move |i: &mut Imports| {
            i.memory("env", "mem", &memory);
        }
    };

    // Too small for the declared initial size.
    let e = attempt((2, None), &with(Memory::new(1, None).unwrap()));
    assert_eq!(e.kind, LinkErrorKind::Memory);
    assert_eq!(
        e.message,
        "Memory import env:mem provided a 'size' that is smaller than the module's declared 'initial' import memory size"
    );
    // The size is the current size, so a grown memory satisfies it.
    let grown = Memory::new(1, None).unwrap();
    grown.grow(1).unwrap();
    let mut imports = Imports::new();
    imports.memory("env", "mem", &grown);
    Instance::with_imports(&memory_module(2, None), imports).unwrap();

    // A declared maximum needs a maximum no larger.
    let e = attempt((1, Some(3)), &with(Memory::new(1, None).unwrap()));
    assert_eq!(
        e.message,
        "Memory import env:mem did not have a 'maximum' but the module requires that it does"
    );
    let e = attempt((1, Some(3)), &with(Memory::new(1, Some(4)).unwrap()));
    assert_eq!(
        e.message,
        "Memory import env:mem provided a 'maximum' that is larger than the module's declared 'maximum' import memory size"
    );
    let mut imports = Imports::new();
    imports.memory("env", "mem", &Memory::new(1, Some(3)).unwrap());
    Instance::with_imports(&memory_module(1, Some(3)), imports).unwrap();
    let mut imports = Imports::new();
    imports.memory("env", "mem", &Memory::new(1, Some(2)).unwrap());
    Instance::with_imports(&memory_module(1, Some(3)), imports).unwrap();
    // A memory with a maximum satisfies a module that declares none.
    let mut imports = Imports::new();
    imports.memory("env", "mem", &Memory::new(1, Some(9)).unwrap());
    Instance::with_imports(&memory_module(1, None), imports).unwrap();
    // The initial size is checked before the maximum.
    let e = attempt((2, Some(3)), &with(Memory::new(1, Some(9)).unwrap()));
    assert!(e.message.contains("'size'"), "{e}");

    // Not a memory.
    let e = attempt((1, None), &|i| {
        i.global_value("env", "mem", Value::I32(1));
    });
    assert_eq!(
        e.message,
        "Memory import env:mem is not an instance of WebAssembly.Memory"
    );
    let e = attempt((1, None), &|i| {
        i.module("env");
    });
    assert_eq!(
        e.message,
        "Memory import env:mem is not an instance of WebAssembly.Memory"
    );
    let e = attempt((1, None), &|_| {});
    assert_eq!(e.kind, LinkErrorKind::MissingModule);
    assert_eq!(e.message, "import env:mem must be an object");
}

#[test]
fn memory_limits_are_checked_when_a_memory_is_made() {
    assert_eq!(
        Memory::new(3, Some(2)).err(),
        Some(MemoryError::InvalidLimits)
    );
    assert_eq!(
        Memory::new(65537, None).err(),
        Some(MemoryError::InvalidLimits)
    );
    assert_eq!(
        Memory::new(0, Some(65537)).err(),
        Some(MemoryError::InvalidLimits)
    );
    let memory = Memory::new(0, Some(0)).unwrap();
    assert!(memory.is_empty());
    assert_eq!(memory.grow(0), Some(0));
    assert_eq!(memory.grow(1), None);
    assert!(!memory.write(0, &[1]));
    assert!(memory.write(0, &[]));
    assert_eq!(memory.read(0, 0), Some(Vec::new()));
    assert_eq!(memory.read(usize::MAX, 2), None);
}

#[test]
fn data_segments_write_into_the_imported_memory() {
    let mut m = Module::new();
    m.import_memory_limits("env", "mem", 1, None);
    m.data(8, b"abc");
    m.export_func("noop", &[], &[], &[], Code::new());
    let bytes = m.build();
    let memory = Memory::new(1, None).unwrap();
    assert!(memory.write(0, &[9; 16]));
    instantiate_memory_plain(&bytes, &memory);
    assert_eq!(
        memory.read(6, 7).unwrap(),
        vec![9, 9, b'a', b'b', b'c', 9, 9]
    );
}

fn instantiate_memory_plain(bytes: &[u8], memory: &Memory) -> Instance {
    instantiate_memory(bytes, memory)
}

#[test]
fn a_failing_data_segment_leaves_earlier_writes_in_the_host_memory() {
    let mut m = Module::new();
    m.import_memory_limits("env", "mem", 1, None);
    m.data(0, b"first");
    m.data(65534, b"abcd");
    m.data(100, b"never");
    m.export_func("noop", &[], &[], &[], Code::new());
    let bytes = m.build();
    let memory = Memory::new(1, None).unwrap();
    let mut imports = Imports::new();
    imports.memory("env", "mem", &memory);
    match Instance::with_imports(&bytes, imports) {
        Err(InstantiateError::Segment(message)) => assert_eq!(
            message,
            "Invalid data segment initialization: segment of 4 bytes memory of 65536 bytes, at offset 65534, segment writes outside of memory"
        ),
        other => panic!("{:?}", other.err()),
    }
    assert_eq!(memory.read(0, 5).unwrap(), b"first".to_vec());
    assert_eq!(memory.read(100, 5).unwrap(), vec![0; 5]);
}

#[test]
fn a_data_segment_is_checked_against_the_hosts_current_size() {
    let mut m = Module::new();
    m.import_memory_limits("env", "mem", 1, None);
    m.data(65536, b"x");
    m.export_func("noop", &[], &[], &[], Code::new());
    let bytes = m.build();
    let memory = Memory::new(1, None).unwrap();
    let mut imports = Imports::new();
    imports.memory("env", "mem", &memory);
    assert!(matches!(
        Instance::with_imports(&bytes, imports),
        Err(InstantiateError::Segment(_))
    ));
    // After the host grew it, the same module instantiates.
    memory.grow(1).unwrap();
    instantiate_memory(&bytes, &memory);
    assert_eq!(memory.read(65536, 1).unwrap(), b"x".to_vec());
}

#[test]
fn a_start_function_leaves_its_effects_when_it_traps() {
    let mut m = Module::new();
    let g = m.import_global("env", "g", I32, true);
    m.import_memory_limits("env", "mem", 1, None);
    let start = m.export_func(
        "start",
        &[],
        &[],
        &[],
        Code::new()
            .i32(0)
            .i32(0x55)
            .mem(op::I32_STORE8, 0, 0)
            .i32(77)
            .global_set(g)
            .op(op::UNREACHABLE),
    );
    m.start(start);
    let bytes = m.build();
    let global = Global::new(Value::I32(0), true);
    let memory = Memory::new(1, None).unwrap();
    let mut imports = Imports::new();
    imports
        .global("env", "g", &global)
        .memory("env", "mem", &memory);
    assert!(matches!(
        Instance::with_imports(&bytes, imports),
        Err(InstantiateError::Start(Trap::Unreachable))
    ));
    assert_eq!(global.get(), Value::I32(77));
    assert_eq!(memory.read(0, 1).unwrap(), vec![0x55]);
}

#[test]
fn a_host_function_sees_the_instances_writes_through_the_shared_handle() {
    let mut m = Module::new();
    let t = m.ty(&[], &[I32]);
    let probe = m.import_func("env", "probe", t);
    m.import_memory_limits("env", "mem", 1, None);
    m.export_func(
        "run",
        &[],
        &[I32],
        &[],
        Code::new()
            .i32(4)
            .i32(0x21)
            .mem(op::I32_STORE8, 0, 0)
            .call(probe)
            .i32(4)
            .mem(op::I32_LOAD8_U, 0, 0)
            .op(op::I32_ADD),
    );
    let bytes = m.build();
    let memory = Memory::new(1, None).unwrap();
    let handle = memory.clone();
    let mut imports = Imports::new();
    imports.memory("env", "mem", &memory);
    imports.function(
        "env",
        "probe",
        HostFunction::new(&[], &[ValueType::I32], move |caller, _| {
            assert!(caller.memory().same(&handle));
            let seen = i32::from(handle.read(4, 1).unwrap()[0]);
            // The host writes; the instance reads it after the call.
            assert!(caller.memory().write(4, &[0x30]));
            assert_eq!(caller.memory().pages(), 1);
            Ok(vec![Value::I32(seen)])
        }),
    );
    let mut instance = Instance::with_imports(&bytes, imports).unwrap();
    assert_eq!(
        instance.call("run", &[]).unwrap(),
        vec![Value::I32(0x21 + 0x30)]
    );
}

#[test]
fn a_host_function_can_grow_the_shared_memory_during_a_call() {
    let mut m = Module::new();
    let t = m.ty(&[], &[]);
    let hook = m.import_func("env", "hook", t);
    m.import_memory_limits("env", "mem", 1, Some(3));
    m.export_func(
        "run",
        &[],
        &[I32],
        &[],
        Code::new()
            .memory_size()
            .call(hook)
            .memory_size()
            .op(op::I32_ADD),
    );
    let bytes = m.build();
    let memory = Memory::new(1, Some(3)).unwrap();
    let mut imports = Imports::new();
    imports.memory("env", "mem", &memory);
    imports.function(
        "env",
        "hook",
        HostFunction::new(&[], &[], |caller, _| {
            assert_eq!(caller.memory().grow(1), Some(1));
            Ok(vec![])
        }),
    );
    let mut instance = Instance::with_imports(&bytes, imports).unwrap();
    assert_eq!(instance.call("run", &[]).unwrap(), vec![Value::I32(3)]);
    assert_eq!(memory.pages(), 2);
}

#[test]
fn bulk_memory_operations_work_on_the_imported_memory() {
    let mut m = Module::new();
    m.import_memory_limits("env", "mem", 1, None);
    m.passive(b"wxyz");
    m.data_count = Some(1);
    m.export_func(
        "init",
        &[],
        &[],
        &[],
        Code::new()
            .i32(20)
            .i32(1)
            .i32(2)
            .memory_init(0)
            .i32(30)
            .i32(20)
            .i32(2)
            .memory_copy()
            .i32(40)
            .i32(0x7f)
            .i32(3)
            .memory_fill(),
    );
    let bytes = m.build();
    let memory = Memory::new(1, None).unwrap();
    let mut instance = instantiate_memory(&bytes, &memory);
    instance.call("init", &[]).unwrap();
    assert_eq!(memory.read(20, 2).unwrap(), b"xy".to_vec());
    assert_eq!(memory.read(30, 2).unwrap(), b"xy".to_vec());
    assert_eq!(memory.read(40, 4).unwrap(), vec![0x7f, 0x7f, 0x7f, 0]);
}

#[test]
fn two_instances_share_one_memory_and_a_reexported_memory() {
    let bytes = memory_module(1, None);
    let memory = Memory::new(1, None).unwrap();
    let mut first = instantiate_memory(&bytes, &memory);
    let reexported = first.exported_memory("mem").unwrap();
    let mut second = instantiate_memory(&bytes, &reexported);
    first
        .call("store", &[Value::I32(1), Value::I32(5)])
        .unwrap();
    assert_eq!(
        second.call("load", &[Value::I32(1)]).unwrap(),
        vec![Value::I32(5)]
    );
    second.call("grow", &[Value::I32(2)]).unwrap();
    assert_eq!(first.call("size", &[]).unwrap(), vec![Value::I32(3)]);
    assert_eq!(memory.pages(), 3);
}

#[test]
fn a_memory_defined_by_a_module_can_be_imported_by_another() {
    let mut definer = Module::new();
    definer.memory(1, Some(2));
    definer.export("mem", 2, 0);
    definer.data(0, b"ok");
    let definer = Instance::new(&definer.build()).unwrap();
    let memory = definer.exported_memory("mem").unwrap();
    assert_eq!(memory.maximum(), Some(2));
    assert_eq!(memory.read(0, 2).unwrap(), b"ok".to_vec());
    let mut user = instantiate_memory(&memory_module(1, Some(2)), &memory);
    user.call("store", &[Value::I32(0), Value::I32(b'O' as i32)])
        .unwrap();
    assert_eq!(&definer.memory("mem").unwrap()[..2], b"Ok");
}

#[test]
fn a_module_with_no_memory_has_none_to_export() {
    let mut m = Module::new();
    m.export_func("f", &[], &[], &[], Code::new());
    let instance = Instance::new(&m.build()).unwrap();
    assert!(instance.exported_memory("f").is_none());
    assert!(instance.exported_global("f").is_none());
    assert!(instance.exported_memory("missing").is_none());
}

#[test]
fn imports_link_in_the_modules_order_across_kinds() {
    let mut m = Module::new();
    m.import_memory_limits("env", "mem", 1, None);
    m.import_global("env", "g", I32, false);
    m.export_func("noop", &[], &[], &[], Code::new());
    let bytes = m.build();
    // Both are wrong; the memory comes first.
    let mut imports = Imports::new();
    imports.module("env");
    let e = link_error(Instance::with_imports(&bytes, imports));
    assert_eq!(e.kind, LinkErrorKind::Memory);
    // With the memory right, the global is reported.
    let mut imports = Imports::new();
    imports.memory("env", "mem", &Memory::new(1, None).unwrap());
    let e = link_error(Instance::with_imports(&bytes, imports));
    assert_eq!(e.kind, LinkErrorKind::Global);
    // A failed link does not touch anything the host gave.
    let memory = Memory::new(1, None).unwrap();
    assert!(memory.write(0, &[1]));
    let mut imports = Imports::new();
    imports.memory("env", "mem", &memory);
    assert!(Instance::with_imports(&bytes, imports).is_err());
    assert_eq!(memory.read(0, 1).unwrap(), vec![1]);
}

#[test]
fn instance_new_still_refuses_imports_of_every_kind() {
    let mut m = Module::new();
    m.import_memory_limits("env", "mem", 1, None);
    m.export_func("noop", &[], &[], &[], Code::new());
    assert!(matches!(
        Instance::new(&m.build()),
        Err(InstantiateError::Unsupported(_))
    ));
    let mut m = Module::new();
    m.import_global("env", "g", I32, false);
    m.export_func("noop", &[], &[], &[], Code::new());
    assert!(matches!(
        Instance::new(&m.build()),
        Err(InstantiateError::Unsupported(_))
    ));
}

#[test]
fn an_imported_memory_alongside_a_defined_one_is_refused() {
    let mut m = Module::new();
    m.import_memory_limits("env", "mem", 1, None);
    m.memory(1, None);
    m.export_func("noop", &[], &[], &[], Code::new());
    let mut imports = Imports::new();
    imports.memory("env", "mem", &Memory::new(1, None).unwrap());
    match Instance::with_imports(&m.build(), imports) {
        Err(InstantiateError::Unsupported(what)) => assert!(what.contains("memory"), "{what}"),
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn a_held_guard_makes_a_nested_access_fail_instead_of_panicking() {
    let memory = Memory::new(1, None).unwrap();
    let mut instance = instantiate_memory(&memory_module(1, None), &memory);
    let guard = memory.bytes().unwrap();
    // While the read guard is out, the instance cannot write; it reports the
    // inconsistency rather than panicking, and the host's own write fails.
    assert!(!memory.write(0, &[1]));
    assert_eq!(
        instance.call("store", &[Value::I32(0), Value::I32(1)]),
        Err(CallError::Trap(Trap::Inconsistent))
    );
    drop(guard);
    assert!(memory.write(0, &[1]));
}

#[test]
fn global_value_types_round_trip_through_objects() {
    for ty in [I32, I64, F32, F64] {
        let wanted = value_type(ty);
        let value = match ty {
            I32 => Value::I32(1),
            I64 => Value::I64(2),
            F32 => Value::F32(3.0),
            _ => Value::F64(4.0),
        };
        let global = Global::new(value, true);
        assert_eq!(global.ty(), wanted);
        let mut instance = instantiate_with(&global_module(ty, true), &global);
        assert_eq!(instance.call("get", &[]).unwrap(), vec![value]);
    }
}
