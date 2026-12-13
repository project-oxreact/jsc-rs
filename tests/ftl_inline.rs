// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
use jsc_rs::{
    bytecode, compiler,
    ftl::{
        self,
        Rep::{Double as D, Int32 as I},
        Scalar,
        inline::{self, Outcome},
    },
    interpreter::RuntimeValue,
    values::ValueBits,
};
use std::sync::atomic::AtomicBool;
static ACTIVE: AtomicBool = AtomicBool::new(false);
fn script(src: &str) -> compiler::Script {
    compiler::compile(&src.encode_utf16().collect::<Vec<_>>()).unwrap()
}
fn int(n: i32) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::from_i32(n))
}
fn number(x: f64) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::encode_double(x).unwrap())
}
const SIMPLE: &str = "function inc(x){return x+1}function g(y){return inc(y)*2}";
#[test]
fn compiled_call_and_frame_metadata() {
    let s = script(SIMPLE);
    let f = inline::compile(&s, 1, &[I], &ACTIVE).unwrap();
    assert_eq!(f.sites(), 1);
    let r = f.run(&[int(8)], 100, &ACTIVE).unwrap();
    assert_eq!(r.entries, 1);
    assert!(matches!(r.outcome, Outcome::Return(Scalar::Int32(18))));
    let mut expected = Vec::new();
    for (i, skip, n) in [(1, 0, 4), (0, 0, 5), (1, 4, 2)] {
        for ins in bytecode::instructions(&s.function_block(i).unwrap().bytecode().bytes)
            .skip(skip)
            .take(n)
        {
            expected.push(inline::Location {
                function: i,
                pc: ins.unwrap().offset(),
            });
        }
    }
    assert_eq!(r.steps, expected.len());
    for (fuel, loc) in expected.into_iter().enumerate() {
        let run = f.run(&[int(8)], fuel, &ACTIVE).unwrap();
        assert!(
            matches!(run.outcome,Outcome::Budget(at) if at==loc),
            "{fuel} {run:?}"
        );
    }
    let exit = f.run(&[int(i32::MAX)], 100, &ACTIVE).unwrap();
    let Outcome::Exit { reason, frames } = exit.outcome else {
        panic!()
    };
    assert_eq!(reason, ftl::Reason::Overflow);
    assert_eq!(frames.len(), 2);
    for (frame, op) in frames.iter().zip(["op_call", "op_add"]) {
        let at = frame.location;
        let code = s.function_block(at.function).unwrap();
        assert_eq!(
            bytecode::decode_at(&code.bytecode().bytes, at.pc)
                .unwrap()
                .opcode()
                .name,
            op
        );
        assert_eq!(frame.arguments, [Scalar::Int32(i32::MAX)]);
        assert_eq!(frame.locals.len(), code.locals());
    }
    assert_eq!(exit.steps, 7);
    let d = inline::compile(&s, 1, &[D], &ACTIVE).unwrap();
    assert!(
        matches!(d.run(&[number(0.25)],100,&ACTIVE).unwrap().outcome,Outcome::Return(x) if x==Scalar::double(2.5))
    );
}
#[test]
fn refuse_unproven_bindings_and_effects() {
    for (src, idx) in [
        ("function f(h,x){return h(x)}", 0),
        (
            "function inc(x){print(x);return x+1}function g(x){return inc(x)}",
            1,
        ),
        ("function f(x){return f(x)}", 0),
        ("function f(x,y){return x+y}function g(x){return f(x)}", 1),
        (
            "let a=4;function f(x){return x+a}function g(x){return f(x)}",
            1,
        ),
        (
            "function f(x){return this.x+x}function g(x){return f(x)}",
            1,
        ),
    ] {
        let s = script(src);
        let sig = vec![I; s.function_block(idx).unwrap().parameters()];
        assert!(inline::compile(&s, idx, &sig, &ACTIVE).is_err(), "{src}");
    }
}
