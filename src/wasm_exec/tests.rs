// SPDX-License-Identifier: BSD-3-Clause
use std::fmt::Write;

use super::builder::{Code, F32, F64, I32, I64, Module, op};
use super::programs::{self, Program};
use super::*;

/// One line per call: the call and what it returned, in `Debug` form.
fn render(program: &Program) -> String {
    let mut instance = Instance::new(&program.bytes).expect("the program instantiates");
    let mut out = String::new();
    for call in &program.calls {
        let result = instance.call(call.name, &call.args);
        writeln!(out, "{}({:?}) = {:?}", call.name, call.args, result).unwrap();
    }
    out
}

fn bits(values: &[Value]) -> Vec<u64> {
    values.iter().map(|v| v.bits()).collect()
}

fn instantiate(m: &Module) -> Instance {
    Instance::new(&m.build()).expect("the module instantiates")
}

fn call(instance: &mut Instance, name: &str, args: &[Value]) -> Result<Vec<Value>, Trap> {
    instance.call(name, args).map_err(|error| match error {
        CallError::Trap(trap) => trap,
        other => panic!("unexpected call error: {other}"),
    })
}

/// The one result of `op` applied to `args`, in a module made for it.
fn evaluate(params: &[u8], result: u8, opcode: &[u8], args: &[Value]) -> Result<Value, Trap> {
    let mut code = Code::new();
    for index in 0..params.len() {
        code = code.get(index as u32);
    }
    let mut m = Module::new();
    m.export_func("f", params, &[result], &[], code.raw(opcode));
    let mut instance = instantiate(&m);
    call(&mut instance, "f", args).map(|values| values[0])
}

fn unary32(opcode: u8, a: i32) -> Result<i32, Trap> {
    match evaluate(&[I32], I32, &[opcode], &[Value::I32(a)])? {
        Value::I32(v) => Ok(v),
        other => panic!("{other:?}"),
    }
}

fn binary32(opcode: u8, a: i32, b: i32) -> Result<i32, Trap> {
    match evaluate(&[I32, I32], I32, &[opcode], &[Value::I32(a), Value::I32(b)])? {
        Value::I32(v) => Ok(v),
        other => panic!("{other:?}"),
    }
}

fn binary64(opcode: u8, a: i64, b: i64) -> Result<i64, Trap> {
    match evaluate(&[I64, I64], I64, &[opcode], &[Value::I64(a), Value::I64(b)])? {
        Value::I64(v) => Ok(v),
        other => panic!("{other:?}"),
    }
}

fn float32(opcode: u8, args: &[f32]) -> f32 {
    let args: Vec<Value> = args.iter().map(|&a| Value::F32(a)).collect();
    let params = vec![F32; args.len()];
    match evaluate(&params, F32, &[opcode], &args).unwrap() {
        Value::F32(v) => v,
        other => panic!("{other:?}"),
    }
}

fn float64(opcode: u8, args: &[f64]) -> f64 {
    let args: Vec<Value> = args.iter().map(|&a| Value::F64(a)).collect();
    let params = vec![F64; args.len()];
    match evaluate(&params, F64, &[opcode], &args).unwrap() {
        Value::F64(v) => v,
        other => panic!("{other:?}"),
    }
}

// ----- the public interface -----

#[test]
fn the_doc_example_module_adds() {
    let mut m = Module::new();
    m.export_func(
        "add",
        &[I32, I32],
        &[I32],
        &[],
        Code::new().get(0).get(1).op(op::I32_ADD),
    );
    let mut instance = instantiate(&m);
    assert_eq!(
        instance.call("add", &[Value::I32(2), Value::I32(40)]),
        Ok(vec![Value::I32(42)])
    );
    assert_eq!(
        instance.call("add", &[Value::I32(i32::MAX), Value::I32(1)]),
        Ok(vec![Value::I32(i32::MIN)])
    );
}

#[test]
fn call_reports_misuse_without_running_anything() {
    let mut m = Module::new();
    m.export_func("f", &[I32, F64], &[I32], &[], Code::new().get(0));
    let g = m.global(I32, true, Code::new().i32(1));
    m.export("g", 3, g);
    let mut instance = instantiate(&m);
    assert_eq!(
        instance.call("missing", &[]),
        Err(CallError::NoSuchExport("missing".to_string()))
    );
    assert_eq!(
        instance.call("g", &[]),
        Err(CallError::NotAFunction("g".to_string()))
    );
    assert_eq!(
        instance.call("f", &[Value::I32(1)]),
        Err(CallError::ArgumentCount {
            expected: 2,
            found: 1
        })
    );
    assert_eq!(
        instance.call("f", &[Value::I32(1), Value::F32(1.0)]),
        Err(CallError::ArgumentType {
            index: 1,
            expected: ValueType::F64,
            found: ValueType::F32
        })
    );
    assert_eq!(
        instance.call("f", &[Value::I32(7), Value::F64(1.0)]),
        Ok(vec![Value::I32(7)])
    );
}

#[test]
fn exports_can_be_listed_and_inspected() {
    let program = programs::globals();
    let instance = Instance::new(&program.bytes).unwrap();
    let names: Vec<(&str, ExternalKind)> = instance.exports().collect();
    assert_eq!(names.len(), 8);
    assert!(names.contains(&("counter", ExternalKind::Global)));
    assert!(names.contains(&("inc", ExternalKind::Func)));
    assert_eq!(instance.global("counter"), Some(Value::I32(5)));
    assert_eq!(instance.global("big"), Some(Value::I64(1 << 40)));
    assert_eq!(instance.global("ratio"), Some(Value::F64(1.5)));
    assert_eq!(instance.global("quarter"), Some(Value::F32(0.25)));
    assert_eq!(instance.global("inc"), None);
    assert_eq!(instance.global("nothing"), None);
    let ty = instance.function_type("scale").unwrap();
    assert_eq!(ty.params, [ValueType::F64]);
    assert_eq!(ty.results, [ValueType::F64]);
    assert!(instance.function_type("counter").is_none());
    assert!(instance.memory("counter").is_none());
}

#[test]
fn exported_memory_shows_the_data_segments_and_stores() {
    let program = programs::memory_access();
    let mut instance = Instance::new(&program.bytes).unwrap();
    {
        let memory = instance.memory("mem").unwrap();
        assert_eq!(memory.len(), 65536);
        assert_eq!(&memory[16..21], b"hello");
        assert_eq!(&memory[100..108], &[0xff, 0x80, 1, 2, 3, 4, 5, 6]);
    }
    call(
        &mut instance,
        "store32",
        &[Value::I32(0), Value::I32(0x0403_0201)],
    )
    .unwrap();
    assert_eq!(&instance.memory("mem").unwrap()[..4], &[1, 2, 3, 4]);
    call(&mut instance, "grow", &[Value::I32(2)]).unwrap();
    assert_eq!(instance.memory("mem").unwrap().len(), 3 * 65536);
}

#[test]
fn instances_of_one_module_are_independent() {
    let program = programs::globals();
    let mut first = Instance::new(&program.bytes).unwrap();
    let mut second = Instance::new(&program.bytes).unwrap();
    assert_eq!(call(&mut first, "inc", &[]), Ok(vec![Value::I32(6)]));
    assert_eq!(call(&mut first, "inc", &[]), Ok(vec![Value::I32(7)]));
    assert_eq!(call(&mut second, "inc", &[]), Ok(vec![Value::I32(6)]));
    assert_eq!(first.global("counter"), Some(Value::I32(7)));
    assert_eq!(second.global("counter"), Some(Value::I32(6)));
}

#[test]
fn float_bits_survive_the_stack_and_memory() {
    let mut m = Module::new();
    m.memory(1, None);
    m.export_func("id32", &[F32], &[F32], &[], Code::new().get(0));
    m.export_func("id64", &[F64], &[F64], &[], Code::new().get(0));
    m.export_func(
        "via_memory",
        &[F32],
        &[F32],
        &[],
        Code::new()
            .i32(4)
            .get(0)
            .mem(0x38, 2, 0)
            .i32(4)
            .mem(op::F32_LOAD, 2, 0),
    );
    let mut instance = instantiate(&m);
    let quiet = f32::from_bits(0x7fc0_0001);
    let signalling = f32::from_bits(0x7fa0_0001);
    for nan in [quiet, signalling, f32::from_bits(0xffc1_2345)] {
        let out = call(&mut instance, "id32", &[Value::F32(nan)]).unwrap();
        assert_eq!(bits(&out), [u64::from(nan.to_bits())]);
        let out = call(&mut instance, "via_memory", &[Value::F32(nan)]).unwrap();
        assert_eq!(bits(&out), [u64::from(nan.to_bits())]);
    }
    let nan64 = f64::from_bits(0x7ff8_dead_beef_0001);
    let out = call(&mut instance, "id64", &[Value::F64(nan64)]).unwrap();
    assert_eq!(bits(&out), [nan64.to_bits()]);
    let out = call(&mut instance, "id32", &[Value::F32(-0.0)]).unwrap();
    assert_eq!(bits(&out), [0x8000_0000]);
}

#[test]
fn values_report_their_types_and_bits() {
    assert_eq!(Value::I32(-1).bits(), 0xffff_ffff);
    assert_eq!(Value::I64(-1).bits(), u64::MAX);
    assert_eq!(Value::F32(1.0).bits(), 0x3f80_0000);
    assert_eq!(Value::F64(1.0).bits(), 0x3ff0_0000_0000_0000);
    for value in [
        Value::I32(-5),
        Value::I64(1 << 50),
        Value::F32(2.5),
        Value::F64(-0.125),
    ] {
        assert_eq!(Value::from_bits(value.ty(), value.bits()), Some(value));
    }
    use crate::wasm_module::RefType;
    for value in [
        Value::FuncRef(None),
        Value::FuncRef(Some(0)),
        Value::FuncRef(Some(u32::MAX)),
    ] {
        assert_eq!(value.ty(), ValueType::Ref(RefType::FuncRef));
        assert_eq!(Value::from_bits(value.ty(), value.bits()), Some(value));
    }
    // A null reference is the zero slot, so a fresh local is null.
    assert_eq!(Value::FuncRef(None).bits(), 0);
    assert_eq!(Value::FuncRef(Some(0)).bits(), 1);
    // Bits that are no reference have no value.
    for ty in [RefType::FuncRef, RefType::ExternRef] {
        assert_eq!(
            Value::from_bits(ValueType::Ref(ty), u64::from(u32::MAX) + 2),
            None
        );
    }
    for value in [
        Value::ExternRef(None),
        Value::ExternRef(Some(0)),
        Value::ExternRef(Some(u32::MAX)),
    ] {
        assert_eq!(value.ty(), ValueType::Ref(RefType::ExternRef));
        assert_eq!(Value::from_bits(value.ty(), value.bits()), Some(value));
    }
    // The same slot is a different reference in a different type.
    assert_eq!(
        Value::ExternRef(Some(7)).bits(),
        Value::FuncRef(Some(7)).bits()
    );
}

// ----- the programs -----

#[test]
fn programs_compute_what_is_expected() {
    let expected: &[(&str, &[(&str, &str)])] = &[
        (
            "factorial",
            &[
                ("fac([I64(0)])", "Ok([I64(1)])"),
                ("fac([I64(10)])", "Ok([I64(3628800)])"),
                ("fac([I64(20)])", "Ok([I64(2432902008176640000)])"),
                ("fac([I64(25)])", "Ok([I64(7034535277573963776)])"),
            ],
        ),
        (
            "loops",
            &[
                ("sum([I32(100)])", "Ok([I32(5050)])"),
                ("fib([I32(10)])", "Ok([I32(55)])"),
                ("fib([I32(46)])", "Ok([I32(1836311903)])"),
                ("fib([I32(47)])", "Ok([I32(-1323752223)])"),
                ("gcd([I32(48), I32(18)])", "Ok([I32(6)])"),
                ("gcd([I32(7), I32(0)])", "Ok([I32(7)])"),
                ("nested([I32(3), I32(4)])", "Ok([I32(12)])"),
                ("nested([I32(5), I32(0)])", "Ok([I32(0)])"),
            ],
        ),
        (
            "switch_and_select",
            &[
                ("switch([I32(0)])", "Ok([I32(100)])"),
                ("switch([I32(1)])", "Ok([I32(200)])"),
                ("switch([I32(2)])", "Ok([I32(300)])"),
                ("switch([I32(-1)])", "Ok([I32(300)])"),
                ("select([I32(10), I32(20), I32(0)])", "Ok([I32(20)])"),
                ("select([I32(10), I32(20), I32(-7)])", "Ok([I32(10)])"),
            ],
        ),
        (
            "multi_value",
            &[
                ("swap([I32(1), I32(2)])", "Ok([I32(2), I32(1)])"),
                ("sub_in_block([I32(10), I32(3)])", "Ok([I32(7)])"),
                ("carry([])", "Ok([I32(9)])"),
                ("carry_over([])", "Ok([I32(5)])"),
                ("carry_if([I32(0)])", "Ok([I32(99)])"),
                ("carry_if([I32(1)])", "Ok([I32(20)])"),
                ("early_return([])", "Ok([I32(4)])"),
                ("triangle([I32(100)])", "Ok([I32(5050)])"),
                ("if_param([I32(5)])", "Ok([I32(6)])"),
                ("if_param([I32(0)])", "Ok([I32(0)])"),
                ("if_no_else([I32(5), I32(1)])", "Ok([I32(6)])"),
                ("if_no_else([I32(5), I32(0)])", "Ok([I32(5)])"),
            ],
        ),
        (
            "unreachable_code",
            &[
                ("dead_add([])", "Ok([I32(1)])"),
                ("dead_if([])", "Ok([I32(1)])"),
                ("dead_after_return([I32(3)])", "Ok([I32(3)])"),
                ("dead_then([I32(0)])", "Ok([I32(22)])"),
                ("dead_then([I32(1)])", "Ok([I32(11)])"),
                ("trap([])", "Err(Trap(Unreachable))"),
            ],
        ),
        (
            "call_indirect",
            &[
                ("dispatch([I32(0), I32(10)])", "Ok([I32(11)])"),
                ("dispatch([I32(1), I32(10)])", "Ok([I32(20)])"),
                ("dispatch([I32(2), I32(10)])", "Ok([I32(-10)])"),
                ("dispatch([I32(3), I32(10)])", "Err(Trap(BadSignature))"),
                ("dispatch([I32(4), I32(10)])", "Err(Trap(BadSignature))"),
                (
                    "dispatch([I32(5), I32(10)])",
                    "Err(Trap(OutOfBoundsCallIndirect))",
                ),
                (
                    "dispatch([I32(-1), I32(10)])",
                    "Err(Trap(OutOfBoundsCallIndirect))",
                ),
            ],
        ),
        (
            "globals",
            &[
                ("scale([F64(2.0)])", "Ok([F64(3.0)])"),
                ("set_quarter([F32(-0.5)])", "Ok([F32(-0.5)])"),
                ("read_big([])", "Ok([I64(1099511627776)])"),
            ],
        ),
        (
            "memory_access",
            &[
                ("load8u([I32(16)])", "Ok([I32(104)])"),
                ("load8s([I32(100)])", "Ok([I32(-1)])"),
                ("load16s([I32(100)])", "Ok([I32(-32513)])"),
                ("i64load8s([I32(100)])", "Ok([I64(-1)])"),
                ("i64load32u([I32(100)])", "Ok([I64(33652991)])"),
                ("load32([I32(65533)])", "Err(Trap(OutOfBoundsMemory))"),
                ("load8u([I32(65535)])", "Ok([I32(0)])"),
                ("load8u([I32(-1)])", "Err(Trap(OutOfBoundsMemory))"),
                ("load32_off([I32(65528)])", "Ok([I32(0)])"),
                ("load32_off([I32(65529)])", "Err(Trap(OutOfBoundsMemory))"),
                ("load8u_off([I32(1)])", "Err(Trap(OutOfBoundsMemory))"),
                ("grow([I32(5)])", "Ok([I32(-1)])"),
                (
                    "store8([I32(196608), I32(7)])",
                    "Err(Trap(OutOfBoundsMemory))",
                ),
            ],
        ),
        (
            "bulk_memory",
            &[
                (
                    "init([I32(200), I32(3), I32(3)])",
                    "Err(Trap(OutOfBoundsMemory))",
                ),
                ("init([I32(65535), I32(0), I32(1)])", "Ok([])"),
                ("init([I32(65536), I32(0), I32(0)])", "Ok([])"),
                (
                    "init([I32(65537), I32(0), I32(0)])",
                    "Err(Trap(OutOfBoundsMemory))",
                ),
                (
                    "init_active([I32(0), I32(0), I32(1)])",
                    "Err(Trap(OutOfBoundsMemory))",
                ),
                ("init_active([I32(0), I32(0), I32(0)])", "Ok([])"),
                (
                    "fill([I32(65536), I32(1), I32(1)])",
                    "Err(Trap(OutOfBoundsMemory))",
                ),
                ("copy([I32(0), I32(65536), I32(0)])", "Ok([])"),
                ("load8([I32(1002)])", "Ok([I32(3)])"),
            ],
        ),
        (
            "arithmetic_traps",
            &[
                ("i32_div_s([I32(-7), I32(2)])", "Ok([I32(-3)])"),
                ("i32_div_s([I32(1), I32(0)])", "Err(Trap(DivisionByZero))"),
                (
                    "i32_div_s([I32(-2147483648), I32(-1)])",
                    "Err(Trap(IntegerOverflow))",
                ),
                ("i32_rem_s([I32(-2147483648), I32(-1)])", "Ok([I32(0)])"),
                ("i32_div_u([I32(-7), I32(2)])", "Ok([I32(2147483644)])"),
                (
                    "i64_div_s([I64(-9223372036854775808), I64(-1)])",
                    "Err(Trap(IntegerOverflow))",
                ),
                ("i64_rem_u([I64(1), I64(0)])", "Err(Trap(DivisionByZero))"),
                ("trunc_f32_s([F32(NaN)])", "Err(Trap(OutOfBoundsTrunc))"),
                ("trunc_f64_u([F64(-0.99)])", "Ok([I64(0)])"),
                ("trunc_f64_u([F64(-1.0)])", "Err(Trap(OutOfBoundsTrunc))"),
                ("sat_f64_s([F64(1e20)])", "Ok([I32(2147483647)])"),
                ("sat_f64_s([F64(NaN)])", "Ok([I32(0)])"),
            ],
        ),
        (
            "start_function",
            &[
                ("get([])", "Ok([I32(42)])"),
                ("peek([])", "Ok([I32(4660)])"),
            ],
        ),
        (
            "recursion",
            &[
                ("depth([I32(1000)])", "Ok([I32(1000)])"),
                ("is_even([I32(501)])", "Ok([I32(0)])"),
                ("is_odd([I32(501)])", "Ok([I32(1)])"),
                ("forever([])", "Err(Trap(StackOverflow))"),
                ("depth([I32(10)])", "Ok([I32(10)])"),
            ],
        ),
        (
            "locals_and_floats",
            &[
                ("zeroed([I32(-1)])", "Ok([F64(-1.0)])"),
                ("hypot([F64(3.0), F64(4.0)])", "Ok([F64(5.0)])"),
                ("hypot([F64(1e200), F64(1e200)])", "Ok([F64(inf)])"),
                ("tee([I32(7)])", "Ok([I32(98)])"),
            ],
        ),
    ];
    let all = programs::all();
    assert_eq!(all.len(), expected.len());
    for (program, (name, lines)) in all.iter().zip(expected) {
        assert_eq!(program.name, *name);
        let rendered = render(program);
        for (call, result) in *lines {
            let line = format!("{call} = {result}");
            assert!(
                rendered.lines().any(|l| l == line),
                "{name}: missing {line}\nin:\n{rendered}"
            );
        }
    }
}

// ----- numeric semantics -----

#[test]
fn integer_operators_wrap_and_trap_like_the_spec() {
    // i32
    assert_eq!(binary32(op::I32_ADD, i32::MAX, 1), Ok(i32::MIN));
    assert_eq!(binary32(op::I32_SUB, i32::MIN, 1), Ok(i32::MAX));
    assert_eq!(binary32(op::I32_MUL, 0x10000, 0x10000), Ok(0));
    assert_eq!(binary32(op::I32_SHL, 1, 33), Ok(2));
    assert_eq!(binary32(0x75, -8, 33), Ok(-4), "shr_s masks the count");
    assert_eq!(binary32(0x76, -8, 28), Ok(15), "shr_u");
    assert_eq!(binary32(0x77, 0x8000_0001u32 as i32, 33), Ok(3), "rotl");
    assert_eq!(binary32(0x78, 3, 1), Ok(0x8000_0001u32 as i32), "rotr");
    assert_eq!(unary32(0x67, 0), Ok(32), "clz 0");
    assert_eq!(unary32(0x68, 0), Ok(32), "ctz 0");
    assert_eq!(unary32(0x69, -1), Ok(32), "popcnt");
    assert_eq!(unary32(op::I32_EQZ, 0), Ok(1));
    assert_eq!(unary32(0xc0, 0x80), Ok(-128), "extend8_s");
    assert_eq!(unary32(0xc1, 0x8000), Ok(-32768), "extend16_s");
    assert_eq!(binary32(op::I32_LT_U, -1, 1), Ok(0));
    assert_eq!(binary32(op::I32_LT_S, -1, 1), Ok(1));
    assert_eq!(binary32(op::I32_DIV_S, 7, 0), Err(Trap::DivisionByZero));
    assert_eq!(binary32(op::I32_DIV_U, 7, 0), Err(Trap::DivisionByZero));
    assert_eq!(binary32(op::I32_REM_S, 7, 0), Err(Trap::DivisionByZero));
    assert_eq!(binary32(op::I32_REM_U, 7, 0), Err(Trap::DivisionByZero));
    assert_eq!(
        binary32(op::I32_DIV_S, i32::MIN, -1),
        Err(Trap::IntegerOverflow)
    );
    assert_eq!(binary32(op::I32_REM_S, i32::MIN, -1), Ok(0));
    assert_eq!(binary32(op::I32_REM_S, -7, 2), Ok(-1));
    assert_eq!(binary32(op::I32_DIV_U, -1, 2), Ok(i32::MAX));
    // i64
    assert_eq!(binary64(op::I64_ADD, i64::MAX, 1), Ok(i64::MIN));
    assert_eq!(binary64(op::I64_MUL, 1 << 32, 1 << 32), Ok(0));
    assert_eq!(binary64(0x86, 1, 65), Ok(2), "shl masks the count");
    assert_eq!(binary64(0x87, -16, 66), Ok(-4), "shr_s");
    assert_eq!(binary64(0x88, -1, 60), Ok(15), "shr_u");
    assert_eq!(binary64(0x89, i64::MIN | 1, 1), Ok(3), "rotl");
    assert_eq!(binary64(0x8a, 1, 1), Ok(i64::MIN), "rotr");
    assert_eq!(
        binary64(op::I64_DIV_S, i64::MIN, -1),
        Err(Trap::IntegerOverflow)
    );
    assert_eq!(binary64(op::I64_REM_S, i64::MIN, -1), Ok(0));
    assert_eq!(binary64(op::I64_DIV_U, 1, 0), Err(Trap::DivisionByZero));
    assert_eq!(binary64(op::I64_REM_U, -1, 10), Ok(5));
    assert_eq!(
        evaluate(&[I64], I32, &[0xa7], &[Value::I64(0x1_2345_6789)]),
        Ok(Value::I32(0x2345_6789))
    );
    assert_eq!(
        evaluate(&[I32], I64, &[0xac], &[Value::I32(-1)]),
        Ok(Value::I64(-1))
    );
    assert_eq!(
        evaluate(&[I32], I64, &[0xad], &[Value::I32(-1)]),
        Ok(Value::I64(0xffff_ffff))
    );
    assert_eq!(
        evaluate(&[I64], I64, &[0xc4], &[Value::I64(0x8000_0000)]),
        Ok(Value::I64(-0x8000_0000))
    );
}

#[test]
fn float_operators_follow_ieee_and_the_spec() {
    assert_eq!(float32(0x90, &[2.5]), 2.0, "nearest ties to even");
    assert_eq!(float32(0x90, &[3.5]), 4.0);
    assert_eq!(float32(0x90, &[-0.5]).to_bits(), (-0.0f32).to_bits());
    assert_eq!(float64(0x9e, &[0.5]).to_bits(), 0.0f64.to_bits());
    assert_eq!(float64(0x9e, &[-1.5]), -2.0);
    assert_eq!(
        float32(0x8d, &[-0.5]).to_bits(),
        (-0.0f32).to_bits(),
        "ceil"
    );
    assert_eq!(float32(0x8e, &[-0.5]), -1.0, "floor");
    assert_eq!(float32(0x8f, &[-1.9]), -1.0, "trunc");
    assert_eq!(
        float32(0x96, &[-0.0, 0.0]).to_bits(),
        (-0.0f32).to_bits(),
        "min"
    );
    assert_eq!(float32(0x96, &[0.0, -0.0]).to_bits(), (-0.0f32).to_bits());
    assert_eq!(
        float32(0x97, &[-0.0, 0.0]).to_bits(),
        0.0f32.to_bits(),
        "max"
    );
    assert_eq!(float64(0xa5, &[0.0, -0.0]).to_bits(), 0.0f64.to_bits());
    assert_eq!(float64(0xa4, &[0.0, -0.0]).to_bits(), (-0.0f64).to_bits());
    assert!(float32(0x96, &[f32::NAN, 1.0]).is_nan());
    assert!(float64(0xa5, &[1.0, f64::NAN]).is_nan());
    assert_eq!(float32(0x96, &[1.0, 2.0]), 1.0);
    assert_eq!(float64(0xa5, &[1.0, 2.0]), 2.0);
    assert_eq!(float32(0x98, &[1.0, -0.0]), -1.0, "copysign");
    assert_eq!(float64(0xa6, &[-3.0, 2.0]), 3.0);
    assert_eq!(float32(0x8b, &[-0.0]).to_bits(), 0, "abs");
    assert_eq!(float32(0x8c, &[0.0]).to_bits(), 0x8000_0000, "neg");
    assert_eq!(float64(0x9a, &[0.0]).to_bits(), 0x8000_0000_0000_0000);
    assert!(float32(0x91, &[-1.0]).is_nan(), "sqrt");
    assert_eq!(float64(0x9f, &[2.25]), 1.5);
    assert_eq!(float32(0x92, &[0.1, 0.2]), 0.1f32 + 0.2f32);
    assert_eq!(float64(0xa3, &[1.0, 0.0]), f64::INFINITY);
    assert!(float64(0xa3, &[0.0, 0.0]).is_nan());
    // Comparisons with NaN.
    let compare32 = |opcode: u8, a: f32, b: f32| {
        evaluate(&[F32, F32], I32, &[opcode], &[Value::F32(a), Value::F32(b)]).unwrap()
    };
    assert_eq!(compare32(0x5b, f32::NAN, f32::NAN), Value::I32(0), "eq");
    assert_eq!(compare32(0x5c, f32::NAN, f32::NAN), Value::I32(1), "ne");
    assert_eq!(compare32(0x5d, f32::NAN, 1.0), Value::I32(0), "lt");
    assert_eq!(compare32(0x60, 1.0, f32::NAN), Value::I32(0), "ge");
    assert_eq!(compare32(0x5b, 0.0, -0.0), Value::I32(1));
    assert_eq!(compare32(0x5f, 1.0, 1.0), Value::I32(1), "le");
}

#[test]
fn conversions_round_saturate_and_trap_like_the_spec() {
    let trunc =
        |opcode: u8, from: Value, to: u8| evaluate(&[from.ty_byte()], to, &[opcode], &[from]);
    // i32.trunc_f32_s: the first value past each end traps.
    assert_eq!(
        trunc(0xa8, Value::F32(-2147483648.0), I32),
        Ok(Value::I32(i32::MIN))
    );
    assert_eq!(
        trunc(0xa8, Value::F32(2147483520.0), I32),
        Ok(Value::I32(2147483520))
    );
    assert_eq!(
        trunc(0xa8, Value::F32(2147483648.0), I32),
        Err(Trap::OutOfBoundsTrunc)
    );
    assert_eq!(
        trunc(0xa8, Value::F32(f32::NAN), I32),
        Err(Trap::OutOfBoundsTrunc)
    );
    // i32.trunc_f64_s accepts everything that truncates into range.
    assert_eq!(
        trunc(0xaa, Value::F64(-2147483648.9), I32),
        Ok(Value::I32(i32::MIN))
    );
    assert_eq!(
        trunc(0xaa, Value::F64(2147483647.9), I32),
        Ok(Value::I32(i32::MAX))
    );
    assert_eq!(
        trunc(0xaa, Value::F64(-2147483649.0), I32),
        Err(Trap::OutOfBoundsTrunc)
    );
    // Unsigned: negative fractions truncate to zero, -1 traps.
    assert_eq!(trunc(0xab, Value::F64(-0.9), I32), Ok(Value::I32(0)));
    assert_eq!(
        trunc(0xab, Value::F64(-1.0), I32),
        Err(Trap::OutOfBoundsTrunc)
    );
    assert_eq!(
        trunc(0xab, Value::F64(4294967295.9), I32),
        Ok(Value::I32(-1))
    );
    assert_eq!(
        trunc(0xab, Value::F64(4294967296.0), I32),
        Err(Trap::OutOfBoundsTrunc)
    );
    assert_eq!(
        trunc(0xb0, Value::F64(-9223372036854775808.0), I64),
        Ok(Value::I64(i64::MIN))
    );
    assert_eq!(
        trunc(0xb0, Value::F64(9223372036854775808.0), I64),
        Err(Trap::OutOfBoundsTrunc)
    );
    assert_eq!(
        trunc(0xb1, Value::F64(18446744073709549568.0), I64),
        Ok(Value::I64(-2048))
    );
    assert_eq!(
        trunc(0xb1, Value::F64(f64::INFINITY), I64),
        Err(Trap::OutOfBoundsTrunc)
    );
    // Saturating forms never trap.
    let sat =
        |which: u8, from: Value, to: u8| evaluate(&[from.ty_byte()], to, &[0xfc, which], &[from]);
    assert_eq!(sat(0, Value::F32(f32::NAN), I32), Ok(Value::I32(0)));
    assert_eq!(sat(0, Value::F32(1e20), I32), Ok(Value::I32(i32::MAX)));
    assert_eq!(sat(0, Value::F32(-1e20), I32), Ok(Value::I32(i32::MIN)));
    assert_eq!(sat(1, Value::F32(-5.0), I32), Ok(Value::I32(0)));
    assert_eq!(sat(1, Value::F32(1e20), I32), Ok(Value::I32(-1)));
    assert_eq!(sat(3, Value::F64(4294967295.5), I32), Ok(Value::I32(-1)));
    assert_eq!(
        sat(4, Value::F32(f32::NEG_INFINITY), I64),
        Ok(Value::I64(i64::MIN))
    );
    assert_eq!(sat(5, Value::F32(f32::INFINITY), I64), Ok(Value::I64(-1)));
    assert_eq!(sat(6, Value::F64(1e300), I64), Ok(Value::I64(i64::MAX)));
    assert_eq!(sat(7, Value::F64(-1.0), I64), Ok(Value::I64(0)));
    // Integer to float rounds to nearest even.
    assert_eq!(
        evaluate(&[I32], F32, &[0xb3], &[Value::I32(-1)]),
        Ok(Value::F32(4294967296.0))
    );
    assert_eq!(
        evaluate(&[I32], F32, &[0xb2], &[Value::I32(16777217)]),
        Ok(Value::F32(16777216.0))
    );
    assert_eq!(
        evaluate(&[I64], F64, &[0xba], &[Value::I64(-1)]),
        Ok(Value::F64(18446744073709551616.0))
    );
    assert_eq!(
        evaluate(&[I64], F32, &[0xb5], &[Value::I64(-1)]),
        Ok(Value::F32(18446744073709551616.0))
    );
    assert_eq!(
        evaluate(&[F64], F32, &[0xb6], &[Value::F64(1e300)]),
        Ok(Value::F32(f32::INFINITY))
    );
    assert_eq!(
        evaluate(&[F32], F64, &[0xbb], &[Value::F32(0.1)]),
        Ok(Value::F64(f64::from(0.1f32)))
    );
    // Reinterpretations keep the bits.
    assert_eq!(
        evaluate(&[F32], I32, &[0xbc], &[Value::F32(-0.0)]),
        Ok(Value::I32(i32::MIN))
    );
    assert_eq!(
        evaluate(&[I64], F64, &[0xbf], &[Value::I64(0x7ff0_0000_0000_0000)]),
        Ok(Value::F64(f64::INFINITY))
    );
}

impl Value {
    fn ty_byte(self) -> u8 {
        match self {
            Value::I32(_) => I32,
            Value::I64(_) => I64,
            Value::F32(_) => F32,
            Value::F64(_) => F64,
            Value::FuncRef(_) => 0x70,
            Value::ExternRef(_) => 0x6f,
        }
    }
}

// ----- traps, state and instantiation -----

#[test]
fn a_trap_leaves_earlier_effects_and_the_instance_usable() {
    let mut m = Module::new();
    m.memory(1, None);
    let counter = m.global(I32, true, Code::new().i32(0));
    m.export("counter", 3, counter);
    m.export_func(
        "bump_then_fail",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .global_get(counter)
            .i32(1)
            .op(op::I32_ADD)
            .global_set(counter)
            .i32(0)
            .i32(0x55)
            .mem(op::I32_STORE8, 0, 0)
            .i32(1)
            .get(0)
            .op(op::I32_DIV_S),
    );
    let mut instance = instantiate(&m);
    assert_eq!(
        call(&mut instance, "bump_then_fail", &[Value::I32(2)]),
        Ok(vec![Value::I32(0)])
    );
    assert_eq!(
        call(&mut instance, "bump_then_fail", &[Value::I32(0)]),
        Err(Trap::DivisionByZero)
    );
    assert_eq!(instance.global("counter"), Some(Value::I32(2)));
    assert_eq!(
        call(&mut instance, "bump_then_fail", &[Value::I32(1)]),
        Ok(vec![Value::I32(1)])
    );
    assert_eq!(instance.global("counter"), Some(Value::I32(3)));
}

#[test]
fn segments_and_the_start_function_fail_with_the_engines_messages() {
    let build = |memory: (u32, Option<u32>), offset: i32, bytes: &[u8]| {
        let mut m = Module::new();
        m.memory(memory.0, memory.1);
        m.data(offset, bytes);
        m.build()
    };
    let error = |bytes: Vec<u8>| Instance::new(&bytes).err().expect("it must fail");
    assert_eq!(
        error(build((1, None), 65535, &[1, 2])),
        InstantiateError::Segment(
            "Invalid data segment initialization: segment of 2 bytes memory of 65536 bytes, at offset 65535, segment writes outside of memory".to_string()
        )
    );
    assert_eq!(
        error(build((0, None), 0, &[1])),
        InstantiateError::Segment(
            "Invalid data segment initialization: segment of 1 bytes memory of 0 bytes, at offset 0, segment is too big".to_string()
        )
    );
    assert!(Instance::new(&build((1, None), 65535, &[1])).is_ok());
    assert!(Instance::new(&build((1, None), 65536, &[])).is_ok());
    assert!(Instance::new(&build((1, None), 65537, &[])).is_err());

    let mut m = Module::new();
    m.table(2, None);
    let ty = m.ty(&[], &[]);
    let f = m.func(ty, &[], Code::new());
    m.elements(0, 1, &[f, f]);
    assert_eq!(
        error(m.build()),
        InstantiateError::Segment(
            "Element is trying to set an out of bounds table index".to_string()
        )
    );

    let mut m = Module::new();
    let ty = m.ty(&[], &[]);
    let start = m.func(ty, &[], Code::new().op(op::UNREACHABLE));
    m.start(start);
    assert_eq!(error(m.build()), InstantiateError::Start(Trap::Unreachable));
}

#[test]
fn data_segments_apply_in_order() {
    let mut m = Module::new();
    m.memory(1, None);
    m.data(0, &[1, 1, 1, 1]);
    m.data(2, &[2, 2]);
    m.export("mem", 2, 0);
    let instance = instantiate(&m);
    assert_eq!(&instance.memory("mem").unwrap()[..5], &[1, 1, 2, 2, 0]);
}

#[test]
fn global_initialisers_can_read_earlier_globals() {
    // The engine accepts `global.get` of an earlier immutable global in an
    // initialiser, and so does this executor.
    let mut m = Module::new();
    let a = m.global(I32, false, Code::new().i32(40));
    let b = m.global(I32, false, Code::new().global_get(a));
    m.export("b", 3, b);
    let instance = instantiate(&m);
    assert_eq!(instance.global("b"), Some(Value::I32(40)));
}

// ----- limits -----

#[test]
fn call_depth_and_operand_stack_are_bounded() {
    let program = programs::recursion();
    let limits = Limits {
        max_call_depth: 50,
        ..Limits::default()
    };
    let mut instance = Instance::with_limits(&program.bytes, limits).unwrap();
    assert_eq!(
        call(&mut instance, "depth", &[Value::I32(40)]),
        Ok(vec![Value::I32(40)])
    );
    assert_eq!(
        call(&mut instance, "depth", &[Value::I32(100)]),
        Err(Trap::StackOverflow)
    );
    assert_eq!(
        call(&mut instance, "forever", &[]),
        Err(Trap::StackOverflow)
    );
    // The instance still works after an overflow.
    assert_eq!(
        call(&mut instance, "depth", &[Value::I32(3)]),
        Ok(vec![Value::I32(3)])
    );

    // Slots, not frames, can run out first.
    let mut m = Module::new();
    let me = m.next_index();
    m.export_func(
        "wide",
        &[I32],
        &[I32],
        &[(500, I32)],
        Code::new().get(0).call(me),
    );
    let limits = Limits {
        max_stack_slots: 2000,
        ..Limits::default()
    };
    let mut instance = Instance::with_limits(&m.build(), limits).unwrap();
    assert_eq!(
        call(&mut instance, "wide", &[Value::I32(1)]),
        Err(Trap::StackOverflow)
    );
    // The default limits make the same recursion fail too, not abort.
    let mut instance = Instance::new(&m.build()).unwrap();
    assert_eq!(
        call(&mut instance, "wide", &[Value::I32(1)]),
        Err(Trap::StackOverflow)
    );
}

#[test]
fn deep_but_legal_recursion_runs_on_the_default_limits() {
    let program = programs::recursion();
    let mut instance = Instance::new(&program.bytes).unwrap();
    assert_eq!(
        call(&mut instance, "depth", &[Value::I32(9000)]),
        Ok(vec![Value::I32(9000)])
    );
}

#[test]
fn fuel_ends_loops_and_resets_for_each_call() {
    let mut m = Module::new();
    m.export_func(
        "spin",
        &[],
        &[],
        &[],
        Code::new().loop_(&[0x40], Code::new().br(0)),
    );
    m.export_func(
        "count",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .block(
                &[0x40],
                Code::new().loop_(
                    &[0x40],
                    Code::new()
                        .get(0)
                        .op(op::I32_EQZ)
                        .br_if(1)
                        .get(0)
                        .i32(1)
                        .op(op::I32_SUB)
                        .set(0)
                        .br(0),
                ),
            )
            .get(0),
    );
    let limits = Limits {
        fuel: 1000,
        ..Limits::default()
    };
    let mut instance = Instance::with_limits(&m.build(), limits).unwrap();
    assert_eq!(call(&mut instance, "spin", &[]), Err(Trap::OutOfFuel));
    assert_eq!(call(&mut instance, "spin", &[]), Err(Trap::OutOfFuel));
    assert_eq!(
        call(&mut instance, "count", &[Value::I32(100)]),
        Ok(vec![Value::I32(0)])
    );
    assert_eq!(
        call(&mut instance, "count", &[Value::I32(100_000)]),
        Err(Trap::OutOfFuel)
    );
}

#[test]
fn memory_and_table_sizes_are_bounded() {
    let mut m = Module::new();
    m.memory(2000, None);
    assert!(matches!(
        Instance::new(&m.build()),
        Err(InstantiateError::Limit(_))
    ));
    let limits = Limits {
        max_memory_pages: 5000,
        ..Limits::default()
    };
    assert!(Instance::with_limits(&m.build(), limits).is_ok());

    let mut m = Module::new();
    m.memory(1, Some(100));
    m.export_func(
        "grow",
        &[I32],
        &[I32],
        &[],
        Code::new().get(0).memory_grow(),
    );
    let limits = Limits {
        max_memory_pages: 4,
        ..Limits::default()
    };
    let mut instance = Instance::with_limits(&m.build(), limits).unwrap();
    assert_eq!(
        call(&mut instance, "grow", &[Value::I32(2)]),
        Ok(vec![Value::I32(1)])
    );
    assert_eq!(
        call(&mut instance, "grow", &[Value::I32(1)]),
        Ok(vec![Value::I32(3)])
    );
    assert_eq!(
        call(&mut instance, "grow", &[Value::I32(1)]),
        Ok(vec![Value::I32(-1)])
    );
    assert_eq!(
        call(&mut instance, "grow", &[Value::I32(-1)]),
        Ok(vec![Value::I32(-1)])
    );

    let mut m = Module::new();
    m.table(5_000_000, None);
    assert!(matches!(
        Instance::new(&m.build()),
        Err(InstantiateError::Limit(_))
    ));
}

// ----- what is refused -----

fn refused(bytes: Vec<u8>) -> String {
    match Instance::new(&bytes) {
        Err(InstantiateError::Unsupported(what)) => what,
        other => panic!("expected an unsupported module, got {:?}", other.err()),
    }
}

#[test]
fn imports_are_refused() {
    let mut m = Module::new();
    let ty = m.ty(&[], &[]);
    m.import_func("env", "f", ty);
    m.export_func("g", &[], &[], &[], Code::new());
    assert!(refused(m.build()).contains("import"));
}

#[test]
fn what_the_validator_does_not_model_is_refused() {
    // v128 parameter.
    let mut m = Module::new();
    m.export_func("f", &[0x7b], &[], &[], Code::new());
    assert!(!refused(m.build()).is_empty());
    // Atomics, and SIMD other than `v128.const`, are unmodeled.
    for body in [
        Code::new().raw(&[0xfe, 0x03, 0x00]),
        Code::new().raw(&[0xfd, 0x11]),
    ] {
        let mut m = Module::new();
        m.export_func("f", &[], &[], &[], body);
        assert!(!refused(m.build()).is_empty());
    }
    // A `v128.const` cut short is malformed, not merely unmodeled.
    let mut m = Module::new();
    m.export_func("f", &[], &[], &[], Code::new().raw(&[0xfd, 0x0c]));
    assert!(matches!(
        Instance::new(&m.build()),
        Err(InstantiateError::Invalid(_))
    ));
}

#[test]
fn malformed_and_invalid_modules_are_rejected_with_their_errors() {
    assert!(matches!(
        Instance::new(&[]),
        Err(InstantiateError::Invalid(ValidateError::Module(_)))
    ));
    assert!(matches!(
        Instance::new(b"\0asm\x02\0\0\0"),
        Err(InstantiateError::Invalid(ValidateError::Module(_)))
    ));
    let mut m = Module::new();
    m.export_func("f", &[], &[I32], &[], Code::new().i64(1));
    match Instance::new(&m.build()) {
        Err(InstantiateError::Invalid(ValidateError::Function(error))) => {
            assert_eq!(error.kind, wasm_validate::ErrorKind::Validation);
        }
        other => panic!("{:?}", other.err()),
    }
}

// ----- robustness -----

/// Instantiating and calling must neither panic nor run away on any input.
fn survive(bytes: &[u8]) {
    let limits = Limits {
        max_call_depth: 64,
        max_stack_slots: 4096,
        max_memory_pages: 4,
        max_table_entries: 1024,
        fuel: 2000,
    };
    let Ok(mut instance) = Instance::with_limits(bytes, limits) else {
        return;
    };
    let names: Vec<(String, ExternalKind)> = instance
        .exports()
        .map(|(name, kind)| (name.to_string(), kind))
        .collect();
    for (name, kind) in names {
        if kind != ExternalKind::Func {
            continue;
        }
        let Some(ty) = instance.function_type(&name).cloned() else {
            continue;
        };
        for seed in [0i32, 1, -1, 65535] {
            let args: Vec<Value> = ty
                .params
                .iter()
                .map(|&ty| match ty {
                    ValueType::I32 => Value::I32(seed),
                    ValueType::I64 => Value::I64(i64::from(seed)),
                    ValueType::F32 => Value::F32(seed as f32),
                    _ => Value::F64(f64::from(seed)),
                })
                .collect();
            let _ = instance.call(&name, &args);
        }
    }
}

#[test]
fn every_truncation_and_byte_substitution_of_the_programs_is_survived() {
    let mut runs = 0usize;
    for program in programs::all() {
        let bytes = &program.bytes;
        for length in 0..bytes.len() {
            survive(&bytes[..length]);
            runs += 1;
        }
        for position in 0..bytes.len() {
            for replacement in [0x00, 0x01, 0x0b, 0x0c, 0x20, 0x41, 0x7f, 0x80, 0xff] {
                if bytes[position] == replacement {
                    continue;
                }
                let mut mutated = bytes.clone();
                mutated[position] = replacement;
                survive(&mutated);
                runs += 1;
            }
        }
    }
    assert!(runs > 20_000, "{runs}");
}

#[test]
fn a_huge_declared_count_does_not_allocate() {
    // br_table with four billion targets in a few bytes.
    let mut m = Module::new();
    m.export_func(
        "f",
        &[],
        &[],
        &[],
        Code::new().block(
            &[0x40],
            Code::new()
                .i32(0)
                .raw(&[0x0e, 0xff, 0xff, 0xff, 0xff, 0x0f, 0x00]),
        ),
    );
    assert!(Instance::new(&m.build()).is_err());
    // A function with the most locals the validator accepts: the frame must
    // fit the stack limit or the call overflows, not abort.
    let mut m = Module::new();
    m.export_func("f", &[], &[], &[(50_000, I64)], Code::new());
    let mut instance = instantiate(&m);
    assert_eq!(call(&mut instance, "f", &[]), Ok(vec![]));
}

#[test]
fn nesting_and_length_are_handled_without_recursion() {
    // Fifty thousand nested blocks, each carrying a value out.
    let depth = 50_000;
    let mut code = Code::new();
    for _ in 0..depth {
        code = code.raw(&[0x02, 0x7f]);
    }
    code = code.i32(7);
    for _ in 0..depth {
        code = code.op(0x0b);
    }
    let mut m = Module::new();
    m.export_func("f", &[], &[I32], &[], code);
    let mut instance = instantiate(&m);
    assert_eq!(call(&mut instance, "f", &[]), Ok(vec![Value::I32(7)]));

    // A branch table with a thousand targets.
    let targets: Vec<u32> = (0..1000).map(|i| i % 3).collect();
    let mut m = Module::new();
    m.export_func(
        "f",
        &[I32],
        &[I32],
        &[],
        Code::new()
            .block(
                &[0x40],
                Code::new()
                    .block(
                        &[0x40],
                        Code::new()
                            .block(&[0x40], Code::new().get(0).br_table(&targets, 1))
                            .i32(10)
                            .op(op::RETURN),
                    )
                    .i32(20)
                    .op(op::RETURN),
            )
            .i32(30),
    );
    let mut instance = instantiate(&m);
    for (input, expected) in [(0, 10), (1, 20), (2, 30), (999, 10), (1000, 20), (-1, 20)] {
        assert_eq!(
            call(&mut instance, "f", &[Value::I32(input)]),
            Ok(vec![Value::I32(expected)]),
            "input {input}"
        );
    }
}

#[test]
fn a_frame_larger_than_the_operand_stack_overflows_instead_of_allocating() {
    let mut code = Code::new();
    for _ in 0..1_100_000 {
        code = code.i32(0);
    }
    for _ in 0..1_100_000 {
        code = code.op(op::DROP);
    }
    let mut m = Module::new();
    m.export_func("f", &[], &[], &[], code);
    let mut instance = instantiate(&m);
    assert_eq!(call(&mut instance, "f", &[]), Err(Trap::StackOverflow));
    let limits = Limits {
        max_stack_slots: 2_000_000,
        ..Limits::default()
    };
    let mut instance = Instance::with_limits(&m.build(), limits).unwrap();
    assert_eq!(call(&mut instance, "f", &[]), Ok(vec![]));
}

#[test]
fn direct_tail_transfer_reuses_slots_and_charges_each_entry() {
    let mut m = Module::new();
    // Each iteration poisons its local and leaves junk below the next argument.
    m.export_func(
        "count",
        &[I32],
        &[I32],
        &[(1, I32)],
        Code::new().raw(&[
            32, 0, 69, 4, 64, 32, 1, 15, 11, 65, 9, 33, 1, 65, 42, 32, 0, 65, 1, 107, 18, 0,
        ]),
    );
    let mut instance = Instance::with_limits(
        &m.build(),
        Limits {
            max_call_depth: 1,
            max_stack_slots: 5,
            fuel: 8,
            ..Limits::default()
        },
    )
    .unwrap();
    assert_eq!(
        call(&mut instance, "count", &[Value::I32(8)]),
        Err(Trap::OutOfFuel)
    );
    assert_eq!(
        call(&mut instance, "count", &[Value::I32(7)]),
        Ok(vec![Value::I32(0)])
    );
    assert_eq!(instance.fuel_left(), 0);
}
