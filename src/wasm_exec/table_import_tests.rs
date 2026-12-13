// SPDX-License-Identifier: BSD-3-Clause
//! Tests of tables that an instance shares with its host and with other
//! instances: the [`Table`] handle, importing and exporting it, and the link
//! checks.

use super::builder::{Code, EXTERNREF, FUNCREF, I32, Module};
use super::*;

fn handle(h: u32) -> Value {
    Value::ExternRef(Some(h))
}

const NULL: Value = Value::ExternRef(None);

fn host_table(initial: u32, maximum: Option<u32>, limit: u32, init: Value) -> Table {
    Table::new(RefType::ExternRef, initial, maximum, limit, init).unwrap()
}

fn entries(table: &Table) -> Vec<Value> {
    (0..table.len()).map(|i| table.get(i).unwrap()).collect()
}

/// A module that imports `env.t` (an `externref` table of at least `min`
/// entries) and exports functions over it.
fn over_import(min: u32, max: Option<u32>) -> Vec<u8> {
    let mut m = Module::new();
    m.import_table_of("env", "t", EXTERNREF, min, max);
    m.export("t", 1, 0);
    m.export_func("size", &[], &[I32], &[], Code::new().table_size(0));
    m.export_func(
        "grow",
        &[EXTERNREF, I32],
        &[I32],
        &[],
        Code::new().get(0).get(1).table_grow(0),
    );
    m.export_func(
        "get",
        &[I32],
        &[EXTERNREF],
        &[],
        Code::new().get(0).table_get(0),
    );
    m.export_func(
        "set",
        &[I32, EXTERNREF],
        &[],
        &[],
        Code::new().get(0).get(1).table_set(0),
    );
    m.export_func(
        "fill",
        &[I32, EXTERNREF, I32],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).table_fill(0),
    );
    m.export_func(
        "copy",
        &[I32, I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).table_copy(0, 0),
    );
    m.build()
}

fn linked(bytes: &[u8], table: &Table) -> Instance {
    let mut imports = Imports::new();
    imports.table("env", "t", table);
    Instance::with_imports(bytes, imports).unwrap()
}

fn link_error(bytes: &[u8], imports: Imports) -> LinkError {
    match Instance::with_imports(bytes, imports) {
        Err(InstantiateError::Link(error)) => error,
        other => panic!("{:?}", other.err()),
    }
}

#[test]
fn a_host_table_is_read_and_written_by_the_host() {
    let table = host_table(3, None, 10, handle(7));
    assert_eq!(table.len(), 3);
    assert_eq!(table.element(), RefType::ExternRef);
    assert_eq!(table.maximum(), None);
    assert_eq!(table.limit(), 10);
    assert_eq!(entries(&table), vec![handle(7); 3]);
    table.set(1, NULL).unwrap();
    table.set(2, handle(9)).unwrap();
    assert_eq!(entries(&table), vec![handle(7), NULL, handle(9)]);
    assert_eq!(table.get(3), None);
    assert_eq!(table.set(3, NULL), Err(TableError::OutOfBounds));
    assert_eq!(table.set(0, Value::FuncRef(None)), Err(TableError::Type));
    assert_eq!(table.set(0, Value::I32(1)), Err(TableError::Type));
    assert!(table.same(&table.clone()));
    assert!(!table.same(&host_table(3, None, 10, NULL)));
}

#[test]
fn a_table_is_made_within_its_limits_and_type() {
    let make = |initial, maximum, limit, init| {
        Table::new(RefType::ExternRef, initial, maximum, limit, init)
    };
    assert_eq!(
        make(5, None, 4, NULL).err(),
        Some(TableError::InvalidLimits)
    );
    assert_eq!(
        make(3, Some(2), 9, NULL).err(),
        Some(TableError::InvalidLimits)
    );
    assert_eq!(
        make(1, None, 9, Value::FuncRef(None)).err(),
        Some(TableError::Type)
    );
    assert!(make(4, Some(4), 4, NULL).is_ok());
    assert!(Table::new(RefType::FuncRef, 2, None, 9, Value::FuncRef(None)).is_ok());
    assert_eq!(
        Table::new(RefType::FuncRef, 2, None, 9, NULL).err(),
        Some(TableError::Type)
    );
}

#[test]
fn the_host_grows_a_table_within_its_maximum_and_limit() {
    let table = host_table(2, Some(5), 100, handle(1));
    assert_eq!(table.grow(0, NULL), Ok(2));
    assert_eq!(table.grow(2, handle(4)), Ok(2));
    assert_eq!(
        entries(&table),
        [handle(1), handle(1), handle(4), handle(4)]
    );
    assert_eq!(table.grow(2, NULL), Err(TableError::Full));
    assert_eq!(table.len(), 4, "a failed growth changes nothing");
    assert_eq!(table.grow(1, Value::FuncRef(None)), Err(TableError::Type));
    assert_eq!(table.grow(1, NULL), Ok(4));
    assert_eq!(table.grow(0, NULL), Ok(5));
    assert_eq!(table.grow(1, NULL), Err(TableError::Full));
    // No maximum: the limit stops it, and so does the 2^31 - 1 of an operand.
    let open = host_table(1, None, 6, NULL);
    assert_eq!(open.grow(5, NULL), Ok(1));
    assert_eq!(open.grow(1, NULL), Err(TableError::Full));
    let huge = host_table(1, None, u32::MAX, NULL);
    assert_eq!(huge.grow(u32::MAX, NULL), Err(TableError::Full));
    assert_eq!(huge.grow(i32::MAX as u32, NULL), Err(TableError::Full));
    assert_eq!(huge.len(), 1);
}

#[test]
fn an_imported_table_is_the_hosts_and_the_module_changes_it() {
    let table = host_table(3, None, 100, handle(5));
    let mut instance = linked(&over_import(2, None), &table);
    assert_eq!(instance.call("size", &[]), Ok(vec![Value::I32(3)]));
    assert_eq!(instance.call("get", &[Value::I32(1)]), Ok(vec![handle(5)]));
    // The module's write is the host's to read, and the host's is the module's.
    instance.call("set", &[Value::I32(1), handle(8)]).unwrap();
    assert_eq!(table.get(1), Some(handle(8)));
    table.set(2, handle(6)).unwrap();
    assert_eq!(instance.call("get", &[Value::I32(2)]), Ok(vec![handle(6)]));
    instance
        .call("fill", &[Value::I32(0), NULL, Value::I32(2)])
        .unwrap();
    assert_eq!(entries(&table), [NULL, NULL, handle(6)]);
    instance
        .call("copy", &[Value::I32(0), Value::I32(2), Value::I32(1)])
        .unwrap();
    assert_eq!(table.get(0), Some(handle(6)));
    // Growth from the module is the host's growth, and the other way round.
    assert_eq!(
        instance.call("grow", &[handle(2), Value::I32(2)]),
        Ok(vec![Value::I32(3)])
    );
    assert_eq!(table.len(), 5);
    assert_eq!(table.get(4), Some(handle(2)));
    assert_eq!(table.grow(1, NULL), Ok(5));
    assert_eq!(instance.call("size", &[]), Ok(vec![Value::I32(6)]));
    assert_eq!(
        instance.call("get", &[Value::I32(6)]),
        Err(CallError::Trap(Trap::OutOfBoundsTable))
    );
}

#[test]
fn the_module_cannot_grow_a_table_past_its_maximum_or_limit() {
    let bounded = host_table(2, Some(3), 100, NULL);
    let mut instance = linked(&over_import(1, Some(3)), &bounded);
    assert_eq!(
        instance.call("grow", &[NULL, Value::I32(2)]),
        Ok(vec![Value::I32(-1)])
    );
    assert_eq!(
        instance.call("grow", &[NULL, Value::I32(1)]),
        Ok(vec![Value::I32(2)])
    );
    assert_eq!(bounded.len(), 3);
    // The host's limit holds where the table declares no maximum.
    let limited = host_table(2, None, 4, NULL);
    let mut instance = linked(&over_import(1, None), &limited);
    assert_eq!(
        instance.call("grow", &[NULL, Value::I32(3)]),
        Ok(vec![Value::I32(-1)])
    );
    assert_eq!(
        instance.call("grow", &[NULL, Value::I32(2)]),
        Ok(vec![Value::I32(2)])
    );
    assert_eq!(limited.len(), 4);
}

#[test]
fn two_instances_share_one_table() {
    let table = host_table(2, None, 100, NULL);
    let bytes = over_import(1, None);
    let mut a = linked(&bytes, &table);
    let mut b = linked(&bytes, &table);
    a.call("set", &[Value::I32(0), handle(3)]).unwrap();
    assert_eq!(b.call("get", &[Value::I32(0)]), Ok(vec![handle(3)]));
    b.call("grow", &[NULL, Value::I32(5)]).unwrap();
    assert_eq!(a.call("size", &[]), Ok(vec![Value::I32(7)]));
    assert_eq!(table.len(), 7);
}

#[test]
fn an_imported_table_exports_as_the_same_table() {
    let table = host_table(2, None, 100, NULL);
    let instance = linked(&over_import(1, None), &table);
    let exported = instance.exported_table("t").unwrap();
    assert!(exported.same(&table));
    assert!(instance.exported_table("size").is_none());
    assert!(instance.exported_table("missing").is_none());
    assert_eq!(instance.table_size("t"), Some(2));
    assert_eq!(instance.table_get("t", 1), Some(NULL));
    assert_eq!(instance.table_get("t", 2), None);
}

#[test]
fn a_tables_own_exports_are_shared_and_importable() {
    let mut m = Module::new();
    m.table_of(EXTERNREF, 2, Some(6));
    m.table_of(FUNCREF, 1, None);
    m.export("ext", 1, 0);
    m.export("again", 1, 0);
    m.export("fun", 1, 1);
    m.export_func(
        "set",
        &[I32, EXTERNREF],
        &[],
        &[],
        Code::new().get(0).get(1).table_set(0),
    );
    m.export_func("size", &[], &[I32], &[], Code::new().table_size(0));
    let mut owner = Instance::new(&m.build()).unwrap();
    let table = owner.exported_table("ext").unwrap();
    assert!(owner.exported_table("again").unwrap().same(&table));
    assert_eq!(table.len(), 2);
    assert_eq!(table.maximum(), Some(6));
    assert_eq!(table.limit(), 6, "the room is the declared maximum");
    assert_eq!(table.get(0), Some(NULL), "a module's own entries are null");
    let functions = owner.exported_table("fun").unwrap();
    assert_eq!(functions.element(), RefType::FuncRef);
    assert_eq!(functions.get(0), Some(Value::FuncRef(None)));
    owner.call("set", &[Value::I32(1), handle(4)]).unwrap();
    assert_eq!(table.get(1), Some(handle(4)));
    // Another instance imports it and they see each other.
    let mut user = linked(&over_import(2, Some(6)), &table);
    assert_eq!(user.call("get", &[Value::I32(1)]), Ok(vec![handle(4)]));
    user.call("grow", &[NULL, Value::I32(3)]).unwrap();
    assert_eq!(owner.call("size", &[]), Ok(vec![Value::I32(5)]));
}

#[test]
fn the_link_checks_are_the_engines_in_its_order() {
    let bytes = over_import(3, Some(8));
    let message = |imports: Imports| {
        let error = link_error(&bytes, imports);
        assert_eq!(error.kind, LinkErrorKind::Table);
        error.message
    };
    let provide = |table: &Table| {
        let mut imports = Imports::new();
        imports.table("env", "t", table);
        imports
    };
    let mut other = Imports::new();
    other.module("env");
    assert_eq!(
        message(other),
        "Table import env:t is not an instance of WebAssembly.Table"
    );
    let mut memory = Imports::new();
    memory.memory("env", "t", &Memory::new(1, None).unwrap());
    assert_eq!(
        message(memory),
        "Table import env:t is not an instance of WebAssembly.Table"
    );
    assert_eq!(
        message(provide(&host_table(2, Some(8), 10, NULL))),
        "Table import env:t provided an 'initial' that is too small"
    );
    assert_eq!(
        message(provide(&host_table(3, None, 10, NULL))),
        "Table import env:t does not have a 'maximum' but the module requires that it does"
    );
    assert_eq!(
        message(provide(&host_table(3, Some(9), 10, NULL))),
        "Imported Table env:t 'maximum' is larger than the module's expected 'maximum'"
    );
    // The size comes before the maximum, and the maximum before the type.
    let funcs = Table::new(RefType::FuncRef, 3, Some(8), 10, Value::FuncRef(None)).unwrap();
    assert_eq!(
        message(provide(&funcs)),
        "Table import env:t provided a 'type' that is wrong"
    );
    let too_small = Table::new(RefType::FuncRef, 1, Some(9), 10, Value::FuncRef(None)).unwrap();
    assert_eq!(
        message(provide(&too_small)),
        "Table import env:t provided an 'initial' that is too small"
    );
    // A table of exactly the declared maximum is fine, and so is a smaller one.
    linked(&bytes, &host_table(3, Some(8), 10, NULL));
    linked(&bytes, &host_table(5, Some(4 + 3), 10, NULL));
    // A module nobody declared is a missing module.
    let error = link_error(&bytes, Imports::new());
    assert_eq!(error.kind, LinkErrorKind::MissingModule);
    assert_eq!(error.message, "import env:t must be an object");
}

#[test]
fn a_segment_writes_into_an_imported_table_and_checks_its_size() {
    let mut m = Module::new();
    m.import_table_of("env", "t", EXTERNREF, 1, None);
    m.active_extern_expressions(0, 1, &[Code::new().ref_null_extern()]);
    m.export_func("size", &[], &[I32], &[], Code::new().table_size(0));
    let bytes = m.build();
    let table = host_table(3, None, 10, handle(2));
    let instance = linked(&bytes, &table);
    assert_eq!(entries(&table), [handle(2), NULL, handle(2)]);
    drop(instance);
    // Too small for the segment: the instantiation fails and nothing is
    // written to a table that is not there.
    let small = host_table(1, None, 10, handle(2));
    let mut imports = Imports::new();
    imports.table("env", "t", &small);
    match Instance::with_imports(&bytes, imports) {
        Err(InstantiateError::Segment(message)) => {
            assert_eq!(
                message,
                "Element is trying to set an out of bounds table index"
            );
        }
        other => panic!("{:?}", other.err()),
    }
    assert_eq!(entries(&small), [handle(2)]);
}

#[test]
fn copies_between_aliased_and_distinct_tables_move_entries() {
    // Table 0 is imported twice (as 0 and 1), table 2 is the module's own.
    let mut m = Module::new();
    m.import_table_of("env", "a", EXTERNREF, 4, None);
    m.import_table_of("env", "a", EXTERNREF, 4, None);
    m.table_of(EXTERNREF, 4, None);
    m.export("own", 1, 2);
    m.export_func(
        "alias",
        &[I32, I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).table_copy(1, 0),
    );
    m.export_func(
        "across",
        &[I32, I32, I32],
        &[],
        &[],
        Code::new().get(0).get(1).get(2).table_copy(2, 0),
    );
    let table = host_table(4, None, 10, NULL);
    table.set(0, handle(1)).unwrap();
    table.set(1, handle(2)).unwrap();
    let mut imports = Imports::new();
    imports.table("env", "a", &table);
    let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
    // Overlapping copy through two names of one table: as `memmove`.
    instance
        .call("alias", &[Value::I32(1), Value::I32(0), Value::I32(2)])
        .unwrap();
    assert_eq!(entries(&table), [handle(1), handle(1), handle(2), NULL]);
    instance
        .call("across", &[Value::I32(0), Value::I32(1), Value::I32(3)])
        .unwrap();
    let own = instance.exported_table("own").unwrap();
    assert_eq!(entries(&own), [handle(1), handle(2), NULL, NULL]);
    assert_eq!(
        instance.call("across", &[Value::I32(2), Value::I32(0), Value::I32(3)]),
        Err(CallError::Trap(Trap::OutOfBoundsTable))
    );
}

#[test]
fn the_externrefs_an_instance_holds_are_visible_to_its_host() {
    let mut m = Module::new();
    m.import_table_of("env", "t", EXTERNREF, 2, None);
    m.table_of(EXTERNREF, 2, None);
    let slot = m.global(EXTERNREF, true, Code::new().ref_null_extern());
    m.export_func(
        "keep",
        &[I32],
        &[],
        &[],
        // own[0] = shared[arg]; slot = shared[arg]
        Code::new()
            .i32(0)
            .get(0)
            .table_get(0)
            .table_set(1)
            .get(0)
            .table_get(0)
            .global_set(slot),
    );
    let table = host_table(2, None, 10, NULL);
    table.set(0, handle(11)).unwrap();
    table.set(1, handle(22)).unwrap();
    let mut imports = Imports::new();
    imports.table("env", "t", &table);
    let mut instance = Instance::with_imports(&m.build(), imports).unwrap();
    let seen = |instance: &Instance| {
        let mut seen = Vec::new();
        instance.visit_externrefs(&mut |h| seen.push(h));
        seen.sort_unstable();
        seen
    };
    assert_eq!(seen(&instance), [11, 22]);
    instance.call("keep", &[Value::I32(1)]).unwrap();
    // The host's table, the instance's own table (a copy) and its global.
    assert_eq!(seen(&instance), [11, 22, 22, 22]);
    table.set(1, NULL).unwrap();
    assert_eq!(seen(&instance), [11, 22, 22]);
    let mut from_table = Vec::new();
    table.visit_handles(&mut |h| from_table.push(h));
    assert_eq!(from_table, [11]);
    let funcs = Table::new(RefType::FuncRef, 2, None, 4, Value::FuncRef(Some(0))).unwrap();
    // A table the host made holds the host's handles whatever its element type.
    let mut from_funcs = Vec::new();
    funcs.visit_handles(&mut |h| from_funcs.push(h));
    assert_eq!(from_funcs, [0, 0]);
}

/// A module with a function no export names, which its funcref table holds.
fn hidden_function_module() -> Vec<u8> {
    let mut m = Module::new();
    let seven = m.ty(&[], &[I32]);
    let inc = m.ty(&[I32], &[I32]);
    let shown = m.func(seven, &[], Code::new().i32(7));
    let hidden = m.func(inc, &[], Code::new().get(0).i32(1).op(0x6a));
    m.table_of(FUNCREF, 3, Some(5));
    m.elements(0, 0, &[shown, hidden]);
    m.export("tab", 1, 0);
    m.export("seven", 0, shown);
    m.export_func(
        "through",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).i32(3).call_indirect(inc, 0),
    );
    m.build()
}

#[test]
fn a_function_no_export_names_is_called_by_its_index() {
    let mut instance = Instance::new(&hidden_function_module()).unwrap();
    assert_eq!(instance.function_index("seven"), Some(0));
    assert_eq!(
        instance.function_type_at(1).unwrap().params,
        [ValueType::I32]
    );
    assert!(
        instance.function_type_at(2).is_some(),
        "the exported `through`"
    );
    assert!(instance.function_type_at(3).is_none());
    assert_eq!(
        instance.call_index(1, &[Value::I32(41)]),
        Ok(vec![Value::I32(42)])
    );
    assert_eq!(instance.call_index(0, &[]), Ok(vec![Value::I32(7)]));
    assert_eq!(
        instance.call_index(3, &[]),
        Err(CallError::BadFunctionReference(3))
    );
    assert_eq!(
        instance.call_index(1, &[]),
        Err(CallError::ArgumentCount {
            expected: 1,
            found: 0
        })
    );
}

#[test]
fn a_funcref_table_exported_holds_the_functions_of_its_instance() {
    let instance = Instance::new(&hidden_function_module()).unwrap();
    let table = instance.exported_table("tab").unwrap();
    assert_eq!(table.element(), RefType::FuncRef);
    assert_eq!(table.get(0), Some(Value::FuncRef(Some(0))));
    assert_eq!(table.get(1), Some(Value::FuncRef(Some(1))));
    assert_eq!(table.get(2), Some(Value::FuncRef(None)));
    // The instance runs what the host writes.
    table.set(2, Value::FuncRef(Some(1))).unwrap();
    assert_eq!(table.get(2), Some(Value::FuncRef(Some(1))));
    assert_eq!(table.grow(2, Value::FuncRef(Some(0))), Ok(3));
    assert_eq!(table.len(), 5);
    assert_eq!(table.grow(1, Value::FuncRef(None)), Err(TableError::Full));
    // Its entries are indices, not handles of a host.
    table.visit_handles(&mut |h| panic!("{h}"));
}

#[test]
fn a_funcref_table_the_host_made_holds_the_hosts_handles() {
    let table = Table::new(RefType::FuncRef, 2, None, 4, Value::FuncRef(Some(9))).unwrap();
    table.set(1, Value::FuncRef(None)).unwrap();
    let mut seen = Vec::new();
    table.visit_handles(&mut |h| seen.push(h));
    assert_eq!(seen, [9]);
    assert_eq!(table.grow(1, Value::FuncRef(Some(4))), Ok(2));
    assert_eq!(table.get(2), Some(Value::FuncRef(Some(4))));
}
