// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use std::fmt::Write as _;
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

#[test]
fn legacy_escape_and_unescape_follow_webkits_old_rules() {
    for (source, expected) in [
        (r"escape('AZaz09*+-./@_ ~!')", "AZaz09*+-./@_%20%7E%21"),
        (r"escape('\u00A9\u00FF\u0080')", "%A9%FF%80"),
        (r"escape('\u0100\u20AC\uFFFF')", "%u0100%u20AC%uFFFF"),
        (r"escape('\uD83D\uDE00')", "%uD83D%uDE00"),
        (r"escape('\uD800\uDC00')", "%uD800%uDC00"),
        (r"escape('\u0000\u001F\u007F')", "%00%1F%7F"),
        ("escape()", "undefined"),
        ("escape(null)", "null"),
        ("escape([1,,3])", "1%2C%2C3"),
        ("escape({})", "%5Bobject%20Object%5D"),
        (r"unescape('%41%u0042%u00e9%7e')", "AB\u{00E9}~"),
        (r"unescape('%ff%a9')", "\u{00FF}\u{00A9}"),
        ("unescape('%00')", "\0"),
        ("unescape('%2520%41')", "%20A"),
        (
            r"unescape('% %2 %GG %u %u12 %uZZZZ %u004 %')",
            "% %2 %GG %u %u12 %uZZZZ %u004 %",
        ),
        (r"unescape('%u20AC%41%ff')", "\u{20AC}A\u{00FF}"),
        (r"unescape('%u0041x%')", "Ax%"),
        ("unescape()", "undefined"),
    ] {
        assert_eq!(
            text(source),
            expected.encode_utf16().collect::<Vec<_>>(),
            "{source}"
        );
    }
    assert_eq!(text(r"unescape('%uD800%uDC00')"), vec![0xD800, 0xDC00]);
}

#[test]
fn legacy_escape_globals_can_be_shadowed() {
    assert_eq!(
        text("function escape(s){return 'e:'+s} escape('a b')"),
        "e:a b".encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(
        text("let unescape = 7; String(unescape)"),
        "7".encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(
        text("var escape = {call: null}; typeof escape"),
        "object".encode_utf16().collect::<Vec<_>>()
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
        ("escape-set", "hex(escape('AZaz09*+-./@_ ~!'))"),
        ("escape-latin1", r"hex(escape('\u00A9\u00FF\u0080'))"),
        ("escape-bmp", r"hex(escape('\u0100\u20AC\uFFFF'))"),
        ("escape-astral", r"hex(escape('\uD83D\uDE00'))"),
        ("escape-lone", r"hex(escape('\uD800\uDC00'))"),
        ("escape-undefined", "hex(escape())"),
        ("escape-null", "hex(escape(null))"),
        ("escape-array", "hex(escape([1,,3]))"),
        ("escape-object", "hex(escape({}))"),
        ("unescape-basic", "hex(unescape('%41%u0042%u00e9%7e'))"),
        (
            "unescape-malformed",
            "hex(unescape('% %2 %GG %u %u12 %uZZZZ %u004 %'))",
        ),
        ("unescape-surrogate", "hex(unescape('%uD800%uDC00'))"),
        ("unescape-null", "hex(unescape('%00'))"),
        ("unescape-percent", "hex(unescape('%2520%41'))"),
        ("unescape-bmp", "hex(unescape('%u20AC%41%ff'))"),
    ];
    let mut source = String::from(
        "function hex(s) { var out = ''; for (var i = 0; i < s.length; ++i) { \
         out += ('0000' + s.charCodeAt(i).toString(16)).slice(-4); } return out; }\n\
         function emit(label, value) { print(label + '=' + value); }\n",
    );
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

fn native_jsc(source: &str) -> String {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    let output = Command::new("timeout")
        .arg(NATIVE_TIMEOUT)
        .env("LD_LIBRARY_PATH", lib)
        .arg(&native)
        .arg("-e")
        .arg(source)
        .output()
        .expect("run native jsc");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "native: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn hex_units(units: &[u16]) -> String {
    let mut out = String::with_capacity(units.len() * 4);
    for unit in units {
        write!(&mut out, "{unit:04x}").unwrap();
    }
    out
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn legacy_escape_and_unescape_match_native_jsc() {
    let native = native_jsc(
        r#"
        function hex(s) {
            var out = '';
            for (var i = 0; i < s.length; ++i)
                out += ('0000' + s.charCodeAt(i).toString(16)).slice(-4);
            return out;
        }
        for (var u = 0; u < 65536; ++u)
            print(hex(escape(String.fromCharCode(u))));
        for (var b = 0; b < 256; ++b)
            print(hex(unescape('%' + ('0' + b.toString(16)).slice(-2))));
        for (var u = 0; u < 65536; ++u)
            print(hex(unescape('%u' + ('000' + u.toString(16)).slice(-4))));
        var fixed = ['%','%2','%GG','%u','%u12','%uZZZZ','%u004','%u0041x',
            '%%41','%41%u0042','%uD800','%uDC00','%uD83D%uDE00','%2520',
            '%25u0041','%u+041','%u-041','%u0 41','%u0041%','%c3%28','%ff%a9','%'];
        for (var i = 0; i < fixed.length; ++i)
            print(hex(unescape(fixed[i])));
    "#,
    );
    let mut lines = native.lines();
    for unit in 0..=u16::MAX {
        assert_eq!(
            lines.next().unwrap(),
            hex_units(&jsc_rs::uri::escape(&[unit])),
            "escape {unit:04X}"
        );
    }
    for byte in 0..=u8::MAX {
        let input = format!("%{byte:02X}");
        assert_eq!(
            lines.next().unwrap(),
            hex_units(&jsc_rs::uri::unescape(
                &input.encode_utf16().collect::<Vec<_>>()
            )),
            "unescape {input}"
        );
    }
    for unit in 0..=u16::MAX {
        let input = format!("%u{unit:04X}");
        assert_eq!(
            lines.next().unwrap(),
            hex_units(&jsc_rs::uri::unescape(
                &input.encode_utf16().collect::<Vec<_>>()
            )),
            "unescape {input}"
        );
    }
    for case in [
        "%",
        "%2",
        "%GG",
        "%u",
        "%u12",
        "%uZZZZ",
        "%u004",
        "%u0041x",
        "%%41",
        "%41%u0042",
        "%uD800",
        "%uDC00",
        "%uD83D%uDE00",
        "%2520",
        "%25u0041",
        "%u+041",
        "%u-041",
        "%u0 41",
        "%u0041%",
        "%c3%28",
        "%ff%a9",
        "%",
    ] {
        assert_eq!(
            lines.next().unwrap(),
            hex_units(&jsc_rs::uri::unescape(
                &case.encode_utf16().collect::<Vec<_>>()
            )),
            "unescape {case}"
        );
    }
    assert!(lines.next().is_none());
}
