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
    assert_eq!(shown("Number(1n << 100000n)"), utf16("Infinity"));
    assert_eq!(shown("Number(-(1n << 100000n))"), utf16("-Infinity"));
    assert_eq!(shown("0n << (1n << 100n)"), utf16("0"));
    assert_eq!(shown("0n >> -(1n << 100n)"), utf16("0"));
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

#[test]
fn bigint_constructor_converts_primitives_and_objects() {
    for (expression, expected) in [
        ("BigInt(0)", "0"),
        ("BigInt(1)", "1"),
        ("BigInt(-1)", "-1"),
        ("BigInt(-0)", "0"),
        ("BigInt(true)", "1"),
        ("BigInt(false)", "0"),
        ("BigInt(2n)", "2"),
        ("BigInt('')", "0"),
        ("BigInt('   ')", "0"),
        ("BigInt('0x10')", "16"),
        ("BigInt(' -12 ')", "-12"),
        ("BigInt([1])", "1"),
        (
            "BigInt(1e300)",
            "1000000000000000052504760255204420248704468581108159154915854115511802457988908195786371375080447864043704443832883878176942523235360430575644792184786706982848387200926575803737830233794788090059368953234970799945081119038967640880074652742780142494579258788820056842838115669472196386865459400540160",
        ),
    ] {
        assert_eq!(shown(expression), utf16(expected), "{expression}");
    }
    assert_eq!(text("typeof BigInt"), utf16("function"));
    assert_eq!(
        text("String(Object.getPrototypeOf(1n) === BigInt.prototype)"),
        utf16("true")
    );
    assert_eq!(text("typeof BigInt.prototype"), utf16("object"));
}

#[test]
fn bigint_constructor_errors_match_javascript() {
    for (expression, expected) in [
        ("BigInt(1.5)", "RangeError:Not an integer"),
        ("BigInt(NaN)", "RangeError:Not an integer"),
        ("BigInt(Infinity)", "RangeError:Not an integer"),
        (
            "BigInt()",
            "TypeError:Invalid argument type in ToBigInt operation",
        ),
        (
            "BigInt(null)",
            "TypeError:Invalid argument type in ToBigInt operation",
        ),
        (
            "BigInt(undefined)",
            "TypeError:Invalid argument type in ToBigInt operation",
        ),
        (
            "BigInt('x')",
            "SyntaxError:Failed to parse String to BigInt",
        ),
        ("BigInt({})", "SyntaxError:Failed to parse String to BigInt"),
        (
            "BigInt('-')",
            "SyntaxError:Failed to parse String to BigInt",
        ),
        (
            "BigInt('  -0x1  ')",
            "SyntaxError:Failed to parse String to BigInt",
        ),
        (
            "new BigInt(1)",
            "TypeError:function is not a constructor (evaluating 'new BigInt(1)')",
        ),
    ] {
        let message = text(&format!(
            "var e; try {{ {expression} }} catch (x) {{ e = x.name + ':' + x.message }} e"
        ));
        assert_eq!(message, utf16(expected), "{expression}");
    }
}

#[test]
fn bigint_as_int_n_and_as_uint_n_wrap_correctly() {
    for (expression, expected) in [
        ("(BigInt.asUintN(1048576, -1n) >> 256n) & 255n", "255"),
        (
            "BigInt.asIntN(1048576, (1n << 1048575n) + 5n) + (1n << 1048575n)",
            "5",
        ),
        ("BigInt.asIntN(0, -1n)", "0"),
        ("BigInt.asUintN(0, -1n)", "0"),
        ("BigInt.asIntN(1, 1n)", "-1"),
        ("BigInt.asIntN(1, 2n)", "0"),
        ("BigInt.asIntN(1, 3n)", "-1"),
        ("BigInt.asUintN(1, -1n)", "1"),
        ("BigInt.asIntN(8, 127n)", "127"),
        ("BigInt.asIntN(8, 128n)", "-128"),
        ("BigInt.asIntN(8, 255n)", "-1"),
        ("BigInt.asIntN(8, 257n)", "1"),
        ("BigInt.asUintN(8, -1n)", "255"),
        ("BigInt.asUintN(8, 257n)", "1"),
        (
            "BigInt.asIntN(64, -9223372036854775808n)",
            "-9223372036854775808",
        ),
        ("BigInt.asIntN(1.5, 3n)", "-1"),
        ("BigInt.asIntN(NaN, 1n)", "0"),
        ("BigInt.asIntN('8', 257n)", "1"),
        ("BigInt.asUintN(2 ** 40, 1n)", "1"),
        ("BigInt.asIntN(2 ** 40, -1n)", "-1"),
    ] {
        assert_eq!(shown(expression), utf16(expected), "{expression}");
    }
    for (expression, expected) in [
        (
            "BigInt.asIntN(-1, 1n)",
            "RangeError:number of bits cannot be negative",
        ),
        (
            "BigInt.asUintN(-Infinity, 1n)",
            "RangeError:number of bits cannot be negative",
        ),
        (
            "BigInt.asIntN(Infinity, 1n)",
            "RangeError:number of bits larger than (2 ** 53) - 1",
        ),
        (
            "BigInt.asUintN(2 ** 40, -1n)",
            "RangeError:Out of memory: BigInt generated from this operation is too big",
        ),
        (
            "BigInt.asIntN(8)",
            "TypeError:Invalid argument type in ToBigInt operation",
        ),
        (
            "BigInt.asUintN(8, null)",
            "TypeError:Invalid argument type in ToBigInt operation",
        ),
        (
            "BigInt.asIntN(8n, 1n)",
            "TypeError:Conversion from 'BigInt' to 'number' is not allowed.",
        ),
    ] {
        let message = text(&format!(
            "var e; try {{ {expression} }} catch (x) {{ e = x.name + ':' + x.message }} e"
        ));
        assert_eq!(message, utf16(expected), "{expression}");
    }
}

#[test]
fn bigint_prototype_to_string_and_value_of() {
    for (expression, expected) in [
        ("(255n).toString()", "255"),
        ("(255n).toString(2)", "11111111"),
        ("(-255n).toString(16)", "-ff"),
        ("(35n).toString(36)", "z"),
        ("(0n).toString(36)", "0"),
        ("(5n).valueOf()", "5"),
        ("typeof (1n).valueOf()", "bigint"),
    ] {
        assert_eq!(shown(expression), utf16(expected), "{expression}");
    }
    for (expression, expected) in [
        (
            "(1n).toString(1)",
            "RangeError:toString() radix argument must be between 2 and 36",
        ),
        (
            "(1n).toString(37)",
            "RangeError:toString() radix argument must be between 2 and 36",
        ),
        (
            "(1n).toString(NaN)",
            "RangeError:toString() radix argument must be between 2 and 36",
        ),
        (
            "(1n).toString(16n)",
            "TypeError:Conversion from 'BigInt' to 'number' is not allowed.",
        ),
    ] {
        let message = text(&format!(
            "var e; try {{ {expression} }} catch (x) {{ e = x.name + ':' + x.message }} e"
        ));
        assert_eq!(message, utf16(expected), "{expression}");
    }
}

#[test]
fn bigint_string_conversion_bounds_huge_inputs() {
    assert_eq!(shown("BigInt('1'.repeat(300000))").len(), 300000);
    assert_eq!(
        text("String(BigInt('0'.repeat(2000000)) === 0n)"),
        utf16("true")
    );
    for (expression, expected) in [
        (
            "BigInt('1'.repeat(2000000))",
            "RangeError:Out of memory: BigInt generated from this operation is too big",
        ),
        (
            "BigInt.asIntN(8, '1'.repeat(2000000))",
            "RangeError:Out of memory: BigInt generated from this operation is too big",
        ),
    ] {
        let message = text(&format!(
            "var e; try {{ {expression} }} catch (x) {{ e = x.name + ':' + x.message }} e"
        ));
        assert_eq!(message, utf16(expected), "{expression}");
    }
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn bigint_constructor_and_methods_match_native_jsc() {
    let source = r#"
    function show(label, thunk) {
        try { print(label + '=' + typeof thunk() + ':' + String(thunk())); }
        catch (error) { print(label + '!' + error.name + ':' + error.message); }
    }
    show('typeofBigInt', function () { return typeof BigInt; });
    show('protoIdentity', function () { return Object.getPrototypeOf(1n) === BigInt.prototype; });
    show('protoType', function () { return typeof BigInt.prototype; });
    show('ctor0', function () { return BigInt(0); });
    show('ctor1', function () { return BigInt(1); });
    show('ctorNeg', function () { return BigInt(-1); });
    show('ctorTrue', function () { return BigInt(true); });
    show('ctorFalse', function () { return BigInt(false); });
    show('ctorBig', function () { return BigInt(2n); });
    show('ctorString', function () { return BigInt('0x10'); });
    show('ctorWhitespace', function () { return BigInt(' -12 '); });
    show('ctorArray', function () { return BigInt([1]); });
    show('ctorHugeNumber', function () { return BigInt(1e300); });
    show('ctorFraction', function () { return BigInt(1.5); });
    show('ctorNaN', function () { return BigInt(NaN); });
    show('ctorInfinity', function () { return BigInt(Infinity); });
    show('ctorMissing', function () { return BigInt(); });
    show('ctorNull', function () { return BigInt(null); });
    show('ctorBadString', function () { return BigInt('x'); });
    show('ctorObject', function () { return BigInt({}); });
    show('ctorSignOnly', function () { return BigInt('-'); });
    show('ctorSignPrefix', function () { return BigInt('  -0x1  '); });
    show('ctorNew', function () { return new BigInt(1); });
    show('hugeZero', function () { return BigInt('0'.repeat(2000000)); });
    show('hugeOneLength', function () { return String(BigInt('1'.repeat(300000))).length; });
    show('hugeOne', function () { return BigInt('1'.repeat(2000000)); });

    var values = [0n, 1n, -1n, 2n, -2n, 127n, 128n, 255n, 256n, 257n,
        0x7fffffffn, -0x80000000n, 0x20000000000000n, -0x20000000000000n];
    var bits = [0, 1, 2, 7, 8, 31, 32, 63, 64, 65, 128, 1000];
    for (var i = 0; i < values.length; ++i) {
        for (var j = 0; j < bits.length; ++j) {
            var value = values[i], width = bits[j];
            print('int|' + width + '|' + value + '=' + BigInt.asIntN(width, value));
            print('uint|' + width + '|' + value + '=' + BigInt.asUintN(width, value));
        }
    }
    show('intNumber', function () { return BigInt.asIntN(8, 1); });
    show('uintNumber', function () { return BigInt.asUintN(0, 1.5); });
    show('maxMask', function () { return (BigInt.asUintN(1048576, -1n) >> 256n) & 255n; });
    show('intNegBits', function () { return BigInt.asIntN(-1, 0n); });
    show('uintNegBits', function () { return BigInt.asUintN(-1, 0n); });
    show('intInfBits', function () { return BigInt.asIntN(Infinity, 0n); });
    show('intFractionBits', function () { return BigInt.asIntN(1.5, 3n); });
    show('intStringBits', function () { return BigInt.asIntN('8', 257n); });
    show('intMissingValue', function () { return BigInt.asIntN(8); });
    show('intNullValue', function () { return BigInt.asUintN(8, null); });
    show('radix2', function () { return (255n).toString(2); });
    show('radix16', function () { return (-255n).toString(16); });
    show('radix36', function () { return (35n).toString(36); });
    show('radixDefault', function () { return (5n).toString(); });
    show('radixOne', function () { return (1n).toString(1); });
    show('radixNaN', function () { return (1n).toString(NaN); });
    show('radixBigInt', function () { return (1n).toString(16n); });
    show('valueOf', function () { return (5n).valueOf(); });
    show('valueOfType', function () { return typeof (5n).valueOf(); });
    "#;
    let expected = native_jsc(source);
    let output = Command::new("timeout")
        .arg("60s")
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
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn upstream_bigint_tests_match_native() {
    let root = std::path::PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE").expect("WEBKIT_SOURCE must name the pinned checkout"),
    );
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    for name in [
        "JSTests/stress/bigint-add-sub-fixed-size.js",
        "JSTests/stress/bigint-bitops.js",
    ] {
        let path = root.join(name);
        assert!(path.is_file(), "missing {}", path.display());
        let run = |shell: &std::ffi::OsStr, native: bool| {
            let mut command = Command::new("timeout");
            command.args(["30s"]).arg(shell).arg(&path);
            if native {
                command.env("LD_LIBRARY_PATH", &lib);
            }
            let output = command.output().expect("run upstream BigInt test");
            assert!(
                output.status.success() && output.stderr.is_empty(),
                "{shell:?} {name}: {:?} {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        };
        let expected = run(
            std::env::var_os("NATIVE_JSC")
                .expect("set NATIVE_JSC")
                .as_ref(),
            true,
        );
        let actual = run(env!("CARGO_BIN_EXE_jsc").as_ref(), false);
        assert_eq!(actual, expected, "{name}");
    }
}
