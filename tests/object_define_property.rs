// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::interpreter::Error;
use jsc_rs::values::ValueBits as Word;
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(100_000).unwrap()
}

fn text(source: &str) -> Vec<u16> {
    value(source).as_utf16().unwrap().to_vec()
}

#[test]
fn define_property_data_descriptors_and_attribute_conversion() {
    assert_eq!(
        script(
            r"
            var o = {};
            var returned = Object.defineProperty(o, 'x', {
                value: 7, writable: true, enumerable: true, configurable: true
            });
            Object.defineProperty(o, 'y', {value: 1});
            Object.defineProperty(o, 'z', {
                value: 2, writable: 1, enumerable: '', configurable: 0
            });
            Object.defineProperty(o, 'empty', {});
            var d = Object.getOwnPropertyDescriptor(o, 'y');
            var e = Object.getOwnPropertyDescriptor(o, 'empty');
            returned === o && o.x === 7 && o.y === 1 && o.z === 2 &&
                d.value === 1 && d.writable === false &&
                d.enumerable === false && d.configurable === false &&
                e.value === undefined && e.writable === false &&
                e.enumerable === false && e.configurable === false
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );

    assert_eq!(
        text(
            r"
            var o = {};
            Object.defineProperty(o, 'x', {
                value: 7, writable: true, enumerable: true, configurable: true
            });
            Object.defineProperty(o, 'x', {value: 8});
            var d = Object.getOwnPropertyDescriptor(o, 'x');
            d.value + ':' + d.writable + ':' + d.enumerable + ':' + d.configurable
            "
        ),
        "8:true:true:true".encode_utf16().collect::<Vec<_>>()
    );
}

#[test]
fn define_property_reads_inherited_descriptor_fields() {
    assert_eq!(
        script(
            r"
            var proto = {
                value: 5, writable: true, enumerable: true, configurable: true
            };
            var descriptor = Object.create(proto);
            var o = {};
            Object.defineProperty(o, 'inherited', descriptor);
            var d = Object.getOwnPropertyDescriptor(o, 'inherited');
            o.inherited === 5 && d.value === 5 && d.writable === true &&
                d.enumerable === true && d.configurable === true
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn define_property_updates_array_length_and_index_attributes() {
    assert_eq!(
        script(
            r"
            var a = [1, 2, 3];
            Object.defineProperty(a, 'length', {value: 1});
            var shrunk = a.length === 1 && !(1 in a);
            Object.defineProperty(a, 'length', {value: 4});
            var grown = a.length === 4 && !(3 in a);
            Object.defineProperty(a, 0, {
                value: 9, writable: false, enumerable: false, configurable: false
            });
            var d = Object.getOwnPropertyDescriptor(a, 0);
            shrunk && grown && a[0] === 9 &&
                d.value === 9 && d.writable === false &&
                d.enumerable === false && d.configurable === false
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );

    assert_eq!(
        script(
            r"
            var a = [1];
            Object.defineProperty(a, 'length', {writable: false});
            var caught = false;
            try { Object.defineProperty(a, 'length', {value: 2}); }
            catch (e) { caught = e.name === 'TypeError'; }
            caught && a.length === 1
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn get_own_property_descriptor_covers_objects_arrays_and_strings() {
    assert_eq!(
        text(
            r"
            function show(d) {
                return d ? d.value + ':' + d.writable + ':' + d.enumerable + ':' + d.configurable : 'none';
            }
            var a = [1];
            show(Object.getOwnPropertyDescriptor(a, 0)) + '|' +
                show(Object.getOwnPropertyDescriptor(a, 'length')) + '|' +
                show(Object.getOwnPropertyDescriptor('abc', 1)) + '|' +
                show(Object.getOwnPropertyDescriptor('abc', 'length')) + '|' +
                show(Object.getOwnPropertyDescriptor({}, 'missing')) + '|' +
                show(Object.getOwnPropertyDescriptor(5, 'x'))
            "
        ),
        "1:true:true:true|1:true:false:false|b:false:true:false|3:false:false:false|none|none"
            .encode_utf16()
            .collect::<Vec<_>>()
    );
}

#[test]
fn define_property_throws_catchable_type_and_range_errors() {
    for (source, expected) in [
        (
            "var e; try { Object.defineProperty(1, 'x', {value:1}) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Properties can only be defined on Objects.",
        ),
        (
            "var e; try { Object.defineProperty({}, 'x', 1) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Property description must be an object.",
        ),
        (
            "var e; try { Object.defineProperty({}, 'x', {value:1, get:undefined}) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Invalid property.  'value' present on property with getter or setter.",
        ),
        (
            "var e; try { Object.defineProperty([], 'length', {value:-1}) } catch (x) { e=x.name+':'+x.message } e",
            "RangeError:Invalid array length",
        ),
        (
            "var e; try { Object.defineProperty({}, 'x', {value:1}); Object.defineProperty(e = {}, 'x', {value:2, configurable:false}); Object.defineProperty(e, 'x', {value:3}) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Attempting to change value of a readonly property.",
        ),
        (
            "var e; try { Object.getOwnPropertyDescriptor(null, 'x') } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:null is not an object (evaluating 'Object.getOwnPropertyDescriptor(null, 'x')')",
        ),
    ] {
        assert_eq!(
            text(source),
            expected.encode_utf16().collect::<Vec<_>>(),
            "{source}"
        );
    }
}

#[test]
fn accessor_descriptors_and_accessor_properties_are_rejected_explicitly() {
    for source in [
        "Object.defineProperty({}, 'x', {get: undefined})",
        "Object.defineProperty({}, 'x', {set: undefined})",
        "Object.getOwnPropertyDescriptor(Object.getPrototypeOf({}), '__proto__')",
    ] {
        assert!(
            matches!(
                script(source).execute_value(10_000),
                Err(Error::Unsupported {
                    opcode: "op_call",
                    ..
                })
            ),
            "{source}"
        );
    }
}

fn native_define_property() -> String {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");

    let source = r#"
        function desc(o, k) {
            var d = Object.getOwnPropertyDescriptor(o, k);
            return d ? d.value + ':' + d.writable + ':' + d.enumerable + ':' + d.configurable : 'none';
        }
        var o = {};
        Object.defineProperty(o, 'x', {value: 7, writable: true, enumerable: true, configurable: true});
        Object.defineProperty(o, 'y', {value: 1});
        print(desc(o, 'x'), desc(o, 'y'), o.x, o.y);
        var proto = {value: 5, writable: true, enumerable: true, configurable: true};
        Object.defineProperty(o, 'z', Object.create(proto));
        print(desc(o, 'z'), o.z);
        var a = [1, 2, 3];
        Object.defineProperty(a, 'length', {value: 1});
        print(a.length, 1 in a, desc(a, 'length'));
        Object.defineProperty(a, 'length', {value: 3});
        Object.defineProperty(a, 0, {value: 9, writable: false, enumerable: false, configurable: false});
        print(a.length, desc(a, 0), desc(a, 'length'));
        print(desc('abc', 1), desc('abc', 'length'), desc({}, 'missing'), desc(5, 'x'));
        try { Object.defineProperty(1, 'x', {value: 1}); } catch (e) { print(e.name + ':' + e.message); }
        try { Object.defineProperty({}, 'x', 1); } catch (e) { print(e.name + ':' + e.message); }
        try { Object.defineProperty([], 'length', {value: -1}); } catch (e) { print(e.name + ':' + e.message); }
        try { Object.getOwnPropertyDescriptor(null, 'x'); } catch (e) { print(e.name + ':' + e.message); }
        var source = {b: 1, 2: 2, a: 3, 1: 4};
        print(Object.getOwnPropertyNames(source).join(','));
        var all = Object.getOwnPropertyDescriptors(source);
        print(Object.getOwnPropertyNames(all).join(','), all.a.value, all[2].writable);
        var dp = {};
        Object.defineProperties(dp, {b: {value: 1, enumerable: true}, 2: {value: 2}, a: {value: 3}});
        print(Object.getOwnPropertyNames(dp).join(','), dp.b, dp[2], dp.a);
        var bare = Object.create(null, {['__proto__']: {value: 5, enumerable: true}, x: {value: 6}});
        print(Object.getPrototypeOf(bare) === null, bare.__proto__, Object.getOwnPropertyNames(bare).join(','));
        print(Object.getOwnPropertyNames([1,,3]).join(','), Object.getOwnPropertyNames('ab').join(','));
    "#;

    let run = |shell: &std::ffi::OsStr, native: bool| {
        let mut command = Command::new("timeout");
        command.arg("20s").arg(shell);
        if native {
            command.env("LD_LIBRARY_PATH", &lib);
        }
        command
            .arg("-e")
            .arg(source)
            .output()
            .expect("run property shell")
    };
    let expected = run(&native, true);
    let actual = run(env!("CARGO_BIN_EXE_jsc").as_ref(), false);
    assert!(
        expected.status.success() && expected.stderr.is_empty(),
        "native: {:?} {}",
        expected.status,
        String::from_utf8_lossy(&expected.stderr)
    );
    assert!(
        actual.status.success() && actual.stderr.is_empty(),
        "rust: {:?} {}",
        actual.status,
        String::from_utf8_lossy(&actual.stderr)
    );
    let actual = String::from_utf8(actual.stdout).unwrap();
    assert_eq!(actual, String::from_utf8(expected.stdout).unwrap());
    actual
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn define_property_matches_native_jsc() {
    assert!(native_define_property().lines().count() >= 9);
}

#[test]
fn define_properties_and_create_validate_before_mutation() {
    assert_eq!(
        script(
            r"
            var target = {};
            Object.defineProperties(target, {
                b: {value: 1, enumerable: true},
                2: {value: 2},
                a: {value: 3}
            });
            var names = Object.getOwnPropertyNames(target);
            names.join(',') === '2,b,a' &&
                target.b === 1 && target[2] === 2 && target.a === 3 &&
                Object.getOwnPropertyDescriptor(target, 'b').enumerable === true &&
                Object.getOwnPropertyDescriptor(target, 'a').enumerable === false
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );

    assert_eq!(
        script(
            r"
            var target = {};
            var caught = false;
            try {
                Object.defineProperties(target, {
                    first: {value: 1},
                    second: {value: 2, get: undefined}
                });
            } catch (e) {
                caught = e.name === 'TypeError';
            }
            caught && Object.getOwnPropertyNames(target).length === 0
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );

    assert_eq!(
        script(
            r"
            var bare = Object.create(null, {
                ['__proto__']: {value: 5, enumerable: true},
                x: {value: 6}
            });
            var withProto = Object.create({inherited: 1}, {own: {value: 2}});
            Object.getPrototypeOf(bare) === null && bare.__proto__ === 5 &&
                Object.hasOwn(bare, '__proto__') && bare.x === 6 &&
                withProto.inherited === 1 && withProto.own === 2 &&
                Object.getPrototypeOf(withProto).inherited === 1
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn define_properties_handles_array_length_after_index_definitions() {
    assert_eq!(
        script(
            r"
            var a = [];
            Object.defineProperties(a, {
                0: {value: 7, enumerable: true},
                length: {value: 3}
            });
            var names = Object.getOwnPropertyNames(a);
            a.length === 3 && a[0] === 7 && !(1 in a) &&
                names.join(',') === '0,length'
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn get_own_property_names_and_descriptors_keep_order() {
    assert_eq!(
        text(
            r"
            var source = {b: 1, 2: 2, a: 3, 1: 4};
            Object.defineProperty(source, 'hidden', {value: 5});
            var names = Object.getOwnPropertyNames(source);
            var descriptors = Object.getOwnPropertyDescriptors(source);
            names.join(',') + '|' +
                Object.getOwnPropertyNames(descriptors).join(',') + '|' +
                descriptors[1].value + ':' + descriptors.a.value + ':' +
                descriptors.hidden.enumerable
            "
        ),
        "1,2,b,a,hidden|1,2,b,a,hidden|4:3:false"
            .encode_utf16()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        text(
            r"
            function names(x) { return Object.getOwnPropertyNames(x).join(','); }
            names([1,,3]) + '|' + names('ab') + '|' +
                Object.getOwnPropertyNames(Object.getOwnPropertyDescriptors('ab')).join(',')
            "
        ),
        "0,2,length|0,1,length|0,1,length"
            .encode_utf16()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        script(
            r"
            var d = Object.getOwnPropertyDescriptor({a:1}, 'a');
            var own = Object.getOwnPropertyDescriptor(d, 'value');
            d.value === 1 && d.writable === true && d.enumerable === true &&
                d.configurable === true && own.value === 1 &&
                own.writable === true && own.enumerable === true &&
                own.configurable === true
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn new_descriptor_builtins_reject_accessors_explicitly() {
    for source in [
        "Object.defineProperties({}, {x: {get: undefined}})",
        "Object.create(null, {x: {set: undefined}})",
        "Object.getOwnPropertyDescriptors(Object.getPrototypeOf({}))",
    ] {
        assert!(
            matches!(
                script(source).execute_value(10_000),
                Err(Error::Unsupported {
                    opcode: "op_call",
                    ..
                })
            ),
            "{source}"
        );
    }
}
