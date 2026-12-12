// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{RuntimeValue, Script, compile};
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
fn uri_builtins_encode_and_decode_like_javascript() {
    for (source, expected) in [
        (r"encodeURI('a b/c?d=e&f')", "a%20b/c?d=e&f"),
        (
            r"encodeURIComponent('a b/c?d=e&f')",
            "a%20b%2Fc%3Fd%3De%26f",
        ),
        (r"decodeURI('a%20b%2Fc%3Fd%3De%26f')", "a b%2Fc%3Fd%3De%26f"),
        (
            r"decodeURIComponent('a%20b%2Fc%3Fd%3De%26f')",
            "a b/c?d=e&f",
        ),
        (r"decodeURI('%3F')", "%3F"),
        (r"decodeURIComponent('%3F')", "?"),
        (r"decodeURIComponent('%25')", "%"),
        (r"decodeURIComponent('%00')", "\0"),
        (r"decodeURIComponent('%F0%9F%98%80')", "😀"),
        (r"encodeURIComponent('\u{1F600}')", "%F0%9F%98%80"),
    ] {
        assert_eq!(
            text(source),
            expected.encode_utf16().collect::<Vec<_>>(),
            "{source}"
        );
    }
    assert_eq!(text(r"decodeURI('\uD800')"), vec![0xD800]);
    assert_eq!(text(r"decodeURIComponent('\uDC00')"), vec![0xDC00]);
}

#[test]
fn uri_builtins_coerce_primitive_and_array_arguments() {
    for (source, expected) in [
        ("String(encodeURIComponent())", "undefined"),
        ("encodeURIComponent(null)", "null"),
        ("encodeURIComponent(true)", "true"),
        ("encodeURIComponent(42)", "42"),
        ("encodeURIComponent(-0)", "0"),
        ("encodeURIComponent(NaN)", "NaN"),
        ("encodeURIComponent([1,,3])", "1%2C%2C3"),
        ("encodeURIComponent({})", "%5Bobject%20Object%5D"),
        ("encodeURIComponent('a', 'ignored', 1)", "a"),
    ] {
        assert_eq!(
            text(source),
            expected.encode_utf16().collect::<Vec<_>>(),
            "{source}"
        );
    }
}

#[test]
fn uri_errors_are_catchable_uri_errors() {
    for (source, message) in [
        (
            r"var e; try { encodeURI('\uD800') } catch (x) { e=x.name+':'+x.message } e",
            "URIError:String contained an illegal UTF-16 sequence.",
        ),
        (
            r"var e; try { encodeURIComponent('\uDC00') } catch (x) { e=x.name+':'+x.message } e",
            "URIError:String contained an illegal UTF-16 sequence.",
        ),
        (
            r"var e; try { decodeURI('%') } catch (x) { e=x.name+':'+x.message } e",
            "URIError:URI error",
        ),
        (
            r"var e; try { decodeURI('%GG') } catch (x) { e=x.name+':'+x.message } e",
            "URIError:URI error",
        ),
        (
            r"var e; try { decodeURIComponent('%E0%A4%A') } catch (x) { e=x.name+':'+x.message } e",
            "URIError:URI error",
        ),
        (
            r"var e; try { decodeURIComponent('%C0%AF') } catch (x) { e=x.name+':'+x.message } e",
            "URIError:URI error",
        ),
        (
            r"var e; try { decodeURIComponent('%ED%A0%80') } catch (x) { e=x.name+':'+x.message } e",
            "URIError:URI error",
        ),
        (
            r"var e; try { decodeURIComponent('%u0041') } catch (x) { e=x.name+':'+x.message } e",
            "URIError:URI error",
        ),
    ] {
        assert_eq!(
            text(source),
            message.encode_utf16().collect::<Vec<_>>(),
            "{source}"
        );
    }
}

#[test]
fn uri_globals_can_be_shadowed() {
    assert_eq!(
        text("function encodeURI(s){return 'local:'+s} encodeURI('a')"),
        "local:a".encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(
        text("function decodeURIComponent(s){return 'd:'+s} decodeURIComponent('x')"),
        "d:x".encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(
        text("let encodeURIComponent = 'local'; encodeURIComponent"),
        "local".encode_utf16().collect::<Vec<_>>()
    );
}

const NATIVE_TIMEOUT: &str = "20s";

fn native_uri_builtins() -> String {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");

    let expressions = [
        ("enc-uri", "encodeURI('a b/c?d=e&f')"),
        ("enc-comp", "encodeURIComponent('a b/c?d=e&f')"),
        ("dec-uri", "decodeURI('a%20b%2Fc%3Fd%3De%26f')"),
        ("dec-comp", "decodeURIComponent('a%20b%2Fc%3Fd%3De%26f')"),
        ("reserved-uri", "decodeURI('%3F')"),
        ("reserved-comp", "decodeURIComponent('%3F')"),
        ("zero", "decodeURIComponent('%00')"),
        ("emoji-enc", r"encodeURIComponent('\uD83D\uDE00')"),
        ("emoji-dec", "decodeURIComponent('%F0%9F%98%80')"),
        ("undefined", "encodeURIComponent()"),
        ("null", "encodeURIComponent(null)"),
        ("number", "encodeURIComponent(-0)"),
        ("array", "encodeURIComponent([1,,3])"),
        ("object", "encodeURIComponent({})"),
        ("surrogate-enc", r"encodeURI('\uD800')"),
        ("surrogate-dec", r"decodeURI('\uDC00')"),
        ("bad-percent", "decodeURI('%')"),
        ("bad-hex", "decodeURI('%GG')"),
        ("bad-utf8", "decodeURIComponent('%C0%AF')"),
        ("bad-surrogate-utf8", "decodeURIComponent('%ED%A0%80')"),
        ("bad-unescape", "decodeURIComponent('%u0041')"),
    ];
    let mut source = String::from("function emit(label, value) { print(label + '=' + value); }\n");
    for (label, expression) in expressions {
        source.push_str(&format!(
            "try {{ emit('{label}', {expression}); }} catch (error) {{ print('{label}!' + error.name + ':' + error.message); }}\n"
        ));
    }

    let run = |shell: &std::ffi::OsStr, native: bool| {
        let mut command = Command::new("timeout");
        command.arg(NATIVE_TIMEOUT).arg(shell);
        if native {
            command.env("LD_LIBRARY_PATH", &lib);
        }
        command
            .arg("-e")
            .arg(&source)
            .output()
            .expect("run URI shell")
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
fn uri_builtins_match_native_jsc() {
    let output = native_uri_builtins();
    assert!(output.lines().count() >= 20);
}
