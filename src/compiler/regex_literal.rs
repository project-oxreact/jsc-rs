// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). Regex literal object
// allocation and the op_new_reg_exp operand layout are adapted from WebKit at
// revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/RegExpObject.cpp
//   Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp
//
// The adapted files are covered by the GNU Lesser General Public License,
// version 2 or later; see COPYING.LIB.
//
// RegExpObject.cpp:
//   Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
//   Copyright (C) 2003-2023 Apple Inc. All rights reserved.
//
// NodesCodegen.cpp:
//   Copyright (C) 1999-2002 Harri Porten (porten@kde.org)
//   Copyright (C) 2001 Peter Kelly (pmk@post.com)
//   Copyright (C) 2003-2022 Apple Inc. All rights reserved.
//   Copyright (C) 2007 Cameron Zwarich (cwzwarich@uwaterloo.ca)
//   Copyright (C) 2007 Maks Orlovich
//   Copyright (C) 2007 Eric Seidel <eric@webkit.org>
//   Copyright (C) 2012 Igalia, S.L.
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, write to the Free Software
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA

//! Regex literal allocation for the bytecode compiler.
//!
//! The literal is an ordinary traced object. Its source and flags are data
//! properties. The realm records its matcher at allocation time.
//! The pattern is validated here with the same Yarr front end used at runtime,
//! so an invalid literal is an early `SyntaxError` before any bytecode runs.

use super::*;
use crate::regex_exec::RegExp;
use crate::regexp::Flags;
use crate::yarr::CompileError;

impl Compiler<'_> {
    pub(super) fn regex_literal(
        &mut self,
        pattern: &[u16],
        flags: Flags,
        span: crate::lexer::Span,
    ) -> Result<i32> {
        RegExp::new_with_flags(pattern, flags).map_err(|error| match error {
            // A limit of this engine, not an error in the program.
            CompileError::Unsupported(_) => Error::Unsupported {
                offset: span.start.offset,
                feature: "regular expression",
            },
            error => Error::Parse(parser::ParseError {
                span,
                message: error.syntax_message(),
            }),
        })?;

        let metadata = self.constant(RuntimeValue::RegExp {
            source: pattern.into(),
            flags,
        })?;
        let dst = self.local()?;
        self.emit("op_new_reg_exp", &[Register(dst), Register(metadata)])?;
        Ok(dst)
    }
}

#[cfg(test)]
mod tests {
    use crate::compiler::compile;
    use crate::interpreter::RuntimeValue;

    fn run(source: &str) -> Vec<String> {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let mut lines = Vec::new();
        script
            .execute_value_with_output(100_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            })
            .unwrap();
        lines
    }

    #[test]
    fn literals_expose_test_exec_captures_and_last_index() {
        let lines = run(r#"
            let r=/a/g;
            print(r.source, r.flags, r.global, r.lastIndex);
            print(r.test("ba"), r.lastIndex);
            let m=/a/g.exec("ba");
            print(m[0], m.index, m.length, m.input, r.lastIndex);
            let c=/(a)?b/.exec("b");
            print(c[0], c[1], c.index);
            let g=/a/g;
            let first=g.exec("aba");
            let second=g.exec("aba");
            let end=g.exec("aba");
            print(first.index, second.index, end, g.lastIndex);
            let s=/a/y; s.lastIndex=1;
            print(s.exec("ba")[0], s.lastIndex);
            s.lastIndex=0;
            print(s.exec("ba"), s.lastIndex);
            let n=/a/; n.lastIndex=1;
            print(n.exec("ba")[0], n.lastIndex, n.test("ba"), n.lastIndex);
            let q=/a/g;
            try { q.source="b"; } catch(e) {}
            try { q.flags="i"; } catch(e) {}
            print(q.source, q.flags, q.test("a"), q.lastIndex);
            q.lastIndex=7;
            print(q.lastIndex);
            let fake={source:"a",flags:"g"};
            try { fake.test("a"); print("no"); } catch(e) { print(e.name); }
            try { fake.exec("a"); print("no"); } catch(e) { print(e.name); }
        "#);
        assert_eq!(
            lines,
            [
                "a g true 0",
                "true 2",
                "a 1 1 ba 2",
                "b undefined 0",
                "0 2 null 0",
                "a 2",
                "null 0",
                "a 1 true 1",
                "a g true 1",
                "7",
                "TypeError",
                "TypeError",
            ]
        );
    }

    #[test]
    fn unsupported_literal_syntax_is_rejected_at_compile_time() {
        assert!(compile(&r"/a/v".encode_utf16().collect::<Vec<_>>()).is_ok());
        let source = r"/[a-]/v";
        assert!(
            compile(&source.encode_utf16().collect::<Vec<_>>()).is_err(),
            "{source}"
        );
        assert!(compile(&r"/a/.source".encode_utf16().collect::<Vec<_>>()).is_ok());
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_regex_literals_test_exec_and_last_index() {
        let source = r#"
            let r=/a/g;
            print(r.source, r.flags, r.global, r.lastIndex);
            print(r.test("ba"), r.lastIndex);
            let m=/a/g.exec("ba");
            print(m[0], m.index, m.length, m.input, r.lastIndex);
            let c=/(a)?b/.exec("b");
            print(c[0], c[1], c.index);
            let g=/a/g;
            let first=g.exec("aba");
            let second=g.exec("aba");
            let end=g.exec("aba");
            print(first.index, second.index, end, g.lastIndex);
            let s=/a/y; s.lastIndex=1;
            print(s.exec("ba")[0], s.lastIndex);
            s.lastIndex=0;
            print(s.exec("ba"), s.lastIndex);
            let n=/a/; n.lastIndex=1;
            print(n.exec("ba")[0], n.lastIndex, n.test("ba"), n.lastIndex);
            let q=/a/g;
            try { q.source="b"; } catch(e) {}
            try { q.flags="i"; } catch(e) {}
            print(q.source, q.flags, q.test("a"), q.lastIndex);
            q.lastIndex=7;
            print(q.lastIndex);
            let fake={source:"a",flags:"g"};
            try { fake.test("a"); print("no"); } catch(e) { print(e.name); }
            try { fake.exec("a"); print("no"); } catch(e) { print(e.name); }
        "#;
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", source])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );

        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let mut actual = String::new();
        script
            .execute_value_with_output(100_000, |args| {
                actual.push_str(
                    &args
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
                actual.push('\n');
            })
            .unwrap();
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    const CONSTRUCTOR_SCRIPT: &str = r#"
        let re=/a/g; re.lastIndex=5;
        let same=RegExp(re);
        print(same===re, same.lastIndex);
        let explicit=RegExp(re,undefined);
        print(explicit===re, explicit.lastIndex);
        let clone=new RegExp(re);
        print(clone===re, clone.source, clone.flags, clone.lastIndex);
        let clonedExplicit=new RegExp(re,undefined);
        print(clonedExplicit===re, clonedExplicit.lastIndex);
        let flags=new RegExp(re,"i");
        print(flags===re, flags.source, flags.flags, flags.lastIndex);
        let emptyFlags=RegExp(re,"");
        print(emptyFlags===re, emptyFlags.source, emptyFlags.flags, emptyFlags.lastIndex);
        let plain=new RegExp("a","ig");
        print(plain.source, plain.flags, plain.lastIndex);
        let pattern="b", flagText="m";
        let dynamic=new RegExp(pattern,flagText);
        print(dynamic.source, dynamic.flags, dynamic.lastIndex);
        let none=new RegExp();
        print(none.source, none.flags, none.lastIndex);
        let undef=new RegExp(undefined);
        print(undef.source, undef.flags, undef.lastIndex);
        let bad="";
        try { new RegExp("a","gg"); } catch(e) { bad=e.name+": "+e.message }
        print(bad);
        let invalid="";
        try { new RegExp("("); } catch(e) { invalid=e.name+": "+e.message }
        print(invalid);
    "#;

    #[test]
    fn regexp_constructor_clone_identity_and_syntax_errors() {
        assert_eq!(
            run(CONSTRUCTOR_SCRIPT),
            [
                "true 5",
                "true 5",
                "false a g 0",
                "false 0",
                "false a i 0",
                "false a  0",
                "a gi 0",
                "b m 0",
                "(?:)  0",
                "(?:)  0",
                "SyntaxError: Invalid flags supplied to RegExp constructor.",
                "SyntaxError: Invalid regular expression: missing )",
            ]
        );
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_regexp_constructor_matches() {
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", CONSTRUCTOR_SCRIPT])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );
        let mut actual = String::new();
        for line in run(CONSTRUCTOR_SCRIPT) {
            actual.push_str(&line);
            actual.push('\n');
        }
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    #[test]
    fn unsupported_constructor_syntax_is_catchable() {
        let lines = run(r#"
            let kind="";
            try { new RegExp("(?<=a)+"); } catch(e) { kind=e.name }
            print(kind);
            kind="";
            try { new RegExp("a","uv"); } catch(e) { kind=e.name }
            print(kind);
            kind="";
            let long="g";
            for(let i=0;i<1024;i++) long=long+"g";
            try { new RegExp("a",long); } catch(e) { kind=e.name }
            print(kind);
        "#);
        assert_eq!(lines, ["SyntaxError", "SyntaxError", "SyntaxError"]);
    }

    const STRING_SEARCH_MATCH_SCRIPT: &str = r#"
        let global=/a/g; global.lastIndex=5;
        let all="aba".match(global);
        print(all.length, all[0], all[1], global.lastIndex);
        let empty=/(?:)/g; empty.lastIndex=3;
        let empties="ab".match(empty);
        print(empties.length, empties[0]==="", empties[1]==="", empties[2]==="", empty.lastIndex);
        let miss=/(?:z)/g; miss.lastIndex=4;
        let none="ab".match(miss);
        print(none, miss.lastIndex);
        let non=/a/; non.lastIndex=1;
        let one="ba".match(non);
        print(one[0], one.index, one.length, non.lastIndex);
        let capture="b".match(/(a)?b/);
        print(capture[0], capture[1], capture.index, capture.length);
        let sticky=/a/y; sticky.lastIndex=1;
        let stickyMatch="ba".match(sticky);
        print(stickyMatch[0], stickyMatch.index, sticky.lastIndex);
        let searchGlobal=/a/g; searchGlobal.lastIndex=5;
        print("ba".search(searchGlobal), searchGlobal.lastIndex);
        let searchSticky=/a/y; searchSticky.lastIndex=1;
        print("ba".search(searchSticky), searchSticky.lastIndex);
        let searchNon=/a/; searchNon.lastIndex=1;
        print("ba".search(searchNon), searchNon.lastIndex);
        print("ba".match("a")[0], "ba".match("a").index, "ba".search("a"));
        let undefinedMatch="ab".match(undefined);
        print(undefinedMatch.length, undefinedMatch[0]==="", undefinedMatch.index);
        let badMatch="";
        try { "a".match("("); } catch(e) { badMatch=e.name+": "+e.message }
        print(badMatch);
        let badSearch="";
        try { "a".search("("); } catch(e) { badSearch=e.name+": "+e.message }
        print(badSearch);
        let text="ab".repeat(2048);
        let bounded=/(?:)/g;
        let matches=text.match(bounded);
        print(matches.length, bounded.lastIndex);
    "#;

    #[test]
    fn string_search_and_match_reuse_regex_state() {
        assert_eq!(
            run(STRING_SEARCH_MATCH_SCRIPT),
            [
                "2 a a 0",
                "3 true true true 0",
                "null 0",
                "a 1 1 1",
                "b undefined 0 2",
                "a 1 2",
                "1 5",
                "-1 1",
                "1 1",
                "a 1 1",
                "1 true 0",
                "SyntaxError: Invalid regular expression: missing )",
                "SyntaxError: Invalid regular expression: missing )",
                "4097 0",
            ]
        );
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_string_search_and_match_match() {
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", STRING_SEARCH_MATCH_SCRIPT])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );
        let mut actual = String::new();
        for line in run(STRING_SEARCH_MATCH_SCRIPT) {
            actual.push_str(&line);
            actual.push('\n');
        }
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    const STRING_REPLACE_SCRIPT: &str = r#"
        let global=/a/g; global.lastIndex=5;
        print("aba".replace(global,"X"), global.lastIndex);
        let sticky=/a/y; sticky.lastIndex=1;
        print("ba".replace(sticky,"X"), sticky.lastIndex);
        let stickyFromZero=/b/y; stickyFromZero.lastIndex=5;
        print("ba".replace(stickyFromZero,"X"), stickyFromZero.lastIndex);
        let non=/a/; non.lastIndex=1;
        print("ba".replace(non,"X"), non.lastIndex);
        let empty=/(?:)/g; empty.lastIndex=3;
        print("ab".replace(empty,"X"), empty.lastIndex);
        print("b ab".replace(/(a)?b/g,"[$1|$&|$`|$'|$$]"));
        print("a".replace(/(a)/,"[$0][$1][$2][$$]"));
        print("a".replace(/(a)/,"$<x>"));
        print("a".replace(/a/,7));
        print("ba".replace("a","X"));
        print("aa".replaceAll("a","b"));
        let replaceAllGlobal=/a/g; replaceAllGlobal.lastIndex=1;
        print("aba".replaceAll(replaceAllGlobal,"Z"), replaceAllGlobal.lastIndex);
        let nonGlobalError="";
        try { "a".replaceAll(/a/,"X") } catch(e) { nonGlobalError=e.name+": "+e.message }
        print(nonGlobalError);
        print("".replace(/(?:)/g,"X"));
        print("aba".replace(/(?:)/g,"-"));
        print("aba".replaceAll(/(?:)/g,"-"));
        let miss=/z/g; miss.lastIndex=4;
        print("abc".replace(miss,"X"), miss.lastIndex);
        print("ab".replace(/(a)(b)/,"$2$1"));
        print("ab".replace(/(a)?(b)/,"[$1][$2]"));
        print("a".replace(/(a)/,"[$01][$10][$00]"));
        print("ab".replace(/(a)(b)/,"$11"));
    "#;

    #[test]
    fn string_replace_and_replace_all_use_the_regex_matcher() {
        assert_eq!(
            run(STRING_REPLACE_SCRIPT),
            [
                "XbX 0",
                "ba 1",
                "Xa 5",
                "bX 1",
                "XaXbX 0",
                "[|b|| ab|$] [a|ab|b ||$]",
                "[$0][a][$2][$]",
                "$<x>",
                "7",
                "bX",
                "bb",
                "ZbZ 0",
                "TypeError: String.prototype.replaceAll argument must not be a non-global regular expression",
                "X",
                "-a-b-a-",
                "-a-b-a-",
                "abc 0",
                "ba",
                "[a][b]",
                "[a][a0][$00]",
                "a1",
            ]
        );
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_string_replace_and_replace_all_match() {
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", STRING_REPLACE_SCRIPT])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );
        let mut actual = String::new();
        for line in run(STRING_REPLACE_SCRIPT) {
            actual.push_str(&line);
            actual.push('\n');
        }
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    const REPLACE_OVERFLOW_SCRIPT: &str = r#"
        let input="a".repeat(1024);
        let replacement="$1";
        for(let i=0;i<15;i++) replacement=replacement+replacement;
        let replaceError="";
        try { input.replace(/(.+)/g,replacement); } catch(e) { replaceError=e.name+": "+e.message }
        print(replaceError);
        let allError="";
        try { input.replaceAll(/(.+)/g,replacement); } catch(e) { allError=e.name+": "+e.message }
        print(allError);
        let global=/(.+)/g; global.lastIndex=9;
        let globalError="";
        try { input.replace(global,replacement); } catch(e) { globalError=e.name+": "+e.message }
        print(globalError, global.lastIndex);
    "#;

    #[test]
    fn regex_replace_length_overflow_is_catchable() {
        assert_eq!(
            run(REPLACE_OVERFLOW_SCRIPT),
            [
                "RangeError: Out of memory",
                "RangeError: Out of memory",
                "RangeError: Out of memory 0",
            ]
        );
    }

    const REGRESS_191563_SCRIPT: &str = r#"
        function foo(str, count) {
            while (str.length < count) {
                try { str += str; } catch (e) {}
            }
            return str.substring();
        }
        let x = foo("1", 1 << 20);
        let y = foo("$1", 1 << 16);
        let exception;
        try {
            let unused = x.replace(/(.+)/g, y);
        } catch (e) {
            exception = e;
        }
        print(exception.name, exception.message);
    "#;

    #[test]
    fn regex_replace_regress_191563_is_catchable_without_a_giant_result() {
        assert_eq!(run(REGRESS_191563_SCRIPT), ["RangeError Out of memory"]);
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_regex_replace_regress_191563_matches() {
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", REGRESS_191563_SCRIPT])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );
        let mut actual = String::new();
        for line in run(REGRESS_191563_SCRIPT) {
            actual.push_str(&line);
            actual.push('\n');
        }
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    const UNICODE_HOST_SCRIPT: &str = r#"
        let r=/😀+/u;
        print(r.source, r.flags, r.unicode, r.unicodeSets, r.test("😀😀"));
        let c=new RegExp("\\u{1F600}","u");
        print(c.test("😀"), c.unicode, c.flags);
        let d=/(?:)/gu; d.lastIndex=1;
        let m=d.exec("😀");
        print(m.index, m[0].length, d.lastIndex);
        let s=/😀/yu; s.lastIndex=1;
        print(s.exec("a😀")[0], s.lastIndex);
        print("a😀b".match(/😀/gu).join("|"));
        print("a😀b".replace(/😀/gu,"X"));
        print("a😀b".split(/😀/u).join("|"));
        print("a😀b".split(/(😀)/u).join("|"));
        print("a😀b".search(/😀/u), /😀/u.test("a😀b"));
        let lone=new RegExp("\uD800","u");
        print(lone.test("\uD800"), lone.test("😀"));
        let paired=/\uD800/u;
        print(paired.test("\uD800"), paired.test("😀"));
    "#;

    #[test]
    fn unicode_literals_and_constructor_reach_the_matcher() {
        assert_eq!(
            run(UNICODE_HOST_SCRIPT),
            [
                "😀+ u true false true",
                "true true u",
                "1 0 1",
                "😀 3",
                "😀",
                "aXb",
                "a|b",
                "a|😀|b",
                "1 true",
                "true false",
                "true false",
            ]
        );
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_unicode_host_matches() {
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", UNICODE_HOST_SCRIPT])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );
        let mut actual = String::new();
        for line in run(UNICODE_HOST_SCRIPT) {
            actual.push_str(&line);
            actual.push('\n');
        }
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    #[test]
    fn invalid_unicode_properties_and_set_operations_are_catchable() {
        let lines = run(r#"
            let property="";
            try { new RegExp("\\p{Script=Bogus}","u"); } catch(e) { property=e.name }
            print(property);
            let sets="";
            try { new RegExp("[a&&b--c]","v"); } catch(e) { sets=e.name }
            print(sets);
            let badEscape="";
            try { new RegExp("\\q","u"); } catch(e) { badEscape=e.name+": "+e.message }
            print(badEscape);
        "#);
        assert_eq!(
            lines,
            [
                "SyntaxError",
                "SyntaxError",
                "SyntaxError: Invalid regular expression: invalid escaped character for Unicode pattern",
            ]
        );
    }

    const NAMED_CAPTURE_SCRIPT: &str = r#"
        let m=/(?<a>x)(?<b>y)/d.exec("xy");
        print(m[1], m[2], m.groups.a, m.groups.b, Object.getPrototypeOf(m.groups) === null,
              m.indices.groups.a.join(","), m.indices.groups.b.join(","));
        let u=/(?<a>x)?(?<b>y)/d.exec("y");
        print(u.groups.a === undefined, Object.keys(u.groups).join(","),
              u.indices.groups.a === undefined, Object.keys(u.indices.groups).join(","));
        let d=/(?<a>x)|(?<a>y)/d.exec("y");
        print(d.groups.a, Object.keys(d.groups).join(","), d.indices.groups.a.join(","));
        let matched="xy".match(/(?<a>x)(?<b>y)/);
        print(matched.groups.a, matched.groups.b, Object.getPrototypeOf(matched.groups) === null);
        print(/(?<a>xy)\k<a>/.test("xyxy"), /\k<a>(?<a>x)/.test("x"),
              /(?<a>x)|(?<a>y)\k<a>/.test("yy"));
        print("xy".replace(/(?<a>x)(?<b>y)/,"$<b>$<a>"));
        print("x".replace(/(?<a>x)/,"$<z>"));
        print("y".replace(/(?<a>x)?(?<b>y)/,"[$<a>][$<b>]"));
        print("x".replace(/(x)/,"$<z>"));
        print("x y".replaceAll(/(?<w>\w+)/g,"[$<w>]"));
        print("a1b".split(/(?<n>\d)/).join("|"));
        let e1="";
        try { new RegExp("(?<a>x)(?<a>y)") } catch(err) { e1=err.name+": "+err.message }
        print(e1);
        let e2="";
        try { new RegExp("(?<a>x)\\k<b>") } catch(err) { e2=err.name+": "+err.message }
        print(e2);
        let e3="";
        try { new RegExp("(?<😀>x)") } catch(err) { e3=err.name+": "+err.message }
        print(e3);
        print(/\k<a>x/.test("k<a>x"));
        let escaped=new RegExp("(?<\\u0061>x)","u").exec("x");
        print(escaped.groups.a);
        let astral=/(?<𐐀>x)/.exec("x");
        print(Object.keys(astral.groups).join(","), astral.groups["𐐀"]);
    "#;

    #[test]
    fn named_captures_reach_exec_groups_indices_and_substitution() {
        assert_eq!(
            run(NAMED_CAPTURE_SCRIPT),
            [
                "x y x y true 0,1 1,2",
                "true a,b true a,b",
                "y a 0,1",
                "x y true",
                "true true true",
                "yx",
                "",
                "[][y]",
                "$<z>",
                "[x] [y]",
                "a|1|b",
                "SyntaxError: Invalid regular expression: duplicate group specifier name",
                r"SyntaxError: Invalid regular expression: invalid \k<> named backreference",
                "SyntaxError: Invalid regular expression: invalid group specifier name",
                "true",
                "x",
                "𐐀 x",
            ]
        );
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_named_captures_match() {
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", NAMED_CAPTURE_SCRIPT])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );
        let mut actual = String::new();
        for line in run(NAMED_CAPTURE_SCRIPT) {
            actual.push_str(&line);
            actual.push('\n');
        }
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    const CAPTURE_SEMANTICS_SCRIPT: &str = r#"
        let r1=/(?:(?<x>a)|(?<x>b)){2}/d.exec("ab");
        print(r1[1]===undefined, r1[2], r1.groups.x, r1.indices[1]===undefined,
              r1.indices[2].join(","), r1.indices.groups.x.join(","));
        let r2=/(?:^(a)|\1(a)|(ab)){2}/.exec("aab");
        print(r2[1]===undefined, r2[2], r2[3]===undefined);
        let r3=/(?<=(a)\1)b/.exec("aab");
        print(r3.index, r3[0], r3[1]);
        let r4=/(?<=(a)\1)b/.exec("ab");
        print(r4.index, r4[0], r4[1]);
        let r5=/(?<=((?:\3|b))(?<=\2(a))(aa))./.exec("aaaax");
        print(r5.index, r5[0], r5[1], r5[2], r5[3]);
        let r6=/(?!(a){2})./.exec("ab");
        print(r6[0], r6[1]===undefined);
        let r7=/(?<=(?<n>a)|(?<n>b))\k<n>/.exec("bb");
        print(r7.index, r7[0], r7[1]===undefined, r7[2], r7.groups.n);
        let r8=/(?:(?<x>a)|(?<x>b)\k<x>)+/.exec("abba");
        print(r8[0], r8[1], r8[2]===undefined);
        let r9=/(a*)+/.exec("b");
        print(r9[0]==="", r9[1]==="");
        let r10=/(?<x>a){2}z|(?<x>b){2}y|c/d.exec("aac");
        print("x" in r10.indices.groups, r10.indices.groups.x===undefined,
              r10.groups.x===undefined);
        let e1="";
        try { new RegExp("\\k(?<a>x)") } catch(err) { e1=err.name+": "+err.message }
        print(e1);
        let e2="";
        try { new RegExp("[\\k](?<a>x)") } catch(err) { e2=err.name+": "+err.message }
        print(e2);
        let e3="";
        try { new RegExp("\\k<1>","u") } catch(err) { e3=err.name+": "+err.message }
        print(e3);
        print(new RegExp("\\k<a-b>").test("k<a-b>"), new RegExp("\\k<1>").test("k<1>"));
    "#;

    #[test]
    fn capture_semantics_reach_groups_and_indices() {
        assert_eq!(
            run(CAPTURE_SEMANTICS_SCRIPT),
            [
                "true b b true 1,2 1,2",
                "true a true",
                "2 b a",
                "1 b a",
                "4 x aa a aa",
                "a true",
                "1 b true b b",
                "abba a true",
                "true true",
                "true true true",
                r"SyntaxError: Invalid regular expression: invalid \k<> named backreference",
                r"SyntaxError: Invalid regular expression: invalid \k<> named backreference",
                "SyntaxError: Invalid regular expression: invalid escaped character for Unicode pattern",
                "true true",
            ]
        );
    }

    const NAMED_ESCAPE_ERROR_SCRIPT: &str = r#"
        let e1="";
        try { new RegExp("\\k<\\u{110000}>") } catch(err) { e1=err.name+": "+err.message }
        print(e1);
        let e2="";
        try { new RegExp("(?<\\u{110000}>x)") } catch(err) { e2=err.name+": "+err.message }
        print(e2);
        let e3="";
        try { new RegExp("\\k<\\x>") } catch(err) { e3=err.name+": "+err.message }
        print(e3);
    "#;

    #[test]
    fn malformed_group_name_escapes_use_pinned_messages() {
        assert_eq!(
            run(NAMED_ESCAPE_ERROR_SCRIPT),
            [
                "SyntaxError: Invalid regular expression: invalid Unicode code point \\u{} escape",
                "SyntaxError: Invalid regular expression: invalid Unicode code point \\u{} escape",
                "SyntaxError: Invalid regular expression: invalid Unicode \\u escape",
            ]
        );
    }

    const PREFILTER_SCRIPT: &str = r#"
        let m=/(?<x>a)|(?<x>b)/d.exec("ba");
        print(m.index, m[0], m[1]===undefined, m[2], m.indices[2].join(","),
              m.indices.groups.x.join(","), m.groups.x);
        let g=/a/g; g.lastIndex=1; let gm=g.exec("ba");
        print(gm.index, g.lastIndex);
        let h=/^a/g; h.lastIndex=1; let hm=h.exec("ba");
        print(hm, h.lastIndex);
        let y=/a/y; y.lastIndex=1; let ym=y.exec("ba");
        print(ym.index, y.lastIndex);
        print(/^a/m.test("x\na"), /^a/.test("x\na"));
        let r=/(a|aa)b/.exec("aab");
        print(r[0], r[1]);
    "#;

    #[test]
    fn prefilters_preserve_script_captures_indices_and_last_index() {
        assert_eq!(
            run(PREFILTER_SCRIPT),
            [
                "0 b true b 0,1 0,1 b",
                "1 2",
                "null 0",
                "1 2",
                "true false",
                "aab aa",
            ]
        );
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_capture_semantics_match() {
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", CAPTURE_SEMANTICS_SCRIPT])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );
        let mut actual = String::new();
        for line in run(CAPTURE_SEMANTICS_SCRIPT) {
            actual.push_str(&line);
            actual.push('\n');
        }
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    const REGEXP_FUNCTION_SCRIPT: &str = r#"
        let R=RegExp;
        let called=R("a","g");
        let constructed=new R("b","im");
        print(called.source, called.flags, called instanceof RegExp);
        print(constructed.source, constructed.flags, constructed instanceof RegExp);
        print(typeof RegExp, globalThis.RegExp===RegExp, RegExp.length, RegExp.name);
        print(typeof RegExp.prototype, Object.getPrototypeOf(new RegExp("a"))===RegExp.prototype);
        print(new RegExp("a").constructor===RegExp);
        let prototypeDescriptor=Object.getOwnPropertyDescriptor(RegExp,"prototype");
        let globalDescriptor=Object.getOwnPropertyDescriptor(globalThis,"RegExp");
        print(prototypeDescriptor.writable, prototypeDescriptor.enumerable, prototypeDescriptor.configurable,
              globalDescriptor.writable, globalDescriptor.enumerable, globalDescriptor.configurable);
        let source=/a/g; source.lastIndex=5;
        let clone=new RegExp(source);
        print(clone===source, clone.source, clone.flags, clone.lastIndex, source.lastIndex);
        let same=R(source);
        print(same===source, same.lastIndex);
        let flags=R(source,"i");
        print(flags===source, flags.source, flags.flags);
        print(new RegExp().source, new RegExp("").flags, new RegExp(undefined).source);
        print(new RegExp("a/b\n","ig").source, new RegExp("a/b\n","ig").flags);
        let badFlags="";
        try { new RegExp("a","gg"); } catch(e) { badFlags=e.name+": "+e.message }
        print(badFlags);
        let badPattern="";
        try { R("("); } catch(e) { badPattern=e.name+": "+e.message }
        print(badPattern);
        print(RegExp.call(null,"c","y").flags, RegExp.apply(null,["d","g"]).flags);
    "#;

    #[test]
    fn regexp_is_a_first_class_callable_and_constructible_value() {
        assert_eq!(
            run(REGEXP_FUNCTION_SCRIPT),
            [
                "a g true",
                "b im true",
                "function true 2 RegExp",
                "object true",
                "true",
                "false false false true false true",
                "false a g 0 5",
                "true 5",
                "false a i",
                "(?:)  (?:)",
                r"a\/b\n gi",
                "SyntaxError: Invalid flags supplied to RegExp constructor.",
                "SyntaxError: Invalid regular expression: missing )",
                "y g",
            ]
        );
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_regexp_function_matches() {
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", REGEXP_FUNCTION_SCRIPT])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );
        let mut actual = String::new();
        for line in run(REGEXP_FUNCTION_SCRIPT) {
            actual.push_str(&line);
            actual.push('\n');
        }
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    const LOOKBEHIND_SCRIPT: &str = r#"
        let m=/(?<=a)b/.exec("ab"); print(m.index,m[0]);
        print(/(?<=a)b/.test("cb"), /(?<!a)b/.test("cb"), /(?<!a)b/.test("ab"));
        let c=/(?<=(a+))b/.exec("aaab"); print(c.index,c[0],c[1]);
        let d=/(?<=(a|b){2})c/.exec("abc"); print(d.index,d[0],d[1]);
        let e=/(?<=(b|ab))c/.exec("abc"); print(e.index,e[0],e[1]);
        let f=/(?<=((a)|(b)))c/.exec("abc"); print(f.index,f[0],f[1],f[2],f[3]);
        let g=/(?<!(a))b/.exec("cb"); print(g.index,g[0],g[1]);
        let h=/(?<=a*)b/.exec("aaab"); print(h.index,h[0]);
        let i=/(?<=😀)b/u.exec("😀b"); print(i.index,i[0]);
        let j=/(?<=(😀))b/u.exec("😀b"); print(j.index,j[0],j[1]);
        let k=new RegExp("(?<=(a+))b").exec("aaab"); print(k.index,k[0],k[1]);
        let bad="";
        try { new RegExp("(?<=a)+"); } catch(e) { bad=e.name+": "+e.message }
        print(bad);
    "#;

    #[test]
    fn lookbehind_literals_and_constructor_match_backwards() {
        assert_eq!(
            run(LOOKBEHIND_SCRIPT),
            [
                "1 b",
                "false true false",
                "3 b aaa",
                "2 c a",
                "2 c b",
                "2 c b undefined b",
                "1 b undefined",
                "3 b",
                "2 b",
                "2 b 😀",
                "3 b aaa",
                "SyntaxError: Invalid regular expression: invalid quantifier",
            ]
        );
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_lookbehind_matches() {
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", LOOKBEHIND_SCRIPT])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );
        let mut actual = String::new();
        for line in run(LOOKBEHIND_SCRIPT) {
            actual.push_str(&line);
            actual.push('\n');
        }
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    const SCOPED_MODIFIER_SCRIPT: &str = r#"
        let a=/(?i:[a-z])/.exec("A"); print(a.index,a[0]);
        print(/(?i:a)b/.test("Ab"), /(?i:a)b/.test("AB"));
        print(/(?i:a(?-i:b)c)/.test("AbC"), /(?i:a(?-i:b)c)/.test("ABC"));
        print(/(?m:^a$)/.exec("x\na\ny").index);
        print(/(?s:.)/.test("\n"), /(?s:.)/.test("x"));
        let c=/(?i:([a-z]))/.exec("A"); print(c.index,c[0],c[1]);
        print(/(a)(?i:\1)/.test("aA"), /(a)(?i:\1)/.test("ab"));
        print(/(?<=(?i:a))b/.exec("Ab").index);
        let d=new RegExp("(?i:[a-z])").exec("A"); print(d.index,d[0]);
        let e=new RegExp("(?im-s:^a.$)").exec("X\nA"); print(e===null?"null":e.index);
        let bad="";
        try { new RegExp("(?ii:a)"); } catch(err) { bad=err.name+": "+err.message }
        print(bad);
    "#;

    #[test]
    fn scoped_modifiers_apply_to_literals_and_constructor() {
        assert_eq!(
            run(SCOPED_MODIFIER_SCRIPT),
            [
                "0 A",
                "true false",
                "true false",
                "2",
                "true true",
                "0 A A",
                "true false",
                "1",
                "0 A",
                "null",
                "SyntaxError: Invalid regular expression: invalid regular expression modifier",
            ]
        );
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_scoped_modifiers_match() {
        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", SCOPED_MODIFIER_SCRIPT])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );
        let mut actual = String::new();
        for line in run(SCOPED_MODIFIER_SCRIPT) {
            actual.push_str(&line);
            actual.push('\n');
        }
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    #[test]
    fn plain_objects_cannot_spoof_the_regexp_brand() {
        for method in ["test", "exec"] {
            let source = format!(
                "let fake={{source:'a',flags:'g'}}; let name='';                  try {{ fake.{method}('a') }} catch(e) {{ name=e.name }} name"
            );
            let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
            let RuntimeValue::String(name) = script.execute_value(100_000).unwrap() else {
                panic!("catch name is a string")
            };
            assert_eq!(String::from_utf16(&name).unwrap(), "TypeError");
        }
    }

    #[test]
    fn regex_literals_use_new_reg_exp_with_a_constant_operand() {
        use crate::bytecode::{FIRST_CONSTANT_REGISTER, Value};

        let script = compile(&r"/a/g".encode_utf16().collect::<Vec<_>>()).unwrap();
        let ops = crate::bytecode::instructions(&script.bytecode().bytes)
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap();
        let op = ops
            .iter()
            .find(|op| op.opcode().name == "op_new_reg_exp")
            .expect("genuine new regexp opcode");
        let mut operands = op.operands();
        let Value::Register(dst) = operands.next().unwrap().value else {
            panic!("regexp destination is not a register")
        };
        let Value::Register(source) = operands.next().unwrap().value else {
            panic!("regexp metadata is not a register")
        };
        assert!(dst < 0);
        assert!(source >= FIRST_CONSTANT_REGISTER);
        let index = (source - FIRST_CONSTANT_REGISTER) as usize;
        assert!(matches!(
            script.main.constants[index],
            RuntimeValue::RegExp { .. }
        ));
        assert!(!ops.iter().any(|op| op.opcode().name == "op_new_object"));
    }

    #[test]
    fn lookahead_literals_use_the_integrated_matcher() {
        let script = compile(
            &r#"
                let r=/(?=(a+))a/;
                let m=r.exec("aa");
                print(m[0], m[1], m.index, r.lastIndex);
                let n=/(?!(a)b)(a)c/.exec("ac");
                print(n[0], n[1], n[2], n.index);
            "#
            .encode_utf16()
            .collect::<Vec<_>>(),
        )
        .unwrap();
        let mut lines = Vec::new();
        script
            .execute_value_with_output(100_000, |args| {
                lines.push(
                    args.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            })
            .unwrap();
        assert_eq!(lines, ["a aa 0 0", "ac undefined a 0"]);
    }
}
