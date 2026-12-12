// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::interpreter::Error;
use jsc_rs::values::ValueBits as Word;
use std::process::Command;
use std::sync::Arc;

fn script(text: &str) -> Script {
    compile(&text.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(text: &str) -> RuntimeValue {
    script(text).execute_value(50_000).unwrap()
}

#[test]
fn code_units_survive_literals_concatenation_and_calls() {
    let code = script(
        r"
        function surround(s) {return '\ud800'+s+'\udc00'}
        function nest(n,s) {return n ? nest(n-1,s+'x') : surround(s)}
        let text=nest(2,'\x00\u{1f600}');
        print(text, 'a' + '\udfff');
        text
    ",
    );
    let mut saved = Vec::new();
    let result = code
        .execute_value_with_output(500, |args| {
            saved.extend_from_slice(args);
            // Independent execution while the outer stack is suspended.
            assert_eq!(code.execute_value(500).unwrap(), args[0]);
        })
        .unwrap();
    drop(code);
    assert_eq!(saved[0], result);
    assert_eq!(saved[1].as_utf16().unwrap(), &[97, 0xdfff]);
    assert_eq!(
        result.as_utf16().unwrap(),
        &[0xd800, 0, 0xd83d, 0xde00, 120, 120, 0xdc00]
    );
    let RuntimeValue::String(units) = &result else {
        panic!()
    };
    let weak = Arc::downgrade(units);
    drop(saved);
    drop(result);
    assert!(weak.upgrade().is_none());

    let raw = [39, 0xdc00, 39, 43, 39, 0xd800, 39];
    let actual = compile(&raw).unwrap().execute_value(10).unwrap();
    assert_eq!(actual.as_utf16().unwrap(), &[0xdc00, 0xd800]);
}

#[test]
fn typed_equality_and_relational_order() {
    for src in [
        r"'abc' === 'a'+'bc'",
        r"'\u{1f600}' === '\ud83d' + '\ude00'",
        r"'\ud800\udc00' < '\ue000'",
        r"'\ud800' !== '\ufffd'",
        r"'\udc00' > '\ud800'",
        r"'2' > '10' && '2' < 10",
        r"'1' == true && '1' !== 1 && '1' != '01'",
        r"'' == 0 && '' != null && '' != undefined",
        r"!('a' >= 1) && !('a' < 1)",
        r"!' ' === false && !'' && !!'0' && !!'\0'",
        r"('' ?? 'fallback') === '' && ('' || 'fallback') === 'fallback'",
        r"('no' && 'yes') === 'yes' && ('0' ? 1 : 0) === 1",
    ] {
        assert_eq!(script(src).execute(500), Ok(Word::TRUE), "{src}");
    }
}

#[test]
fn coercions_updates_and_typeof() {
    for (src, expected) in [
        (
            "'s' + -0 + true + false + null + undefined",
            "s0truefalsenullundefined",
        ),
        ("1+2+'3'+4", "334"),
        ("let x='a'; x += (x='b'); x", "ab"),
        ("let x='41'; x++ + ':' + ++x", "41:43"),
        (
            "typeof +'' + typeof null + typeof undefined",
            "numberobjectundefined",
        ),
        (
            "typeof false + typeof typeof 0 + typeof missing",
            "booleanstringundefined",
        ),
        (
            "function f(x){return typeof x} typeof f + f('a') + f()",
            "functionstringundefined",
        ),
        ("typeof (''+1)", "string"),
        ("let n=0; typeof (n++) + n", "number1"),
        (
            "String() + String(-0) + String(1e21) + String(NaN)",
            "01e+21NaN",
        ),
        ("let s=''; for(let i=0;i<3;i++)s+=i; s", "012"),
        ("function Number(x){return x+'!'} Number('7')", "7!"),
    ] {
        assert_eq!(
            value(src).as_utf16().unwrap(),
            expected.encode_utf16().collect::<Vec<_>>(),
            "{src}"
        );
    }
    assert!(compile(&"typeof x; let x='';".encode_utf16().collect::<Vec<_>>()).is_err());
    for (src, expected) in [
        ("Number() + Number('0b11') + +'0x10'", 19.0),
        ("Math.max('3','9') - '2'", 7.0),
        (r"Number('\u00a0-0\u2028')", -0.0),
        ("'7' * '6'", 42.0),
        ("'32' >> '2'", 8.0),
    ] {
        assert_eq!(
            value(src).to_number().to_bits(),
            f64::to_bits(expected),
            "{src}"
        );
    }
    assert!(value(r"+'42\ud800'").to_number().is_nan());
}

#[test]
fn scalar_apis_do_not_expose_string_storage() {
    assert_eq!(script("'s'").execute(50), Err(Error::NonScalar));
    let code = script("print(1,'x'); 42");
    assert_eq!(code.execute(50), Ok(Word::from_i32(42)));
    assert_eq!(
        code.execute_with_output(50, |_| panic!("non-scalar output")),
        Err(Error::NonScalar)
    );
    let mut seen = Vec::new();
    let result =
        script("print(+'3'); 'x'").execute_with_output(50, |args| seen.extend_from_slice(args));
    assert_eq!(seen, [Word::from_i32(3)]);
    assert_eq!(result, Err(Error::NonScalar));
}

#[test]
fn shell_print_and_completion_use_utf8_at_the_boundary() {
    let output = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args([
            "--print-result",
            "-e",
            r"print('é\0𐐀','\ud800X','\udc00'); 'a' + '\ud83d' + '\ude00'",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(output.stdout, "é\0𐐀 �X �\na😀\n".as_bytes());
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_string_execution() {
    // Use ASCII escapes since jsc interprets its command-line bytes as Latin-1.
    let mut src = String::from(
        r#"
        function compare(a,b) {
            print(a+b, a==b, a!=b, a===b, a!==b, a<b, a<=b, a>b, a>=b,
                  a-b, a*b, a/b, a%b, a&b, a<<b, a>>>b,
                  !!a, Boolean(a), a && b, a || b, a ?? b, a ? b : a, typeof a);
        }
        function recurse(n,s){return n ? recurse(n-1,s+n) : s}
        function tap(s){ print(s); return s }
        print(recurse(8,'\u{1F600}'),tap('l')+tap('r'),typeof recurse);
        print('\ud800'+'\udc00','\ud800\x00\udc00','\ud800'<'\ue000');
        let x='5'; print(x++,++x,x+='s',typeof x);
        print(String(), Number(), String(null), Number('0o17'), Math.min('8','-4'));
    "#,
    );
    let operands = [
        "''",
        "'0'",
        "'-0'",
        "'1'",
        "'01'",
        "'2'",
        "'11'",
        "'true'",
        "'x'",
        "' '",
        r"'\u00a0+1.5e2\u2029'",
        "'0xFF'",
        r"'\ud800'",
        r"'\udc00'",
        r"'\u{10000}'",
        r"'\ue000'",
        r"'\0'",
        "1",
        "0",
        "-0",
        "NaN",
        "Infinity",
        "true",
        "false",
        "null",
        "undefined",
    ];
    for left in operands {
        for right in operands {
            src.push_str(&format!("compare({left},{right});"));
        }
    }
    let last = r#"recurse(4,'end:')+' '+typeof missing"#;
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    let run = |binary: &std::ffi::OsStr, flags: &[&str], script: String| {
        let output = Command::new("timeout")
            .arg("15s")
            .arg(binary)
            .args(flags)
            .arg("-e")
            .arg(script)
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let native = run(&shell, &[], format!("{src}print({last});"));
    let rust = run(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        &["--print-result"],
        format!("{src}{last}"),
    );
    assert_eq!(native.lines().count(), operands.len() * operands.len() + 7);
    for (i, (actual, expected)) in rust.lines().zip(native.lines()).enumerate() {
        assert_eq!(actual, expected, "line {}", i + 1);
    }
    assert_eq!(rust.len(), native.len());
    eprintln!(
        "{} UTF-8 output lines matched native JSC",
        native.lines().count()
    );
}
