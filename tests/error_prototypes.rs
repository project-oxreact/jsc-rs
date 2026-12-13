// SPDX-License-Identifier: BSD-3-Clause
//! Error constructors and real per-realm error prototype chains used by
//! `instanceof` and VM-thrown errors.

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(200_000).unwrap()
}

fn text(source: &str) -> Vec<u16> {
    value(source).as_utf16().unwrap().to_vec()
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn wasm_errors_inherit_their_name_without_adding_globals() {
    let source = r#"
        var result;
        try { new WebAssembly.Module(new Uint8Array(0)) }
        catch (e) {
            result = [e.name, e instanceof Error, e.constructor.name,
                Object.getPrototypeOf(e).name, e.hasOwnProperty("name"),
                typeof CompileError].join(" ");
        }
        result
    "#;
    assert_eq!(
        text(source),
        utf16("CompileError true CompileError CompileError false undefined")
    );
}

#[test]
fn error_constructors_share_real_prototype_chains() {
    assert_eq!(
        text(
            r#"
            var constructors = [Error, EvalError, RangeError, ReferenceError,
                SyntaxError, TypeError, URIError];
            var out = [];
            for (var i = 0; i < constructors.length; ++i) {
                var constructor = constructors[i];
                var prototype = constructor.prototype;
                out.push(typeof constructor);
                out.push(constructor.name + ":" + constructor.length);
                out.push(prototype.name + ":" + prototype.message);
                out.push(Object.getPrototypeOf(prototype) ===
                    (i === 0 ? Object.prototype : Error.prototype));
                out.push(prototype.constructor === constructor);
                var error = new constructor("m" + i);
                out.push((error instanceof constructor) + ":" + (error instanceof Error));
                out.push(Object.getPrototypeOf(error) === prototype);
            }
            out.join("|")
            "#
        ),
        utf16(
            "function|Error:1|Error:|true|true|true:true|true|function|EvalError:1|EvalError:|true|true|true:true|true|function|RangeError:1|RangeError:|true|true|true:true|true|function|ReferenceError:1|ReferenceError:|true|true|true:true|true|function|SyntaxError:1|SyntaxError:|true|true|true:true|true|function|TypeError:1|TypeError:|true|true|true:true|true|function|URIError:1|URIError:|true|true|true:true|true"
        )
    );
    assert_eq!(
        text(
            r#"
            [
                Error === Error,
                TypeError === TypeError,
                Error.prototype === Error.prototype,
                Error.prototype instanceof Error,
                TypeError.prototype instanceof Error,
                Error.prototype instanceof TypeError,
                new TypeError("t") instanceof TypeError,
                new TypeError("t") instanceof Error
            ].join("|")
            "#
        ),
        utf16("true|true|true|false|true|false|true|true")
    );
}

#[test]
fn error_constructor_messages_causes_and_own_properties() {
    assert_eq!(
        text(
            r#"
            var out = [];
            var plain = new Error();
            var undef = new Error(undefined);
            var message = new Error("x");
            var cause = new Error("x", {cause: 7});
            out.push(JSON.stringify(Object.getOwnPropertyDescriptor(plain, "message")));
            out.push(JSON.stringify(Object.getOwnPropertyDescriptor(undef, "message")));
            out.push(message.message, message.name, String(message));
            out.push(cause.cause, String(cause));
            out.push(Error("called").message);
            out.join("|")
            "#
        ),
        utf16("||x|Error|Error: x|7|Error: x|called")
    );
    assert_eq!(
        text(
            r#"
            var out = [];
            try { throw new TypeError; } catch (error) {
                out.push(error instanceof TypeError, error instanceof Error,
                    String(error), Object.getOwnPropertyDescriptor(error, "message") === undefined);
            }
            try { throw TypeError("z"); } catch (error) {
                out.push(error instanceof TypeError, error.message);
            }
            out.join("|")
            "#
        ),
        utf16("true|true|TypeError|true|true|z")
    );
}

#[test]
fn vm_thrown_errors_use_their_specific_prototypes() {
    let source = r#"
        var out = [];
        function check(name, thunk) {
            try { thunk(); out.push(name + ":none"); }
            catch (error) {
                out.push(name + ":" + error.name + ":" +
                    (error instanceof Error) + ":" +
                    (error instanceof TypeError) + ":" +
                    (error instanceof RangeError) + ":" +
                    (error instanceof SyntaxError) + ":" +
                    (error instanceof URIError));
            }
        }
        check("null", function () { return null.x; });
        check("in", function () { return 1 in 5; });
        check("bigint", function () { return 1n + 1; });
        check("divide", function () { return 1n / 0n; });
        check("json", function () { return JSON.parse("{"); });
        check("uri", function () { return decodeURIComponent("%"); });
        out.join("|")
    "#;
    assert_eq!(
        text(source),
        utf16(
            "null:TypeError:true:true:false:false:false|in:TypeError:true:true:false:false:false|bigint:TypeError:true:true:false:false:false|divide:RangeError:true:false:true:false:false|json:SyntaxError:true:false:false:true:false|uri:URIError:true:false:false:false:true"
        )
    );
}

#[test]
fn error_globals_preserve_shadowing() {
    assert_eq!(
        text(
            r#"
            function Local() { this.local = true; }
            var Error = Local;
            var a = new Error();
            var b = new TypeError("x");
            [
                a.local,
                a instanceof Error,
                a instanceof Local,
                typeof Error,
                b instanceof TypeError,
                b instanceof Error,
                TypeError === TypeError
            ].join("|")
            "#
        ),
        utf16("true|true|true|function|true|false|true")
    );
    assert_eq!(
        text(
            r#"
            var TypeError = 5;
            String(TypeError)
            "#
        ),
        utf16("5")
    );
    assert_eq!(
        text(
            r#"
            var o = {prototype: {}};
            function f(Error) { return Error.prototype === o.prototype; }
            String(f(o))
            "#
        ),
        utf16("true")
    );
}

fn native_jsc(source: &str) -> String {
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    let output = Command::new("timeout")
        .arg("20s")
        .env("LD_LIBRARY_PATH", lib)
        .arg(&native)
        .arg("-e")
        .arg(source)
        .output()
        .expect("run bounded native jsc");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "native: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[ignore = "needs NATIVE_JSC (bounded) and WEBKIT_RELEASE"]
fn error_prototypes_match_native_jsc() {
    let source = r#"
    function show(label, thunk) {
        try { print(label + '=' + String(thunk())); }
        catch (error) { print(label + '!' + error.name + ':' + error.message); }
    }
    var constructors = [Error, EvalError, RangeError, ReferenceError,
        SyntaxError, TypeError, URIError];
    var names = ["Error", "EvalError", "RangeError", "ReferenceError",
        "SyntaxError", "TypeError", "URIError"];
    show('constructors', function () {
        return constructors.map(function (constructor, index) {
            var prototype = constructor.prototype;
            var name = names[index];
            return [typeof constructor, constructor.name, constructor.length,
                prototype.name, prototype.message,
                Object.getPrototypeOf(prototype) ===
                    (name === "Error" ? Object.prototype : Error.prototype),
                prototype.constructor === constructor].join(':');
        }).join('|');
    });
    show('instances', function () {
        var out = [];
        for (var i = 0; i < constructors.length; ++i) {
            var Constructor = constructors[i];
            var error = new Constructor('m' + i);
            out.push((error instanceof Constructor) + ',' + (error instanceof Error)
                + ',' + (Object.getPrototypeOf(error) === Constructor.prototype));
        }
        out.push(Error.prototype instanceof Error,
            TypeError.prototype instanceof Error,
            Error.prototype instanceof TypeError);
        return out.join('|');
    });
    show('messages', function () {
        var plain = new Error();
        var undef = new Error(undefined);
        var message = new Error('x');
        var cause = new Error('x', {cause: 7});
        return [JSON.stringify(Object.getOwnPropertyDescriptor(plain, 'message')),
            JSON.stringify(Object.getOwnPropertyDescriptor(undef, 'message')),
            message.message, message.name, String(message), cause.cause,
            Error('called').message].join('|');
    });
    show('thrown', function () {
        var out = [];
        try { throw new TypeError; } catch (e) {
            out.push((e instanceof TypeError) + ',' + (e instanceof Error) + ',' +
                String(e) + ',' + (Object.getOwnPropertyDescriptor(e, 'message') === undefined));
        }
        try { throw TypeError('z'); } catch (e) {
            out.push((e instanceof TypeError) + ',' + e.message);
        }
        return out.join('|');
    });
    show('vm', function () {
        var out = [];
        function check(name, thunk) {
            try { thunk(); out.push(name + ':none'); }
            catch (error) {
                out.push(name + ':' + error.name + ':' + (error instanceof Error) +
                    ':' + (error instanceof TypeError) + ':' +
                    (error instanceof RangeError) + ':' + (error instanceof SyntaxError) +
                    ':' + (error instanceof URIError));
            }
        }
        check('null', function () { return null.x; });
        check('in', function () { return 1 in 5; });
        check('bigint', function () { return 1n + 1; });
        check('divide', function () { return 1n / 0n; });
        check('json', function () { return JSON.parse('{'); });
        check('uri', function () { return decodeURIComponent('%'); });
        return out.join('|');
    });
    show('shadow', function () {
        function Local() { this.local = true; }
        var Error = Local;
        var a = new Error();
        return [a.local, a instanceof Error, a instanceof Local, typeof Error,
            Error === Error, TypeError === TypeError].join('|');
    });
    show('ids', function () {
        return [Error === Error, TypeError === TypeError,
            Error.prototype === Error.prototype].join('|');
    });
    "#;
    let expected = native_jsc(source);
    let output = Command::new("timeout")
        .arg("20s")
        .arg(env!("CARGO_BIN_EXE_jsc"))
        .arg("-e")
        .arg(source)
        .output()
        .expect("run Rust shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "rust: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual, expected);
}
