// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use crate::{
    bytecode::instructions,
    compiler::{Script, compile},
    interpreter::RuntimeValue as V,
    values::ValueBits as Bits,
};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn ret(script: &Script) -> Origin {
    let b = script.function_block(0).unwrap();
    let op = instructions(&b.bytecode().bytes)
        .map(Result::unwrap)
        .find(|i| i.opcode().name == "op_ret")
        .unwrap();
    Origin {
        function: Some(0),
        pc: op.offset(),
    }
}

fn fixture() -> Script {
    script("function f(a,b){var n=a+b;return n*2}")
}

fn frame(code: &Script) -> Vec<V> {
    vec![V::text("old"); code.function_block(0).unwrap().locals()]
}

fn every(code: &Script, step: usize) -> Vec<Write> {
    (0..frame(code).len())
        .map(|local| Write { local, step })
        .collect()
}

#[test]
fn exact_scalar_encodings_and_inverse_arithmetic() {
    let code = fixture();
    let origin = ret(&code);
    let banks = Banks {
        registers: 1,
        spills: 1,
    };
    let a = Recipe::Read(Location::Register(0));
    let b = Recipe::Read(Location::Spill(0));
    for (x, y, op, expected) in [
        (
            Native::Boolean(false),
            Native::Boolean(true),
            Recipe::Copy(1),
            Bits::from_bool(true),
        ),
        (
            Native::Int32(i32::MIN),
            Native::Int32(1),
            Recipe::UndoAdd(0, 1),
            Bits::from_i32(i32::MAX),
        ),
        (
            Native::Int32(i32::MAX),
            Native::Int32(1),
            Recipe::Add(0, 1),
            Bits::from_i64(1 << 31),
        ),
        (
            Native::Int52((1 << 51) - 1),
            Native::Int32(1),
            Recipe::Sub(0, 1),
            Bits::from_i64((1 << 51) - 2),
        ),
        (
            Native::Int32(0),
            Native::Double(-1.),
            Recipe::Mul(0, 1),
            Bits::from_number_purified(-0.),
        ),
        (
            Native::Double(-0.),
            Native::Int32(0),
            Recipe::Copy(0),
            Bits::from_number_purified(-0.),
        ),
        (
            Native::Double(f64::from_bits(u64::MAX)),
            Native::Int32(0),
            Recipe::Copy(0),
            Bits::nan(),
        ),
    ] {
        let p = Plan::validate(&code, origin, banks, &[a, b, op], &every(&code, 2)).unwrap();
        let image = Input {
            origin,
            registers: &[x],
            spills: &[y],
            receiver: None,
            arguments: &[],
        };
        let mut out = frame(&code);
        out.fill(V::Scalar(Bits::from_i32(0)));
        let applied = p.apply(&image, &mut out).unwrap();
        assert_eq!(applied.written, out.len());
        assert!(
            out.iter()
                .all(|v| v.as_scalar().unwrap().raw() == expected.raw())
        );
        assert_eq!(p.apply(&image, &mut out).unwrap().written, 0);
    }
}

#[test]
fn reject_malformed_descriptors_and_preserve_failed_destinations() {
    let code = fixture();
    let origin = ret(&code);
    let valid = [Recipe::Argument(0)];
    let writes = every(&code, 0);
    let check = |o, b, s: &[Recipe], w: &[Write]| Plan::validate(&code, o, b, s, w).err();
    let banks = Banks::default();
    assert_eq!(
        check(
            Origin {
                pc: usize::MAX,
                ..origin
            },
            banks,
            &valid,
            &writes
        ),
        Some(Error::Origin)
    );
    assert_eq!(
        check(
            Origin {
                function: Some(usize::MAX),
                ..origin
            },
            banks,
            &valid,
            &writes
        ),
        Some(Error::Origin)
    );
    assert_eq!(
        check(origin, banks, &[Recipe::Copy(0)], &writes),
        Some(Error::ForwardReference)
    );
    assert_eq!(
        check(origin, banks, &[Recipe::Add(usize::MAX, 0)], &writes),
        Some(Error::ForwardReference)
    );
    assert_eq!(
        check(
            origin,
            banks,
            &[Recipe::Literal(Bits::from_raw(16))],
            &writes
        ),
        Some(Error::BadValue)
    );
    for bad in [
        Recipe::Read(Location::Register(0)),
        Recipe::Read(Location::Spill(usize::MAX)),
        Recipe::Constant(usize::MAX),
        Recipe::Argument(2),
    ] {
        assert_eq!(check(origin, banks, &[bad], &writes), Some(Error::Location));
    }
    assert_eq!(
        check(
            origin,
            Banks {
                spills: usize::MAX,
                ..banks
            },
            &valid,
            &writes
        ),
        Some(Error::Limit)
    );
    assert_eq!(
        check(origin, banks, &vec![valid[0]; MAX_STEPS + 1], &writes),
        Some(Error::Limit)
    );
    assert!(matches!(
        check(origin, banks, &valid, &[]),
        Some(Error::Missing(_))
    ));
    assert_eq!(
        check(origin, banks, &valid, &[writes[0]; 2]),
        Some(Error::Duplicate)
    );
    assert_eq!(
        check(
            origin,
            banks,
            &valid,
            &[Write {
                local: usize::MAX,
                step: 0
            }]
        ),
        Some(Error::Destination)
    );

    let p = Plan::validate(
        &code,
        origin,
        banks,
        &[valid[0], Recipe::Negate(0)],
        &every(&code, 1),
    )
    .unwrap();
    let original = frame(&code);
    let mut out = original.clone();
    let mut input = Input {
        origin,
        registers: &[],
        spills: &[],
        arguments: &[V::text("no coercion")],
        receiver: None,
    };
    assert_eq!(p.apply(&input, &mut out), Err(Error::Unsupported));
    input.origin.pc += 1;
    assert_eq!(p.apply(&input, &mut out), Err(Error::Origin));
    input.origin = origin;
    input.arguments = &[];
    assert_eq!(p.apply(&input, &mut out), Err(Error::Shape));
    assert_eq!(out, original);
}

#[test]
fn full_coverage_for_exceptional_control_and_shared_key_identity() {
    let code =
        script("function f(x){var k=x;try{return x()}catch(e){return k}} print({},Symbol())");
    let origin = ret(&code);
    let steps = [Recipe::Read(Location::Register(0)), Recipe::Copy(0)];
    let mut writes = every(&code, 1);
    let banks = Banks {
        registers: 1,
        spills: 0,
    };
    let missing = writes.pop().unwrap();
    assert_eq!(
        Plan::validate(&code, origin, banks, &steps, &writes).err(),
        Some(Error::Missing(missing.local))
    );
    writes.push(missing);
    let p = Plan::validate(&code, origin, banks, &steps, &writes).unwrap();
    let mut calls = 0;
    code.execute_value_with_output(10_000, |values| {
        for value in values {
            let mut output = frame(&code);
            let image = Input {
                origin,
                registers: &[Native::Boxed(value.clone())],
                spills: &[],
                arguments: &[],
                receiver: None,
            };
            p.apply(&image, &mut output).unwrap();
            assert!(output.iter().all(|v| v == value));
            calls += 1;
        }
    })
    .unwrap();
    assert_eq!(calls, 2);
}

#[test]
fn dfg_prefix_slices_constants_and_stops_at_saved_nodes() {
    let code = fixture();
    let origin = ret(&code);
    let plan = Plan::from_dfg(&code, origin, Banks::default(), &[]).unwrap();
    assert!(
        plan.steps()
            .iter()
            .any(|r| matches!(r, Recipe::Constant(_)))
    );
    assert!(plan.steps().iter().any(|r| matches!(r, Recipe::Add(_, _))));
    let mut locals = frame(&code);
    let image = Input {
        origin,
        registers: &[],
        spills: &[],
        arguments: &[V::Scalar(Bits::from_i32(5)), V::Scalar(Bits::from_i32(16))],
        receiver: None,
    };
    let recovered = plan.apply(&image, &mut locals).unwrap();
    assert_eq!(recovered.origin, origin);
    assert_eq!(plan.writes().len(), 1);
    let dst = plan.writes()[0].local;
    assert_eq!(locals[dst], V::Scalar(Bits::from_i32(42)));
    let div = script("function f(a,b){return (a/b)*2}");
    let origin = ret(&div);
    let banks = Banks {
        spills: 1,
        ..Banks::default()
    };
    let graph = crate::dfg::build_graph(&div.function_block(0).unwrap()).unwrap();
    let id = graph
        .nodes
        .iter()
        .position(|n| n.kind == crate::dfg::NodeKind::ValueDiv)
        .unwrap();
    let build = |saved: &[(usize, Location)]| Plan::from_dfg(&div, origin, banks, saved);
    let binding = (id, Location::Spill(0));
    assert_eq!(build(&[]).err(), Some(Error::Unsupported));
    assert_eq!(build(&[binding, binding]).err(), Some(Error::Duplicate));
    assert_eq!(
        build(&[(id, Location::Register(0))]).err(),
        Some(Error::Location)
    );
    assert_eq!(
        build(&[(graph.return_node, Location::Spill(0))]).err(),
        Some(Error::Location)
    );
    let plan = build(&[binding]).unwrap();
    let mut locals = frame(&div);
    let image = Input {
        origin,
        spills: &[Native::Double(-0.)],
        arguments: &[],
        ..image
    };
    plan.apply(&image, &mut locals).unwrap();
    let bits = locals[plan.writes()[0].local].as_scalar().unwrap();
    assert_eq!(bits.raw(), Bits::from_number_purified(-0.).raw());
}

#[test]
fn unsupported_arithmetic_falls_back_without_invoking_user_code() {
    let code = fixture();
    let origin = ret(&code);
    let plan = Plan::from_dfg(&code, origin, Banks::default(), &[]).unwrap();
    let mut out = frame(&code);
    let mut image = Input {
        origin,
        registers: &[],
        spills: &[],
        arguments: &[V::text("2"), V::Scalar(Bits::from_i32(1))],
        receiver: None,
    };
    let mut saved = frame(&code);
    let dst = plan.writes()[0].local;
    saved[dst] = V::Scalar(Bits::from_raw(16));
    assert_eq!(
        plan.apply_or_full(&image, &mut out, &saved),
        Err(Error::BadValue)
    );
    assert_eq!(plan.apply_or_full(&image, &mut out, &[]), Err(Error::Shape));
    saved[dst] = V::Scalar(Bits::from_i32(42));
    image.origin.pc += 1;
    assert_eq!(
        plan.apply_or_full(&image, &mut out, &saved),
        Err(Error::Origin)
    );
    assert_eq!(out, frame(&code));
    image.origin = origin;
    assert!(matches!(
        plan.apply_or_full(&image, &mut out, &saved),
        Ok(Recovery::Full(_))
    ));
    assert_eq!(out, saved);
}

#[test]
fn longest_legal_alias_chain_is_iterative() {
    let code = fixture();
    let origin = ret(&code);
    let mut steps = vec![Recipe::Receiver];
    steps.extend((0..MAX_STEPS - 1).map(Recipe::Copy));
    let plan = Plan::validate(
        &code,
        origin,
        Banks::default(),
        &steps,
        &every(&code, MAX_STEPS - 1),
    )
    .unwrap();
    let mut out = frame(&code);
    let value = V::text("shared");
    let input = Input {
        origin,
        registers: &[],
        spills: &[],
        arguments: &[],
        receiver: Some(&value),
    };
    plan.apply(&input, &mut out).unwrap();
    assert!(out.iter().all(|v| v == &value));
}

#[test]
fn before_use_excludes_result_of_failed_op() {
    let code = fixture();
    let graph = crate::dfg::build_graph(&code.function_block(0).unwrap()).unwrap();
    let (id, node) = graph
        .nodes
        .iter()
        .enumerate()
        .find(|(_, n)| n.kind == crate::dfg::NodeKind::ValueMul)
        .unwrap();
    let origin = Origin {
        function: Some(0),
        pc: node.origin.offset,
    };
    let plan = Plan::from_dfg(&code, origin, Banks::default(), &[]).unwrap();
    assert_eq!(
        Plan::from_dfg(
            &code,
            origin,
            Banks {
                registers: 1,
                spills: 0
            },
            &[(id, Location::Register(0))]
        )
        .err(),
        Some(Error::Location)
    );
    let mut out = frame(&code);
    let input = Input {
        origin,
        registers: &[],
        spills: &[],
        arguments: &[V::Scalar(Bits::from_i32(6)), V::Scalar(Bits::from_i32(15))],
        receiver: None,
    };
    plan.apply(&input, &mut out).unwrap();
    assert_eq!(plan.writes().len(), 1);
    assert_eq!(out[plan.writes()[0].local], V::Scalar(Bits::from_i32(21)));
}

#[test]
fn pack_only_live_spills_and_reject_truncated_inputs_atomically() {
    let code = fixture();
    let origin = ret(&code);
    let plan = Plan::for_spills(&code, origin).unwrap();
    assert_eq!(plan.writes().len(), 1);
    let dst = plan.writes()[0].local;
    let mut locals = frame(&code);
    assert!(locals.len() > 1);
    let mut input = Input {
        origin,
        registers: &[],
        spills: &[],
        arguments: &[],
        receiver: None,
    };
    assert_eq!(plan.apply(&input, &mut locals), Err(Error::Shape));
    assert_eq!(locals, frame(&code));
    input.spills = &[Native::Boolean(true)];
    assert_eq!(plan.apply(&input, &mut locals).unwrap().written, 1);
    assert_eq!(locals[dst], V::Scalar(Bits::from_bool(true)));
    assert_eq!(plan.apply(&input, &mut locals).unwrap().unchanged, 1);
    assert!(
        locals
            .iter()
            .enumerate()
            .all(|(i, v)| i == dst || *v == V::text("old"))
    );
}
