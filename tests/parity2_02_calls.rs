// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::application::{Context, Error, Primitive};

#[test]
fn retained_arity_paths_preserve_checkpoint_and_throw_order() {
    let mut log = Vec::new();
    let mut app = Context::new(&[("record", 1)], &[], |_, args| {
        log.push(args[0].as_scalar().unwrap().as_number().unwrap() as i32);
        Ok(Primitive::Undefined)
    })
    .unwrap();
    let source = "(function(a,b,c) { let n=arguments.length; record(n); Promise.resolve().then(()=>record(10+n)); if (n===2) throw b; return (a||0)+(b||0)+(c||0); })";
    let f = app
        .evaluate(&source.encode_utf16().collect::<Vec<_>>(), 20_000)
        .unwrap();
    let args = [
        Primitive::Number(1.),
        Primitive::Number(2.),
        Primitive::Number(4.),
    ];
    for n in [0, 1, 2, 3, 1] {
        let result = app.call(&f, &args[..n], 20_000);
        if n == 2 {
            let Err(Error::Thrown(handle)) = result else {
                panic!("missing throw")
            };
            assert_eq!(handle.value().as_scalar().unwrap().as_number(), Some(2.));
        } else {
            assert_eq!(
                result.unwrap().value().as_scalar().unwrap().as_number(),
                Some(((1 << n) - 1) as f64)
            );
        }
        app.collect().unwrap();
    }
    drop(app);
    assert_eq!(log, [0, 10, 1, 11, 2, 12, 3, 13, 1, 11]);
}

#[test]
fn cloned_scalar_and_closure_handles_survive_collection() {
    let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    let source = "(function(label, n, flag) { 'use strict'; if (this !== undefined || arguments.length !== 3 || !flag) throw 'receiver'; return function(x){ if(x===null) throw n; return x===undefined ? label : n+x } })";
    let make = app
        .evaluate(&source.encode_utf16().collect::<Vec<_>>(), 20_000)
        .unwrap();
    let args = [
        Primitive::Text("a\0λ".into()),
        Primitive::Number(40.),
        Primitive::Boolean(true),
    ];
    let first = app.call(&make, &args, 20_000).unwrap();
    let callback = first.clone();
    drop(first);
    drop(make);
    drop(args);
    app.collect().unwrap();
    let value = app
        .call(&callback, &[Primitive::Number(2.)], 20_000)
        .unwrap();
    let copy = value.clone();
    drop(value);
    let Err(Error::Thrown(thrown)) = app.call(&callback, &[Primitive::Null], 20_000) else {
        panic!("expected captured number")
    };
    app.collect().unwrap();
    assert_eq!(copy.value().as_scalar().unwrap().as_number(), Some(42.));
    assert_eq!(thrown.value().as_scalar().unwrap().as_number(), Some(40.));
    assert_eq!(
        app.call(&callback, &[], 20_000)
            .unwrap()
            .value()
            .to_string(),
        "a\0λ"
    );
    let mut other = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    assert!(matches!(
        other.call(&copy, &[], 20_000),
        Err(Error::ForeignHandle)
    ));
    #[cfg(feature = "baseline-jit")]
    assert_eq!(app.scalar_tier_stats(), Default::default());
}
