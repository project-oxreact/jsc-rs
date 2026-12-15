// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use crate::compiler::{PersistentOutcome, PersistentStep};
use crate::embedding::context::Evaluated;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn eval(ctx: &Arc<OpaqueJSContext>, text: &str) -> usize {
    let Evaluated::Normal(id) = ctx.evaluate(&units(text), true).unwrap() else {
        panic!("script threw: {text}");
    };
    id
}

fn collect(ctx: &Arc<OpaqueJSContext>) {
    let worker = ctx.evaluator.get().unwrap().as_ref().unwrap();
    let ctx = ctx.clone();
    worker
        .call(move |session| ctx.collect_live(session.as_mut().unwrap()))
        .unwrap()
        .unwrap();
}

#[test]
fn persistent_global_and_cyclic_aliases_across_group_members() {
    let id = OpaqueJSContext::create().unwrap();
    let a = OpaqueJSContext::lookup(id).unwrap();
    let peer = OpaqueJSContext::create_in_group(a.group_id).unwrap();
    let b = OpaqueJSContext::lookup(peer).unwrap();
    let global = a.global_object().unwrap();
    let x = units("x");
    let n = b.immediate(ValueBits::from_i32(33)).unwrap();
    b.set_property(global, &x, n, 0).unwrap();
    assert_eq!(eval(&a, "globalThis.x"), n);
    assert_eq!(eval(&a, "globalThis"), global);
    assert_ne!(eval(&b, "globalThis"), global);
    assert_eq!(
        eval(&b, "globalThis.x"),
        b.immediate(ValueBits::UNDEFINED).unwrap()
    );
    let obj = eval(&a, "var c={n:1}, o={a:c,b:c}; c.parent=o; o");
    let child = b.get_property(obj, &units("a")).unwrap();
    assert_eq!(a.get_property(obj, &units("b")).unwrap(), child);
    assert_eq!(eval(&a, "o"), obj);
    assert_eq!(eval(&a, "c"), child);
    assert_eq!(b.get_property(child, &units("parent")).unwrap(), obj);
    b.set_property(child, &units("n"), n, 0).unwrap();
    assert_eq!(eval(&a, "o.b.n"), n);
    eval(&a, "o.a.n=77");
    assert_eq!(b.get_property(child, &units("n")).unwrap(), eval(&a, "77"));
    assert_eq!(b.protect(obj, true), Some(1));
    collect(&a);
    assert_eq!(eval(&a, "o.a"), child);
    OpaqueJSContext::release(id);
    drop(a);
    assert_eq!(b.get_property(obj, &units("b")).unwrap(), child);
    assert!(OpaqueJSContext::lookup(id).is_none());
    assert_eq!(b.protect(obj, false), Some(0));
    OpaqueJSContext::release(peer);
}

#[test]
fn persistent_roots_reclaim_stale_tokens_and_keep_protected_closures() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let obj = eval(&ctx, "({x:42})");
    let f = eval(&ctx, "((n)=>()=>++n)(41)");
    assert!(ctx.is_live_function(f));
    assert_eq!(ctx.protect(obj, true), Some(1));
    assert_eq!(ctx.protect(obj, true), Some(2));
    ctx.protect(f, true).unwrap();
    assert_eq!(ctx.protect(obj, false), Some(1));
    collect(&ctx);
    assert_eq!(
        ctx.get_property(obj, &units("x")).unwrap(),
        eval(&ctx, "42")
    );
    let owner = ctx.clone();
    ctx.evaluator
        .get()
        .unwrap()
        .as_ref()
        .unwrap()
        .call(move |session| {
            let session = session.as_mut().unwrap();
            let function = owner.import(session, f).unwrap();
            let PersistentStep::Done(PersistentOutcome::Value(RuntimeValue::Scalar(result))) =
                session
                    .call(function, ValueBits::UNDEFINED.into(), &[], 10000)
                    .unwrap()
            else {
                panic!("closure did not return")
            };
            assert_eq!(result.as_number(), Some(42.));
        })
        .unwrap();
    ctx.protect(obj, false).unwrap();
    ctx.protect(f, false).unwrap();
    collect(&ctx);
    assert!(ctx.decode(obj).is_none());
    assert!(OpaqueJSContextGroup::owner(obj).is_none());
    assert!(!ctx.is_live_function(f));
    for _ in 0..20 {
        assert_ne!(eval(&ctx, "({x:1})"), obj);
        collect(&ctx);
    }
    assert!(ctx.get_property(obj, &units("x")).is_err());
    assert!(ctx.protect(obj, true).is_none());
    assert_eq!(
        ctx.evaluator
            .get()
            .unwrap()
            .as_ref()
            .unwrap()
            .call(|s| s
                .as_ref()
                .unwrap()
                .handles
                .roots
                .keys()
                .copied()
                .collect::<HashSet<_>>())
            .unwrap(),
        HashSet::from([
            ctx.global_object().unwrap(),
            ctx.prototypes.array,
            ctx.prototypes.object,
            ctx.prototypes.function
        ])
    );
    OpaqueJSContext::release(id);
}

#[test]
fn persistent_host_mapping_and_collection_during_suspension() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let host = ctx.make_function(Some(&units("host")), None).unwrap();
    ctx.set_property(ctx.global_object().unwrap(), &units("host"), host, 0)
        .unwrap();
    let temp = eval(&ctx, "({x:1})");
    let worker = ctx.evaluator.get().unwrap().as_ref().unwrap();
    let owner = ctx.clone();
    let arg = worker
        .call(move |s| {
            let s = s.as_mut().unwrap();
            let PersistentStep::Host(call) = s.begin(&units("host({n:1}).n"), 10000).unwrap()
            else {
                panic!("missing callback")
            };
            assert_eq!(owner.host_id(s, call.id), Some(host));
            assert_eq!(owner.export(s, call.function).unwrap(), host);
            owner.export(s, call.args[0].clone()).unwrap()
        })
        .unwrap();
    let peer_id = OpaqueJSContext::create_in_group(ctx.group_id).unwrap();
    let peer = OpaqueJSContext::lookup(peer_id).unwrap();
    let weak = Arc::downgrade(&ctx);
    OpaqueJSContext::release(id);
    assert!(OpaqueJSContext::lookup(id).is_none());
    collect(&ctx);
    assert!(ctx.decode(temp).is_some());
    peer.set_property(
        arg,
        &units("n"),
        ctx.immediate(ValueBits::from_i32(42)).unwrap(),
        0,
    )
    .unwrap();
    let owner = ctx.clone();
    worker
        .call(move |s| {
            let s = s.as_mut().unwrap();
            let answer = owner.import(s, arg).unwrap();
            let PersistentStep::Done(PersistentOutcome::Value(RuntimeValue::Scalar(result))) =
                s.resume(Ok(answer)).unwrap()
            else {
                panic!("resume failed")
            };
            assert_eq!(result.as_number(), Some(42.));
        })
        .unwrap();
    collect(&ctx);
    assert!(ctx.decode(temp).is_none());
    drop(ctx);
    OpaqueJSContext::release(peer_id);
    assert!(weak.upgrade().is_none());
}

#[test]
fn persistent_imports_c_graphs_and_symbol_keys_without_copying_aliases() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let global = ctx.global_object().unwrap();
    let child = ctx.make_object(None).unwrap();
    let pair = ctx.make_object(Some(&[child, child])).unwrap();
    let key = ctx.allocate(Value::Symbol(Arc::new(None))).unwrap();
    let boxed = ctx.to_object(key).unwrap();
    ctx.set_for_key(child, boxed, pair, 0).unwrap();
    ctx.set_property(global, &units("key"), key, 0).unwrap();
    ctx.set_property(global, &units("pair"), pair, 0).unwrap();
    assert_eq!(eval(&ctx, "pair[1][key][0]"), child);
    assert_eq!(eval(&ctx, "key"), key);
    let local = eval(&ctx, "var local = Symbol('z'); pair[0][local]=42; local");
    assert_eq!(eval(&ctx, "local"), local);
    assert_ne!(eval(&ctx, "Symbol('z')"), local);
    assert_eq!(ctx.get_for_key(child, local).unwrap(), eval(&ctx, "42"));
    assert_eq!(ctx.get_for_key(child, key).unwrap(), pair);
    assert!(ctx.delete_for_key(child, boxed).unwrap());
    assert!(!ctx.has_for_key(child, key).unwrap());
    assert_eq!(
        eval(&ctx, "pair[1][key]"),
        ctx.immediate(ValueBits::UNDEFINED).unwrap()
    );
    ctx.set_for_key(child, local, child, 0).unwrap();
    collect(&ctx);
    assert_eq!(eval(&ctx, "pair[1][local]"), child);
    assert_eq!(eval(&ctx, "local"), local);
    OpaqueJSContext::release(id);
}

#[test]
fn persistent_json_and_accessors_follow_current_properties() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let obj = eval(
        &ctx,
        "var reads=0, base={get x(){++reads; return this.child},set x(v){this.child=v}}, obj=Object.create(base); obj.child={n:1}; obj",
    );
    let x = units("x");
    assert!(ctx.has_property(obj, &x));
    assert_eq!(ctx.property_names(obj).unwrap().len(), 2);
    assert_eq!(eval(&ctx, "reads"), eval(&ctx, "0"));
    let old = ctx.get_property(obj, &x).unwrap();
    assert_eq!(eval(&ctx, "reads"), eval(&ctx, "1"));
    let new = eval(&ctx, "({n:2})");
    ctx.set_property(obj, &x, new, 0).unwrap();
    assert_eq!(eval(&ctx, "obj.child"), new);
    assert_ne!(old, new);
    let pair = ctx.make_object(Some(&[obj, obj])).unwrap();
    eval(&ctx, "obj.child.n=3; obj.f=()=>1; JSON.stringify=()=>42");
    assert_eq!(
        ctx.stringify_json(obj, 0).unwrap().unwrap(),
        r#"{"child":{"n":3}}"#
    );
    assert_eq!(
        ctx.stringify_json(pair, 0).unwrap().unwrap(),
        r#"[{"child":{"n":3}},{"child":{"n":3}}]"#
    );
    eval(&ctx, "obj.child.loop=obj");
    assert!(ctx.stringify_json(pair, 0).is_err());
    let getter = eval(&ctx, "({get n(){return ++reads},get bad(){throw 1}})");
    assert!(ctx.get_property(getter, &units("bad")).is_err());
    assert!(ctx.delete_property(getter, &units("bad")).unwrap());
    assert_eq!(
        ctx.stringify_json(getter, 0).unwrap().unwrap(),
        r#"{"n":2}"#
    );
    assert_eq!(eval(&ctx, "reads"), eval(&ctx, "2"));
    OpaqueJSContext::release(id);
}

#[test]
fn persistent_temporary_exports_are_bounded_without_an_explicit_gc() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let saved = eval(&ctx, "({child:{n:42}})");
    ctx.protect(saved, true).unwrap();
    let child = ctx.get_property(saved, &units("child")).unwrap();
    let baseline = ctx.values.lock().unwrap().len();
    let owner = ctx.clone();
    let (first, last, count) = ctx
        .evaluator
        .get()
        .unwrap()
        .as_ref()
        .unwrap()
        .call(move |s| {
            let s = s.as_mut().unwrap();
            let RuntimeValue::Object(global) = s.global_this().unwrap() else {
                panic!("missing global")
            };
            let mut first = None;
            let mut last = 0;
            for _ in 0..(2 * MAX_OBJECTS + 10) {
                let RuntimeValue::Object(cell) = global.embedding_object(false).unwrap() else {
                    panic!("missing object")
                };
                cell.embedding_put("tag".into(), RuntimeValue::text("temporary string"), None)
                    .unwrap();
                last = owner.export(s, RuntimeValue::Object(cell)).unwrap();
                first.get_or_insert(last);
                assert!(s.handles.roots.contains_key(&last));
            }
            (first.unwrap(), last, s.handles.roots.len())
        })
        .unwrap();
    assert!(ctx.decode(first).is_none());
    assert!(OpaqueJSContextGroup::owner(first).is_none());
    assert!(ctx.decode(last).is_some());
    assert!(count < 32, "{count} roots after repeated sweeps");
    assert!(ctx.values.lock().unwrap().len() < baseline + 32);
    assert_eq!(ctx.get_property(saved, &units("child")).unwrap(), child);
    ctx.protect(saved, false).unwrap();
    collect(&ctx);
    assert!(ctx.decode(child).is_none());
    assert!(ctx.decode(saved).is_none());
    OpaqueJSContext::release(id);
}

#[test]
fn persistent_shared_symbol_outlives_collection_in_one_vm() {
    let first = OpaqueJSContext::create().unwrap();
    let a = OpaqueJSContext::lookup(first).unwrap();
    let second = OpaqueJSContext::create_in_group(a.group_id).unwrap();
    let b = OpaqueJSContext::lookup(second).unwrap();
    let symbol = eval(&a, "Symbol('shared')");
    b.set_property(b.global_object().unwrap(), &units("shared"), symbol, 0)
        .unwrap();
    collect(&a);
    assert!(matches!(b.decode(symbol), Some(Value::Symbol(_))));
    assert_eq!(eval(&b, "shared"), symbol);
    assert_eq!(b.protect(symbol, true), Some(1));
    eval(&b, "delete globalThis.shared");
    collect(&b);
    assert_eq!(a.protect(symbol, false), Some(0));
    collect(&b);
    assert!(b.decode(symbol).is_none());
    OpaqueJSContext::release(first);
    OpaqueJSContext::release(second);
}

#[test]
fn persistent_repeated_c_writes_retire_replaced_handles() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let global = ctx.global_object().unwrap();
    let key = units("current");
    let baseline = ctx.values.lock().unwrap().len();
    let first = ctx.make_object(None).unwrap();
    ctx.set_property(global, &key, first, 0).unwrap();
    let mut last = first;
    for _ in 0..(2 * MAX_OBJECTS + 10) {
        last = ctx.make_object(None).unwrap();
        ctx.set_property(global, &key, last, 0).unwrap();
    }
    assert!(ctx.decode(first).is_none());
    assert!(OpaqueJSContextGroup::owner(first).is_none());
    assert!(ctx.values.lock().unwrap().len() < baseline + 32);
    assert_eq!(ctx.get_property(global, &key).unwrap(), last);
    assert_eq!(eval(&ctx, "current"), last);
    OpaqueJSContext::release(id);
}

#[test]
fn persistent_caller_identity_survives_reentry_and_collection() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let host = ctx.make_function(Some(&units("host")), None).unwrap();
    ctx.set_property(ctx.global_object().unwrap(), &units("host"), host, 0)
        .unwrap();
    let outer = eval(
        &ctx,
        "function inner(){return inner.caller}
         function nested(){return inner()}
         function leaf(){var before=host(leaf.caller);return before===leaf.caller}
         function outer(){return leaf()} outer",
    );
    let worker = ctx.evaluator.get().unwrap().as_ref().unwrap();
    let owner = ctx.clone();
    let caller = worker
        .call(move |session| {
            let session = session.as_mut().unwrap();
            let PersistentStep::Host(call) = session.begin(&units("outer()"), 10000).unwrap()
            else {
                panic!("missing callback")
            };
            owner.export(session, call.args[0].clone()).unwrap()
        })
        .unwrap();
    assert_eq!(caller, outer);
    collect(&ctx);
    assert_eq!(eval(&ctx, "leaf.caller"), outer);
    assert_eq!(eval(&ctx, "nested()"), eval(&ctx, "nested"));
    let inner = eval(&ctx, "inner");
    let owner = ctx.clone();
    worker
        .call(move |session| {
            let session = session.as_mut().unwrap();
            let function = owner.import(session, inner).unwrap();
            // The host enters through a forwarding frame. It must hide the
            // suspended JS activation from this fresh call.
            let result = session
                .call(function, ValueBits::UNDEFINED.into(), &[], 10000)
                .unwrap();
            assert!(matches!(
                result,
                PersistentStep::Done(PersistentOutcome::Value(RuntimeValue::Scalar(
                    ValueBits::NULL
                )))
            ));
            owner.collect_live(session).unwrap();
            let answer = owner.import(session, caller).unwrap();
            assert!(matches!(
                session.resume(Ok(answer)).unwrap(),
                PersistentStep::Done(PersistentOutcome::Value(RuntimeValue::Scalar(
                    ValueBits::TRUE
                )))
            ));
        })
        .unwrap();
    collect(&ctx);
    assert_eq!(eval(&ctx, "leaf.caller"), eval(&ctx, "null"));
    OpaqueJSContext::release(id);
}

#[test]
fn persistent_internal_slots_and_properties_follow_both_writers() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let date = eval(&ctx, "var d=new Date(123); d");
    let re = eval(&ctx, "var r=/a/g; r");
    let err = eval(&ctx, "var e=new Error('old'); e");
    eval(
        &ctx,
        "d.setTime(321); r.test('aa'); e.message='new'; e.tag=42",
    );
    collect(&ctx);
    assert_eq!(ctx.to_number(date), Ok(321.));
    assert_eq!(ctx.to_number(ctx.make_date(&[date]).unwrap()), Ok(321.));
    assert_eq!(
        ctx.get_property(re, &units("lastIndex")),
        Ok(eval(&ctx, "1"))
    );
    assert_eq!(ctx.get_property(err, &units("tag")), Ok(eval(&ctx, "42")));
    assert_eq!(
        ctx.string_input(err).unwrap().text().unwrap().as_ref(),
        units("Error: new")
    );
    let n = eval(&ctx, "9");
    for (obj, key) in [(date, "tag"), (re, "lastIndex"), (err, "tag")] {
        ctx.set_property(obj, &units(key), n, 0).unwrap();
    }
    assert_eq!(eval(&ctx, "d.tag+r.lastIndex+e.tag"), eval(&ctx, "27"));
    assert_eq!(ctx.delete_property(err, &units("tag")), Ok(true));
    assert_eq!(eval(&ctx, "e.tag"), eval(&ctx, "undefined"));
    OpaqueJSContext::release(id);
}

#[test]
fn promote_c_created_date_regex_and_error_with_their_brands() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let n = eval(&ctx, "17");
    let text = eval(&ctx, "'ok'");
    let date = ctx.make_date(&[n]).unwrap();
    let regex = ctx.make_regexp(&[text]).unwrap();
    let crate::embedding::Construction::Object(error) = ctx.make_error(&[text]).unwrap() else {
        panic!("expected Error")
    };
    for (obj, key) in [(date, "d"), (regex, "r"), (error, "e")] {
        ctx.set_property(ctx.global_object().unwrap(), &units(key), obj, 0)
            .unwrap();
        assert_eq!(eval(&ctx, key), obj);
    }
    let check = "d.getTime()===17 && r.test('okay') && e instanceof Error && e.message==='ok'";
    assert_eq!(eval(&ctx, check), eval(&ctx, "true"));
    eval(&ctx, "d.setTime(99); r.lastIndex=4; e.tag=15");
    assert_eq!(ctx.to_number(date), Ok(99.));
    assert_eq!(
        ctx.get_property(regex, &units("lastIndex")),
        Ok(eval(&ctx, "4"))
    );
    assert_eq!(ctx.get_property(error, &units("tag")), Ok(eval(&ctx, "15")));
    OpaqueJSContext::release(id);
}

#[test]
fn peer_gc_returns_the_buffer_budget_after_the_last_lease() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let peer = OpaqueJSContext::create_in_group(ctx.group_id).unwrap();
    let other = OpaqueJSContext::lookup(peer).unwrap();
    let view = eval(
        &ctx,
        "new Uint8Array(new ArrayBuffer(20,{maxByteLength:32}),2)",
    );
    let buffer = ctx.get_property(view, &units("buffer")).unwrap();
    let weak = match ctx.typed(buffer) {
        Some(typed::Typed::Buffer(b)) => Arc::downgrade(&b),
        _ => panic!("expected backing"),
    };
    other
        .set_property(other.global_object().unwrap(), &units("peerView"), view, 0)
        .unwrap();
    collect(&ctx);
    collect(&other);
    {
        let values = ctx.values.lock().unwrap();
        assert_eq!((values.buffer_bytes, values.typed_objects), (32, 2));
        assert_eq!(values.peer_leases.len(), 2);
    }
    assert_eq!(eval(&other, "peerView.buffer"), buffer);
    eval(&other, "peerView=null");
    collect(&other);
    collect(&ctx);
    {
        let values = ctx.values.lock().unwrap();
        assert_eq!((values.buffer_bytes, values.typed_objects), (0, 0));
        assert!(values.peer_leases.is_empty());
        assert!(!values.contains_key(&view) && !values.contains_key(&buffer));
    }
    assert!(weak.upgrade().is_none());
    OpaqueJSContext::release(id);
    OpaqueJSContext::release(peer);
}

#[test]
fn constructors_read_live_messages_causes_and_regexp_slots() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let reason = eval(&ctx, "var reason=new Uint8Array([4,5]); reason");
    let message = eval(&ctx, "var msg=new Error('old'); msg");
    let options = eval(&ctx, "var gets=0; ({get cause(){gets++;return reason}})");
    eval(&ctx, "msg.message='changed'");
    let crate::embedding::Construction::Object(err) = ctx.make_error(&[message, options]).unwrap()
    else {
        panic!("unexpected throw")
    };
    assert_eq!(ctx.get_property(err, &units("cause")), Ok(reason));
    assert_eq!(eval(&ctx, "gets"), eval(&ctx, "1"));
    let text = |token| {
        ctx.string_input(token)
            .unwrap()
            .text()
            .unwrap()
            .into_owned()
    };
    assert_eq!(text(err), units("Error: Error: changed"));
    assert_eq!(
        text(ctx.make_regexp(&[message]).unwrap()),
        units("/Error: changed/")
    );
    let regex = eval(&ctx, "var rx=/a/g; rx.lastIndex=3; rx");
    let copy = ctx.make_regexp(&[regex]).unwrap();
    assert_eq!(text(copy), units("/a/g"));
    assert_eq!(
        ctx.get_property(copy, &units("lastIndex")),
        Ok(eval(&ctx, "0"))
    );
    let flags = eval(&ctx, "'i'");
    assert_eq!(
        text(ctx.make_regexp(&[regex, flags]).unwrap()),
        units("/a/i")
    );
    let absent = eval(&ctx, "({})");
    let supplied = eval(&ctx, "({cause:undefined})");
    for (options, present) in [(absent, false), (supplied, true)] {
        let crate::embedding::Construction::Object(err) =
            ctx.make_error(&[message, options]).unwrap()
        else {
            panic!("unexpected throw")
        };
        assert_eq!(ctx.has_property(err, &units("cause")), present);
    }
    // A C-created Error is now a collectible realm object. Only this
    // protection keeps it (and its otherwise unreachable cause) alive.
    assert_eq!(ctx.protect(err, true), Some(1));
    eval(&ctx, "reason=null");
    collect(&ctx);
    assert_eq!(ctx.get_property(err, &units("cause")), Ok(reason));
    assert!(ctx.typed(reason).is_some());
    assert_eq!(ctx.protect(err, false), Some(0));
    collect(&ctx);
    assert!(ctx.decode(err).is_none());
    assert!(ctx.typed(reason).is_none());
    OpaqueJSContext::release(id);
}

#[cfg(not(feature = "system-icu"))]
#[test]
fn portable_live_date_uses_current_time_and_respects_custom_conversion() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let date = eval(&ctx, "var liveDate = new Date(0); liveDate");
    let text = || ctx.string_input(date).unwrap().text().unwrap().to_vec();
    eval(&ctx, "liveDate.setTime(86400000)");
    assert_eq!(
        text(),
        units("Fri Jan 02 1970 00:00:00 GMT+0000 (Coordinated Universal Time)")
    );
    eval(&ctx, "liveDate.toString = () => 'custom'; 0");
    assert_eq!(text(), units("custom"));
    eval(
        &ctx,
        "Object.defineProperty(liveDate, Symbol.toPrimitive, {value: () => 'symbol'}); 0",
    );
    assert_eq!(text(), units("symbol"));
    OpaqueJSContext::release(id);
}

#[test]
fn intermediate_builtin_conversions_do_not_publish_temporary_strings() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let date = eval(&ctx, "var d=new Date(17); d");
    let err = eval(&ctx, "var e=new Error('x'); e");
    let re = eval(&ctx, "var r=/x/g; r");
    let exercise = || {
        assert_eq!(ctx.to_number(date), Ok(17.));
        assert_eq!(
            ctx.stringify_json(date, 0).unwrap().as_deref(),
            Some("\"1970-01-01T00:00:00.017Z\"")
        );
        for (id, expected) in [(err, "Error: x"), (re, "/x/g")] {
            assert_eq!(
                ctx.string_input(id).unwrap().text().unwrap().as_ref(),
                units(expected)
            );
        }
    };
    exercise();
    let before = ctx.values.lock().unwrap().len();
    for _ in 0..64 {
        exercise();
    }
    assert_eq!(ctx.values.lock().unwrap().len(), before);
    OpaqueJSContext::release(id);
}

#[test]
fn live_numeric_writes_convert_once_and_recheck_the_backing() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let view = eval(
        &ctx,
        "var buf=new ArrayBuffer(4,{maxByteLength:8}), v=new Uint8Array(buf,1,2); v",
    );
    let d = eval(&ctx, "var d=new Date(0); d");
    eval(&ctx, "d.setTime(123)");
    ctx.set_property(view, &units("0"), d, 0).unwrap();
    assert_eq!(eval(&ctx, "v[0]"), eval(&ctx, "123"));
    let n = eval(
        &ctx,
        "var calls=0; d.valueOf=()=>{calls++;buf.resize(2);return 77}; d",
    );
    ctx.set_for_key(view, eval(&ctx, "'0'"), n, 0).unwrap();
    assert_eq!(eval(&ctx, "calls"), eval(&ctx, "1"));
    assert_eq!(eval(&ctx, "buf.resize(4); v[0]"), eval(&ctx, "123"));
    let array = ctx.make_object(Some(&[d, d, d])).unwrap();
    eval(&ctx, "d.valueOf=()=>{calls++;return 1}; 0");
    ctx.set_property(array, &units("length"), d, 0).unwrap();
    assert_eq!(
        ctx.get_property(array, &units("length")),
        Ok(eval(&ctx, "1"))
    );
    assert_eq!(eval(&ctx, "calls"), eval(&ctx, "2"));
    OpaqueJSContext::release(id);
}

#[test]
fn live_builtin_default_hints_and_getter_failures_preserve_identity() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let reason = eval(&ctx, "var why={}; why");
    let e = eval(
        &ctx,
        "var e=new Error('x'), hints=[]; e[Symbol.toPrimitive]=h=>{hints.push(h);return 9}; e",
    );
    let nine = eval(&ctx, "9");
    assert_eq!(ctx.equal(e, e), Ok(true));
    assert_eq!(ctx.equal(e, eval(&ctx, "null")), Ok(false));
    assert_eq!(ctx.equal(e, nine), Ok(true));
    assert_eq!(ctx.to_number(e), Ok(9.));
    let map = ctx.make_object(None).unwrap();
    ctx.set_for_key(map, e, reason, 0).unwrap();
    assert_eq!(ctx.get_property(map, &units("9")), Ok(reason));
    assert_eq!(
        eval(&ctx, "hints.join(',')==='default,number,string'"),
        eval(&ctx, "true")
    );
    let options = eval(&ctx, "({get cause(){throw why}})");
    assert_eq!(
        ctx.make_error(&[nine, options]),
        Err(Failure::Thrown(reason))
    );
    let pattern = eval(&ctx, "({get [Symbol.match](){throw why}})");
    assert_eq!(ctx.make_regexp(&[pattern]), Err(Failure::Thrown(reason)));
    eval(&ctx, "e[Symbol.toPrimitive]=()=>{throw why}; 0");
    assert_eq!(ctx.make_date(&[e]), Err(Failure::Thrown(reason)));
    assert_eq!(ctx.equal(e, nine), Err(Failure::Thrown(reason)));
    assert_eq!(eval(&ctx, "why"), reason);
    OpaqueJSContext::release(id);
}

#[test]
fn c_builtins_keep_live_brands_without_caching_mutable_slots() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let date = ctx.make_date(&[0]).unwrap();
    let re = ctx.make_regexp(&[]).unwrap();
    let crate::embedding::Construction::Object(error) = ctx.make_error(&[]).unwrap() else {
        panic!("expected an Error")
    };
    for (obj, class) in [(date, "Date"), (re, "RegExp"), (error, "Error")] {
        assert_eq!(ctx.live_owner(obj), Some(id));
        assert_eq!(
            ctx.prototype(obj),
            Some(eval(&ctx, &format!("{class}.prototype")))
        );
    }
    assert!(matches!(
        ctx.decode(date).unwrap().date(),
        Some(InternalSlot::Live)
    ));
    assert!(matches!(
        ctx.decode(re).unwrap().regexp_receiver().unwrap().regexp,
        Some(InternalSlot::Live)
    ));
    let global = ctx.global_object().unwrap();
    ctx.set_property(global, &units("rx"), re, 0).unwrap();
    eval(
        &ctx,
        "rx.compile('ab','i'); rx.lastIndex=2; Object.defineProperty(rx,'source',{value:'shadow'}); 0",
    );
    let copy = ctx.make_regexp(&[re]).unwrap();
    assert_eq!(
        ctx.string_input(copy).unwrap().text().unwrap().as_ref(),
        units("/ab/i")
    );
    assert_eq!(
        ctx.get_property(copy, &units("lastIndex")),
        Ok(eval(&ctx, "0"))
    );
    let proto = ctx.prototype(re).unwrap();
    eval(&ctx, "RegExp.prototype.extra=42; 0");
    let second = eval(&ctx, "/t/");
    assert_eq!(ctx.prototype(second), Some(proto));
    assert_eq!(
        ctx.get_property(second, &units("extra")),
        Ok(eval(&ctx, "42"))
    );
    OpaqueJSContext::release(id);
}

#[test]
fn retained_entry_reads_current_roots_and_declines_before_any_promotion() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let f = eval(&ctx, "(function(x){ return x })");
    let receiver = ctx.global_object().unwrap();
    let a = eval(&ctx, "-0");
    let b = eval(&ctx, "'λ'");
    let plain = ctx.make_object(None).unwrap();
    let owner = ctx.clone();
    ctx.worker()
        .unwrap()
        .call(move |session| {
            let session = session.as_mut().unwrap();
            let fast = |args: &[usize]| owner.retained_call(session, f, receiver, args, None);
            for args in [&[][..], &[a], &[a, b], &[a, b, 0]] {
                let (function, frame) = fast(args).unwrap();
                assert_eq!(&function, session.handles.roots[&f].as_ref());
                assert_eq!(&frame[0], session.handles.roots[&receiver].as_ref());
                if !args.is_empty() {
                    assert_eq!(
                        frame[1].as_scalar().unwrap().as_number().unwrap().to_bits(),
                        (-0.0_f64).to_bits()
                    );
                }
            }
            assert!(fast(&[a, b, 0, a]).is_none());
            assert!(fast(&[a, plain]).is_none());
            assert!(fast(&[a, usize::MAX]).is_none());
            assert!(!session.handles.roots.contains_key(&plain));
            assert!(owner.retained_call(session, f, plain, &[], None).is_none());
        })
        .unwrap();
    collect(&ctx);
    assert!(ctx.decode(f).is_none());
    assert!(ctx.call_script(f, receiver, vec![a], true).is_err());
    OpaqueJSContext::release(id);
}

#[test]
fn concurrent_retained_calls_preserve_request_and_job_order_across_fallback() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let f = eval(
        &ctx,
        "var admitted=0,drained=0; (function(x){'use strict'; if(this!==globalThis || drained!==admitted) throw -1; const n=++admitted; Promise.resolve().then(()=>{drained=n}); return x;})",
    );
    let global = ctx.global_object().unwrap();
    assert_eq!(ctx.protect(f, true), Some(1));
    std::thread::scope(|threads| {
        for caller in 0..4 {
            let ctx = &ctx;
            threads.spawn(move || {
                for i in 0..64 {
                    let arg = ctx.immediate(ValueBits::from_i32(caller * 64 + i)).unwrap();
                    let args = vec![arg; 1 + i as usize % 4];
                    let answer = ctx.call_script(f, global, args, true).unwrap();
                    assert!(matches!(answer, Evaluated::Normal(id) if id == arg));
                    if i % 8 == 0 {
                        collect(ctx);
                    }
                }
            });
        }
    });
    assert_eq!(eval(&ctx, "drained"), eval(&ctx, "256"));
    assert_eq!(ctx.protect(f, false), Some(0));
    OpaqueJSContext::release(id);
}

#[test]
fn script_peer_preserves_identity_writes_and_lifetime() {
    let first = OpaqueJSContext::create().unwrap();
    let a = OpaqueJSContext::lookup(first).unwrap();
    let second = OpaqueJSContext::create_in_group(a.group_id).unwrap();
    let b = OpaqueJSContext::lookup(second).unwrap();
    let token = eval(&a, "({x: 1, child: {n: 11}, read(){ return this.x }})");
    let global = b.global_object().unwrap();
    for name in ["peer", "alias"] {
        b.set_property(global, &units(name), token, 0).unwrap();
    }
    collect(&b);
    collect(&a);
    assert_eq!(
        eval(&b, "peer === alias && !(peer instanceof Object)"),
        eval(&b, "true")
    );
    assert_eq!(eval(&b, "peer.x=42; alias.read()"), eval(&a, "42"));
    assert_eq!(eval(&b, "peer.child.n"), eval(&a, "11"));
    assert_eq!(eval(&b, "alias"), token);
    assert_eq!(a.get_property(token, &units("x")).unwrap(), eval(&a, "42"));
    assert_eq!(eval(&b, "delete peer.x; 'x' in alias"), eval(&b, "false"));
    eval(&b, "peer=alias=null");
    assert_eq!(
        b.get_property(global, &units("peer")).unwrap(),
        eval(&a, "null")
    );
    collect(&b);
    collect(&a);
    assert!(!a.values.lock().unwrap().peer_leases.contains_key(&token));
    OpaqueJSContext::release(first);
    OpaqueJSContext::release(second);
}
