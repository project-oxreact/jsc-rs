// SPDX-License-Identifier: BSD-3-Clause
//! Tests of host function imports.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::builder::{Code, EXTERNREF, F32, F64, I32, I64, Module, VOID, op};
use super::*;

type Log = Rc<RefCell<Vec<String>>>;

fn log() -> Log {
    Rc::new(RefCell::new(Vec::new()))
}

fn entries(log: &Log) -> Vec<String> {
    log.borrow().clone()
}

fn ty(byte: u8) -> ValueType {
    match byte {
        I32 => ValueType::I32,
        I64 => ValueType::I64,
        F32 => ValueType::F32,
        _ => ValueType::F64,
    }
}

fn types(bytes: &[u8]) -> Vec<ValueType> {
    bytes.iter().map(|&b| ty(b)).collect()
}

/// A host function that records `name(args)` in `log` and returns `results`.
fn recording(log: &Log, name: &'static str, params: &[u8], results: Vec<Value>) -> HostFunction {
    let log = Rc::clone(log);
    let result_types: Vec<ValueType> = results.iter().map(|v| v.ty()).collect();
    let _ = &result_types;
    HostFunction::new(&types(params), &result_types, move |_, args| {
        log.borrow_mut().push(format!("{name}{args:?}"));
        Ok(results.clone())
    })
}

fn call(instance: &mut Instance, name: &str, args: &[Value]) -> Result<Vec<Value>, CallError> {
    instance.call(name, args)
}

fn ok(values: &[Value]) -> Result<Vec<Value>, CallError> {
    Ok(values.to_vec())
}

// ----- linking -----

#[test]
fn new_still_refuses_a_module_with_imports() {
    let mut m = Module::new();
    let t = m.ty(&[], &[]);
    m.import_func("env", "f", t);
    m.export_func("g", &[], &[], &[], Code::new());
    match Instance::new(&m.build()) {
        Err(InstantiateError::Unsupported(what)) => {
            assert_eq!(what, "imports: the module must be import-free");
        }
        other => panic!("{:?}", other.err()),
    }
    // And an import-free module behaves the same with an empty `Imports`.
    let mut m = Module::new();
    m.export_func("one", &[], &[I32], &[], Code::new().i32(1));
    let mut with = Instance::with_imports(&m.build(), Imports::new()).unwrap();
    let mut without = Instance::new(&m.build()).unwrap();
    assert_eq!(call(&mut with, "one", &[]), call(&mut without, "one", &[]));
}

fn importing(import_module: &str, import_name: &str, params: &[u8], results: &[u8]) -> Vec<u8> {
    let mut m = Module::new();
    let t = m.ty(params, results);
    m.import_func(import_module, import_name, t);
    m.export_func("g", &[], &[], &[], Code::new());
    m.build()
}

fn link_error(bytes: &[u8], imports: Imports) -> LinkError {
    match Instance::with_imports(bytes, imports) {
        Err(InstantiateError::Link(error)) => error,
        other => panic!("expected a link error, got {:?}", other.err()),
    }
}

#[test]
fn a_missing_module_or_function_is_a_link_error_in_the_engines_words() {
    let bytes = importing("env", "f", &[I32], &[I32]);
    let error = link_error(&bytes, Imports::new());
    assert_eq!(error.kind, LinkErrorKind::MissingModule);
    assert_eq!(error.message, "import env:f must be an object");

    let mut imports = Imports::new();
    imports.module("env");
    let error = link_error(&bytes, imports);
    assert_eq!(error.kind, LinkErrorKind::MissingFunction);
    assert_eq!(error.message, "import function env:f must be callable");

    // A function under another name, or in another module, does not help.
    let other = || HostFunction::new(&[ValueType::I32], &[ValueType::I32], |_, a| Ok(a.to_vec()));
    let mut imports = Imports::new();
    imports.function("env", "g", other());
    assert_eq!(
        link_error(&bytes, imports).kind,
        LinkErrorKind::MissingFunction
    );
    let mut imports = Imports::new();
    imports.function("other", "f", other());
    assert_eq!(
        link_error(&bytes, imports).kind,
        LinkErrorKind::MissingModule
    );

    let mut imports = Imports::new();
    imports.function("env", "f", other());
    assert!(Instance::with_imports(&bytes, imports).is_ok());
}

#[test]
fn imports_are_linked_in_the_modules_order() {
    let mut m = Module::new();
    let t = m.ty(&[], &[]);
    m.import_func("a", "first", t);
    m.import_func("b", "second", t);
    m.import_func("c", "third", t);
    m.export_func("g", &[], &[], &[], Code::new());
    let bytes = m.build();
    let unit = || HostFunction::new(&[], &[], |_, _| Ok(vec![]));
    let mut imports = Imports::new();
    imports.function("a", "first", unit());
    let error = link_error(&bytes, imports);
    assert_eq!(error.message, "import b:second must be an object");
    let mut imports = Imports::new();
    imports.function("a", "first", unit());
    imports.module("b");
    imports.function("c", "third", unit());
    assert_eq!(
        link_error(&bytes, imports).message,
        "import function b:second must be callable"
    );
}

#[test]
fn a_host_function_must_have_the_imported_signature() {
    let bytes = importing("env", "f", &[I32, I64], &[F64]);
    let attempt = |params: &[ValueType], results: &[ValueType]| {
        let mut imports = Imports::new();
        imports.function(
            "env",
            "f",
            HostFunction::new(params, results, |_, _| Ok(vec![Value::F64(0.0)])),
        );
        Instance::with_imports(&bytes, imports)
    };
    assert!(attempt(&[ValueType::I32, ValueType::I64], &[ValueType::F64]).is_ok());
    for (params, results) in [
        (vec![ValueType::I32], vec![ValueType::F64]),
        (vec![ValueType::I32, ValueType::I32], vec![ValueType::F64]),
        (vec![ValueType::I32, ValueType::I64], vec![ValueType::F32]),
        (vec![ValueType::I32, ValueType::I64], vec![]),
        (vec![ValueType::I64, ValueType::I32], vec![ValueType::F64]),
    ] {
        match attempt(&params, &results) {
            Err(InstantiateError::Link(error)) => {
                assert_eq!(error.kind, LinkErrorKind::Signature);
                assert!(error.message.contains("import #0 env:f"), "{error}");
                assert!(error.message.contains("(i32, i64) -> (f64)"), "{error}");
            }
            other => panic!("{:?}", other.err()),
        }
    }
}

#[test]
fn imported_funcref_tables_are_refused_after_the_link_checks() {
    // An entry of a `funcref` table is an index into one instance's functions,
    // so the executor does not share one, even when the engine's checks pass.
    let mut m = Module::new();
    m.import_table("env", "table", 1);
    m.export_func("g", &[], &[], &[], Code::new());
    let table = Table::new(RefType::FuncRef, 2, None, 10, Value::FuncRef(None)).unwrap();
    let mut imports = Imports::new();
    imports.table("env", "table", &table);
    match Instance::with_imports(&m.build(), imports) {
        Err(InstantiateError::Unsupported(what)) => assert!(what.contains("funcref"), "{what}"),
        other => panic!("{:?}", other.err()),
    }
    // A module that wants an `externref` table is told the type is wrong first.
    let mut m = Module::new();
    m.import_table_of("env", "table", EXTERNREF, 1, None);
    m.export_func("g", &[], &[], &[], Code::new());
    let mut imports = Imports::new();
    imports.table("env", "table", &table);
    match Instance::with_imports(&m.build(), imports) {
        Err(InstantiateError::Link(error)) => {
            assert_eq!(error.kind, LinkErrorKind::Table);
            assert_eq!(
                error.message,
                "Table import env:table provided a 'type' that is wrong"
            );
        }
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn imported_functions_with_reference_types_are_refused() {
    let mut m = Module::new();
    let t = m.ty(&[0x70], &[]);
    m.import_func("env", "f", t);
    m.export_func("g", &[], &[], &[], Code::new());
    let mut imports = Imports::new();
    imports.function("env", "f", HostFunction::new(&[], &[], |_, _| Ok(vec![])));
    match Instance::with_imports(&m.build(), imports) {
        Err(InstantiateError::Unsupported(what)) => assert!(what.contains("reference"), "{what}"),
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn extra_entries_are_ignored() {
    let bytes = importing("env", "f", &[], &[]);
    let mut imports = Imports::new();
    imports.function("env", "f", HostFunction::new(&[], &[], |_, _| Ok(vec![])));
    imports.function(
        "env",
        "unused",
        HostFunction::new(&[], &[], |_, _| Ok(vec![])),
    );
    imports.module("unrelated");
    assert!(Instance::with_imports(&bytes, imports).is_ok());
}

// ----- execution -----

/// A module that imports `env.log: (i32) -> ()` and exports `run(n)`, which
/// logs 100, then 0..n, then 200.
fn logging_module() -> Vec<u8> {
    let mut m = Module::new();
    let t = m.ty(&[I32], &[]);
    let log_fn = m.import_func("env", "log", t);
    m.export_func(
        "run",
        &[I32],
        &[],
        &[(1, I32)],
        Code::new()
            .i32(100)
            .call(log_fn)
            .block(
                VOID,
                Code::new().loop_(
                    VOID,
                    Code::new()
                        .get(1)
                        .get(0)
                        .op(op::I32_EQ)
                        .br_if(1)
                        .get(1)
                        .call(log_fn)
                        .get(1)
                        .i32(1)
                        .op(op::I32_ADD)
                        .set(1)
                        .br(0),
                ),
            )
            .i32(200)
            .call(log_fn),
    );
    m.build()
}

#[test]
fn host_functions_run_in_program_order_with_typed_arguments() {
    let seen = log();
    let mut imports = Imports::new();
    imports.function("env", "log", recording(&seen, "log", &[I32], vec![]));
    let mut instance = Instance::with_imports(&logging_module(), imports).unwrap();
    assert!(
        entries(&seen).is_empty(),
        "nothing runs before it is called"
    );
    assert_eq!(call(&mut instance, "run", &[Value::I32(3)]), ok(&[]));
    assert_eq!(
        entries(&seen),
        [
            "log[I32(100)]",
            "log[I32(0)]",
            "log[I32(1)]",
            "log[I32(2)]",
            "log[I32(200)]"
        ]
    );
    assert_eq!(call(&mut instance, "run", &[Value::I32(0)]), ok(&[]));
    assert_eq!(entries(&seen).len(), 7);
}

#[test]
fn arguments_arrive_in_declared_types_and_bits() {
    let mut m = Module::new();
    let t = m.ty(&[I32, I64, F32, F64], &[]);
    let sink = m.import_func("env", "sink", t);
    m.export_func(
        "pass",
        &[I32, I64, F32, F64],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).get(3).call(sink),
    );
    let seen: Rc<RefCell<Vec<Vec<Value>>>> = Rc::new(RefCell::new(Vec::new()));
    let seen_in_host = Rc::clone(&seen);
    let mut imports = Imports::new();
    imports.function(
        "env",
        "sink",
        HostFunction::new(&types(&[I32, I64, F32, F64]), &[], move |_, args| {
            seen_in_host.borrow_mut().push(args.to_vec());
            Ok(vec![])
        }),
    );
    let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
    let nan32 = f32::from_bits(0x7fa0_0001);
    let nan64 = f64::from_bits(0xfff8_0000_dead_beef);
    call(
        &mut instance,
        "pass",
        &[
            Value::I32(-1),
            Value::I64(i64::MIN),
            Value::F32(nan32),
            Value::F64(nan64),
        ],
    )
    .unwrap();
    let seen = seen.borrow();
    let bits: Vec<u64> = seen[0].iter().map(|v| v.bits()).collect();
    assert_eq!(
        bits,
        [
            0xffff_ffff,
            1 << 63,
            u64::from(nan32.to_bits()),
            nan64.to_bits()
        ]
    );
    assert_eq!(seen[0][0].ty(), ValueType::I32);
}

#[test]
fn host_state_persists_and_is_shared_by_repeated_imports() {
    // Two imports of the same name are one host function.
    let mut m = Module::new();
    let t = m.ty(&[], &[I32]);
    let a = m.import_func("env", "next", t);
    let b = m.import_func("env", "next", t);
    m.export_func("both", &[], &[I32, I32], &[], Code::new().call(a).call(b));
    let counter = Rc::new(Cell::new(0));
    let in_host = Rc::clone(&counter);
    let mut imports = Imports::new();
    imports.function(
        "env",
        "next",
        HostFunction::new(&[], &types(&[I32]), move |_, _| {
            in_host.set(in_host.get() + 1);
            Ok(vec![Value::I32(in_host.get())])
        }),
    );
    let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
    assert_eq!(
        call(&mut instance, "both", &[]),
        ok(&[Value::I32(1), Value::I32(2)])
    );
    assert_eq!(
        call(&mut instance, "both", &[]),
        ok(&[Value::I32(3), Value::I32(4)])
    );
    assert_eq!(counter.get(), 4);
}

#[test]
fn every_result_type_and_arity_comes_back() {
    let mut m = Module::new();
    let nothing = m.ty(&[], &[]);
    let one = m.ty(&[], &[I64]);
    let many = m.ty(&[], &[I32, F32, I64, F64]);
    let a = m.import_func("env", "nothing", nothing);
    let b = m.import_func("env", "one", one);
    let c = m.import_func("env", "many", many);
    m.export_func("nothing", &[], &[], &[], Code::new().call(a));
    m.export_func("one", &[], &[I64], &[], Code::new().call(b));
    m.export_func("many", &[], &[I32, F32, I64, F64], &[], Code::new().call(c));
    m.export_func(
        "sum",
        &[],
        &[I64],
        &[],
        Code::new()
            .call(c)
            .op(0x1a)
            .op(0x1a)
            .op(0x1a)
            .op(0x1a)
            .call(b)
            .call(b)
            .op(op::I64_ADD),
    );
    let mut imports = Imports::new();
    imports.function(
        "env",
        "nothing",
        HostFunction::new(&[], &[], |_, _| Ok(vec![])),
    );
    imports.function(
        "env",
        "one",
        HostFunction::new(&[], &types(&[I64]), |_, _| Ok(vec![Value::I64(-9)])),
    );
    imports.function(
        "env",
        "many",
        HostFunction::new(&[], &types(&[I32, F32, I64, F64]), |_, _| {
            Ok(vec![
                Value::I32(7),
                Value::F32(1.5),
                Value::I64(1 << 40),
                Value::F64(-0.25),
            ])
        }),
    );
    let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
    assert_eq!(call(&mut instance, "nothing", &[]), ok(&[]));
    assert_eq!(call(&mut instance, "one", &[]), ok(&[Value::I64(-9)]));
    assert_eq!(
        call(&mut instance, "many", &[]),
        ok(&[
            Value::I32(7),
            Value::F32(1.5),
            Value::I64(1 << 40),
            Value::F64(-0.25)
        ])
    );
    assert_eq!(call(&mut instance, "sum", &[]), ok(&[Value::I64(-18)]));
}

#[test]
fn the_operand_stack_below_a_host_call_is_untouched() {
    let mut m = Module::new();
    let t = m.ty(&[I32, I32], &[I32]);
    let add = m.import_func("env", "add", t);
    // 1 + (2 * add(3, 4)): values wait on the stack across the host call.
    m.export_func(
        "f",
        &[],
        &[I32],
        &[],
        Code::new()
            .i32(1)
            .i32(2)
            .i32(3)
            .i32(4)
            .call(add)
            .op(op::I32_MUL)
            .op(op::I32_ADD),
    );
    let mut imports = Imports::new();
    imports.function(
        "env",
        "add",
        HostFunction::new(&types(&[I32, I32]), &types(&[I32]), |_, args| {
            match (args[0], args[1]) {
                (Value::I32(a), Value::I32(b)) => Ok(vec![Value::I32(a + b)]),
                _ => Err(HostError::new("types")),
            }
        }),
    );
    let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
    assert_eq!(call(&mut instance, "f", &[]), ok(&[Value::I32(15)]));
}

#[test]
fn host_functions_can_reach_the_memory_and_only_the_memory() {
    let mut m = Module::new();
    m.memory(1, None);
    m.export("mem", 2, 0);
    let t = m.ty(&[I32, I32], &[I32]);
    let sum = m.import_func("env", "sum", t);
    let t = m.ty(&[I32], &[]);
    let fill = m.import_func("env", "fill", t);
    m.data(10, &[1, 2, 3, 4]);
    m.export_func(
        "sum",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(0).get(1).call(sum),
    );
    m.export_func("fill", &[I32], &[], &[], Code::new().get(0).call(fill));
    let mut imports = Imports::new();
    imports.function(
        "env",
        "sum",
        HostFunction::new(&types(&[I32, I32]), &types(&[I32]), |caller, args| {
            let (Value::I32(at), Value::I32(len)) = (args[0], args[1]) else {
                return Err(HostError::new("types"));
            };
            let total: i32 = caller
                .memory()
                .read(at as usize, len as usize)
                .ok_or_else(|| HostError::new("out of range"))?
                .iter()
                .map(|&b| i32::from(b))
                .sum();
            Ok(vec![Value::I32(total)])
        }),
    );
    imports.function(
        "env",
        "fill",
        HostFunction::new(&types(&[I32]), &[], |caller, args| {
            let Value::I32(at) = args[0] else {
                return Err(HostError::new("types"));
            };
            if !caller.memory().write(at as usize, &[0xee; 3]) {
                return Err(HostError::new("out of range"));
            }
            Ok(vec![])
        }),
    );
    let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
    assert_eq!(
        call(&mut instance, "sum", &[Value::I32(10), Value::I32(4)]),
        ok(&[Value::I32(10)])
    );
    match call(&mut instance, "sum", &[Value::I32(65535), Value::I32(4)]) {
        Err(CallError::Host(error)) => assert_eq!(error.message(), "out of range"),
        other => panic!("{other:?}"),
    }
    assert_eq!(call(&mut instance, "fill", &[Value::I32(100)]), ok(&[]));
    assert_eq!(
        &instance.memory("mem").unwrap()[99..104],
        &[0, 0xee, 0xee, 0xee, 0]
    );
    // A module without memory shows the host an empty one.
    let mut m = Module::new();
    let t = m.ty(&[], &[I32]);
    let probe = m.import_func("env", "probe", t);
    m.export_func("probe", &[], &[I32], &[], Code::new().call(probe));
    let mut imports = Imports::new();
    imports.function(
        "env",
        "probe",
        HostFunction::new(&[], &types(&[I32]), |caller, _| {
            Ok(vec![Value::I32(caller.memory().len() as i32)])
        }),
    );
    let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
    assert_eq!(call(&mut instance, "probe", &[]), ok(&[Value::I32(0)]));
}

// ----- calls from everywhere -----

#[test]
fn imports_can_be_exported_called_indirectly_and_started() {
    let mut m = Module::new();
    m.memory(1, None);
    let unary = m.ty(&[I32], &[I32]);
    let unit = m.ty(&[], &[]);
    let nullary = m.ty(&[], &[I32]);
    let double = m.import_func("env", "double", unary);
    let ping = m.import_func("env", "ping", unit);
    m.export("double", 0, double);
    let own = m.func(unary, &[], Code::new().get(0).i32(1).op(op::I32_ADD));
    let other = m.func(nullary, &[], Code::new().i32(5));
    m.table(4, None);
    m.elements(0, 0, &[double, own, other]);
    m.export_func(
        "dispatch",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(1).get(0).call_indirect(unary, 0),
    );
    let start = m.func(unit, &[], Code::new().call(ping).call(ping));
    m.start(start);
    let seen = log();
    let mut imports = Imports::new();
    imports.function("env", "double", {
        let seen = Rc::clone(&seen);
        HostFunction::new(&types(&[I32]), &types(&[I32]), move |_, args| {
            seen.borrow_mut().push(format!("double{args:?}"));
            let Value::I32(v) = args[0] else {
                return Err(HostError::new("types"));
            };
            Ok(vec![Value::I32(v * 2)])
        })
    });
    imports.function("env", "ping", recording(&seen, "ping", &[], vec![]));
    let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
    // The start function ran during instantiation, in order.
    assert_eq!(entries(&seen), ["ping[]", "ping[]"]);
    // An exported import can be called like any export.
    assert_eq!(
        call(&mut instance, "double", &[Value::I32(21)]),
        ok(&[Value::I32(42)])
    );
    let ty = instance.function_type("double").unwrap();
    assert_eq!(ty.params, [ValueType::I32]);
    // Through the table: the import, a module function, a wrong type, a null.
    assert_eq!(
        call(&mut instance, "dispatch", &[Value::I32(0), Value::I32(8)]),
        ok(&[Value::I32(16)])
    );
    assert_eq!(
        call(&mut instance, "dispatch", &[Value::I32(1), Value::I32(8)]),
        ok(&[Value::I32(9)])
    );
    assert_eq!(
        call(&mut instance, "dispatch", &[Value::I32(2), Value::I32(8)]),
        Err(CallError::Trap(Trap::BadSignature))
    );
    assert_eq!(
        call(&mut instance, "dispatch", &[Value::I32(3), Value::I32(8)]),
        Err(CallError::Trap(Trap::BadSignature))
    );
    assert_eq!(
        call(&mut instance, "dispatch", &[Value::I32(4), Value::I32(8)]),
        Err(CallError::Trap(Trap::OutOfBoundsCallIndirect))
    );
    assert_eq!(entries(&seen).len(), 4);
}

#[test]
fn an_import_can_be_the_start_function() {
    let mut m = Module::new();
    let unit = m.ty(&[], &[]);
    let ping = m.import_func("env", "ping", unit);
    m.start(ping);
    m.export_func("g", &[], &[], &[], Code::new());
    let seen = log();
    let mut imports = Imports::new();
    imports.function("env", "ping", recording(&seen, "ping", &[], vec![]));
    Instance::with_imports(&m.build(), imports).unwrap();
    assert_eq!(entries(&seen), ["ping[]"]);
}

// ----- failures -----

/// A module with `env.fail: () -> ()`, a mutable global and memory byte that
/// `f` changes before the host call and `g` changes after it.
fn failing_module() -> Vec<u8> {
    let mut m = Module::new();
    m.memory(1, None);
    m.export("mem", 2, 0);
    let t = m.ty(&[], &[]);
    let fail = m.import_func("env", "fail", t);
    let counter = m.global(I32, true, Code::new().i32(0));
    m.export("counter", 3, counter);
    let bump = Code::new()
        .global_get(counter)
        .i32(1)
        .op(op::I32_ADD)
        .global_set(counter);
    m.export_func(
        "f",
        &[],
        &[I32],
        &[],
        bump.clone()
            .i32(0)
            .i32(0x11)
            .mem(op::I32_STORE8, 0, 0)
            .call(fail)
            .then(bump.clone())
            .i32(1)
            .i32(0x22)
            .mem(op::I32_STORE8, 0, 0)
            .i32(7),
    );
    m.export_func("clean", &[], &[I32], &[], Code::new().i32(3));
    m.export_func(
        "then_trap",
        &[],
        &[I32],
        &[],
        bump.call(fail).op(op::UNREACHABLE),
    );
    m.build()
}

#[test]
fn a_host_error_ends_the_call_and_keeps_what_was_done() {
    let fails = Rc::new(Cell::new(true));
    let in_host = Rc::clone(&fails);
    let mut imports = Imports::new();
    imports.function(
        "env",
        "fail",
        HostFunction::new(&[], &[], move |_, _| {
            if in_host.get() {
                Err(HostError::new("the host said no"))
            } else {
                Ok(vec![])
            }
        }),
    );
    let mut instance = Instance::with_imports(&failing_module(), imports).unwrap();
    match call(&mut instance, "f", &[]) {
        Err(CallError::Host(error)) => {
            assert_eq!(error.kind(), HostErrorKind::Failed);
            assert_eq!(error.message(), "the host said no");
            assert_eq!(error.to_string(), "the host said no");
        }
        other => panic!("{other:?}"),
    }
    // Before the host call: done. After it: never reached.
    assert_eq!(instance.global("counter"), Some(Value::I32(1)));
    assert_eq!(&instance.memory("mem").unwrap()[..2], &[0x11, 0]);
    // The instance is still usable, and the same function can now succeed.
    assert_eq!(call(&mut instance, "clean", &[]), ok(&[Value::I32(3)]));
    fails.set(false);
    assert_eq!(call(&mut instance, "f", &[]), ok(&[Value::I32(7)]));
    assert_eq!(instance.global("counter"), Some(Value::I32(3)));
    assert_eq!(&instance.memory("mem").unwrap()[..2], &[0x11, 0x22]);
}

#[test]
fn a_trap_after_a_host_call_is_still_a_trap() {
    let seen = log();
    let mut imports = Imports::new();
    imports.function("env", "fail", recording(&seen, "fail", &[], vec![]));
    let mut instance = Instance::with_imports(&failing_module(), imports).unwrap();
    assert_eq!(
        call(&mut instance, "then_trap", &[]),
        Err(CallError::Trap(Trap::Unreachable))
    );
    assert_eq!(instance.global("counter"), Some(Value::I32(1)));
    assert_eq!(entries(&seen), ["fail[]"]);
}

#[test]
fn wrong_results_are_reported_not_coerced() {
    let mut m = Module::new();
    let t = m.ty(&[], &[I32, I64]);
    let host = m.import_func("env", "pair", t);
    m.export_func("pair", &[], &[I32, I64], &[], Code::new().call(host));
    let behaviours: [fn() -> Vec<Value>; 4] = [
        || vec![Value::I32(1)],
        || vec![Value::I32(1), Value::I64(2), Value::I32(3)],
        || vec![Value::I32(1), Value::I32(2)],
        || vec![Value::I64(1), Value::I32(2)],
    ];
    for behaviour in behaviours {
        let mut imports = Imports::new();
        imports.function(
            "env",
            "pair",
            HostFunction::new(&[], &types(&[I32, I64]), move |_, _| Ok(behaviour())),
        );
        let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
        match call(&mut instance, "pair", &[]) {
            Err(CallError::Host(error)) => assert_eq!(error.kind(), HostErrorKind::BadResults),
            other => panic!("{other:?}"),
        }
    }
    let mut imports = Imports::new();
    imports.function(
        "env",
        "pair",
        HostFunction::new(&[], &types(&[I32, I64]), |_, _| {
            Ok(vec![Value::I32(1), Value::I64(2)])
        }),
    );
    let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
    assert_eq!(
        call(&mut instance, "pair", &[]),
        ok(&[Value::I32(1), Value::I64(2)])
    );
}

#[test]
fn the_start_function_can_fail_through_the_host() {
    let mut m = Module::new();
    let unit = m.ty(&[], &[]);
    let fail = m.import_func("env", "fail", unit);
    let start = m.func(unit, &[], Code::new().call(fail));
    m.start(start);
    m.export_func("g", &[], &[], &[], Code::new());
    let mut imports = Imports::new();
    imports.function(
        "env",
        "fail",
        HostFunction::new(&[], &[], |_, _| Err(HostError::new("no start for you"))),
    );
    assert_eq!(
        Instance::with_imports(&m.build(), imports).err(),
        Some(InstantiateError::Host(HostError::new("no start for you")))
    );
}

#[test]
fn host_calls_spend_fuel_and_cannot_hide_a_loop() {
    let mut m = Module::new();
    let unit = m.ty(&[], &[]);
    let ping = m.import_func("env", "ping", unit);
    m.export_func(
        "spin",
        &[],
        &[],
        &[],
        Code::new().loop_(VOID, Code::new().call(ping).br(0)),
    );
    let count = Rc::new(Cell::new(0u32));
    let in_host = Rc::clone(&count);
    let mut imports = Imports::new();
    imports.function(
        "env",
        "ping",
        HostFunction::new(&[], &[], move |_, _| {
            in_host.set(in_host.get() + 1);
            Ok(vec![])
        }),
    );
    let limits = Limits {
        fuel: 100,
        ..Limits::default()
    };
    let mut instance = Instance::with_imports_and_limits(&m.build(), imports, limits).unwrap();
    assert_eq!(
        call(&mut instance, "spin", &[]),
        Err(CallError::Trap(Trap::OutOfFuel))
    );
    assert!(count.get() > 30 && count.get() <= 100, "{}", count.get());
}

#[test]
fn host_calls_inside_unbounded_recursion_end_in_stack_overflow() {
    let mut m = Module::new();
    let unit = m.ty(&[], &[]);
    let ping = m.import_func("env", "ping", unit);
    let me = m.next_index();
    m.export_func("recurse", &[], &[], &[], Code::new().call(ping).call(me));
    let count = Rc::new(Cell::new(0u32));
    let in_host = Rc::clone(&count);
    let mut imports = Imports::new();
    imports.function(
        "env",
        "ping",
        HostFunction::new(&[], &[], move |_, _| {
            in_host.set(in_host.get() + 1);
            Ok(vec![])
        }),
    );
    let limits = Limits {
        max_call_depth: 50,
        ..Limits::default()
    };
    let mut instance = Instance::with_imports_and_limits(&m.build(), imports, limits).unwrap();
    assert_eq!(
        call(&mut instance, "recurse", &[]),
        Err(CallError::Trap(Trap::StackOverflow))
    );
    // One host call per frame that fit.
    assert!(count.get() >= 49 && count.get() <= 50, "{}", count.get());
}

// ----- robustness -----

#[test]
fn mutated_importing_modules_are_survived() {
    let originals = [logging_module(), failing_module()];
    let mut runs = 0;
    for original in originals {
        for position in 0..original.len() {
            for replacement in [0x00, 0x01, 0x10, 0x11, 0x20, 0x7f, 0xff] {
                if original[position] == replacement {
                    continue;
                }
                let mut bytes = original.clone();
                bytes[position] = replacement;
                let mut imports = Imports::new();
                // Hosts for every plausible shape; extras are ignored.
                for (name, params, results) in [
                    ("log", vec![ValueType::I32], vec![]),
                    ("fail", vec![], vec![]),
                ] {
                    let results_for_host = results.clone();
                    imports.function(
                        "env",
                        name,
                        HostFunction::new(&params, &results, move |_, _| {
                            Ok(results_for_host.iter().map(|_| Value::I32(0)).collect())
                        }),
                    );
                }
                let limits = Limits {
                    fuel: 1000,
                    max_memory_pages: 2,
                    ..Limits::default()
                };
                if let Ok(mut instance) = Instance::with_imports_and_limits(&bytes, imports, limits)
                {
                    let names: Vec<String> =
                        instance.exports().map(|(n, _)| n.to_string()).collect();
                    for name in names {
                        let args = instance
                            .function_type(&name)
                            .map(|t| vec![Value::I32(2); t.params.len()]);
                        if let Some(args) = args {
                            let _ = instance.call(&name, &args);
                        }
                    }
                }
                runs += 1;
            }
        }
    }
    assert!(runs > 1000, "{runs}");
}

// ----- a host function that runs another instance -----

/// A host function of `params -> results` that calls function `index` of
/// `callee`, on the fuel its caller has left and as the callee's trap if it
/// traps: how a host imports a function another instance exports.
fn into_instance(callee: &Rc<RefCell<Instance>>, index: u32) -> HostFunction {
    let (params, results) = {
        let guard = callee.borrow();
        let ty = guard.function_type_at(index).unwrap();
        (ty.params.clone(), ty.results.clone())
    };
    let callee = Rc::clone(callee);
    HostFunction::new(&params, &results, move |caller, args| {
        let mut guard = callee
            .try_borrow_mut()
            .map_err(|_| HostError::new("the callee is already running"))?;
        guard.set_fuel(caller.fuel());
        let outcome = guard.call_index(index, args);
        caller.set_fuel(guard.fuel_left());
        outcome.map_err(|error| match error {
            CallError::Trap(trap) => HostError::from_trap(trap),
            other => HostError::new(other.to_string()),
        })
    })
}

/// `div(a, b)` and `spin()` over `env.f`: the consumer calls what it imports.
fn provider() -> Rc<RefCell<Instance>> {
    let mut m = Module::new();
    m.export_func(
        "div",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(0).get(1).op(op::I32_DIV_S),
    );
    m.export_func(
        "spin",
        &[],
        &[],
        &[],
        Code::new().loop_(VOID, Code::new().br(0)),
    );
    Rc::new(RefCell::new(Instance::new(&m.build()).unwrap()))
}

fn consumer(provider: &Rc<RefCell<Instance>>, index: u32, fuel: u64) -> Instance {
    let mut m = Module::new();
    let (params, results) = {
        let guard = provider.borrow();
        let ty = guard.function_type_at(index).unwrap();
        let byte = |t: &ValueType| match t {
            ValueType::I32 => I32,
            _ => unreachable!(),
        };
        (
            ty.params.iter().map(byte).collect::<Vec<_>>(),
            ty.results.iter().map(byte).collect::<Vec<_>>(),
        )
    };
    let t = m.ty(&params, &results);
    let import = m.import_func("env", "f", t);
    let mut code = Code::new();
    for position in 0..params.len() as u32 {
        code = code.get(position);
    }
    m.export_func("call", &params, &results, &[], code.call(import));
    let mut imports = Imports::new();
    imports.function("env", "f", into_instance(provider, index));
    let limits = Limits {
        fuel,
        ..Limits::default()
    };
    Instance::with_imports_and_limits(&m.build(), imports, limits).unwrap()
}

#[test]
fn a_host_function_can_run_another_instance() {
    let provider = provider();
    let mut consumer = consumer(&provider, 0, u64::MAX);
    assert_eq!(
        consumer.call("call", &[Value::I32(7), Value::I32(2)]),
        ok(&[Value::I32(3)])
    );
}

#[test]
fn a_trap_of_the_callee_is_a_trap_of_the_caller() {
    let provider = provider();
    let mut consumer = consumer(&provider, 0, u64::MAX);
    assert_eq!(
        consumer.call("call", &[Value::I32(1), Value::I32(0)]),
        Err(CallError::Trap(Trap::DivisionByZero))
    );
    // Both instances are still usable.
    assert_eq!(
        consumer.call("call", &[Value::I32(9), Value::I32(3)]),
        ok(&[Value::I32(3)])
    );
    assert_eq!(
        provider
            .borrow_mut()
            .call("div", &[Value::I32(8), Value::I32(2)]),
        ok(&[Value::I32(4)])
    );
}

#[test]
fn the_callee_runs_on_the_fuel_of_its_caller() {
    let provider = provider();
    // `spin` never ends: only the one budget stops it, and it ends the caller
    // too, with nothing left.
    let mut consumer = consumer(&provider, 1, 5_000);
    assert_eq!(
        consumer.call("call", &[]),
        Err(CallError::Trap(Trap::OutOfFuel))
    );
    assert_eq!(consumer.fuel_left(), 0);
}

#[test]
fn a_callee_that_is_running_is_refused_not_re_entered() {
    let provider = provider();
    let mut consumer = consumer(&provider, 0, u64::MAX);
    let held = provider.borrow_mut();
    let outcome = consumer.call("call", &[Value::I32(1), Value::I32(1)]);
    drop(held);
    match outcome {
        Err(CallError::Host(error)) => {
            assert_eq!(error.kind(), HostErrorKind::Failed);
            assert_eq!(error.trap(), None);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn suspended_import_preserves_frames_operands_and_charges_each_call_once() {
    let mut m = Module::new();
    let unary = m.ty(&[I32], &[I32]);
    let f = m.import_func("env", "f", unary);
    m.table(1, None);
    m.elements(0, 0, &[f]);
    let inner = m.func(
        unary,
        &[],
        Code::new().get(0).call(f).i32(0).call_indirect(unary, 0),
    );
    let outer = m.func(
        unary,
        &[],
        Code::new().i32(7).get(0).call(inner).op(op::I32_ADD),
    );
    let mut imports = Imports::new();
    imports.function(
        "env",
        "f",
        HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], 42),
    );
    let instance = Instance::with_imports(&m.build(), imports).unwrap();
    let suspend = |index| {
        let Turn::Import(call) = instance.begin(index, &[Value::I32(3)], 4).unwrap() else {
            panic!()
        };
        assert_eq!(call.request.slot, 42);
        assert_eq!(call.request.args, [Value::I32(3)]);
        assert_eq!(call.request.results, [ValueType::I32]);
        *call
    };
    let first = suspend(outer);
    assert_eq!(instance.fuel_left(), 1);
    let Turn::Import(second) = instance.resume(first, &[Value::I32(5)], 100).unwrap() else {
        panic!()
    };
    assert_eq!(instance.fuel_left(), 0);
    assert_eq!(second.request.args, [Value::I32(5)]);
    let Turn::Returned(result) = instance.resume(*second, &[Value::I32(9)], 0).unwrap() else {
        panic!()
    };
    assert_eq!(result, [Value::I32(16)]);
    assert!(matches!(
        instance.resume(suspend(outer), &[Value::I32(5)], 0),
        Err(CallError::Trap(Trap::OutOfFuel))
    ));
    assert!(matches!(
        instance.resume(suspend(f), &[Value::I64(3)], 1),
        Err(CallError::Host(_))
    ));
    let Turn::Returned(result) = instance.resume(suspend(f), &[Value::I32(1)], 1).unwrap() else {
        panic!()
    };
    assert_eq!(result, [Value::I32(1)]);
}

#[test]
fn suspended_stack_and_fuel_are_shared_and_cancellation_drops_only_one_call() {
    let mut m = Module::new();
    let ty = m.ty(&[I32], &[I32]);
    let imported = m.import_func("env", "f", ty);
    let entry = m.func(ty, &[], Code::new().get(0).call(imported));
    let bytes = m.build();
    let make = || {
        let mut imports = Imports::new();
        imports.function(
            "env",
            "f",
            HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], 0),
        );
        Instance::with_imports_and_limits(
            &bytes,
            imports,
            Limits {
                max_call_depth: 2,
                max_stack_slots: 3,
                ..Limits::default()
            },
        )
        .unwrap()
    };
    let (first, second) = (make(), make());
    let args = [Value::I32(1)];
    let Turn::Import(saved) = first.begin(entry, &args, 4).unwrap() else {
        panic!()
    };
    assert_eq!(saved.usage(), (1, 1));
    let Turn::Import(nested) = second
        .begin_bounded(entry, &args, first.fuel_left(), saved.usage())
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(second.fuel_left(), 0);
    for used in [(2, 1), (1, 2)] {
        assert!(matches!(
            first.begin_bounded(entry, &args, 2, used),
            Err(CallError::Trap(Trap::StackOverflow))
        ));
    }
    assert!(matches!(
        first.begin_bounded(entry, &args, 1, (1, 1)),
        Err(CallError::Trap(Trap::OutOfFuel))
    ));
    assert!(matches!(
        first.resume(*nested, &args, 0),
        Err(CallError::Trap(Trap::Inconsistent))
    ));
    drop(second.begin(entry, &args, 2).unwrap());
    let Turn::Returned(values) = first.resume(*saved, &args, 0).unwrap() else {
        panic!()
    };
    assert_eq!(values, args);
    assert_eq!(first.fuel_left(), 0);
}

#[test]
fn direct_tail_import_retires_only_its_own_frame() {
    let mut m = Module::new();
    let unary = m.ty(&[I32], &[I32]);
    m.import_func("env", "f", unary);
    let inner = m.export_func(
        "inner",
        &[I32],
        &[I32],
        &[],
        Code::new().i32(9).get(0).raw(&[18, 0]),
    );
    let outer = m.export_func(
        "outer",
        &[I32],
        &[I32],
        &[],
        Code::new().i32(7).get(0).call(inner).op(op::I32_ADD),
    );
    let bytes = m.build();
    let mut imports = Imports::new();
    imports.function(
        "env",
        "f",
        HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], 42),
    );
    let instance = Instance::with_imports(&bytes, imports).unwrap();
    for (index, usage, expected) in [(inner, (0, 0), 5), (outer, (1, 2), 12)] {
        let fuel = 2 + usage.0 as u64;
        let suspend = || {
            let Turn::Import(saved) = instance.begin(index, &[Value::I32(3)], fuel).unwrap() else {
                panic!()
            };
            assert_eq!(saved.usage(), usage);
            assert_eq!(saved.request.args, [Value::I32(3)]);
            assert_eq!(instance.fuel_left(), 0);
            saved
        };
        drop(suspend());
        let Turn::Returned(values) = instance.resume(*suspend(), &[Value::I32(5)], 0).unwrap()
        else {
            panic!()
        };
        assert_eq!(values, [Value::I32(expected)]);
    }
    let events = log();
    let mut imports = Imports::new();
    imports.function(
        "env",
        "f",
        recording(&events, "f", &[I32], vec![Value::I32(5)]),
    );
    let mut sync = Instance::with_imports(&bytes, imports).unwrap();
    assert_eq!(
        call(&mut sync, "outer", &[Value::I32(3)]),
        ok(&[Value::I32(12)])
    );
    assert_eq!(entries(&events), ["f[I32(3)]"]);
}

#[test]
fn tail_references_have_no_saved_callee_and_no_second_charge() {
    for target in [&[65, 0, 19, 0, 0][..], &[210, 0, 21, 0]] {
        let fixture = |ops: &[u8]| {
            let mut m = Module::new();
            let unary = m.ty(&[I32], &[I32]);
            m.import_func("env", "f", unary);
            m.table(1, None);
            m.elements(0, 0, &[0]);
            m.func(unary, &[], Code::new().get(0).raw(ops));
            m.build()
        };
        let mut imports = Imports::new();
        imports.function(
            "env",
            "f",
            HostFunction::suspending(&[ValueType::I32], &[ValueType::I32], 42),
        );
        let mut instance = Instance::with_imports(&fixture(&[16, 0]), imports).unwrap();
        instance.install_fixture_body(&fixture(target));
        let args = [Value::I32(9)];
        assert!(matches!(
            instance.begin(1, &args, 1),
            Err(CallError::Trap(Trap::OutOfFuel))
        ));
        drop(instance.begin(1, &args, 2).unwrap());
        let Turn::Import(saved) = instance.begin(1, &args, 2).unwrap() else {
            panic!()
        };
        assert_eq!(saved.request.args, args);
        assert_eq!(saved.usage(), (0, 0));
        assert_eq!(instance.fuel_left(), 0);
        let Turn::Returned(values) = instance.resume(*saved, &args, 0).unwrap() else {
            panic!()
        };
        assert_eq!(values, args);
    }
}
