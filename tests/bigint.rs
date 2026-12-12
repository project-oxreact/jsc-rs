// SPDX-License-Identifier: BSD-3-Clause

//! BigInt literals, runtime values, comparisons and arithmetic.

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::lexer::{Lexer, TokenKind};
use jsc_rs::parser::{self, ExprKind, StmtKind};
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

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn shown(expression: &str) -> Vec<u16> {
    text(&format!("String({expression})"))
}

#[test]
fn bigint_literal_tokens_keep_digits_and_source_ranges() {
    for (source, digits, radix, range) in [
        ("0n", "0", 10, 0..2),
        ("1_000n", "1000", 10, 0..6),
        ("12345678901234567890n", "12345678901234567890", 10, 0..21),
        ("0x00_AB_cdn", "00ABcd", 16, 0..11),
        ("0b11_0n", "110", 2, 0..7),
        ("0O7_7n", "77", 8, 0..6),
    ] {
        let mut lexer = Lexer::latin1(source.as_bytes());
        let token = lexer.next_token();
        assert_eq!(
            token.kind,
            TokenKind::BigInt {
                digits: digits.into(),
                radix
            },
            "{source}"
        );
        assert_eq!(token.span.range(), range, "{source}");
    }

    for bad in [
        "1__0n", "0_1n", "1_n", "0x_ffn", "0b2n", "0o8n", "1.0n", "1e2n", "01n", "09n",
    ] {
        let mut lexer = Lexer::latin1(bad.as_bytes());
        let token = lexer.next_token();
        assert!(
            matches!(token.kind, TokenKind::Error(_)),
            "{bad}: {:?}",
            token.kind
        );
        assert_eq!(token.span.range().start, 0, "{bad}");
    }
}

#[test]
fn bigint_literal_ast_spans_cover_the_expression() {
    let source = "0x1_fn + 2n";
    let program = parser::parse(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let StmtKind::Expression(expression) = program.stmt(program.body[0]).kind else {
        panic!("expected an expression statement");
    };
    assert_eq!(program.expr(expression).span.range(), 0..11);
    let ExprKind::Binary { left, right, .. } = &program.expr(expression).kind else {
        panic!("expected a binary expression");
    };
    assert_eq!(program.expr(*left).span.range(), 0..6);
    assert!(matches!(
        program.expr(*left).kind,
        ExprKind::BigInt { ref digits, radix: 16 } if digits == "1f"
    ));
    assert_eq!(program.expr(*right).span.range(), 9..11);
    assert!(matches!(
        program.expr(*right).kind,
        ExprKind::BigInt { ref digits, radix: 10 } if digits == "2"
    ));
}

#[test]
fn bigint_literals_become_runtime_values() {
    for (expression, expected) in [
        ("typeof 0n", "bigint"),
        ("typeof 1n", "bigint"),
        ("String(0n)", "0"),
        ("String(1_000_000n)", "1000000"),
        ("String(0x00_AB_cdn)", "43981"),
        ("String(0b1010n)", "10"),
        ("String(0O777n)", "511"),
        (
            "String(123456789012345678901234567890n)",
            "123456789012345678901234567890",
        ),
        ("String(-1n)", "-1"),
        ("String(!0n)", "true"),
        ("String(!1n)", "false"),
        ("'' + 1n", "1"),
        ("1n + 'x'", "1x"),
        ("'x' + 1n", "x1"),
    ] {
        assert_eq!(
            text(&format!("String({expression})")),
            utf16(expected),
            "{expression}"
        );
    }
    assert_eq!(script("0n ? 1 : 2").execute(100_000), Ok(Word::from_i32(2)));
    assert_eq!(script("1n ? 1 : 2").execute(100_000), Ok(Word::from_i32(1)));
}

#[test]
fn bigint_arithmetic_matches_javascript() {
    for (expression, expected) in [
        ("1n + 2n", "3"),
        ("1n - 2n", "-1"),
        ("3n * 4n", "12"),
        ("7n / 2n", "3"),
        ("-7n / 2n", "-3"),
        ("7n % 2n", "1"),
        ("-7n % 2n", "-1"),
        ("2n ** 10n", "1024"),
        ("2n ** 0n", "1"),
        ("0n ** 0n", "1"),
        ("2n ** 64n", "18446744073709551616"),
        ("1n << 3n", "8"),
        ("16n >> 2n", "4"),
        ("-5n >> 1n", "-3"),
        ("8n << -2n", "2"),
        ("8n >> -2n", "32"),
        ("5n & 3n", "1"),
        ("5n | 3n", "7"),
        ("5n ^ 3n", "6"),
        ("~5n", "-6"),
        ("-1n", "-1"),
        ("(function(){ var x = 1n; ++x; return x; })()", "2"),
        ("(function(){ var x = 1n; x++; return x; })()", "2"),
        ("(function(){ var x = 1n; x += 2n; return x; })()", "3"),
        ("(function(){ var x = 5n; x -= 2n; return x; })()", "3"),
        ("(function(){ var x = 2n; x **= 3n; return x; })()", "8"),
        ("(function(){ var x = 5n; x &= 3n; return x; })()", "1"),
        ("(function(){ var x = 5n; x <<= 1n; return x; })()", "10"),
    ] {
        assert_eq!(shown(expression), utf16(expected), "{expression}");
    }
}

#[test]
fn bigint_comparisons_are_exact_and_mixed() {
    for (expression, expected) in [
        ("1n < 2n", true),
        ("1n <= 1n", true),
        ("1n > 2n", false),
        ("1n >= 1n", true),
        ("1n == 1", true),
        ("1n == 1.0", true),
        ("1n == '1'", true),
        ("1n == true", true),
        ("0n == false", true),
        ("0n == null", false),
        ("0n == undefined", false),
        ("0n != null", true),
        ("0n <= null", true),
        ("0n < null", false),
        ("1n > null", true),
        ("1n === 1", false),
        ("1n === 1n", true),
        ("1n !== 1", true),
        ("1n < 1.5", true),
        ("1n < 0.5", false),
        ("1n > -1.5", true),
        ("9007199254740993n == 9007199254740992", false),
        ("9007199254740992n == 9007199254740992", true),
        ("9007199254740993n > 9007199254740992", true),
        ("1n < '2'", true),
        ("'2' < 3n", true),
        ("1n < 'x'", false),
        ("'x' < 3n", false),
        ("1n < NaN", false),
        ("NaN < 1n", false),
        ("1n < Infinity", true),
        ("Infinity < 1n", false),
        ("0n == ''", true),
        ("0x10 == 16n", true),
        ("' 0x10 ' == 16n", true),
        ("'0' == 0n", true),
    ] {
        assert_eq!(
            script(&format!("{expression} ? 1 : 0")).execute(100_000),
            Ok(Word::from_i32(if expected { 1 } else { 0 })),
            "{expression}"
        );
    }
}

#[test]
fn bigint_values_can_be_stored_and_used_as_property_keys() {
    assert_eq!(
        shown("(function(){ var o = {a: 1n}; return o.a; })()"),
        utf16("1")
    );
    assert_eq!(
        shown("(function(){ var a = [1n, 2n]; return a[1]; })()"),
        utf16("2")
    );
    assert_eq!(
        shown("(function(){ var o = {}; o[1n] = 2n; return o['1']; })()"),
        utf16("2")
    );
    assert_eq!(
        shown("(function(){ var o = {}; o[1n] = 2n; return Object.keys(o).join(); })()"),
        utf16("1")
    );
    assert_eq!(
        shown("(function(){ var o = {a: 1n}; return 'a' in o; })()"),
        utf16("true")
    );
    assert_eq!(
        shown("(function(){ var a = [1n]; return a.length; })()"),
        utf16("1")
    );
    assert_eq!(shown("Number(1n)"), utf16("1"));
    assert_eq!(shown("Number(2n ** 100n)"), utf16("1.2676506002282294e+30"));
    assert_eq!(shown("Number(10n ** 400n)"), utf16("Infinity"));
    assert_eq!(
        shown("(function(){ var o = {}; o[1n] = 2n; return 1n in o; })()"),
        utf16("true")
    );
}

#[test]
fn bigint_errors_match_javascript() {
    for (expression, expected) in [
        (
            "1n + 1",
            "TypeError:Invalid mix of BigInt and other type in addition.",
        ),
        (
            "1n - 1",
            "TypeError:Invalid mix of BigInt and other type in subtraction.",
        ),
        (
            "1n * 1",
            "TypeError:Conversion from 'BigInt' to 'number' is not allowed.",
        ),
        (
            "1n / 1",
            "TypeError:Invalid mix of BigInt and other type in division.",
        ),
        (
            "1n % 1",
            "TypeError:Invalid mix of BigInt and other type in remainder.",
        ),
        (
            "1n ** 1",
            "TypeError:Invalid mix of BigInt and other type in exponentiation.",
        ),
        (
            "1n & 1",
            "TypeError:Invalid mix of BigInt and other type in bitwise 'and' operation.",
        ),
        (
            "1n | 1",
            "TypeError:Invalid mix of BigInt and other type in bitwise 'or' operation.",
        ),
        (
            "1n ^ 1",
            "TypeError:Invalid mix of BigInt and other type in bitwise 'xor' operation.",
        ),
        (
            "1n << 1",
            "TypeError:Invalid mix of BigInt and other type in left shift operation.",
        ),
        (
            "1n >> 1",
            "TypeError:Invalid mix of BigInt and other type in signed right shift operation.",
        ),
        ("1n >>> 1", "TypeError:BigInt does not support >>> operator"),
        ("1n / 0n", "RangeError:0 is an invalid divisor value."),
        ("1n % 0n", "RangeError:0 is an invalid divisor value."),
        ("1n ** -1n", "RangeError:Negative exponent is not allowed"),
        (
            "+1n",
            "TypeError:Conversion from 'BigInt' to 'number' is not allowed.",
        ),
        (
            "isNaN(1n)",
            "TypeError:Conversion from 'BigInt' to 'number' is not allowed.",
        ),
        (
            "'abc'.at(1n)",
            "TypeError:Conversion from 'BigInt' to 'number' is not allowed.",
        ),
        (
            "'abc'.indexOf('a', 1n)",
            "TypeError:Conversion from 'BigInt' to 'number' is not allowed.",
        ),
        (
            "Math.abs(1n)",
            "TypeError:Conversion from 'BigInt' to 'number' is not allowed.",
        ),
        (
            "String.fromCharCode(1n)",
            "TypeError:Conversion from 'BigInt' to 'number' is not allowed.",
        ),
        (
            "JSON.stringify(1n)",
            "TypeError:JSON.stringify cannot serialize BigInt.",
        ),
    ] {
        let message = text(&format!(
            "var e; try {{ {expression} }} catch (x) {{ e = x.name + ':' + x.message }} e"
        ));
        assert_eq!(message, utf16(expected), "{expression}");
    }
}

fn native_jsc(source: &str) -> String {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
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
        .expect("run native jsc");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "native: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn bigint_operator_results_match_native_jsc() {
    let source = r#"
    function show(label, thunk) {
        try { print(label + '=' + String(thunk())); }
        catch (error) { print(label + '!' + error.name + ':' + error.message); }
    }
    show('typeof0', function () { return typeof 0n; });
    show('typeof1', function () { return typeof 1n; });
    show('add', function () { return 1n + 2n; });
    show('sub', function () { return 1n - 2n; });
    show('mul', function () { return 3n * 4n; });
    show('div', function () { return -7n / 2n; });
    show('mod', function () { return -7n % 2n; });
    show('pow', function () { return 2n ** 64n; });
    show('shl', function () { return 8n << -2n; });
    show('shr', function () { return -5n >> 1n; });
    show('bits', function () { return [5n & 3n, 5n | 3n, 5n ^ 3n, ~5n].join(','); });
    show('increment', function () { var x = 1n; ++x; x++; return x; });
    show('assign', function () { var x = 5n; x <<= 1n; x += 2n; return x; });
    show('concat', function () { return 'x' + 1n + 2n; });
    show('eq', function () {
        return [1n == 1, 1n == '1', 1n == true, 1n == null,
            1n === 1, 1n === 1n, 9007199254740993n == 9007199254740992].join(',');
    });
    show('rel', function () {
        return [1n < 1.5, 1n < 0.5, 1n < '2', 1n < 'x',
            '2' < 3n, 1n < NaN, Infinity < 1n].join(',');
    });
    show('store', function () {
        var o = {};
        o[1n] = 2n;
        var a = [1n];
        return o[1] + ',' + a[0] + ',' + Object.keys(o).join();
    });
    show('number', function () { return Number(2n ** 100n); });
    show('addmix', function () { return 1n + 1; });
    show('mulmix', function () { return 1n * 1; });
    show('divzero', function () { return 1n / 0n; });
    show('negexp', function () { return 1n ** -1n; });
    show('unsigned', function () { return 1n >>> 1; });
    show('unary', function () { return +1n; });
    show('isnan', function () { return isNaN(1n); });
    show('json', function () { return JSON.stringify(1n); });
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

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn bigint_float_ordering_matches_native_jsc() {
    let source = r#"
    var bigs = [0n, 1n, -1n, 2n, 9007199254740992n, 9007199254740993n,
        18446744073709551616n, 10n ** 100n, -(10n ** 100n),
        1n << 1023n, (1n << 1023n) + 1n];
    var numbers = [0, 1, -1, 1.5, -1.5, 5e-324, 1e-300, 1e300,
        9007199254740991, 9007199254740992, Number.MAX_VALUE,
        Infinity, -Infinity, NaN];
    for (var i = 0; i < bigs.length; ++i) {
        for (var j = 0; j < numbers.length; ++j) {
            var a = bigs[i], b = numbers[j];
            print(a + '|' + b + '|' + [a == b, a < b, a > b, a <= b, a >= b].join(','));
        }
    }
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
