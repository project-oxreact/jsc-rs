// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{RuntimeValue, Script, compile};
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
            "var e; try { Object.defineProperty({}, 'x', {get:1}) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Getter must be a function.",
        ),
        (
            "var e; try { Object.defineProperty({}, 'x', {set:1}) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Setter must be a function.",
        ),
        (
            "var e; try { Object.defineProperty({}, 'x', {get:null}) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Getter must be a function.",
        ),
        (
            "var e; try { Object.defineProperty({}, 'x', {get:function(){}, value:1}) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Invalid property.  'value' present on property with getter or setter.",
        ),
        (
            "var e; try { Object.defineProperty({}, 'x', {set:function(){}, writable:true}) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Invalid property.  'writable' present on property with getter or setter.",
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
fn accessor_descriptors_keep_function_identity_and_undefined_halves() {
    assert_eq!(
        script(
            r"
            var calls = 0;
            var getter = function () { calls++; return this.base + 1 };
            var setter = function (value) { this.base = value - 1 };
            var o = {base: 1};
            var returned = Object.defineProperty(o, 'x', {
                get: getter, set: setter, enumerable: true, configurable: true
            });
            var d = Object.getOwnPropertyDescriptor(o, 'x');
            var halves = {};
            Object.defineProperty(halves, 'read', {get: function () { return 5 }});
            Object.defineProperty(halves, 'write', {set: function (v) { this.seen = v }});
            Object.defineProperty(halves, 'empty', {get: undefined, set: undefined});
            var r = Object.getOwnPropertyDescriptor(halves, 'read');
            var w = Object.getOwnPropertyDescriptor(halves, 'write');
            var e = Object.getOwnPropertyDescriptor(halves, 'empty');
            returned === o && d.get === getter && d.set === setter &&
                d.enumerable === true && d.configurable === true &&
                Object.getOwnPropertyNames(d).join(',') === 'get,set,enumerable,configurable' &&
                !Object.hasOwn(d, 'value') && !Object.hasOwn(d, 'writable') &&
                o.x === 2 && calls === 1 && (o.x = 9, o.base === 8) &&
                r.get !== undefined && r.set === undefined &&
                w.get === undefined && w.set !== undefined &&
                e.get === undefined && e.set === undefined &&
                halves.read === 5 && (halves.write = 6, halves.seen === 6) &&
                halves.empty === undefined
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn invalid_accessor_descriptors_do_not_touch_the_target() {
    assert_eq!(
        script(
            r"
            var o = {}, caught = 0;
            function bad(d) {
                try { Object.defineProperty(o, 'x', d) }
                catch (e) { if (e.name === 'TypeError') caught++ }
            }
            bad({get: 1});
            bad({set: 1});
            bad({get: function () {}, value: 1});
            bad({set: function () {}, writable: true});
            bad({get: null});
            caught === 5 && Object.getOwnPropertyNames(o).length === 0 && !Object.hasOwn(o, 'x')
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn accessor_redefinition_and_rejections_follow_descriptor_rules() {
    assert_eq!(
        script(
            r"
            var g1 = function () { return 1 }, g2 = function () { return 2 };
            var o = {};
            Object.defineProperty(o, 'x', {get: g1, configurable: true});
            Object.defineProperty(o, 'x', {set: g2});
            var d = Object.getOwnPropertyDescriptor(o, 'x');
            var combined = o.x === 1 && d.get === g1 && d.set === g2;
            Object.defineProperty(o, 'x', {value: 7});
            var data = o.x === 7 && Object.getOwnPropertyDescriptor(o, 'x').value === 7;
            Object.defineProperty(o, 'x', {get: g1});
            var accessorAgain = o.x === 1;
            var fixed = {};
            Object.defineProperty(fixed, 'x', {get: g1});
            var same = Reflect.defineProperty(fixed, 'x', {get: g1});
            var different = Reflect.defineProperty(fixed, 'x', {get: g2});
            var threwGetter = false, threwKind = false, threwExtensions = false;
            try { Object.defineProperty(fixed, 'x', {get: g2}) }
            catch (e) { threwGetter = e.name === 'TypeError' }
            try { Object.defineProperty(fixed, 'x', {value: 1}) }
            catch (e) { threwKind = e.name === 'TypeError' }
            try { Object.defineProperty(Object.preventExtensions({}), 'x', {get: g1}) }
            catch (e) { threwExtensions = e.name === 'TypeError' }
            combined && data && accessorAgain && same === true && different === false &&
                threwGetter && threwKind && threwExtensions &&
                Reflect.defineProperty(Object.preventExtensions({}), 'x', {get: g1}) === false &&
                fixed.x === 1 && Object.getOwnPropertyDescriptor(fixed, 'x').get === g1
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn accessor_dispatch_handles_inherited_receivers_throws_gc_arrays_and_symbols() {
    assert_eq!(
        script(
            r"
            var log = '';
            var proto = {};
            Object.defineProperty(proto, 'p', {
                get: function () { log += 'g'; return this.v },
                set: function (n) { log += 's' + n; this.v = n }
            });
            var child = Object.create(proto);
            child.v = 3;
            var inherited = child.p === 3 && (child.p = 8, child.v === 8) &&
                proto.v === undefined && log === 'gs8';
            var throwing = {};
            Object.defineProperty(throwing, 'bad', {get: function () { throw new Error('getter') }});
            Object.defineProperty(throwing, 'worse', {set: function (v) { throw new Error('setter' + v) }});
            var got = false, put = false;
            try { throwing.bad } catch (e) { got = e.name === 'Error' && e.message === 'getter' }
            try { throwing.worse = 4 } catch (e) { put = e.name === 'Error' && e.message === 'setter4' }
            var array = [1, 2], arrayGetter = function () { return 9 };
            Object.defineProperty(array, 0, {get: arrayGetter, configurable: true});
            var arrayOkay = array[0] === 9 &&
                Object.getOwnPropertyDescriptor(array, 0).get === arrayGetter &&
                Object.getOwnPropertyDescriptor(array, 0).writable === undefined;
            var symbol = Symbol('s'), symbolObject = {v: 1};
            Object.defineProperty(symbolObject, symbol, {
                get: function () { return this.v },
                set: function (n) { this.v = n }
            });
            symbolObject.v = 4;
            var symbolOkay = symbolObject[symbol] === 4 &&
                (symbolObject[symbol] = 6, symbolObject.v === 6) &&
                Object.getOwnPropertyDescriptor(symbolObject, symbol).get !== undefined;
            function make() {
                var token = {v: 7}, out = {};
                Object.defineProperty(out, 'kept', {get: function () { return token.v }});
                return out;
            }
            var kept = make();
            gc();
            var keptGetter = Object.getOwnPropertyDescriptor(kept, 'kept').get;
            gc();
            inherited && got && put && arrayOkay && symbolOkay && kept.kept === 7 &&
                keptGetter === Object.getOwnPropertyDescriptor(kept, 'kept').get
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn intrinsic_proto_descriptor_reports_native_accessor_metadata() {
    assert_eq!(
        text(
            r"
            var d = Object.getOwnPropertyDescriptor(Object.getPrototypeOf({}), '__proto__');
            d.get.name + ':' + d.get.length + ':' + d.set.name + ':' + d.set.length + ':' +
                d.enumerable + ':' + d.configurable
            "
        ),
        "get __proto__:0:set __proto__:0:false:true"
            .encode_utf16()
            .collect::<Vec<_>>()
    );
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
        var getter = function () { return this.base + 1 };
        var setter = function (v) { this.base = v - 1 };
        var accessor = {base: 1};
        Object.defineProperty(accessor, 'x', {get: getter, set: setter, enumerable: true, configurable: true});
        var ad = Object.getOwnPropertyDescriptor(accessor, 'x');
        print(ad.get === getter, ad.set === setter, ad.enumerable, ad.configurable, Object.getOwnPropertyNames(ad).join(','));
        print(accessor.x, accessor.x = 9, accessor.base);
        var halves = {};
        Object.defineProperty(halves, 'g', {get: undefined});
        Object.defineProperty(halves, 's', {set: undefined});
        var hg = Object.getOwnPropertyDescriptor(halves, 'g');
        var hs = Object.getOwnPropertyDescriptor(halves, 's');
        print(hg.get === undefined, hg.set === undefined, hs.get === undefined, hs.set === undefined, halves.g);
        var proto = {};
        Object.defineProperty(proto, 'p', {get: function () { return this.v }, set: function (n) { this.v = n * 2 }});
        var child = Object.create(proto);
        child.v = 3;
        print(child.p, child.p = 5, child.v, proto.v);
        var throwing = {};
        Object.defineProperty(throwing, 't', {get: function () { throw new Error('boom') }});
        try { throwing.t } catch (e) { print(e.name, e.message) }
        var fixed = {};
        Object.defineProperty(fixed, 'f', {get: getter});
        print(Reflect.defineProperty(fixed, 'f', {get: getter}), Reflect.defineProperty(fixed, 'f', {set: setter}));
        try { Object.defineProperty(fixed, 'f', {get: setter}) } catch (e) { print(e.name, e.message) }
        var indexed = [1, 2];
        Object.defineProperty(indexed, 0, {get: function () { return 9 }, enumerable: true, configurable: true});
        print(indexed[0], Object.getOwnPropertyDescriptor(indexed, 0).get === Object.getOwnPropertyDescriptor(indexed, 0).get);
        function makeKept() {
            var token = {v: 7}, out = {};
            Object.defineProperty(out, 'kept', {get: function () { return token.v }});
            return out;
        }
        var kept = makeKept();
        gc();
        var keptGetter = Object.getOwnPropertyDescriptor(kept, 'kept').get;
        gc();
        print(kept.kept, keptGetter === Object.getOwnPropertyDescriptor(kept, 'kept').get);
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
fn intrinsic_descriptor_collections_report_native_accessors() {
    assert_eq!(
        text(
            r"
            var d = Object.getOwnPropertyDescriptors(Object.getPrototypeOf({})).__proto__;
            d.get.name + ':' + d.get.length + ':' + d.set.name + ':' + d.set.length + ':' +
                d.enumerable + ':' + d.configurable
            "
        ),
        "get __proto__:0:set __proto__:0:false:true"
            .encode_utf16()
            .collect::<Vec<_>>()
    );
}
