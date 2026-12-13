// SPDX-License-Identifier: BSD-3-Clause
//! Tests of globals of reference types that an instance shares with its host:
//! `externref` globals imported and exported, and `funcref` globals, whose
//! cell is an index into the functions of one instance and so is copied, not
//! shared.

use super::builder::{Code, EXTERNREF, FUNCREF, I32, Module};
use super::*;

const EXTERN: ValueType = ValueType::Ref(RefType::ExternRef);
const FUNC: ValueType = ValueType::Ref(RefType::FuncRef);

fn link_error(result: Result<Instance, InstantiateError>) -> LinkError {
    match result {
        Err(InstantiateError::Link(error)) => error,
        other => panic!("expected a link error, got {:?}", other.err()),
    }
}

fn unsupported(result: Result<Instance, InstantiateError>) -> String {
    match result {
        Err(InstantiateError::Unsupported(what)) => what,
        other => panic!("expected an unsupported module, got {:?}", other.err()),
    }
}

/// Imports an immutable externref global `x` and a mutable one `m`, defines a
/// mutable externref global that starts as `x`, and exports `x_is_null`,
/// `m_is_null`, `copy` (m = x) and `clear` (m = null).
fn extern_module() -> Vec<u8> {
    let mut m = Module::new();
    let x = m.import_global("env", "x", EXTERNREF, false);
    let held = m.import_global("env", "m", EXTERNREF, true);
    let own = m.global(EXTERNREF, true, Code::new().global_get(x));
    m.export("own", 3, own);
    m.export("m", 3, held);
    m.export("x", 3, x);
    m.export_func(
        "x_is_null",
        &[],
        &[I32],
        &[],
        Code::new().global_get(x).ref_is_null(),
    );
    m.export_func(
        "m_is_null",
        &[],
        &[I32],
        &[],
        Code::new().global_get(held).ref_is_null(),
    );
    m.export_func(
        "own_is_null",
        &[],
        &[I32],
        &[],
        Code::new().global_get(own).ref_is_null(),
    );
    m.export_func(
        "copy",
        &[],
        &[],
        &[],
        Code::new().global_get(x).global_set(held),
    );
    m.export_func(
        "clear",
        &[],
        &[],
        &[],
        Code::new().ref_null_extern().global_set(held),
    );
    m.build()
}

fn call_i32(instance: &mut Instance, name: &str) -> i32 {
    match instance.call(name, &[]).unwrap().as_slice() {
        [Value::I32(value)] => *value,
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_externref_global_is_one_variable_for_the_host_and_instances() {
    let shared = Global::new(Value::ExternRef(None), true);
    let mut imports = Imports::new();
    imports
        .global_value("env", "x", Value::ExternRef(Some(7)))
        .global("env", "m", &shared);
    let mut a = Instance::with_imports(&extern_module(), imports).unwrap();
    let mut imports = Imports::new();
    imports
        .global_value("env", "x", Value::ExternRef(Some(9)))
        .global("env", "m", &shared);
    let mut b = Instance::with_imports(&extern_module(), imports).unwrap();
    assert_eq!(call_i32(&mut a, "m_is_null"), 1);
    shared.set(Value::ExternRef(Some(3))).unwrap();
    assert_eq!(call_i32(&mut a, "m_is_null"), 0);
    assert_eq!(call_i32(&mut b, "m_is_null"), 0);
    // The instance stores its own constant, which the host and the other
    // instance see.
    a.call("copy", &[]).unwrap();
    assert_eq!(shared.get(), Value::ExternRef(Some(7)));
    b.call("copy", &[]).unwrap();
    assert_eq!(shared.get(), Value::ExternRef(Some(9)));
    b.call("clear", &[]).unwrap();
    assert_eq!(shared.get(), Value::ExternRef(None));
    assert_eq!(call_i32(&mut a, "m_is_null"), 1);
}

#[test]
fn an_immutable_externref_import_is_the_hosts_object_or_a_copy() {
    let fixed = Global::new(Value::ExternRef(Some(4)), false);
    let shared = Global::new(Value::ExternRef(None), true);
    let mut imports = Imports::new();
    imports
        .global("env", "x", &fixed)
        .global("env", "m", &shared);
    let mut with_object = Instance::with_imports(&extern_module(), imports).unwrap();
    // The instance's own global starts as the import.
    let own = with_object.exported_global("own").unwrap();
    assert_eq!(own.get(), Value::ExternRef(Some(4)));
    assert!(with_object.exported_global("x").unwrap().same(&fixed));
    assert!(with_object.exported_global("m").unwrap().same(&shared));
    assert_eq!(call_i32(&mut with_object, "x_is_null"), 0);

    // A plain value is copied: the export is the instance's own object.
    let mut imports = Imports::new();
    imports
        .global_value("env", "x", Value::ExternRef(None))
        .global("env", "m", &shared);
    let mut with_value = Instance::with_imports(&extern_module(), imports).unwrap();
    assert_eq!(call_i32(&mut with_value, "x_is_null"), 1);
    assert_eq!(call_i32(&mut with_value, "own_is_null"), 1);
    assert!(!with_value.exported_global("x").unwrap().same(&fixed));
    assert_eq!(
        with_value.exported_global("x").unwrap().ty(),
        EXTERN,
        "an exported global keeps its type"
    );
}

#[test]
fn externref_global_links_check_type_and_mutability_in_the_engines_order() {
    let funcref = Global::new(Value::FuncRef(None), false);
    let mutable = Global::new(Value::ExternRef(None), true);
    let immutable = Global::new(Value::ExternRef(None), false);
    let link = |x: &dyn Fn(&mut Imports), m: &dyn Fn(&mut Imports)| {
        let mut imports = Imports::new();
        x(&mut imports);
        m(&mut imports);
        Instance::with_imports(&extern_module(), imports)
    };
    let e = link_error(link(
        &|i| {
            i.global("env", "x", &funcref);
        },
        &|i| {
            i.global("env", "m", &mutable);
        },
    ));
    assert_eq!(e.message, "imported global env:x must be a same type");
    let e = link_error(link(
        &|i| {
            i.global("env", "x", &mutable);
        },
        &|i| {
            i.global("env", "m", &mutable);
        },
    ));
    assert_eq!(e.message, "imported global env:x must be a same mutability");
    let e = link_error(link(
        &|i| {
            i.global_value("env", "x", Value::ExternRef(None));
        },
        &|i| {
            i.global_value("env", "m", Value::ExternRef(None));
        },
    ));
    assert_eq!(
        e.message,
        "imported global env:m must be a WebAssembly.Global object since it is mutable"
    );
    let e = link_error(link(
        &|i| {
            i.global_value("env", "x", Value::I32(1));
        },
        &|i| {
            i.global("env", "m", &mutable);
        },
    ));
    assert_eq!(e.message, "imported global env:x must be a same type");
    let e = link_error(link(
        &|i| {
            i.global("env", "x", &immutable);
        },
        &|i| {
            i.global("env", "m", &immutable);
        },
    ));
    assert_eq!(e.message, "imported global env:m must be a same mutability");
}

#[test]
fn handles_are_visited_where_the_host_made_them() {
    let visited = |global: &Global| {
        let mut seen = Vec::new();
        global.visit_handle(&mut |handle| seen.push(handle));
        seen
    };
    assert_eq!(visited(&Global::new(Value::ExternRef(Some(5)), true)), [5]);
    assert_eq!(
        visited(&Global::new(Value::ExternRef(None), true)),
        [] as [u32; 0]
    );
    // The host's `funcref` holds the host's handle, as a host table does.
    assert_eq!(visited(&Global::new(Value::FuncRef(Some(6)), false)), [6]);
    assert_eq!(visited(&Global::new(Value::I32(3), true)), [] as [u32; 0]);
    // An instance's own `funcref` global holds an index of its functions.
    let mut m = Module::new();
    let ty = m.ty(&[], &[]);
    let f = m.func(ty, &[], Code::new());
    let own = m.global(FUNCREF, true, Code::new().ref_func(f));
    let ext = m.global(EXTERNREF, true, Code::new().ref_null_extern());
    m.export("f", 0, f);
    m.export("own", 3, own);
    m.export("ext", 3, ext);
    let instance = Instance::new(&m.build()).unwrap();
    let own = instance.exported_global("own").unwrap();
    assert_eq!(own.ty(), FUNC);
    assert_eq!(own.get(), Value::FuncRef(Some(0)));
    assert_eq!(visited(&own), [] as [u32; 0]);
    let ext = instance.exported_global("ext").unwrap();
    assert_eq!(ext.get(), Value::ExternRef(None));
    ext.set(Value::ExternRef(Some(11))).unwrap();
    assert_eq!(visited(&ext), [11]);
    let mut seen = Vec::new();
    instance.visit_externrefs(&mut |handle| seen.push(handle));
    assert_eq!(seen, [11]);
    assert_eq!(instance.exported_global_index("ext"), Some(1));
    assert_eq!(instance.exported_global_index("f"), None);
    assert_eq!(
        own.set(Value::ExternRef(Some(1))),
        Err(GlobalError::Type),
        "a global takes only values of its type"
    );
}

/// Imports an immutable funcref global `f`, defines a mutable funcref global
/// that starts as it, a table of two entries, and exports `is_null`, `store`
/// (table[0] = f), `call` (table[0]() as `() -> i32`) and the globals.
fn func_module() -> Vec<u8> {
    let mut m = Module::new();
    let f = m.import_global("env", "f", FUNCREF, false);
    let held = m.global(FUNCREF, true, Code::new().global_get(f));
    m.table(2, None);
    m.export("f", 3, f);
    m.export("held", 3, held);
    m.export_func(
        "is_null",
        &[],
        &[I32],
        &[],
        Code::new().global_get(f).ref_is_null(),
    );
    m.export_func(
        "held_is_null",
        &[],
        &[I32],
        &[],
        Code::new().global_get(held).ref_is_null(),
    );
    m.export_func(
        "store",
        &[],
        &[],
        &[],
        Code::new().i32(0).global_get(f).table_set(0),
    );
    let ty = m.ty(&[], &[I32]);
    m.export_func(
        "call",
        &[],
        &[I32],
        &[],
        Code::new().i32(0).call_indirect(ty, 0),
    );
    m.build()
}

fn seven() -> HostFunction {
    HostFunction::shared(&[], &[ValueType::I32], |_, _| Ok(vec![Value::I32(7)]))
}

#[test]
fn an_immutable_funcref_import_of_null_is_null() {
    let mut imports = Imports::new();
    imports.global_value("env", "f", Value::FuncRef(None));
    let mut instance = Instance::with_imports(&func_module(), imports).unwrap();
    assert_eq!(call_i32(&mut instance, "is_null"), 1);
    assert_eq!(call_i32(&mut instance, "held_is_null"), 1);
    let null = Global::new(Value::FuncRef(None), false);
    let mut imports = Imports::new();
    imports.global_funcref("env", "f", &null, None);
    let mut instance = Instance::with_imports(&func_module(), imports).unwrap();
    assert_eq!(call_i32(&mut instance, "is_null"), 1);
    // The cell is the instance's own copy, which no handle of the host's is.
    let exported = instance.exported_global("f").unwrap();
    assert!(!exported.same(&null));
    assert_eq!(exported.get(), Value::FuncRef(None));
}

#[test]
fn an_immutable_funcref_import_of_a_function_is_one_of_the_instances_own() {
    let host = Global::new(Value::FuncRef(Some(40)), false);
    for plain in [false, true] {
        let mut imports = Imports::new();
        if plain {
            imports.global_function("env", "f", seven().with_origin((1, 2)));
        } else {
            imports.global_funcref("env", "f", &host, Some(seven().with_origin((1, 2))));
        }
        let mut instance = Instance::with_imports(&func_module(), imports).unwrap();
        assert_eq!(call_i32(&mut instance, "is_null"), 0);
        assert_eq!(call_i32(&mut instance, "held_is_null"), 0);
        // It takes the next index past the instance's own functions, which a
        // table can hold and `call_indirect` can call.
        let own = instance.function_count();
        let index = instance.function_of((1, 2)).unwrap();
        assert_eq!(index as usize, own - 1);
        assert_eq!(
            instance.exported_global("f").unwrap().get(),
            Value::FuncRef(Some(index))
        );
        assert_eq!(
            instance.exported_global("held").unwrap().get(),
            Value::FuncRef(Some(index))
        );
        instance.call("store", &[]).unwrap();
        assert_eq!(call_i32(&mut instance, "call"), 7);
    }
}

#[test]
fn a_function_imported_twice_has_one_index() {
    let mut m = Module::new();
    let ty = m.ty(&[], &[I32]);
    let imported = m.import_func("env", "g", ty);
    let a = m.import_global("env", "a", FUNCREF, false);
    let b = m.import_global("env", "b", FUNCREF, false);
    m.export("a", 3, a);
    m.export("b", 3, b);
    m.export("g", 0, imported);
    let mut imports = Imports::new();
    imports
        .function("env", "g", seven().with_origin((5, 1)))
        .global_function("env", "a", seven().with_origin((5, 1)))
        .global_function("env", "b", seven().with_origin((5, 2)));
    let instance = Instance::with_imports(&m.build(), imports).unwrap();
    // The first is the import it already is, the second a function past the
    // instance's own.
    assert_eq!(
        instance.exported_global("a").unwrap().get(),
        Value::FuncRef(Some(0))
    );
    assert_eq!(
        instance.exported_global("b").unwrap().get(),
        Value::FuncRef(Some(1))
    );
}

#[test]
fn a_mutable_funcref_import_is_refused_after_the_engines_checks() {
    let mut m = Module::new();
    let g = m.import_global("env", "g", FUNCREF, true);
    m.export("g", 3, g);
    let module = m.build();
    let mutable = Global::new(Value::FuncRef(None), true);
    let mut imports = Imports::new();
    imports.global("env", "g", &mutable);
    assert!(unsupported(Instance::with_imports(&module, imports)).contains("mutable funcref"));
    // The checks that fail come first.
    let immutable = Global::new(Value::FuncRef(None), false);
    let mut imports = Imports::new();
    imports.global("env", "g", &immutable);
    let e = link_error(Instance::with_imports(&module, imports));
    assert_eq!(e.message, "imported global env:g must be a same mutability");
    let wrong = Global::new(Value::ExternRef(None), true);
    let mut imports = Imports::new();
    imports.global("env", "g", &wrong);
    let e = link_error(Instance::with_imports(&module, imports));
    assert_eq!(e.message, "imported global env:g must be a same type");
    let mut imports = Imports::new();
    imports.global_value("env", "g", Value::FuncRef(None));
    let e = link_error(Instance::with_imports(&module, imports));
    assert_eq!(
        e.message,
        "imported global env:g must be a WebAssembly.Global object since it is mutable"
    );
}

#[test]
fn a_funcref_import_the_host_cannot_give_is_a_link_error() {
    let mut imports = Imports::new();
    imports.module("env");
    let e = link_error(Instance::with_imports(&func_module(), imports));
    assert_eq!(
        e.message,
        "imported global env:f must be a wasm exported function or null"
    );
    let mut imports = Imports::new();
    imports.global_value("env", "f", Value::ExternRef(None));
    let e = link_error(Instance::with_imports(&func_module(), imports));
    assert_eq!(e.message, "imported global env:f must be a same type");
    let mutable = Global::new(Value::FuncRef(None), true);
    let mut imports = Imports::new();
    imports.global_funcref("env", "f", &mutable, None);
    let e = link_error(Instance::with_imports(&func_module(), imports));
    assert_eq!(e.message, "imported global env:f must be a same mutability");
    let wrong = Global::new(Value::ExternRef(None), false);
    let mut imports = Imports::new();
    imports.global_funcref("env", "f", &wrong, None);
    let e = link_error(Instance::with_imports(&func_module(), imports));
    assert_eq!(e.message, "imported global env:f must be a same type");
    let mut imports = Imports::new();
    imports.global_value("env", "f", Value::I32(0));
    let e = link_error(Instance::with_imports(&func_module(), imports));
    assert_eq!(e.message, "imported global env:f must be a same type");
}
