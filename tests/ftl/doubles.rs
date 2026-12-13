// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use Rep::Double as D;

fn double(x: f64) -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::encode_double(x).unwrap())
}
fn verify(f: &NativeFunction, args: [RuntimeValue; 2]) -> ftl::NativeRun {
    let ir = f.lowered();
    let scalars = args.each_ref().map(|v| {
        let bits = v.as_scalar().unwrap();
        bits.as_i32()
            .map(Scalar::Int32)
            .or_else(|| bits.as_double().map(Scalar::double))
            .or_else(|| bits.as_bool().map(Scalar::Boolean))
            .unwrap()
    });
    let high = ir
        .eval_dfg_scalars(&scalars, &mut ftl::Budget::new(20000, &ACTIVE))
        .unwrap();
    let low = ir
        .enter(&args, &mut ftl::Budget::new(40000, &ACTIVE))
        .unwrap();
    let run = f.run(&args, 20000, &ACTIVE).unwrap();
    assert!(run.entries > 0);
    match (&run.completion, low, high) {
        (Completion::Return(x), Execution::Return(y), Outcome::Return(z)) => {
            assert_eq!(*x, y);
            assert_eq!(*x, z);
        }
        (Completion::Exit(x), Execution::Exit(y), Outcome::Exit { frame, reason, .. }) => {
            assert_eq!(*x, y);
            assert_eq!(x.frame(), frame);
            assert_eq!(x.site().reason, reason);
        }
        other => panic!("{other:?}"),
    }
    run
}

#[test]
fn boxed_double_abi_and_recovery() {
    let id = function("let t=a;return t", &[D, I]);
    let exit = function("let t=a;let c=b+1;return t", &[D, I]);
    for x in [
        -0.,
        0.,
        -2.25,
        f64::from_bits(1),
        f64::MAX,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ] {
        let value = Scalar::double(x);
        let r = verify(&id, [double(x), int(1)]);
        assert_eq!(r.completion, Completion::Return(value));
        assert_eq!(value.boxed(), ValueBits::from_number_purified(x));
        let Completion::Exit(s) = verify(&exit, [double(x), int(i32::MAX)]).completion else {
            panic!()
        };
        assert_eq!(s.argument(0), Some(value));
        assert!(s.frame().locals.contains(&Some(value)));
    }
    for arg in [
        boolean(false),
        int(1),
        RuntimeValue::Scalar(ValueBits::UNDEFINED),
    ] {
        let r = id.run(&[arg, int(0)], 10, &ACTIVE).unwrap();
        assert_eq!((r.steps, r.completion), (0, Completion::Guard(0)));
    }
    assert_eq!(
        verify(&function("return 1.5", &[I, I]), [int(0), int(0)]).completion,
        Completion::Return(Scalar::double(1.5))
    );
}

#[test]
fn double_truthiness() {
    let branch = function("if(a)return b;return 0", &[D, I]);
    let not = function("return !a", &[D, I]);
    for x in [
        0.,
        -0.,
        f64::NAN,
        0.5,
        -3.,
        f64::INFINITY,
        f64::from_bits(1),
    ] {
        let truth = x != 0. && !x.is_nan();
        assert_eq!(
            verify(&branch, [double(x), int(1)]).completion,
            Completion::Return(Scalar::Int32(i32::from(truth)))
        );
        assert_eq!(
            verify(&not, [double(x), int(1)]).completion,
            Completion::Return(Scalar::Boolean(!truth))
        );
    }
}
