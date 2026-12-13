// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::interpreter::Error;
use jsc_rs::values::ValueBits as Word;
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(10_000).unwrap()
}

#[test]
fn utf16_receivers_and_result_types() {
    let result = value(r"function f(s){return s.trim().slice(1,-1)} f(' a\ud800\0\udfffz ')");
    assert_eq!(result.as_utf16(), Some(&[0xd800, 0, 0xdfff][..]));
    for source in [
        r"'\u{1f600}'.at(-1) === '\ude00'",
        r"'\u{1f600}'.charAt() === '\ud83d'",
        r"'\u{1f600}'.codePointAt(0) === 128512",
        r"'\u{1f600}'.charCodeAt(1) === 56832",
        r"'\ud800'.toWellFormed() === '\ufffd' && !'\ud800'.isWellFormed()",
        r"'abc'.at(3) === undefined && ''.codePointAt() === undefined",
        r"'abc'.charAt(-1) === '' && Number.isNaN(''.charCodeAt())",
        r"'abc'.slice(1,undefined) === 'bc' && 'abc'.slice(1,NaN) === ''",
        r"'abc'.substr(-2,1) === 'b' && 'abc'.substring(3,1) === 'bc'",
        r"'a12a'.lastIndexOf('a',NaN) === 3 && 'a12a'.indexOf(12) === 1",
        r"'abc'.indexOf('x') === -1 && 'abc'.lastIndexOf('',Infinity) === 3",
        r"'abc'.endsWith('c',undefined) && !'abc'.endsWith('c',null)",
        r"'undefined'.includes() && 'abc'.startsWith('b','1')",
        r"'a'.concat(1,undefined,false,null) === 'a1undefinedfalsenull'",
        r"'aab'.replace('a','[$&]') === '[a]ab' && 'aab'.replaceAll('a','') === 'b'",
        r"'\ud800'.replaceAll('', 'x') === 'x\ud800x'",
    ] {
        assert_eq!(script(source).execute(500), Ok(Word::TRUE), "{source}");
    }
}

#[test]
fn numeric_prefixes_predicates_and_missing_arguments() {
    for source in [
        "parseInt(' -0xffpx') === -255 && Number.parseInt('11','2') === 3",
        "parseInt('11',4294967298) === 3 && parseInt('ff',16.9) === 255",
        "Number.parseFloat(' +.5e+3x') === 500 && parseFloat('1e-') === 1",
        "1/parseInt('-0') === -Infinity && 1/parseFloat(-0) === Infinity",
        "Number.isNaN(parseInt()) && Number.isNaN(parseFloat())",
        "isNaN() && !isFinite() && !Number.isNaN() && !Number.isFinite()",
        "isFinite('') && !Number.isFinite('') && isNaN('junk') && !Number.isNaN('junk')",
        "Number.isInteger(-0) && !Number.isInteger(true) && !Number.isInteger(0.1)",
        "Number.isSafeInteger(-9007199254740991) && !Number.isSafeInteger(9007199254740992)",
        "typeof parseInt === 'function' && typeof isFinite === 'function'",
    ] {
        assert_eq!(script(source).execute(500), Ok(Word::TRUE), "{source}");
    }
}

#[test]
fn resolve_shadowing_and_snapshot_receiver_before_arguments() {
    let code = script(
        r"function tap(x){print(x); return x}
          let s='abc';
          let a=s.slice((s='new',tap(1)), tap(3), tap(4));
          tap(s).trim(tap(5)); parseInt(tap('12'),tap(10),tap(6));
          a+s",
    );
    let mut order = Vec::new();
    let end = code.execute_value_with_output(1_000, |args| order.push(args[0].to_string()));
    assert_eq!(order, ["1", "3", "4", "new", "5", "12", "10", "6"]);
    assert_eq!(end.unwrap().to_string(), "bcnew");
    assert_eq!(
        value("function parseInt(s){return s.trim()} parseInt(' x ')").to_string(),
        "x"
    );
    assert_eq!(value("let Number='xy'; Number['at'](-1)").to_string(), "y");
    assert_eq!(value("let k='slice'; 'abcd'[k](1,3)").to_string(), "bc");
    // A property lookup on Math can miss. Arguments run before the call throws.
    assert_eq!(
        value("let x = 0; try { Math.unknown(++x) } catch (e) { e.name + x }").to_string(),
        "TypeError1"
    );
    assert!(compile(&"'s'.unknown()".encode_utf16().collect::<Vec<_>>()).is_err());
}

#[test]
fn nullish_receivers_throw_before_argument_evaluation() {
    for source in ["null.slice(print(1))", "let s; s.indexOf(print(1))"] {
        let code = script(source);
        let mut called = false;
        let result = code.execute_value_with_output(500, |_| called = true);
        assert!(!called, "{source}");
        assert!(
            matches!(result, Err(Error::Thrown { .. })),
            "{source}: {result:?}"
        );
    }
    // `trim` is now a real String.prototype property, so calling it on a number
    // evaluates its arguments and throws a catchable TypeError like native JSC.
    let mut called = false;
    let thrown = script("let n=42; try { n.trim(print(1)); 'ok' } catch (e) { e.name }")
        .execute_value_with_output(500, |_| called = true)
        .unwrap();
    assert!(called);
    assert_eq!(thrown.to_string(), "TypeError");
}

#[test]
fn a_missing_method_on_a_number_evaluates_arguments_before_the_call() {
    let code = script("let n=42; n.trim(print(1))");
    let mut called = false;
    let result = code.execute_value_with_output(500, |_| called = true);
    assert!(called);
    let Err(Error::Unsupported {
        offset,
        opcode: "op_call",
    }) = result
    else {
        panic!("{result:?}");
    };
    assert_eq!(
        jsc_rs::bytecode::decode_at(&code.bytecode().bytes, offset)
            .unwrap()
            .opcode()
            .name,
        "op_call"
    );
}

#[test]
#[ignore = "requires the pinned NATIVE_JSC shell and timeout"]
fn native_builtin_calls() {
    // ASCII source makes both shells receive the same command-line text.
    // Show signed zeros and individual UTF-16 code units before rendering.
    let mut source = String::from(
        r#"
        function units(s) {
            if (typeof s !== 'string') return typeof s + ':' + s;
            let r='s';
            for(let i=0; i<32 && !isNaN(s.charCodeAt(i)); ++i) r+=','+s.charCodeAt(i);
            return r;
        }
        function stringCase(s,x,y) {
            print(units(s.at(x)),units(s.charAt(x)),s.charCodeAt(x),s.codePointAt(x),
                  units(s.slice(x,y)),units(s.substr(x,y)),units(s.substring(x,y)),
                  s.indexOf(x,y),s.lastIndexOf(x,y),s.includes(x,y),s.startsWith(x,y),s.endsWith(x,y));
        }
        function numericCase(x,r) {
            let i=parseInt(x,r), f=parseFloat(x);
            print(i,1/i,f,1/f,Number.parseInt(x,r),Number.parseFloat(x),
                  isFinite(x),isNaN(x),Number.isFinite(x),Number.isNaN(x),
                  Number.isInteger(x),Number.isSafeInteger(x));
        }
        function tap(x){print(x);return x}
        let s='\ufeff \u00a0x\u2028 ';
        print(units(s.trim()), units(s.trimStart()), units(s.trimEnd()),units(s.trimLeft()),units(s.trimRight()));
        print(''.at(),''.charAt(),''.charCodeAt(),''.codePointAt(),''.includes(),''.lastIndexOf());
        print('abc'.slice(), 'abc'.substr(), 'abc'.substring(), 'abc'.indexOf(), 'abc'.at());
        print('x'.valueOf().toString().concat(null,true,2,'!',undefined),Number['isInteger'](4));
        print('\udc00'.isWellFormed(),units('\udc00'.toWellFormed()),'\u{10000}'.isWellFormed());
        print('aba'.replace('a',"$&-$'-$`"),'aa'.replaceAll('','x'),'a'.replace('a'));
        print(parseInt(),parseFloat(),isNaN(),isFinite(),Number.isNaN(),Number.isSafeInteger());
        print(tap('abcd')['slice'](tap(1),tap(3),tap(4)),Number.parseInt(tap('f'),tap('16')));
    "#,
    );
    let positions = [
        "undefined",
        "null",
        "NaN",
        "-Infinity",
        "Infinity",
        "true",
        "-2.9",
        "0",
        "1",
        "'2'",
        "'a'",
        "''",
        r"'\ud800'",
    ];
    let strings = [
        "''",
        "'aba12a'",
        r"'\u{1f600}a\ud800\0'",
        "'undefinednulltrue'",
    ];
    for s in strings {
        for x in positions {
            for y in positions {
                source.push_str(&format!("stringCase({s},{x},{y});"));
            }
        }
    }
    let inputs = [
        "undefined",
        "null",
        "true",
        "false",
        "NaN",
        "-Infinity",
        "Infinity",
        "-0",
        "0.01",
        "-0.25",
        "1e-7",
        "1e21",
        "9007199254740991",
        "9007199254740992",
        "' -0px'",
        "'0Xfa'",
        "'+Infinityx'",
        "'2.55e+2x'",
        "'1e+'",
        "'0o17'",
        "''",
        r"'\ufeff-12\udfff'",
    ];
    let radices = [
        "undefined",
        "null",
        "0",
        "1",
        "2.9",
        "10",
        "'16'",
        "36",
        "37",
        "4294967298",
    ];
    for x in inputs {
        for radix in radices {
            source.push_str(&format!("numericCase({x},{radix});"));
        }
    }
    let run = |shell: &std::ffi::OsStr| {
        let output = Command::new("timeout")
            .arg("15s")
            .arg(shell)
            .args(["-e", &source])
            .output()
            .unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let expected = run(&std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"));
    let actual = run(env!("CARGO_BIN_EXE_jsc").as_ref());
    let lines = strings.len() * positions.len().pow(2) + inputs.len() * radices.len() + 14;
    assert_eq!(expected.lines().count(), lines);
    assert_eq!(actual.lines().count(), lines);
    for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(left, right, "output line {}", i + 1);
    }
    eprintln!("{lines} builtin output lines matched native JSC");
}

#[test]
fn string_repeat_pad_case_and_constructor_builtins() {
    for (source, expected) in [
        ("'ab'.repeat(3)", "ababab"),
        ("'ab'.repeat(2.9)", "abab"),
        ("'ab'.repeat('2')", "abab"),
        ("'ab'.repeat(NaN)", ""),
        ("'ab'.repeat(-0)", ""),
        ("'' + '\u{1F600}'.repeat(2).length", "4"),
        ("'x'.padStart(3, 'ab')", "abx"),
        ("'x'.padEnd(3, 'ab')", "xab"),
        ("'x'.padStart(5)", "    x"),
        ("'x'.padEnd(5, '')", "x"),
        ("'' + 'x'.padStart(2, '\u{1F600}').length", "2"),
        ("'abc'.padStart('5')", "  abc"),
        ("'abc'.padEnd(5.9, 12)", "abc12"),
        ("'ABC'.toLowerCase()", "abc"),
        ("'abc'.toUpperCase()", "ABC"),
        ("'\u{00DF}'.toUpperCase()", "SS"),
        ("'\u{0130}'.toLowerCase()", "i\u{0307}"),
        ("'\u{03A3}'.toLowerCase()", "\u{03C3}"),
        ("'A\u{03A3}'.toLowerCase()", "a\u{03C2}"),
        ("'A\u{03A3}A'.toLowerCase()", "a\u{03C3}a"),
        ("'' + '\\uD800'.toLowerCase().length", "1"),
        ("'' + '\\uD800'.toUpperCase().length", "1"),
        ("String.fromCharCode(65, 66, 0x1F600)", "AB\u{F600}"),
        (
            "String.fromCharCode(-1, 65.9, NaN, Infinity)",
            "\u{FFFF}A\0\0",
        ),
        ("String.fromCharCode('66', true, null)", "B\u{0001}\0"),
        (
            "String.fromCodePoint(0x41, 0x1F600, 0x10FFFF)",
            "A\u{1F600}\u{10FFFF}",
        ),
        ("String.fromCodePoint('0x41', true, null)", "A\u{0001}\0"),
        ("'' + String.fromCodePoint(-0, 0xD800).length", "2"),
        ("String.fromCharCode()", ""),
        ("String.fromCodePoint()", ""),
    ] {
        assert_eq!(
            value(source).as_utf16().unwrap(),
            expected.encode_utf16().collect::<Vec<_>>(),
            "{source}"
        );
    }
}

#[test]
fn string_builtins_reject_range_and_flat_allocation_limits() {
    for (source, expected) in [
        (
            "'x'.repeat(-1)",
            "String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity",
        ),
        (
            "'x'.repeat(-Infinity)",
            "String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity",
        ),
        (
            "'x'.repeat(Infinity)",
            "String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity",
        ),
        (
            "String.fromCodePoint(-1)",
            "Arguments contain a value that is out of range of code points",
        ),
        (
            "String.fromCodePoint(0.5)",
            "Arguments contain a value that is out of range of code points",
        ),
        (
            "String.fromCodePoint(0x110000)",
            "Arguments contain a value that is out of range of code points",
        ),
        (
            "String.fromCodePoint(NaN)",
            "Arguments contain a value that is out of range of code points",
        ),
        (
            "String.fromCodePoint(Infinity)",
            "Arguments contain a value that is out of range of code points",
        ),
    ] {
        let Err(Error::Thrown {
            value: RuntimeValue::Object(error),
            ..
        }) = script(source).execute_value(1_000)
        else {
            panic!("{source}: expected a thrown object");
        };
        let field = |name: &str| {
            error
                .get(&name.encode_utf16().collect::<Vec<_>>())
                .unwrap()
                .to_string()
        };
        assert_eq!(field("name"), "RangeError", "{source}");
        assert_eq!(field("message"), expected, "{source}");
    }

    for source in ["'x'.padStart(16777217)", "'x'.padEnd(16777217)"] {
        let padded = value(source);
        assert!(padded.is_rope());
        assert_eq!(padded.string_len(), Some(16777217));
    }
    // Past 2^31-1 the reference throws a catchable RangeError, including
    // Infinity; the empty fill still returns the string unchanged first.
    for source in [
        "'x'.padStart(2147483648)",
        "'x'.padEnd(2147483648)",
        "'x'.padStart(Infinity)",
        "'x'.padEnd(Infinity)",
        "String.prototype.padStart.call('x', 2147483648)",
        "String.prototype.padEnd.call('x', Infinity)",
        "String.prototype.padEnd.apply('x', [2147483648])",
    ] {
        let Err(Error::Thrown {
            value: RuntimeValue::Object(error),
            ..
        }) = script(source).execute_value(1_000)
        else {
            panic!("{source}: expected a thrown object");
        };
        let field = |name: &str| {
            error
                .get(&name.encode_utf16().collect::<Vec<_>>())
                .unwrap()
                .to_string()
        };
        assert_eq!(field("name"), "RangeError", "{source}");
        assert_eq!(field("message"), "Out of memory", "{source}");
    }
    // Empty fill short-circuits before the limit for both methods, direct
    // and borrowed.
    for source in [
        "'x'.padStart(Infinity, '')",
        "'x'.padEnd(Infinity, '')",
        "String.prototype.padStart.call('x', Infinity, '')",
        "String.prototype.padEnd.apply('x', [Infinity, ''])",
    ] {
        assert_eq!(
            script(source).execute_value(1_000).unwrap().to_string(),
            "x",
            "{source}"
        );
    }
}

#[test]
fn string_builtins_handle_large_rope_receivers() {
    assert_eq!(
        script(
            "var s='ab'; for(var i=0;i<17;i++) s=s+s; \
             s.toLowerCase().length === 262144 && \
             s.repeat(2).length === 524288 && \
             s.padStart(300000, 'x').length === 300000"
        )
        .execute(1_000_000),
        Ok(Word::TRUE)
    );

    for source in [
        "var s='ab'; for(var i=0;i<20;i++) s=s+s; s.toLowerCase()",
        "var s='ab'; for(var i=0;i<20;i++) s=s+s; s.toUpperCase()",
        "var s='ab'; for(var i=0;i<20;i++) s=s+s; String.fromCharCode(s)",
    ] {
        assert_eq!(
            script(source).execute_value(1_000_000),
            Err(Error::StringLimit),
            "{source}"
        );
    }
}

const CONSTRUCTORS: &str = r#"
let sparse = new Array(4294967295);
let singleton = Array.of(3);
let obj = new Object;
let n = 1;
let many = Array(n++, n++, n++);

function check(x) {
    try { new Array(x); }
    catch (e) {
        if (e.name === "RangeError" && e.message === "Array length must be a positive integer of safe magnitude.")
            return 1;
    }
}
let caught = check(-1) + check(3.25) + check(NaN) + check(Infinity) + check(4294967296);
if (!(sparse.length === 4294967295 && !(0 in sparse) && !(4294967294 in sparse)
    && singleton.length === 1 && singleton[0] === 3 && (new Array).length === 0
    && many.join() === "1,2,3" && n === 4 && Array(-0).length === 0
    && Array("5")[0] === "5" && Array(true)[0] === true && new Array(null)[0] === null
    && Array.isArray(new Object(singleton)) && Object(obj) === obj
    && Object(null) !== Object(undefined) && caught === 5))
    throw new Error("constructor mismatch");
true
"#;

#[test]
fn constructor_lengths_holes_and_identity() {
    assert_eq!(value(CONSTRUCTORS), Word::TRUE.into());
    assert_eq!(
        value("function Array(n){return n+5} Array(3)"),
        Word::from_i32(8).into()
    );
    assert_eq!(
        value("function Array(n){this.n=n} let a=new Array(3); a.n===3 && a instanceof Array"),
        Word::TRUE.into()
    );
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn constructor_behavior_matches_native() {
    let output = Command::new("timeout")
        .arg("15s")
        .arg(std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned shell"))
        .args(["-e", CONSTRUCTORS])
        .output()
        .unwrap();
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    assert_eq!(value(CONSTRUCTORS), Word::TRUE.into());
}

#[test]
fn repeated_ropes_survive_storage_and_search_without_flattening() {
    let result = value(
        r#"
        let s = "ab".repeat(100000001);
        let a = [s, s+"!"], o = {long: s};
        s.length === 200000002 && s[200000001] === "b" &&
        a.indexOf(s) === 0 && a.includes(o.long) && a[1][200000002] === "!" &&
        o.long.repeat(2).length === 400000004 && s.repeat(0) === ""
    "#,
    );
    assert_eq!(result, Word::TRUE.into());
    assert_eq!(
        value(
            r#"
        let caught = false;
        try { "a".repeat(2147483648); } catch(e) {
            caught = e.name === "RangeError" && e.message === "Out of memory";
        }
        caught
    "#
        ),
        Word::TRUE.into()
    );
}

#[test]
fn large_padding_reuses_full_and_partial_repeats_until_join_needs_a_view() {
    for (source, first, last) in [
        ("'xy'.padEnd(2147483647,'ab')", b'x', b'a'),
        ("'xy'.padStart(2147483647,'ab')", b'a', b'y'),
    ] {
        let padded = value(source);
        assert_eq!(padded.string_len(), Some(i32::MAX as usize));
        assert_eq!(padded.code_unit_at(0), Some(first.into()));
        assert_eq!(padded.code_unit_at(2147483646), Some(last.into()));
    }
    let source =
        "let x={toString(){return ''.padEnd(2147483647,'Āx')}};try{[x].join()}catch(e){String(e)}";
    assert_eq!(value(source).to_string(), "RangeError: Out of memory");
}

#[test]
fn resolving_an_oversized_utf16_view_for_replace_throws() {
    let source = "let s='Ā'.padEnd(2147483644,'123');try{s.replace(/foo/,'')}catch(e){String(e)}";
    assert_eq!(value(source).to_string(), "RangeError: Out of memory");
}
