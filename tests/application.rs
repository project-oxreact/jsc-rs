// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::application::{Context, Error, Primitive};
use jsc_rs::domjit::NumericKernel;
use jsc_rs::interpreter;

fn units(source: &str) -> Vec<u16> {
    source.encode_utf16().collect()
}

#[test]
fn retains_callbacks_and_owned_kernels_across_events() {
    let mut sent = vec![];
    {
        let mut app = Context::new(
            &[("submit", 1)],
            &[NumericKernel::binary("add", |x, y| x + y)],
            |i, args| {
                assert_eq!(i, 0);
                sent.push(args[0].as_scalar().unwrap().as_number().unwrap());
                Ok(Primitive::Boolean(true))
            },
        )
        .unwrap();
        let handler = app
            .evaluate(
                &units("let n = 0; (d => { n = add(n,d); return submit(n) && n; })"),
                10000,
            )
            .unwrap();
        for i in 1..=4 {
            let v = app.call(&handler, &[Primitive::Number(2.)], 10000).unwrap();
            assert_eq!(
                v.value().as_scalar().unwrap().as_number(),
                Some(f64::from(i * 2))
            );
        }
        assert_eq!(app.stats().direct, 4);
        assert_eq!(app.stats().allocations, 0);
        let mut foreign = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
        assert!(matches!(
            foreign.call(&handler, &[], 100),
            Err(Error::ForeignHandle)
        ));
    }
    assert_eq!(sent, [2., 4., 6., 8.]);
}

#[test]
fn host_throws_are_catchable_and_exhaustion_aborts_one_event() {
    let mut app = Context::new(&[("fail", 0)], &[], |_, _| {
        Err(Primitive::Text("stop".into()))
    })
    .unwrap();
    let f = app
        .evaluate(
            &units(
                "(limit => { if (limit) while (true) {} try { fail() } catch(e) { return e } })",
            ),
            10000,
        )
        .unwrap();
    assert!(matches!(
        app.call(&f, &[Primitive::Boolean(true)], 100),
        Err(Error::Engine(interpreter::Error::BudgetExceeded(_)))
    ));
    assert_eq!(
        app.call(&f, &[], 10000).unwrap().value().to_string(),
        "stop"
    );
    assert!(
        matches!(app.evaluate(&units("fail()"),1000),Err(Error::Thrown(v)) if v.value().to_string()=="stop")
    );
    assert!(matches!(
        Context::new(
            &[("f", 1)],
            &[NumericKernel::unary("f", |x| x)],
            |_, _| unreachable!()
        ),
        Err(Error::DuplicateName)
    ));
}

#[test]
fn event_handlers_see_typed_constructors_without_shell_services() {
    let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    let f=app.evaluate(&units("const Bytes=Uint8ClampedArray; () => { const b=new Bytes([270]); return [b instanceof Uint8ClampedArray,b[0],typeof gc,typeof print, typeof load].join() }"),20000).unwrap();
    assert_eq!(
        app.call(&f, &[], 10000).unwrap().value().to_string(),
        "true,255,undefined,undefined,undefined"
    );
    app.evaluate(&units("Uint8ClampedArray=Array"), 10000)
        .unwrap();
    assert_eq!(
        app.call(&f, &[], 10000).unwrap().value().to_string(),
        "false,255,undefined,undefined,undefined"
    );
}

#[test]
fn host_controls_the_fifo_between_events() {
    let mut log = String::new();
    let mut app = Context::with_checkpoints(&[("send", 1)], &[], |i, args| {
        assert_eq!(i, 0);
        log.push_str(&args[0].to_string());
        Ok(Primitive::Undefined)
    })
    .unwrap();
    let cb=app.evaluate(&units("Promise.resolve().then(()=>send('a')); queueMicrotask(()=>{send('b');throw 42}); try{queueMicrotask()} catch(e){if(!(e instanceof TypeError))throw e;send('s')} (()=>queueMicrotask(()=>send('c')))"), 20000).unwrap();
    app.call(&cb, &[], 5000).unwrap();
    assert_eq!(app.pending_microtasks(), 3);
    assert_eq!(app.checkpoint(1, 5000).unwrap(), 1);
    assert!(app.remaining_instructions() < 5000);
    assert!(matches!(app.checkpoint(4,5000),Err(Error::Thrown(h)) if h.value().to_string()=="42"));
    assert_eq!(app.checkpoint(4, 5000).unwrap(), 1);
    assert_eq!(app.pending_microtasks(), 0);
    drop(app);
    assert_eq!(log, "sabc");
}

#[test]
fn gc_preserves_private_closure_frames_and_rejection_handles() {
    let mut app = Context::with_checkpoints(&[], &[], |_, _| unreachable!()).unwrap();
    app.set_rejection_tracking(true).unwrap();
    let cb = app
        .evaluate(
            &units("Promise.reject((x=>()=>x)(42)); (x=>()=>++x)(3)"),
            20000,
        )
        .unwrap();
    app.collect().unwrap();
    app.checkpoint(10, 5000).unwrap();
    let event = app
        .take_rejection_events()
        .into_iter()
        .find(|e| e.kind == jsc_rs::modules::RejectionKind::Unhandled)
        .unwrap();
    app.collect().unwrap();
    assert_eq!(
        app.call(&event.reason, &[], 2000)
            .unwrap()
            .value()
            .to_string(),
        "42"
    );
    for i in 4..8 {
        app.collect().unwrap();
        assert_eq!(
            app.call(&cb, &[], 2000).unwrap().value().to_string(),
            i.to_string()
        );
    }
}

#[test]
fn journal_prefix_is_copied_only_for_attached_fixed_buffers() {
    let mut app = Context::new(&[("flush", 2)], &[], |_, args| {
        let mut data = [0xcc; 3];
        if args[1].as_scalar().unwrap().as_number() == Some(1.) {
            assert_eq!(args[0].fixed_buffer_byte_length(), Some(4));
            assert!(args[0].copy_fixed_buffer_into(1, &mut data));
            assert_eq!(data, [20, 30, 40]);
            assert!(!args[0].copy_fixed_buffer_into(2, &mut data));
            assert!(!args[0].copy_fixed_buffer_into(usize::MAX, &mut data));
            assert_eq!(data, [20, 30, 40]);
        } else {
            assert_eq!(args[0].fixed_buffer_byte_length(), None);
            assert!(!args[0].copy_fixed_buffer_into(0, &mut data));
            assert_eq!(data, [0xcc; 3]);
        }
        Ok(Primitive::Undefined)
    })
    .unwrap();
    for source in [
        "const v=new Uint8Array([10,20,30,40])",
        "const b=v.buffer",
        "flush(b,1)",
        "flush(v,0)",
        "flush(new SharedArrayBuffer(4),0)",
        "flush(new ArrayBuffer(4,{maxByteLength:8}),0)",
        "flush(new Proxy(b,{get(){throw 42}}),0)",
        "b.transfer()",
        "flush(b,0)",
    ] {
        app.evaluate(&units(source), 20000)
            .unwrap_or_else(|e| panic!("{source} {e:?}"));
    }
}
