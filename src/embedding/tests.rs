// SPDX-License-Identifier: BSD-3-Clause

use super::*;

fn source(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn distinguishes_completion_from_failure() {
    for (text, expected) in [
        ("", ValueBits::UNDEFINED),
        ("let x = 1;", ValueBits::UNDEFINED),
        ("null", ValueBits::NULL),
        ("true && false", ValueBits::FALSE),
        ("3 < 4", ValueBits::TRUE),
        ("let x = 2; x * 21", ValueBits::from_i32(42)),
    ] {
        assert_eq!(
            evaluate(&source(text), 100),
            Ok(Completion::Normal(expected.into())),
            "{text}"
        );
    }
    let input = source("let x = ;");
    assert_eq!(check_syntax(&input), Err(Failure::Syntax));
    assert_eq!(evaluate(&input, 100), Err(Failure::Syntax));
    assert_eq!(evaluate(&source("missing"), 100), Err(Failure::Binding));
}

#[test]
fn checking_never_executes_or_requires_lowering() {
    let infinite = source("while(true) {}");
    assert_eq!(check_syntax(&infinite), Ok(()));
    assert_eq!(evaluate(&infinite, 64), Err(Failure::Execution));
    for text in ["print(1)", "function f(){} noInline(f)", r"pr\u0069nt(1)"] {
        assert_eq!(check_syntax(&source(text)), Ok(()), "{text}");
        assert_eq!(
            evaluate(&source(text), 100),
            Err(Failure::Unsupported),
            "{text}"
        );
    }
    let Completion::Normal(RuntimeValue::BigInt(value)) = evaluate(&source("1n"), 100).unwrap()
    else {
        panic!("expected a BigInt completion");
    };
    assert_eq!(value.to_string(), "1");
}

#[test]
fn conversions_preserve_negative_zero_and_reject_non_scalars() {
    for (text, expected, truthy) in [
        ("-0", -0.0_f64, false),
        ("null", 0.0, false),
        ("false", 0.0, false),
        ("true", 1.0, true),
        ("Infinity", f64::INFINITY, true),
        ("-0.125", -0.125, true),
    ] {
        let Completion::Normal(RuntimeValue::Scalar(word)) = evaluate(&source(text), 100).unwrap()
        else {
            panic!("expected a scalar result for {text}");
        };
        let v = Value::scalar(word).unwrap();
        assert_eq!(v.number().unwrap().to_bits(), expected.to_bits(), "{text}");
        assert_eq!(v.truthy(), truthy, "{text}");
    }
    for word in [ValueBits::UNDEFINED, ValueBits::nan()] {
        let value = Value::scalar(word).unwrap();
        assert!(value.number().unwrap().is_nan());
        assert!(!value.truthy());
    }
    for word in [
        ValueBits::EMPTY,
        ValueBits::DELETED,
        ValueBits::from_raw(0x1000),
    ] {
        assert!(Value::scalar(word).is_none());
    }
}

#[test]
fn thrown_scalars_keep_their_type_and_payload() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    for (expr, expected) in [
        ("null", ValueBits::NULL),
        ("undefined", ValueBits::UNDEFINED),
        ("false", ValueBits::FALSE),
        ("true", ValueBits::TRUE),
        ("-0", ValueBits::from_number_purified(-0.0)),
        ("-123.5", ValueBits::from_number_purified(-123.5)),
        ("6 * 7", ValueBits::from_i32(42)),
        ("Infinity", ValueBits::from_number_purified(f64::INFINITY)),
    ] {
        let input = source(&format!("function fail() {{throw {expr}}} fail()"));
        let Completion::Thrown(value) = evaluate(&input, 100).unwrap() else {
            panic!("expected an uncaught throw for {expr}");
        };
        let token = ctx.store_result(value).unwrap();
        assert_ne!(token, 0);
        assert_eq!(token, expected.raw() as usize, "{expr}");
        assert_eq!(
            ctx.decode(token).unwrap().ty(),
            Value::scalar(expected).unwrap().ty()
        );
    }
    assert_eq!(
        ctx.store_result(ValueBits::EMPTY.into()),
        Err(Failure::Unsupported)
    );
    assert_eq!(
        ctx.store_result(ValueBits::from_raw(0x1000).into()),
        Err(Failure::Unsupported)
    );
    OpaqueJSContext::release(id);
}

#[test]
fn string_completions_keep_the_engine_buffer_until_context_release() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let expected = [0xd800, 0, 0xd83d, 0xde00, 0xdfff];
    let mut buffers = Vec::new();
    for (text, thrown) in [
        (r"'\ud800' + '\0\u{1f600}\udfff'", false),
        (
            r"function fail(s){throw s + '\udfff'} fail('\ud800\0\u{1f600}')",
            true,
        ),
        (
            r"try {throw '\ud800\0'} catch (e) {e + '\u{1f600}\udfff'}",
            false,
        ),
        (
            r"try {throw '\ud800\0'} catch (e) {throw e + '\u{1f600}\udfff'}",
            true,
        ),
    ] {
        let completion = evaluate(&source(text), 100).unwrap();
        let value = match (completion, thrown) {
            (Completion::Normal(v), false) | (Completion::Thrown(v), true) => v,
            _ => panic!("wrong completion for {text}"),
        };
        let RuntimeValue::String(units) = &value else {
            panic!("expected a string")
        };
        let weak = Arc::downgrade(units);
        let token = ctx.store_result(value).unwrap();
        let Some(Value::String(stored)) = ctx.decode(token) else {
            panic!("missing string")
        };
        assert!(Arc::ptr_eq(&weak.upgrade().unwrap(), &stored));
        assert_eq!(&*stored, &expected);
        buffers.push(weak);
    }
    drop(ctx);
    assert!(buffers.iter().all(|s| s.upgrade().is_some()));
    OpaqueJSContext::release(id);
    assert!(buffers.iter().all(|s| s.upgrade().is_none()));
}

#[test]
fn date_snapshots_preserve_time_identity_and_own_properties() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let program =
        "let d=new Date(0); d.tag='ok'; d.self=d; d.setTime(-1.9); [d,d,new Date(d),new Date(NaN)]";
    let Completion::Normal(value) = evaluate(&source(program), 1000).unwrap() else {
        panic!("expected an array");
    };
    let array = ctx.store_result(value).unwrap();
    let at = |key| ctx.get_property(array, &source(key)).unwrap();
    let date = at("0");
    assert_eq!(date, at("1"));
    assert_ne!(date, at("2"));
    assert_eq!(ctx.get_property(date, &source("self")), Ok(date));
    assert!(ctx.has_property(date, &source("tag")));
    assert_eq!(ctx.to_number(date), Ok(-1.0));
    assert_eq!(ctx.to_number(at("2")), Ok(-1.0));
    assert!(ctx.to_number(at("3")).unwrap().is_nan());
    assert_eq!(
        ctx.stringify_json(array, 0).unwrap().unwrap(),
        r#"["1969-12-31T23:59:59.999Z","1969-12-31T23:59:59.999Z","1969-12-31T23:59:59.999Z",null]"#
    );
    let proto = ctx.prototype(date).unwrap();
    assert_eq!(ctx.prototype(at("2")), Some(proto));
    assert!(ctx.decode(proto).unwrap().date().is_none());
    let sibling = OpaqueJSContext::create_in_group(OpaqueJSContext::group(id).unwrap()).unwrap();
    drop(ctx);
    OpaqueJSContext::release(id);
    let other = OpaqueJSContext::lookup(sibling).unwrap();
    assert_eq!(other.to_number(date), Ok(-1.0));
    let copy = other.make_date(&[date]).unwrap();
    assert_ne!(other.prototype(copy), Some(proto));
    assert_eq!(other.to_number(copy), Ok(-1.0));
    OpaqueJSContext::release(sibling);
}

#[test]
fn script_function_source_preserves_method_identity_without_exporting_closures() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let snapshot = |program: &str| {
        let Completion::Normal(value) = evaluate(&source(program), 5000).unwrap() else {
            panic!("expected normal completion")
        };
        ctx.store_result(value)
    };
    let proxy = snapshot("Proxy.toString()").unwrap();
    assert!(
        matches!(ctx.decode(proxy), Some(Value::String(units)) if *units == *source("function Proxy() {\n    [native code]\n}"))
    );
    let method = snapshot("Function.prototype.toString").unwrap();
    assert_eq!(snapshot("(() => 1).toString"), Ok(method));
    let text = snapshot("(() => /*é*/ 1).toString()").unwrap();
    assert!(
        matches!(ctx.decode(text), Some(Value::String(units)) if *units == *source("() => /*é*/ 1"))
    );
    for program in [
        "let t=Function.prototype.toString; t.extra=true; t",
        "let t=Function.prototype.toString; delete t.name; t",
        "x => x",
    ] {
        assert_eq!(snapshot(program), Err(Failure::Unsupported), "{program}");
    }
    OpaqueJSContext::release(id);
}

#[test]
fn script_dates_share_the_context_prototype_only_when_pristine() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let snapshot = |program: &str| {
        let Completion::Normal(value) = evaluate(&source(program), 5000).unwrap() else {
            panic!("expected normal completion")
        };
        ctx.store_result(value)
    };
    let a = snapshot("new Date(4)").unwrap();
    let proto = snapshot("Date.prototype").unwrap();
    assert_eq!(ctx.prototype(a), Some(proto));
    assert_eq!(ctx.prototype(ctx.make_date(&[0]).unwrap()), Some(proto));
    assert_eq!(
        snapshot("Date.prototype.tag=1; new Date(0)"),
        Err(Failure::Unsupported)
    );
    assert_eq!(
        snapshot("Date.prototype.getTime=Date.prototype.setTime;new Date(0)"),
        Err(Failure::Unsupported)
    );
    assert_eq!(
        snapshot("delete Date.prototype[Symbol.toPrimitive];new Date(0)"),
        Err(Failure::Unsupported)
    );
    assert!(!ctx.has_property(proto, &source("tag")));
    OpaqueJSContext::release(id);
}

#[test]
fn date_construction_checks_handles_and_keeps_nan_distinct_from_failure() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let zero = ctx.make_date(&[0]).unwrap();
    assert_eq!(ctx.to_number(zero), Ok(0.0));
    let invalid = ctx
        .make_date(&[ctx.immediate(ValueBits::UNDEFINED).unwrap()])
        .unwrap();
    assert!(ctx.to_number(invalid).unwrap().is_nan());
    assert_eq!(ctx.stringify_json(invalid, 0), Ok(Some("null".into())));
    let text = ctx.string_input(invalid).unwrap();
    assert_eq!(text.text().unwrap().as_ref(), source("Invalid Date"));
    let symbol = ctx.allocate(Value::Symbol(Arc::new(None))).unwrap();
    // The reference's `new Date(Symbol())` throws a TypeError.
    assert!(matches!(ctx.make_date(&[symbol]), Err(Failure::Thrown(_))));
    assert_eq!(ctx.make_date(&[usize::MAX]), Err(Failure::Unsupported));
    assert_eq!(
        ctx.make_date(&[0, 0, 0, 0, 0, 0, 0, usize::MAX]),
        Err(Failure::Unsupported)
    );
    assert!(ctx.make_date(&[0, 0, 0, 0, 0, 0, 0, symbol]).is_ok());
    assert!(ctx.make_date(&[ctx.make_object(None).unwrap()]).is_err());
    let plain = ctx.make_object(None).unwrap();
    ctx.set_prototype(plain, zero).unwrap();
    assert!(ctx.decode(plain).unwrap().date().is_none());
    OpaqueJSContext::release(id);
}

#[test]
fn thrown_date_can_be_copied_across_threads() {
    let id = OpaqueJSContext::create().unwrap();
    let token = std::thread::spawn(move || {
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let Completion::Thrown(value) =
            evaluate(&source("throw new Date('2000-01-01T00:00:00Z')"), 1000).unwrap()
        else {
            panic!("expected a throw");
        };
        ctx.store_result(value).unwrap()
    })
    .join()
    .unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    assert_eq!(ctx.to_number(token), Ok(946684800000.0));
    let copy = ctx.make_date(&[token]).unwrap();
    assert_ne!(copy, token);
    assert_eq!(
        ctx.stringify_json(copy, 0),
        Ok(Some(r#""2000-01-01T00:00:00.000Z""#.into()))
    );
    OpaqueJSContext::release(id);
}

#[test]
fn snapshots_refuse_values_with_unsupported_internal_slots() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    for text in [
        "new ArrayBuffer(2, {maxByteLength:8})",
        "new DataView(new ArrayBuffer(2))",
        "[new Uint8Array(new ArrayBuffer(2, {maxByteLength:8}))]",
        "new Map([[1,2]])",
        "({values:new Set([3])})",
        "new Map([[1,2]]).keys()",
        "[new Set([3]).entries()]",
        "[()=>1]",
        "Object(Symbol('a'))",
        "({wrapped: Object(Symbol.iterator)})",
        "Symbol.prototype",
        "Object(1)",
        "Object(1n)",
        "new (class extends Number {})(1)",
        "[new (class extends String {})('a')]",
        "[Object(2n)]",
        "({held: Object(3n)})",
        "BigInt",
        "Object('a')",
        "[new String('b')]",
        "String.prototype",
        "String",
        "[new Boolean(false)]",
        "({count: new Number(2)})",
        "Number.prototype",
        "Boolean.prototype",
        "Number",
        "Map.prototype",
    ] {
        let Completion::Normal(value) = evaluate(&source(text), 1000).unwrap() else {
            panic!("{text} threw");
        };
        assert_eq!(ctx.store_result(value), Err(Failure::Unsupported), "{text}");
    }
    drop(ctx);
    OpaqueJSContext::release(id);
}

#[test]
fn custom_global_classes_are_rejected_without_inspection() {
    let mut marker = 0_u8;
    assert!(JSGlobalContextCreate(std::ptr::from_mut(&mut marker).cast()).is_null());
}

#[test]
fn strings_compare_as_code_units_and_coerce_only_when_needed() {
    let text = |s: &str| Value::String(source(s).into());
    let one = text("1");
    let hex = text("\u{feff}0x1");
    assert!(one.strict_equal(&text("1")));
    assert!(!one.strict_equal(&Value::Number(1.0)));
    assert!(!one.equal(&hex).unwrap());
    assert!(hex.equal(&Value::Boolean(true)).unwrap());
    assert!(Value::Boolean(false).equal(&text("")).unwrap());
    assert!(!Value::Null.equal(&text("")).unwrap());
    assert!(Value::Null.equal(&Value::Undefined).unwrap());
    assert!(!text("é").strict_equal(&text("e\u{301}")));
    assert!(!text("1\0").equal(&Value::Number(1.0)).unwrap());
    let units = [0, 0xd800, 0x31, 0xdc00];
    let malformed = Value::String(Arc::from(units));
    assert_eq!(malformed.text().unwrap().as_ref(), units);
    assert!(malformed.truthy());
    assert!(malformed.number().unwrap().is_nan());
}

#[test]
fn symbols_have_identity_and_cannot_be_coerced_to_numbers_or_strings() {
    let symbol = || Value::Symbol(Arc::new(Some(source("name").into())));
    let a = symbol();
    assert!(a.strict_equal(&a.clone()));
    assert!(!a.equal(&symbol()).unwrap());
    assert!(!a.equal(&Value::Boolean(true)).unwrap());
    assert!(a.truthy());
    assert!(a.number().is_err());
    assert!(a.text().is_err());
}

#[test]
fn predicates_require_issued_handles_and_preserve_numeric_semantics() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = std::ptr::without_provenance(id);
    let unissued = std::ptr::without_provenance(ValueBits::from_i32(7).raw() as usize);
    assert!(!JSValueIsNumber(ctx, unissued));
    assert!(!JSValueIsUndefined(ctx, unissued));
    assert!(!JSValueIsStrictEqual(ctx, unissued, unissued));
    assert!(JSValueIsNull(ctx, std::ptr::null()));
    let seven = JSValueMakeNumber(ctx, 7.0);
    assert!(JSValueIsNumber(ctx, seven));
    assert!(JSValueIsStrictEqual(
        ctx,
        seven,
        JSValueMakeNumber(ctx, 7.0)
    ));
    let zero = JSValueMakeNumber(ctx, -0.0);
    assert!(JSValueIsStrictEqual(ctx, zero, JSValueMakeNumber(ctx, 0.0)));
    assert!(!JSValueIsStrictEqual(
        ctx,
        zero,
        JSValueMakeBoolean(ctx, false)
    ));
    let nan = JSValueMakeNumber(ctx, f64::from_bits(u64::MAX));
    assert!(JSValueIsNumber(ctx, nan));
    assert!(!JSValueIsStrictEqual(ctx, nan, nan));
    OpaqueJSContext::release(id);
    assert!(!JSValueIsNumber(ctx, seven));
    assert!(JSValueMakeNull(ctx).is_null());
}

#[test]
fn roots_are_counted_and_context_release_reclaims_storage() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let string: Arc<[u16]> = source("test").into();
    let weak = Arc::downgrade(&string);
    let cell = ctx.allocate(Value::String(string)).unwrap();
    let number = ctx.immediate(ValueBits::from_i32(123)).unwrap();
    assert_eq!(ctx.protect(number, true), Some(0));
    assert_eq!(ctx.protect(cell, true), Some(1));
    assert_eq!(ctx.protect(cell, true), Some(2));
    assert_eq!(ctx.protect(cell, false), Some(1));
    assert_eq!(ctx.protect(cell, false), Some(0));
    assert_eq!(ctx.protect(cell, false), None);
    assert_eq!(ctx.protect(cell, true), Some(1));

    assert_eq!(OpaqueJSContext::retain(id), Some(id));
    OpaqueJSContext::release(id);
    assert!(OpaqueJSContext::lookup(id).is_some());
    OpaqueJSContext::release(id);
    assert!(OpaqueJSContext::lookup(id).is_none());
    // In-flight operations still own the context until their last Arc drops.
    assert!(ctx.decode(cell).is_some());
    drop(ctx);
    assert!(weak.upgrade().is_none());
    assert!(OpaqueJSContext::retain(id).is_none());

    let next = OpaqueJSContext::create().unwrap();
    let other = OpaqueJSContext::lookup(next).unwrap();
    assert_ne!(id, next);
    assert!(other.decode(cell).is_none());
    assert!(other.decode(number).is_none());
    assert!(other.protect(cell, true).is_none());
    OpaqueJSContext::release(next);
}

#[test]
fn context_names_retire_on_replacement_and_final_context_release() {
    let group = JSContextGroupCreate();
    let ctx = JSGlobalContextCreateInGroup(group, std::ptr::null_mut());
    let live = OpaqueJSContext::lookup(ctx.addr()).unwrap();
    assert!(JSGlobalContextCopyName(ctx).is_null());
    live.set_name(Some(source("first").into()));
    let first = Arc::downgrade(&live.name().unwrap());
    live.set_name(Some(source("second").into()));
    assert!(first.upgrade().is_none());
    let second = Arc::downgrade(&live.name().unwrap());
    drop(live);
    assert_eq!(OpaqueJSContext::retain(ctx.addr()), Some(ctx.addr()));
    OpaqueJSContext::release(ctx.addr());
    assert_eq!(&*second.upgrade().unwrap(), source("second"));
    OpaqueJSContext::release(ctx.addr());
    assert!(second.upgrade().is_none());
    assert!(JSGlobalContextCopyName(ctx).is_null());
    JSContextGroupRelease(group);
}

#[test]
fn inspection_stays_disabled_on_the_linux_build() {
    let ctx = JSGlobalContextCreate(std::ptr::null_mut());
    assert!(!ctx.is_null());
    assert!(!JSGlobalContextIsInspectable(ctx));
    JSGlobalContextSetInspectable(ctx, true);
    assert!(!JSGlobalContextIsInspectable(ctx));
    JSGlobalContextSetRemoteInspectionEnabled(ctx, true);
    assert!(!JSGlobalContextGetRemoteInspectionEnabled(ctx));
    OpaqueJSContext::release(ctx.addr());
}

#[test]
fn group_storage_survives_context_turnover_and_retires_with_the_last_owner() {
    let id = OpaqueJSContext::create().unwrap();
    let a = OpaqueJSContext::lookup(id).unwrap();
    let first = std::ptr::without_provenance(id);
    let group = JSContextGetGroup(first);
    assert_eq!(JSContextGetGlobalContext(first).addr(), id);
    assert_eq!(JSContextGroupRetain(group), group);
    let text: Arc<[u16]> = source("shared").into();
    let weak = Arc::downgrade(&text);
    let cell = a.allocate(Value::String(text)).unwrap();
    let number = a.immediate(ValueBits::from_i32(1234)).unwrap();
    let marker = a.exception(Failure::Binding);
    assert_eq!(a.protect(cell, true), Some(1));
    drop(a);
    OpaqueJSContext::release(id);
    assert!(JSContextGetGroup(first).is_null());
    assert!(JSContextGetGlobalContext(first).is_null());
    assert!(weak.upgrade().is_some());

    let second = JSGlobalContextCreateInGroup(group, std::ptr::null_mut());
    assert_eq!(JSContextGetGroup(second), group);
    JSContextGroupRelease(group);
    let b = OpaqueJSContext::lookup(second.addr()).unwrap();
    assert_eq!(b.protect(cell, false), Some(0));
    assert_eq!(b.decode(number).unwrap().number(), Ok(1234.0));
    assert!(
        !b.decode(marker)
            .unwrap()
            .strict_equal(&b.decode(b.exception(Failure::Binding)).unwrap())
    );
    assert_eq!(OpaqueJSContext::retain(second.addr()), Some(second.addr()));
    OpaqueJSContext::release(second.addr());
    assert_eq!(JSContextGetGroup(second), group);
    OpaqueJSContext::release(second.addr());
    // An in-flight operation keeps storage alive but cannot revive either token.
    assert!(JSContextGroupRetain(group).is_null());
    assert!(JSGlobalContextCreateInGroup(group, std::ptr::null_mut()).is_null());
    assert!(b.decode(cell).is_some());
    drop(b);
    assert!(weak.upgrade().is_none());
}

#[test]
fn concurrent_global_publication_and_borrowed_owner_retains() {
    use std::ptr::{without_provenance, without_provenance_mut};
    use std::sync::Barrier;

    let group = JSContextGroupCreate();
    let id = OpaqueJSContext::create_in_group(group.addr()).unwrap();
    let start = Barrier::new(4);
    let global = std::thread::scope(|scope| {
        let workers = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    JSContextGetGlobalObject(without_provenance(id)).addr()
                })
            })
            .collect::<Vec<_>>();
        let results = workers
            .into_iter()
            .map(|w| w.join().unwrap())
            .collect::<Vec<_>>();
        assert_ne!(results[0], 0);
        assert!(results.iter().all(|&obj| obj == results[0]));
        results[0]
    });
    let live = OpaqueJSContext::lookup(id).unwrap();
    assert_eq!(live.protect(global, true), Some(1));
    let weak = Arc::downgrade(&live);
    drop(live);
    OpaqueJSContext::release(id);
    // No lookup has yet issued a borrowed owner. The group alone keeps
    // the object's realm and data available for the first reverse lookup.
    assert!(OpaqueJSContext::lookup(id).is_none());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                start.wait();
                for _ in 0..16 {
                    let owner = JSObjectGetGlobalContext(without_provenance_mut(global));
                    assert_eq!(owner.addr(), id);
                    assert_eq!(OpaqueJSContext::retain(id), Some(id));
                    assert_eq!(JSContextGetGlobalObject(owner).addr(), global);
                    OpaqueJSContext::release(id);
                }
            });
        }
    });
    assert_eq!(
        OpaqueJSContext::lookup(id).unwrap().protect(global, false),
        Some(0)
    );
    JSContextGroupRelease(group);
    assert!(weak.upgrade().is_none());
    assert!(JSObjectGetGlobalContext(without_provenance_mut(global)).is_null());
    assert!(JSContextGetGlobalObject(without_provenance(id)).is_null());
    assert!(OpaqueJSContext::retain(id).is_none());
}

#[test]
fn cross_context_cycles_keep_their_owners_until_group_teardown() {
    let first = OpaqueJSContext::create().unwrap();
    let a = OpaqueJSContext::lookup(first).unwrap();
    let second = OpaqueJSContext::create_in_group(OpaqueJSContext::group(first).unwrap()).unwrap();
    let b = OpaqueJSContext::lookup(second).unwrap();
    let ga = a.global_object().unwrap();
    let gb = b.global_object().unwrap();
    let key = source("peer");
    a.set_property(gb, &key, ga, 0).unwrap();
    b.set_property(ga, &key, gb, 0).unwrap();
    let proto = b.prototype(ga).unwrap();
    let marker = a.exception(Failure::Execution);
    let child = b.make_object(None).unwrap();
    assert!(a.set_prototype(ga, child).is_err());
    assert_eq!(a.prototype(ga), Some(proto));
    let objects = [
        (ga, first),
        (proto, first),
        (marker, first),
        (gb, second),
        (child, second),
    ];
    OpaqueJSContext::release(first);
    assert_eq!(b.get_property(gb, &key).unwrap(), ga);
    for (object, owner) in objects {
        assert_eq!(OpaqueJSContextGroup::owner(object), Some(owner));
    }
    OpaqueJSContext::release(second);
    // The local Arcs still hold a heap snapshot. All public tokens are dead.
    for (object, owner) in objects {
        assert!(OpaqueJSContextGroup::owner(object).is_none());
        assert!(OpaqueJSContext::lookup(owner).is_none());
    }
    assert!(a.make_object(None).is_err());
    assert!(b.make_object(None).is_err());
}

#[test]
fn final_group_release_drops_protected_graphs_without_live_contexts() {
    let group = JSContextGroupCreate();
    let id = OpaqueJSContext::create_in_group(group.addr()).unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let graph = ctx.parse_json(&source(r#"{"n":1}"#)).unwrap();
    ctx.set_property(graph, &source("self"), graph, 0).unwrap();
    assert_eq!(ctx.protect(graph, true), Some(1));
    let weak = match ctx.decode(graph).unwrap() {
        Value::Object(object) => Arc::downgrade(&object),
        _ => panic!("expected a graph"),
    };
    OpaqueJSContext::release(id);
    drop(ctx);
    assert!(weak.upgrade().is_some());
    JSContextGroupRelease(group);
    assert!(weak.upgrade().is_none());
    assert!(JSContextGroupRetain(group).is_null());
}

#[test]
fn empty_groups_and_invalid_tokens_do_not_create_implicit_memberships() {
    let group = JSContextGroupCreate();
    assert!(!group.is_null());
    assert!(JSContextGroupRetain(std::ptr::null()).is_null());
    assert!(JSContextGetGroup(group.cast()).is_null());
    assert!(JSContextGetGlobalContext(group.cast()).is_null());
    assert!(JSGlobalContextCreateInGroup(group, std::ptr::dangling_mut()).is_null());
    JSContextGroupRelease(group);
    assert!(JSContextGroupRetain(group).is_null());
    let next = JSContextGroupCreate();
    assert_ne!(group, next);
    assert!(JSGlobalContextCreateInGroup(group, std::ptr::null_mut()).is_null());
    JSContextGroupRelease(next);
}

#[test]
fn concurrent_members_share_mutations_and_protection_counts() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    let group = OpaqueJSContext::group(id).unwrap();
    let obj = ctx.make_object(None).unwrap();
    let workers = 8;
    let gate = std::sync::Barrier::new(workers);
    std::thread::scope(|scope| {
        for i in 0..workers {
            let gate = &gate;
            scope.spawn(move || {
                gate.wait();
                let sibling = OpaqueJSContext::create_in_group(group).unwrap();
                let member = OpaqueJSContext::lookup(sibling).unwrap();
                let n = member.immediate(ValueBits::from_i32(i as i32)).unwrap();
                member
                    .set_property(obj, &source(&i.to_string()), n, 0)
                    .unwrap();
                member.protect(obj, true).unwrap();
                OpaqueJSContext::release(sibling);
            });
        }
    });
    for i in 0..workers {
        let n = ctx.get_property(obj, &source(&i.to_string())).unwrap();
        assert_eq!(ctx.decode(n).unwrap().number(), Ok(i as f64));
        assert_eq!(ctx.protect(obj, false), Some(workers - i - 1));
    }
    let unrelated = OpaqueJSContext::create().unwrap();
    let outsider = OpaqueJSContext::lookup(unrelated).unwrap();
    assert!(outsider.decode(obj).is_none());
    assert!(outsider.protect(obj, true).is_none());
    OpaqueJSContext::release(unrelated);
    OpaqueJSContext::release(id);
    assert!(OpaqueJSContext::create_in_group(group).is_none());
}

// Run with WEBKIT_RELEASE set and cargo test embedding::tests::native_client -- --ignored.
#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_client() {
    live_clients(
        "client",
        &[
            "src/embedding/client.c",
            "src/embedding/contexts.c",
            "src/embedding/keys.c",
            "src/embedding/compare.c",
            "src/embedding/values.c",
            "src/embedding/objects.c",
            "src/embedding/dates.c",
            "src/embedding/typed.c",
        ],
        compare_client,
    );
}

#[test]
#[ignore = "requires WEBKIT_RELEASE private headers and libJavaScriptCore, cc and timeout"]
fn native_scripts() {
    live_clients(
        "scripts",
        &["src/embedding/scripts.c"],
        |reference, actual, tz| {
            assert_eq!(reference.lines().count(), 21 + 5);
            assert_eq!(actual, reference, "script client in {tz}");
        },
    );
}

#[test]
#[ignore = "requires WEBKIT_RELEASE private headers and libJavaScriptCore, cc and timeout"]
fn native_private_properties() {
    live_clients(
        "private",
        &["src/embedding/private.c"],
        |reference, actual, tz| {
            assert_eq!(reference.lines().count(), 13);
            assert_eq!(actual, reference, "private properties in {tz}");
        },
    );
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc, pthreads and timeout"]
fn native_class_identity() {
    live_clients(
        "classes",
        &["src/embedding/classes.c"],
        |reference, actual, tz| {
            assert_eq!(reference.lines().count(), 8);
            assert_eq!(actual, reference, "class identity and private data in {tz}");
        },
    );
}

#[test]
#[ignore = "requires WEBKIT_RELEASE private headers and libJavaScriptCore, cc and timeout"]
fn native_globals() {
    live_clients(
        "globals",
        &["src/embedding/globals.c"],
        |reference, actual, tz| {
            assert_eq!(reference.lines().count(), 19);
            assert_eq!(actual, reference, "global object ownership in {tz}");
        },
    );
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_external_buffers() {
    live_clients(
        "external",
        &["src/embedding/external.c"],
        |reference, actual, tz| {
            assert_eq!(reference.lines().count(), 17);
            assert_eq!(actual, reference, "external buffers in {tz}");
        },
    );
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_session() {
    live_clients(
        "session",
        &["src/embedding/session.c"],
        |reference, actual, tz| {
            assert_eq!(reference.lines().count(), 44);
            assert_eq!(actual, reference, "persistent contexts in {tz}");
        },
    );
}

#[test]
#[ignore = "requires WEBKIT_RELEASE private headers and libJavaScriptCore, cc and timeout"]
fn native_functions() {
    live_clients(
        "functions",
        &["src/embedding/functions.c"],
        |reference, actual, tz| {
            assert_eq!(reference.lines().count(), 8);
            assert_eq!(actual, reference, "callback functions in {tz}");
        },
    );
}

fn live_clients(name: &str, sources: &[&str], compare: impl Fn(&str, &str, &str)) {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    let native = PathBuf::from(std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let icu = cfg!(feature = "system-icu");
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join(if icu {
        "target/embedding-test-icu"
    } else {
        "target/embedding-test"
    });
    let mut cargo = Command::new("timeout");
    cargo.arg("120s").arg(env!("CARGO")).args([
        "rustc",
        "--lib",
        "--release",
        "--crate-type=cdylib",
    ]);
    if icu {
        cargo.args(["--features", "system-icu"]);
    }
    let built = cargo.arg("--target-dir").arg(&target).status().unwrap();
    assert!(built.success(), "cdylib build failed: {built}");

    // Keep implementations in different processes to prevent accidental
    // symbol interposition or sharing of incompatible context allocations.
    let compile = |dir: &Path, library: &str| {
        let binary = target.join(format!("{name}-{library}"));
        let mut cc = Command::new("timeout");
        cc.args(["30s", "cc", "-std=c11", "-Wall", "-Wextra", "-Werror"]);
        if icu {
            cc.arg("-DDATE_SYSTEM_ICU");
        }
        if library == "jsc_rs" {
            cc.arg("-DRUST_SUBSET");
        }
        cc.arg("-I").arg(native.join("JavaScriptCore/Headers"));
        if name == "classes" {
            // The threaded class client must build with public headers alone.
            cc.arg("-pthread");
        } else if name != "external" {
            cc.arg("-I")
                .arg(native.join("JavaScriptCore/PrivateHeaders"));
        }
        let compiled = cc
            .args(sources)
            .arg("-L")
            .arg(dir)
            .arg(format!("-l{library}"))
            .arg("-o")
            .arg(&binary)
            .status()
            .unwrap();
        assert!(compiled.success(), "C compilation failed: {compiled}");
        binary
    };
    let run = |dir: &Path, binary: &Path, tz: &str| {
        let output = Command::new("timeout")
            .arg("15s")
            .arg(binary)
            .env("TZ", tz)
            .env("LD_LIBRARY_PATH", dir)
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{binary:?} {tz}: {} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };

    let native_dir = native.join("lib");
    let rust_dir = target.join("release");
    let native = compile(&native_dir, "JavaScriptCore");
    let rust = compile(&rust_dir, "jsc_rs");
    let zones: &[&str] = if icu {
        &["UTC", "America/New_York", "Asia/Kathmandu"]
    } else {
        &["UTC"]
    };
    for tz in zones {
        let reference = run(&native_dir, &native, tz);
        let actual = run(&rust_dir, &rust, tz);
        compare(&reference, &actual, tz);
    }
}

fn compare_client(reference: &str, actual: &str, tz: &str) {
    const SCRIPTS: usize = 332 + 2 * 2048; // Return and throw every surrogate.
    const OBJECT_CASES: usize = 7;
    const GROUP_CASES: usize = 1;
    const CONTEXT_CASES: usize = 10;
    const KEY_CASES: usize = 23 + 3; // String aliases, conversion failure, indices and symbols.
    const RELATION_CASES: usize = 24 + 30; // Both operand orders, then all three C numeric types.
    // Numeric, primitive, string, wrapper, component and snapshot cases.
    const DATE_CASES: usize =
        10 + 4 + 8 + 1 + 5 + 4 + if cfg!(feature = "system-icu") { 2 } else { 0 };
    const REGEXP_CASES: usize = 12;
    const TYPED_CASES: usize = 11 + 4 + 1;
    const WRITE_CASES: usize = 8 * 2 + 2 + 3 + 3 + 2;
    const NAME_CASES: usize = 10 + 4 + 2;
    // Eight JSON texts, raw UTF-16, four wrappers and eight scripts at four indents.
    const JSON_CASES: usize = (8 + 1 + 4 + 8) * 4;
    const INVALID_JSON: usize = 3;
    // BigInts from signed, unsigned, double, string and script inputs.
    const BIGINTS: usize = 7 + 5 + 8 + 14 + 3;
    const VALUES: usize = 62 + BIGINTS;
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("type=7 "))
            .count(),
        BIGINTS
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("syntax="))
            .count(),
        SCRIPTS
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("invalid json "))
            .count(),
        INVALID_JSON
    );
    assert_eq!(
        reference.lines().filter(|s| s.starts_with("type=")).count(),
        VALUES
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("objects "))
            .count(),
        OBJECT_CASES
    );
    assert_eq!(
        reference.lines().filter(|s| s.starts_with("json ")).count(),
        JSON_CASES
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("write "))
            .count(),
        WRITE_CASES
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("names "))
            .count(),
        NAME_CASES
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("group "))
            .count(),
        GROUP_CASES
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("context "))
            .count(),
        CONTEXT_CASES
    );
    assert_eq!(
        reference.lines().filter(|s| s.starts_with("key ")).count(),
        KEY_CASES
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("compare "))
            .count(),
        RELATION_CASES
    );
    assert_eq!(
        reference.lines().filter(|s| s.starts_with("date ")).count(),
        DATE_CASES
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("regexp "))
            .count(),
        REGEXP_CASES
    );
    assert_eq!(
        reference
            .lines()
            .filter(|s| s.starts_with("typed "))
            .count(),
        TYPED_CASES
    );
    // Each value contributes a conversion row and an equality row.
    assert_eq!(
        reference.lines().count(),
        SCRIPTS
            + OBJECT_CASES
            + DATE_CASES
            + REGEXP_CASES
            + TYPED_CASES
            + GROUP_CASES
            + CONTEXT_CASES
            + KEY_CASES
            + RELATION_CASES
            + WRITE_CASES
            + NAME_CASES
            + JSON_CASES
            + INVALID_JSON
            + 2 * VALUES
    );
    assert_eq!(actual.lines().count(), reference.lines().count());
    for (index, (rust, native)) in actual.lines().zip(reference.lines()).enumerate() {
        assert_eq!(rust, native, "{tz} case {index}");
    }
}

#[test]
fn global_creation_is_shell_only() {
    for script in [
        "typeof createGlobalObject === 'undefined'",
        "typeof checkScriptSyntax === 'undefined'",
        "typeof checkModuleSyntax === 'undefined'",
        "Function('return typeof globalThis.checkModuleSyntax')() === 'undefined'",
        "typeof runString === 'undefined'",
        "eval('typeof globalThis.runString') === 'undefined'",
        "typeof globalThis.createGlobalObject === 'undefined'",
        "eval('typeof createGlobalObject') === 'undefined'",
        "Function('return typeof globalThis.createGlobalObject')() === 'undefined'",
    ] {
        assert_eq!(
            evaluate(&source(script), 10_000),
            Ok(Completion::Normal(ValueBits::TRUE.into())),
            "{script}"
        );
    }
}

#[test]
fn timers_are_shell_only() {
    for script in [
        "typeof setTimeout === 'undefined'",
        "typeof globalThis.setTimeout === 'undefined'",
        "eval('typeof setTimeout') === 'undefined'",
        "Function('return typeof globalThis.setTimeout')() === 'undefined'",
    ] {
        assert_eq!(
            evaluate(&source(script), 10_000),
            Ok(Completion::Normal(ValueBits::TRUE.into())),
            "{script}"
        );
    }
}

#[test]
fn quit_is_shell_only() {
    for script in [
        "typeof quit === 'undefined'",
        "typeof globalThis.quit === 'undefined'",
        "eval('typeof quit') === 'undefined'",
        "Function('return typeof globalThis.quit')() === 'undefined'",
    ] {
        assert_eq!(
            evaluate(&source(script), 10_000),
            Ok(Completion::Normal(ValueBits::TRUE.into())),
            "{script}"
        );
    }
}

fn eval_text(ctx: &std::sync::Arc<OpaqueJSContext>, text: &str) -> Result<String, String> {
    let name = |token| {
        let key: Vec<u16> = "name".encode_utf16().collect();
        match ctx
            .get_property(token, &key)
            .ok()
            .and_then(|id| ctx.decode(id))
        {
            Some(Value::String(text)) => String::from_utf16_lossy(&text),
            other => format!("{other:?}"),
        }
    };
    match ctx.evaluate(&source(text), true).unwrap() {
        context::Evaluated::Normal(token) => match ctx.decode(token).unwrap() {
            Value::String(text) => Ok(String::from_utf16_lossy(&text)),
            other => panic!("{text}: {other:?}"),
        },
        context::Evaluated::Thrown(token) => Err(name(token)),
        context::Evaluated::Discarded => unreachable!(),
    }
}

#[test]
fn evaluations_share_one_global_environment_per_context() {
    let group = OpaqueJSContextGroup::create().unwrap();
    let a = OpaqueJSContext::create_in_group(group).unwrap();
    let b = OpaqueJSContext::create_in_group(group).unwrap();
    let (a_ctx, b_ctx) = (
        OpaqueJSContext::lookup(a).unwrap(),
        OpaqueJSContext::lookup(b).unwrap(),
    );
    assert_eq!(
        eval_text(&a_ctx, "var x = 1; let y = 2; String(x + y)"),
        Ok("3".into())
    );
    assert_eq!(eval_text(&a_ctx, "x += 10; String(x * y)"), Ok("22".into()));
    assert_eq!(eval_text(&a_ctx, "let y = 3"), Err("SyntaxError".into()));
    assert_eq!(eval_text(&a_ctx, "String(y)"), Ok("2".into()));
    assert_eq!(eval_text(&a_ctx, "zzz"), Err("ReferenceError".into()));
    assert_eq!(eval_text(&a_ctx, "String(x)"), Ok("11".into()));
    // Another context of the same group has its own realm.
    assert_eq!(
        eval_text(&b_ctx, "typeof x + typeof y"),
        Ok("undefinedundefined".into())
    );
    assert_eq!(
        eval_text(&b_ctx, "var x = 'b'; let y = 'b'; x + y"),
        Ok("bb".into())
    );
    assert_eq!(eval_text(&a_ctx, "String(x) + y"), Ok("112".into()));
    // Releasing one context does not touch the other. A new one starts empty.
    drop(a_ctx);
    OpaqueJSContext::release(a);
    let c = OpaqueJSContext::create_in_group(group).unwrap();
    let c_ctx = OpaqueJSContext::lookup(c).unwrap();
    assert_eq!(eval_text(&c_ctx, "typeof x"), Ok("undefined".into()));
    assert_eq!(eval_text(&b_ctx, "x + y"), Ok("bb".into()));
    for id in [b, c] {
        OpaqueJSContext::release(id);
    }
    drop((b_ctx, c_ctx));
    OpaqueJSContextGroup::release(group);
}

#[test]
fn concurrent_callers_are_serialized_on_the_contexts_realm() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    assert_eq!(
        eval_text(&ctx, "var counter = 0; String(counter)"),
        Ok("0".into())
    );
    let threads: Vec<_> = (0..8)
        .map(|_| {
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                for _ in 0..50 {
                    eval_text(&ctx, "counter++; String(counter)").unwrap();
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    assert_eq!(eval_text(&ctx, "String(counter)"), Ok("400".into()));
    // A thread that did not create the context sees the same bindings.
    let other = ctx.clone();
    let seen = std::thread::spawn(move || eval_text(&other, "String(counter)"))
        .join()
        .unwrap();
    assert_eq!(seen, Ok("400".into()));
    OpaqueJSContext::release(id);
}

#[test]
fn a_call_from_the_evaluator_thread_is_refused_instead_of_deadlocking() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    eval_text(&ctx, "String(1)").unwrap();
    let inner = ctx.clone();
    let evaluator = ctx.evaluator.get().unwrap().as_ref().unwrap();
    let nested = evaluator
        .call(move |_| inner.evaluate(&source("2"), true).map(|_| ()))
        .unwrap();
    assert_eq!(nested, Err(Failure::Unsupported));
    assert_eq!(eval_text(&ctx, "'alive'"), Ok("alive".into()));
    OpaqueJSContext::release(id);
}

#[test]
fn evaluator_threads_are_bounded_and_end_with_their_owner() {
    use evaluator::{Evaluator, Pool};
    static POOL: Pool = Pool::new(3);
    let held: Vec<_> = (0..3)
        .map(|_| Evaluator::spawn_in(&POOL).unwrap())
        .collect();
    assert_eq!(POOL.active(), 3);
    assert!(Evaluator::spawn_in(&POOL).is_none());
    // A thread that panics in an action loses its realm and still answers.
    let answer = held[0].call(|_| panic!("boom"));
    assert_eq!(answer.map(|_: ()| ()), Err(Failure::Execution));
    assert_eq!(held[0].call(|session| session.is_none()), Ok(true));
    // Dropping the owner joins the thread before the slot is reused.
    let mut held = held;
    drop(held.pop());
    assert_eq!(POOL.active(), 2);
    let again = Evaluator::spawn_in(&POOL).unwrap();
    assert_eq!(POOL.active(), 3);
    drop((held, again));
    assert_eq!(POOL.active(), 0);
}

#[test]
fn releasing_a_context_ends_its_evaluator_and_later_contexts_start_fresh() {
    let id = OpaqueJSContext::create().unwrap();
    let ctx = OpaqueJSContext::lookup(id).unwrap();
    eval_text(&ctx, "var survivor = 1; String(survivor)").unwrap();
    let weak = std::sync::Arc::downgrade(&ctx);
    drop(ctx);
    OpaqueJSContext::release(id);
    assert!(weak.upgrade().is_none(), "the context was kept alive");
    let next = OpaqueJSContext::create().unwrap();
    let next_ctx = OpaqueJSContext::lookup(next).unwrap();
    assert_eq!(
        eval_text(&next_ctx, "typeof survivor"),
        Ok("undefined".into())
    );
    OpaqueJSContext::release(next);
}
