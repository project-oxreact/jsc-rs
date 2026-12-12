// SPDX-License-Identifier: BSD-3-Clause

use super::*;

fn script(src: &str) -> Parsed<Program> {
    parse(&src.encode_utf16().collect::<Vec<_>>())
}

fn expression(program: &Program, id: StmtId) -> ExprId {
    let StmtKind::Expression(id) = program.stmt(id).kind else {
        panic!("expected expression")
    };
    id
}

fn binary(program: &Program, id: ExprId, expected: BinaryOp) -> (ExprId, ExprId) {
    let ExprKind::Binary { op, left, right } = program.expr(id).kind else {
        panic!("expected {expected:?}")
    };
    assert_eq!(op, expected);
    (left, right)
}

#[test]
fn precedence_and_associativity() {
    use BinaryOp::*;
    let p = script("a=b=c?d+e*f**g**h:i||j&&k, m-n-o;").unwrap();
    let (assign, sub) = binary(&p, expression(&p, p.body[0]), Comma);
    let (lhs, _) = binary(&p, sub, Sub);
    binary(&p, lhs, Sub);
    let ExprKind::Assignment { value, .. } = p.expr(assign).kind else {
        panic!()
    };
    let ExprKind::Assignment { value, .. } = p.expr(value).kind else {
        panic!()
    };
    let ExprKind::Conditional {
        consequent,
        alternate,
        ..
    } = p.expr(value).kind
    else {
        panic!()
    };
    let (_, mul) = binary(&p, consequent, Add);
    let (_, pow) = binary(&p, mul, Mul);
    let (_, rhs) = binary(&p, pow, Pow);
    binary(&p, rhs, Pow);
    let (_, and) = binary(&p, alternate, Or);
    binary(&p, and, And);
}

#[test]
fn grouped_operators_and_assignment_references() {
    let p = script("(-a) ** -b; (a && b) ?? c; obj.f(1, (a,b),)[k].x ||= ++y;").unwrap();
    let (a, b) = binary(&p, expression(&p, p.body[0]), BinaryOp::Pow);
    for id in [a, b] {
        assert!(matches!(
            p.expr(id).kind,
            ExprKind::Unary {
                op: UnaryOp::Minus,
                ..
            }
        ));
    }
    let (a, _) = binary(&p, expression(&p, p.body[1]), BinaryOp::Nullish);
    binary(&p, a, BinaryOp::And);
    let ExprKind::Assignment {
        op: AssignOp::Or,
        target,
        value,
    } = p.expr(expression(&p, p.body[2])).kind
    else {
        panic!()
    };
    assert!(matches!(
        p.expr(value).kind,
        ExprKind::Update { prefix: true, .. }
    ));
    let ExprKind::Member {
        object,
        property: Property::Named(ref name),
    } = p.expr(target).kind
    else {
        panic!()
    };
    assert_eq!(name, "x");
    let ExprKind::Member {
        object,
        property: Property::Computed(_),
    } = p.expr(object).kind
    else {
        panic!()
    };
    let ExprKind::Call { ref arguments, .. } = p.expr(object).kind else {
        panic!()
    };
    assert_eq!(arguments.len(), 2);
    binary(&p, arguments[1], BinaryOp::Comma);
}

#[test]
fn utf16_values_and_source_spans() {
    let p = script("  𐐀 = [,'\\ud800',0xA_Bn,{true: null, 'x': false},]\r\nz").unwrap();
    let first = p.stmt(p.body[0]);
    assert_eq!(first.span.start.offset, 2);
    assert_eq!(first.span.end.line, 1);
    assert_eq!(p.stmt(p.body[1]).span.start.line, 2);
    let ExprKind::Assignment { target, value, .. } = p.expr(expression(&p, p.body[0])).kind else {
        panic!()
    };
    assert_eq!(p.expr(target).span.range(), 2..4);
    let ExprKind::Array(ref values) = p.expr(value).kind else {
        panic!()
    };
    assert_eq!(values.len(), 4);
    assert!(values[0].is_none());
    assert_eq!(
        p.expr(values[1].unwrap()).kind,
        ExprKind::String(vec![0xd800])
    );
    assert_eq!(
        p.expr(values[2].unwrap()).kind,
        ExprKind::BigInt {
            digits: "AB".into(),
            radix: 16
        }
    );
    let ExprKind::Object(ref props) = p.expr(values[3].unwrap()).kind else {
        panic!()
    };
    assert_eq!(p.expr(props[0].1).kind, ExprKind::Null);
    assert_eq!(p.expr(props[1].1).kind, ExprKind::Bool(false));
    let error = script("a;\r\n  let 𐐀 = ;").unwrap_err();
    assert_eq!((error.span.start.line, error.span.start.column), (2, 11));
    assert_eq!(error.span.range(), 15..16);
    let lexical = parse(&[0xd800]).unwrap_err();
    assert!(lexical.message.contains("InvalidEncoding"));
}

#[test]
fn statement_lists_and_function_ids() {
    let p = script("function sum(n){let x=0; for(let i=0;i<n;i++){if(i)if(n)continue;else break; x+=i}return x}").unwrap();
    let StmtKind::Function(id) = p.stmt(p.body[0]).kind else {
        panic!()
    };
    let f = p.function(id);
    assert_eq!(f.name.as_deref(), Some("sum"));
    assert_eq!(f.params, ["n"]);
    assert_eq!(f.body.len(), 3);
    let StmtKind::For {
        init: Some(ForInit::Declaration(ref decl)),
        body,
        test: Some(_),
        update: Some(_),
    } = p.stmt(f.body[1]).kind
    else {
        panic!()
    };
    assert_eq!(decl.kind, DeclKind::Let);
    assert_eq!(decl.bindings[0].name, "i");
    let StmtKind::Block(ref block) = p.stmt(body).kind else {
        panic!()
    };
    let StmtKind::If {
        consequent,
        alternate: None,
        ..
    } = p.stmt(block[0]).kind
    else {
        panic!()
    };
    let StmtKind::If {
        consequent,
        alternate: Some(other),
        ..
    } = p.stmt(consequent).kind
    else {
        panic!()
    };
    assert_eq!(p.stmt(consequent).kind, StmtKind::Continue);
    assert_eq!(p.stmt(other).kind, StmtKind::Break);
    assert!(matches!(p.stmt(f.body[2]).kind, StmtKind::Return(Some(_))));
}

#[test]
fn restricted_productions_and_continuations() {
    let p = script("function f(){return/*\n*/x\n++y\nz//comment\n--q} a\n(b)\n[c]\n+d").unwrap();
    let body = &p.functions[0].body;
    assert_eq!(body.len(), 5);
    assert_eq!(p.stmt(body[0]).kind, StmtKind::Return(None));
    assert_eq!(p.stmt(body[0]).span.range(), 13..19);
    for id in [body[2], body[4]] {
        assert!(matches!(
            p.expr(expression(&p, id)).kind,
            ExprKind::Update { prefix: true, .. }
        ));
    }
    assert_eq!(p.body.len(), 2);
    let (member, _) = binary(&p, expression(&p, p.body[1]), BinaryOp::Add);
    let ExprKind::Member { object, .. } = p.expr(member).kind else {
        panic!()
    };
    assert!(matches!(p.expr(object).kind, ExprKind::Call { .. }));
}

#[test]
fn directives_and_scope_boundaries() {
    let p = script("function f(){'first'\n'use strict'\nreturn function(){} } 077").unwrap();
    assert!(!p.strict);
    assert_eq!(p.functions.len(), 2);
    assert!(p.functions.iter().all(|f| f.strict));
    assert!(script("'use strict'\nvar a=1").unwrap().strict);
    for s in [
        r#""use\x20strict";"#,
        "('use strict');",
        "'use strict'\n+x",
        "'use strict'\n(x)",
        "'use strict'\n[0]",
        ";'use strict'",
    ] {
        assert!(!script(s).unwrap().strict, "{s}");
    }
}

#[test]
fn recursion_is_bounded_and_flat_chains_do_not_recurse() {
    for prefix in [
        "(",
        "[",
        "{",
        "a=",
        "a**",
        "a?b:",
        "f(",
        "!",
        "for(;;)",
        "function f(){",
        "var a=function(){",
    ] {
        let error = script(&format!("{}x", prefix.repeat(2000))).unwrap_err();
        assert!(error.message.contains("nesting limit"), "{prefix}: {error}");
    }
    let p = script(&format!("x{}{}", ".x".repeat(5000), "+x".repeat(5000))).unwrap();
    assert_eq!(p.expressions.len(), 15001);
}

const VALID: &[&str] = &[
    "new f",
    "new new ns.C(1).x(2)",
    "throw new Error('bad')",
    "try { throw x } catch(e) { var e; } finally { debugger; }",
    "try{}catch{}",
    "try{}finally{}",
    "do {} while (0) x++",
    "",
    "#!js\n; // ok",
    "var x,y=2; let a,b; const c=4,d=5",
    "while(a) var x=1;",
    "x=y=z=3",
    "(a)=1; ++(obj.k); (x)++",
    "a+=1,b*=3,c**=4",
    "1..toString()",
    "typeof !~+x; void 0; delete obj.x; this.a",
    "a.b().default[1,2](c,);",
    "if (true) {let a;} else if (x) y(); else ;",
    "if(x) y()\nelse z()",
    "function z(a,a,){return a}",
    "function f(a){var a; { let a; } return a;}",
    "function outer(x){return function inner(y){return x+y;}}",
    "(function(){return 3})()",
    "function f(){return //comment\n1}",
    "function f(){return\u{2028}x}",
    "while(1){break\nx}",
    "for(;;)continue;",
    "for(;;){while(1){break;} continue;}",
    "for(var i=0,j=9;i<j;i++,j--) {}",
    "for(a=(x in y);;);",
    "for(x=a?b in c:d;;){}",
    "for(let a=0; a<5; a++) {let a=3;}",
    "let a; function f(){var a;}",
    "var a; {let a;} var a",
    "let a; {let a;}",
    "let = 3; var yield,await;",
    "'use strict'; var await; obj.static = 3;",
    "'use strict'\n+1; var eval",
    "'use strict';function f(){return arguments[0]}",
    "a??b??c",
    "(a || b) ?? (c && d)",
    "a??b,c&&d",
    "a||b?c??d:e&&f",
    "(-1)**2; 2**-3; ++a**2",
    "1.0e2; 0b10; 0x1fn; null; false; true",
    "({for:1,return:[1,,3,], 'x': 3,})",
    "x\n++y",
    "x\n/y/g",
    "x\n.foo()",
    "a = b ? c = 2 : d = 3;",
    r"\u0061.priv\u0061te",
    r"obj.\u0069f;",
    "let π=𐐀; π++;",
    "a >>>= 3; b ??= c; d &&= e; f ||= g",
];

const INVALID: &[&str] = &[
    "throw\n1",
    "throw/*\n*/1",
    "throw;",
    "try{}",
    "try{}catch(e){let e}",
    "try{}catch()",
    "try x; finally {}",
    "new ;",
    "new f() = 1",
    "do {}",
    "1 2",
    "}",
    "{",
    "if()",
    "if(x)",
    "if(x) let y=1",
    "if (x) x else y",
    "while(x) const y=2",
    "break;",
    "continue;",
    "return;",
    "while(1){break foo;}",
    "for(;;){continue label;}",
    "while(1){ var f=function(){break;} }",
    "for(a\nb;c){}",
    "for(x in obj;;);",
    "function(){}",
    "function f(x,,){}",
    "function f(a){let a;}",
    "function f(){return 1 2}",
    "let x;var x;",
    "let x; {var x;}",
    "{var x;} let x;",
    "for(let x;;){var x;}",
    "let f;function f(){}",
    "function f(){}const f=1",
    "const x;",
    "var x,;",
    "let let;",
    "let x=1,x=2",
    "let x = ;",
    "const if=1;",
    "var true;",
    "a+b=c",
    "++1",
    "++a++",
    "(x,y)++",
    "a?b:c+d=e",
    "x = ()",
    "1=2",
    "a +",
    "a ? b",
    "a ? b, c : d",
    "a[]",
    "a.",
    "a(,)",
    "f(1,,2)",
    "f().",
    "a ?? b && c",
    "a && b ?? c",
    "a || b ?? c",
    "a ?? b || c",
    "a || b && c ?? d",
    "-1 ** 2",
    "a ** -b ** c",
    "typeof x ** 2",
    "a + -b ** c",
    "'use strict'; eval = 2",
    "'use strict'; ++arguments",
    "'use strict'; delete (x)",
    "'use strict'; var static;",
    "'use strict'; var let",
    "'use strict'; 08",
    r"'\1';'use strict'",
    "function eval(){'use strict'}",
    "function f(x,x){'use strict'}",
    "function f(private){'use strict'}",
    "function f(yield){'use strict'}",
    "function f(){'use strict';var eval;}",
    r"var \u0069f = 1",
    r"\u0072eturn 1",
    r"tr\u0075e",
    r"1 \u0069n x",
    "/*",
    "'bad\n'",
    "0x",
    "1__2",
    "1e",
    "1.0n",
    "0b102",
    "1foo",
    "({a:})",
    "[1 2]",
];

const UNSUPPORTED: &[&str] = &[
    "x=>x",
    "function* f(){}",
    "async function f(){}",
    "function f(a=1){}",
    "function f(...a){}",
    "{function f(){}}",
    "class C{}",
    "a?.b",
    "/a/gi",
    "`x`",
    "tag`x`",
    "var {a}=x",
    "let [a]=x",
    "({a}=b)",
    "[...a]",
    "f(...args)",
    "({x})",
    "({[x]:y})",
    "({__proto__:p})",
    "for(x of y);",
    "for (a in b) {}",
    "label: while (true) break label;",
    "switch(x){}",
    "with(x){}",
    "import x from 'm'",
    "export const x=1",
    "f()=1",
    "++f()",
];

#[test]
fn script_syntax_corpus() {
    for &src in VALID {
        script(src).unwrap_or_else(|e| panic!("{src:?}: {e}"));
    }
    for &src in INVALID.iter().chain(UNSUPPORTED) {
        assert!(script(src).is_err(), "accepted {src:?}");
    }
}

// The JSC shell's checkScriptSyntax parses source text without evaluating it.
// Run with NATIVE_JSC=/path/to/jsc cargo test native_syntax -- --ignored
#[test]
#[ignore = "requires the native JavaScriptCore shell"]
fn native_syntax() {
    use std::process::Command;
    let shell = std::env::var_os("NATIVE_JSC").unwrap_or_else(|| "jsc".into());
    let mut scripts: Vec<String> = VALID.iter().chain(INVALID).map(|s| s.to_string()).collect();
    let ops = [
        "+",
        "-",
        "*",
        "/",
        "%",
        "**",
        "<<",
        ">>",
        ">>>",
        "<",
        ">",
        "<=",
        ">=",
        "==",
        "!=",
        "===",
        "!==",
        "in",
        "instanceof",
        "&",
        "|",
        "^",
        "&&",
        "||",
        "??",
        ",",
        "=",
        "+=",
        "&&=",
        "??=",
    ];
    for a in ops {
        for b in ops {
            scripts.push(format!("x {a} y {b} z"));
        }
    }
    // jsc treats argv bytes as Latin-1. Send ASCII hex so both parsers
    // receive the same UTF-16 units, including LS and astral identifiers.
    let encoded = scripts.iter().map(|s| {
        use std::fmt::Write;
        let mut hex = String::new();
        for unit in s.encode_utf16() {
            write!(hex, "{unit:04x}").unwrap();
        }
        hex
    });
    let output = Command::new(shell)
        .args([
            "-e",
            r#"for (const hex of arguments) {
            const text = hex.replace(/..../g, u => String.fromCharCode(parseInt(u, 16)));
            try { checkScriptSyntax(text); print("ok"); }
            catch (error) {
                if (!String(error).startsWith("SyntaxError:")) throw error;
                print("error");
            }
        }"#,
            "--",
        ])
        .args(encoded)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().count(), scripts.len());
    for (src, result) in scripts.iter().zip(stdout.lines()) {
        assert!(matches!(result, "ok" | "error"));
        assert_eq!(
            script(src).is_ok(),
            result == "ok",
            "differential mismatch for {src:?}"
        );
    }
    eprintln!("{} scripts matched native JSC syntax", scripts.len());
}

#[test]
fn construction_precedes_following_calls() {
    let p = script("new a.b(3).c()").unwrap();
    let ExprKind::Call { callee, .. } = p.expr(expression(&p, p.body[0])).kind else {
        panic!()
    };
    let ExprKind::Member { object, .. } = p.expr(callee).kind else {
        panic!()
    };
    let ExprKind::Construct { callee, .. } = p.expr(object).kind else {
        panic!()
    };
    assert_eq!(p.expr(callee).span.range(), 4..7);
    assert_eq!(p.expr(object).span.range(), 0..10);
}
