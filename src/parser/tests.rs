// SPDX-License-Identifier: BSD-3-Clause

use super::*;
mod bindings;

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
        ..
    } = p.expr(target).kind
    else {
        panic!()
    };
    assert_eq!(name, "x");
    let ExprKind::Member {
        object,
        property: Property::Computed(_),
        ..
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
fn optional_chain_ends_at_grouping() {
    let source = "(obj?.[key].m)?.(arg).x";
    let p = script(source).unwrap();
    let ExprKind::OptionalChain(tail) = p.expr(expression(&p, p.body[0])).kind else {
        panic!("expected outer chain")
    };
    let ExprKind::Member {
        object,
        optional: false,
        ..
    } = p.expr(tail).kind
    else {
        panic!("expected ordinary continuation")
    };
    let ExprKind::Call {
        callee,
        optional: true,
        ..
    } = p.expr(object).kind
    else {
        panic!("expected optional call")
    };
    let ExprKind::OptionalChain(inner) = p.expr(callee).kind else {
        panic!("expected grouped chain")
    };
    assert_eq!(&source[p.expr(callee).span.range()], "(obj?.[key].m)");
    let ExprKind::Member {
        object,
        optional: false,
        ..
    } = p.expr(inner).kind
    else {
        panic!("expected ordinary member")
    };
    assert!(matches!(
        p.expr(object).kind,
        ExprKind::Member {
            property: Property::Computed(_),
            optional: true,
            ..
        }
    ));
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
        "x=>",
        "`${",
        "a**",
        "a?b:",
        "f(",
        "!",
        "for(;;)",
        "switch(0){default:",
        "class C extends ",
        "class C { static {",
        "class C { m(){",
        "class C { x = ",
        "for(x of y)",
        "for(x in y)",
        "({m(){return ",
        "[...",
        "function f(){",
        "var a=function(){",
        "(function(){",
        "x=>{",
    ] {
        let error = script(&format!("{}x", prefix.repeat(2000))).unwrap_err();
        assert!(error.message.contains("nesting limit"), "{prefix}: {error}");
    }
    let p = script(&format!("x{}{}", ".x".repeat(5000), "+x".repeat(5000))).unwrap();
    assert_eq!(p.expressions.len(), 15001);
    // Grouping and the function expression each use a level. The
    // surrounding expression statement shares the first of those levels.
    let nested = |n| format!("{}{}", "(function(){".repeat(n), "})()".repeat(n));
    assert_eq!(script(&nested(32)).unwrap().functions.len(), 32);
    assert!(
        script(&nested(33))
            .unwrap_err()
            .message
            .contains("nesting limit")
    );
}

#[test]
fn switch_clause_spans_and_tests() {
    let source = "switch(a,b){ case '😀': default: x++\n case u?v:w, z: break }";
    let p = script(source).unwrap();
    let stmt = p.stmt(p.body[0]);
    let StmtKind::Switch {
        discriminant,
        cases,
    } = &stmt.kind
    else {
        panic!()
    };
    binary(&p, *discriminant, BinaryOp::Comma);
    let units = source.encode_utf16().collect::<Vec<_>>();
    assert_eq!(stmt.span.end.offset, units.len());
    let [first, fallback, last] = cases.as_slice() else {
        panic!()
    };
    assert!(first.body.is_empty());
    assert!(fallback.test.is_none());
    assert_eq!(fallback.body.len(), 1);
    binary(&p, last.test.unwrap(), BinaryOp::Comma);
    assert_eq!(p.stmt(last.body[0]).kind, StmtKind::Break);
    for (case, text) in cases
        .iter()
        .zip(["case '😀':", "default: x++", "case u?v:w, z: break"])
    {
        assert_eq!(
            String::from_utf16(&units[case.span.start.offset..case.span.end.offset]).unwrap(),
            text
        );
    }
}

const VALID: &[&str] = &[
    "label: while (true) break label;",
    "f()=1",
    "++f()",
    "(f()) -= 2",
    "async()--",
    "with(x){}",
    "with (o) if (x) with (p) y(); else z()",
    "with (o) var x = 1;",
    "({a}=b)",
    "([a] = x)",
    "for ([a] of xs) {}",
    "for ({x} in obj) {}",
    "({async m(){}})",
    "class C{async f(){}}",
    "async function f(){}",
    "async (x)=>x",
    "async x=>x",
    "a?.b.c?.[k](x)?.(y); (a?.b)(); (a?.b).c = x",
    "delete a?.b; new (a?.C)(); new A()?.default; false?.4:5",
    "a\n?.b; (a?.tag)`template`",
    "{function f(){}}",
    "'use strict';{f();function f(){}}",
    "{function f(){} function f(){}}",
    "if(1)function f(){}else function f(){}",
    "outer: inner: function f() {}",
    "{ l: function g() {} }",
    "function g(f){{function f(){}}}",
    "{function f(){}}let f;",
    "try{}catch(f){{function f(){}}}",
    "switch(x){}",
    "switch(x){default:}",
    "switch(x){case 1:case 1:break;default:case 2:;}",
    "switch(x){case a,b: x++\ncase c?d:e:break\ndefault:var y}",
    "switch(x){case /a/.test(y):let a;break;default:const {b}=y}",
    "switch(x){case 1:{let y}case 2:{const y=1}default:var y}",
    "switch(x){case 1: 'use strict'; var eval=4;break}",
    "while(1)switch(x){case 1:continue;default:break}",
    "switch(x){default:while(1){continue}break;}",
    "class C{static{switch(1){case 1:break}}}",
    "switch(x){case 0: (()=>{switch(0){default:break}})()}",
    "switch(x){case 1:class A{}default:class B{}}",
    "({m(...args){}})",
    "for (const [k,v] of entries) {}",
    "let [a]=x",
    "var {a}=x",
    "class C{m({x}){}}",
    "class C{constructor(...args){}}",
    "class C{m(a=1){}}",
    "function f(...a){}",
    "function f(a=1){}",
    "({x})=>x",
    "(...args)=>args",
    "(a=1)=>a",
    "class C{}",
    "class await {}",
    "let C=class C extends mixin(Base).Derived { constructor(x){super(x)} };",
    "(class extends (a || b) {m(){}}).prototype",
    "new class { x = 1; m(){return this.x} }().m()",
    "class A extends class { m(){} } { n(){super.m()} }",
    "class C extends null { constructor(){return new.target} }",
    "class A { constructor(){} static constructor(){} ['constructor'](){} }",
    "class A { static get constructor(){} static ['prototype'](){} prototype(){} }",
    "class C { ; static; static = 1; static(){} static static(){} static static; }",
    "class C { get(){} set(){} async(){} async\nm(){} }",
    "class C { get x(){return this.v} set x(v){this.v = v} }",
    "class C { get\n*m(){} static set\n*n(){} }",
    "class C { get\nx(){} set\ny(v){} }",
    "class C { get [x](){} static set 3n(v){} 's'(){} 1.2(){} default(){} }",
    "class C { x\ny = 2\nz = /a/.test(s)\nstatic a = super.x; [k] = 3 }",
    "class C { x = new.target; y = () => super.m(); z = function(){return arguments} }",
    "class C { [arguments](){} m(){return arguments} }",
    "class C { [super.x](){} }",
    "class C { [()=>super.x]; }",
    "class A extends B { constructor(x){(()=>super(x))(); this.x = x} static m(){return super.m()} }",
    "class A extends B { 'constructor'(){super()} }",
    "class C { static { let a; var b; super.x; this.y=new.target; } static { let b; } } let b;",
    "class C { static { function f(){return arguments} for(;;) break; } }",
    "for(;;){class C { static {while(1)break;} } break}",
    "class C { static { this.await = this.arguments } }",
    "class C { m(){return this.#x} #x; static #other = 1 }",
    "class C { #x; m(o){o.#x++; this.#x = o.#x; return #x in o && #x in this} }",
    "class C { #x; test(o){return 1 == #x in o + a} }",
    "class C { #x; [#x in obj](){} y = this.#x }",
    "class C { static #x; static { if (#x in this) this.#x=2 } }",
    "class C { #m(x){return x} get #value(){return this.#m(1)} set #value(v){} }",
    "class C { static set #x(v){} static get #x(){} static #prototype; }",
    "class C { get #x(){} set #x(v){} get #x(){} }",
    "class C { #class; #𐐀; m(){return this.#class + this.#𐐀} }",
    r"class C { #\u0078; m(){return this.#x} }",
    "class C { m(o){return class Inner { read(){return o.#x} }} #x; }",
    "class C { m(o){return class Inner extends o.#x { #x; }} #x; }",
    "class C { m(o){function f(){return o.#x} return f} #x; }",
    "class C { m(o){return class Inner { #x; read(){return o.#x} }} #x; }",
    "{ class C{} } let C; let D = class Named {}; var Named;",
    "try{}catch(C){{class C{}}}",
    "class C {}; 077; var static; var implements;",
    "let c = class { m(){return 1} }; 077;",
    "[...a]",
    "f(...args)",
    "({x})",
    "({[x]:y})",
    "({__proto__:p})",
    "for(x of y);",
    "for (a in b) {}",
    "for (const item of items) { if (item) continue; break; }",
    "for (let x of xs) for (const key in x) { print(x[key]); }",
    "for (let x in o) {let x;} let x;",
    "for (var x=1 in a,b) {}",
    "for (var x=(a in b) in obj) {}",
    "for (obj[key in o] of (a,b)) {}",
    "for (item of x in obj) {}",
    "for (x of y => y) {}",
    "for (x of /re/.exec(s)) {}",
    "for (x\nof\nitems) {}",
    "for (let of of list); for (of of of); for (let in obj);",
    "for (async in obj); for (async.key of list); for ((async) of list);",
    "for ((let).key of list);",
    r"for (a\u0073ync of list);",
    "for (f() in o);",
    "for (const x of xs) try { do { new C(x) } while (false) } catch(e){continue}",
    "({x, y, let, await, yield, get, set, async,})",
    r"({\u0069f, \u0063lass, \u0067et, \u0066or(){}})",
    r"'use strict'; ({\u0079ield, \u006cet})",
    "({m(x,y,){return x+y}, n(){return this.m(1,2)}})",
    "({get(){}, set(x){}, async(){}, default(){}, null(){}, 's'(){}})",
    "({get x(){return this.v}, set x(v){this.v=v}})",
    "({get [name](){},set 42(v){},get 3n(){}, set 'for'(v){}})",
    "({0:1, .5:2, 1e3:3, 0x2a:4, 10n:5, 12(){}, 0b11n(){}})",
    "({[a in b]:x, [(a,b)](){}, [f()](a){return a}})",
    "({m(){return super.x()}, get y(){return super[y]}, n(){return ()=>super.z}})",
    "({m(){try {return new C(...args)} catch(e){throw e} finally {debugger;}}})",
    "({m(){'use strict'; return 1}, n(){return 077}})",
    "({__proto__:null, __proto__, __proto__(){}, ['__proto__']: 1, ...other})",
    "({a:1, ...x, b, ...f(), ...cond ? x : y,})",
    "[, ...xs,, ...ys,]; f(1, ...args, 2, ...x,); new F(...xs,)",
    "for (let x of [...xs]) ({m(){for (x in o) break;}})",
    "new f",
    "new new ns.C(1).x(2)",
    "throw new Error('bad')",
    "try { throw x } catch(e) { var e; } finally { debugger; }",
    "try{}catch{}",
    "try{}finally{}",
    "do {} while (0) x++",
    "x=>x",
    "a=x=>{}\n/foo/",
    "x?b:y=>{}\n+1",
    "'use strict'\n`x`; var eval;",
    "async=>async",
    "let=>let",
    "await=>await",
    "(yield,await,)=>yield+await",
    "(/*a*/) => 1",
    "(x, y,) /*ok*/ => x+y",
    "x => y => x*y",
    "f(x=>1, (a,b)=>{return a+b;})",
    "(x=>x)(2); (()=>({a:1}))().a",
    "a=x=>x?y=>y:z=>z; b = (x=>x, y=>y)",
    "var f=(x)=>x=1, g=()=>0; a, b=>{}, c=>c",
    "for(let f=x=>(x in obj);;);",
    "x =>\n x; x => /*\n*/ { return x }",
    "x=>{var x; {let x;} return x;}",
    "x=>{ function inner(x,x){} return inner; }",
    "x=>{'use strict'; return x} \n 077",
    "x=>'use strict'; var eval",
    "function f(){return\nx=>x}",
    "function f(){return (x)=>{return\n/x/}}",
    "while(true){let f=()=>{while(x)break;};break;}",
    "`x`",
    "tag`x`",
    "``; ````; tag.foo()`x`.value[0]",
    "`a${x, y}b${z}`",
    "`${({a:`${1}`}).a}`",
    "tag`a${x => { return /}/; }}b${x / 2}`",
    "`${x /* } */}a${/[/]/.test(x)}`",
    r"`\`\n\${x}`",
    r"tag`\8${x}\xZ${y}\u{}`",
    "tag\n`str`; 'use strict'\n`x`; var eval;",
    "`a${()=>`x${/a/}`}b`",
    "`${function(){return {x:42}}()}`",
    "/a/gi",
    "/(?:a|b){2,4}?c+?$/i",
    r"/\(\?\)[()]/; /(?<=a)b(?!c)/; /(?i:a)/",
    r"/[[a]--[b]]/v; /[a--b]/v; /[\p{ASCII}--[ab]]/v",
    r"/\u{1f600}/u; /(?<\u{41}>x)/u",
    "/a{foo}/; /[[]/; /(?=a)+/",
    "/=/dgimsuy; /x/v",
    r"/a[\/]b\/c/.test(t); /[/]/; /(?:ab)+/g",
    r"/(?<a>a)\k<a>/u; /\p{Letter}+/u; /[[a]&&[ab]]/v",
    "if (x) /a/.test(s); else /b/.test(t)",
    "while (b) /x/.exec(y); {} /x/",
    "x / /a/g.test(s); x /= /a/.exec(s); x /= y / z",
    "a=>/x/.test(a); a=>a/b/g; /a/ / /b/",
    "x ? /a/ : /=b/; // comment\n /x/",
    "x++ / y; x + /y/; x\n/ y / g",
    "function f(){return /*a*/ /=a/;} function g(){return\n/=b/}",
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
    "label: while (true) break other;",
    "label: while(true){label:for(;;){}}",
    "outer: for(;;){function f(){while(true)break outer;}}",
    "'use strict';with(x){}",
    "function f(){'use strict';with({}){}}",
    "with (o) let a = 1",
    "with (o) function f(){}",
    "with () {}",
    "with (o)",
    "a?.",
    "a?..b",
    "a?.[]",
    "a?.b = 1",
    "a?.b.c += 1",
    "(a?.b) ??= x",
    "++a?.[k]",
    "a?.b().x--",
    "for (a?.b of xs) {}",
    "new a?.b()",
    "new a?.[k]",
    "new a?.()",
    "a?.`x`",
    "a?.b()`x`",
    "'use strict'; {function f(){} function f(){}}",
    "'use strict'; if(1)function f(){}",
    "while(false)function f(){}",
    "'use strict'; l: function f(){}",
    "l: function* f(){}",
    "l: async function f(){}",
    "if(0) l: function f(){}",
    "if(0) function* f(){}",
    "while(0) l: function f(){}",
    "{var f;function f(){}}",
    "{function f(){} {var f}}",
    "{let f;function f(){}}",
    "{function f(){} const f=1}",
    "try{}catch(e){function e(){}}",
    "switch {}",
    "switch(){}",
    "switch(x)",
    "switch(x){",
    "switch(x){;case 1:}",
    "switch(x){case :break}",
    "switch(x){case 1 x++}",
    "switch(x){default x++}",
    "switch(x){default:case 1:default:}",
    "switch(x){case 1: break case 2:}",
    "switch(x){case 1:x++ default:}",
    "case 1: break",
    "default: ;",
    "switch(0){case 1:continue}",
    "switch(0){case 1:break label}",
    "switch(0){case 1: (()=>{break})()}",
    "switch(0){case 1: (function(){break})()}",
    "switch(0){default:class C{static{break}}}",
    "switch(0){case 1:let x;case 2:const x=1}",
    "switch(0){case 1:var x;default:let [x]=a}",
    "switch(0){default:let x;case 1:if(y){var {x}=a}}",
    "switch(0){case 1:class A{}case 2:let A}",
    "switch(0){case 1:var x}let x",
    r"switch(0){c\u0061se 1:}",
    r"switch(0){def\u0061ult:}",
    "class C {} 077;",
    "class C {} static;",
    "class {}",
    "class extends B {}",
    "class C",
    "class C extends {}",
    "class C extends x+y {}",
    "class C extends ++x {}",
    "class C extends x++ {}",
    "class C extends await x {}",
    "if(x) class A{}",
    "while(x) class A{}",
    "class eval {}",
    "class arguments {}",
    "let C=class yield{}",
    "class static {}",
    "class let {}",
    "class C{} class C{}",
    "let C; class C{}",
    "class C{} var C;",
    "class C{} function C(){}",
    "function f(C){class C{}}",
    "try{}catch(C){class C{}}",
    "class C { m(eval){} }",
    "class C { m(x,x){} }",
    "class C { m(){ var arguments; } }",
    "class C { m(){delete x} }",
    "class C { x = 077 }",
    "class C { x=arguments }",
    "class C { x=()=>arguments }",
    "class C { x=1, y=2 }",
    "class C { x y }",
    "class C { [x,y](){} }",
    "class C { constructor(){} 'constructor'(){} }",
    "class C { get constructor(){} }",
    "class C { constructor; }",
    "class C { static constructor=1 }",
    "class C { static prototype(){} }",
    "class C { static get prototype(){} }",
    "class C { static 'prototype'; }",
    "class C { set x(){} }",
    "class C { get x(a){} }",
    "class C { get x; }",
    "class C { set *m(){} }",
    "class C { static get *m(){} }",
    "class C { static { return; } }",
    "function f(){class C { static { return 1 } }}",
    "while (x) {class C { static { continue } }}",
    "class C { static { arguments } }",
    "class C { static { var await; } }",
    "class C { static { var x; let x; } }",
    "class C { static { super() } }",
    "class C { x = super() }",
    "class C { constructor(){super()} }",
    "class C extends B { static constructor(){super()} }",
    "class C extends B { ['constructor'](){super()} }",
    "class C extends B { m(){super()} }",
    "class C extends B { constructor(){function f(){super()}} }",
    "class C extends B { constructor(){new super()} }",
    "class C { [new.target](){} }",
    "class C { [super()](){} }",
    "class C { m(){return super} }",
    "class C { m(){function f(){return super.x}} }",
    "class C { #constructor; }",
    "class C { #constructor(){} }",
    "class C { get #constructor(){} }",
    "class C { #x; #x; }",
    r"class C { #x; #\u0078(){} }",
    "class C { #x; static #x; }",
    "class C { #x; get #x(){} }",
    "class C { get #x(){} static set #x(v){} }",
    "class C { get #x(){} get #x(){} }",
    "class C { m(){return this.#x} }",
    "class C { #x; m(){delete this.#x} }",
    "class C { #x; m(){return super.#x} }",
    "class C { #x; m(){return #x} }",
    "class C { #x; m(o){return 1 + #x in o} }",
    "class C { #x; m(o){return #x in #x in o} }",
    "class C extends obj.#x { #x; }",
    "class C extends (class {m(){return C.#x}}) {static #x}",
    "class C { m(){class D {#x;} return this.#x} }",
    "class C { #x; } C.#x",
    "class C { #x; m(){return ({#x:1})} }",
    "new.target",
    "super()",
    "#x in obj",
    "obj.#x",
    "for (const x;;);",
    "for (let a,b of xs);",
    "for (var x,y in o);",
    "for (const x=1 in o);",
    "for (let x=1 in o);",
    "for (var x=1 of xs);",
    "'use strict'; for (var x=1 in o);",
    "'use strict'; for (eval in o);",
    "'use strict'; for (arguments of xs);",
    "for (const x of xs) {var x;}",
    "for (let x in o) var x;",
    "for (let x of xs) let y;",
    "for (x of xs) ; break;",
    "for (x of xs) {(()=>{continue})()}",
    "for (x in o) ({m(){break;}})",
    "for (a,b in o);",
    "for (a+b of xs);",
    "for (a=b in o);",
    "for (async of xs);",
    "for (let of xs);",
    "for (let.x of xs);",
    r"for (x \u006ff xs);",
    "for (x of a,b);",
    "for (x in );",
    "for (x of );",
    "for (x of xs; ;);",
    "for await (x of xs);",
    "({if})",
    "'use strict'; ({yield})",
    "({x=1})",
    "({'x'})",
    "({1})",
    "({-1:0})",
    "({[a,b]:1})",
    "({[]:1})",
    "({[x]})",
    "({m(a,a){}})",
    "({m(x){let x;}})",
    "({m(eval){'use strict';}})",
    "'use strict'; ({m(arguments){}})",
    "({m(){}}); return 0",
    "({m() 1})",
    "({get x(v){}})",
    "({set x(){}})",
    "({set x(a,b){}})",
    "({set x(v,){}})",
    r"({g\u0065t x(){}})",
    "({__proto__:1, ...x, '__proto__':2})",
    r"({__proto__:1, '__\u0070roto__':2})",
    "({m(){super()}})",
    "({m(){return super}})",
    "({m(){function f(){return super.x}}})",
    "({[super.x](){}})",
    "({m(){}}); super.x",
    "({...})",
    "[...]",
    "f(...,)",
    "new C(...)",
    "...xs",
    "throw\n1",
    "throw/*\n*/1",
    "throw;",
    "try{}",
    "try{}catch(e){let e}",
    "try{}catch()",
    "try x; finally {}",
    "new ;",
    "new f() = 1",
    "'use strict';f()=1",
    "'use strict';++f()",
    "'use strict';f()--",
    "'use strict';f()+=2",
    "f() &&= 1",
    "f() ||= 1",
    "f() ??= 1",
    "f?.() = 1",
    "[f()] = []",
    "({a:f()} = {})",
    "do {}",
    "x\n=>x",
    "(x)/*\n*/=>x",
    "()\u{2028}=>x",
    "x=>",
    "=> x",
    "(,)=>x",
    "(a,,b)=>a",
    "((a))=>a",
    "(a+b)=>a",
    "obj.x=>x",
    "a+b=>b",
    "!a=>a",
    "(if)=>1",
    "x=>{x:1, y:2}",
    "x=>{}()",
    "a,b=>{}+1",
    "x=>{}?a:b",
    "a=x=>{}+1",
    "a=x=>{}?1:2",
    "a?b:x=>{}+1",
    "a=x=>{}&&c",
    "a=x=>{} / 2",
    "(x=>x)=x",
    "(x,x)=>x",
    r"(a,\u0061)=>a",
    "eval=>{'use strict'}",
    "(arguments)=>{'use strict'}",
    "(static)=>{'use strict'}",
    "yield=>{'use strict'}",
    "'use strict'; (eval)=>1",
    "'use strict'; x=>delete x",
    "x=>{'use strict'; 077}",
    "x=>{let x;}",
    "while(true){(()=>{break})()}",
    "x=>{}; return 1",
    "`",
    "`a${x}b",
    "`${}`",
    "tag`${/* nothing */}`",
    "`${x y}`",
    "`${x`",
    "`${x;}`",
    r"`\1`",
    r"`ok${x}\x4`",
    r"`\u{110000}`",
    "tag`x`=1",
    "`x`++",
    "/x",
    "/[x/",
    "/a\nb/",
    "/x/gg",
    "/[/]/v",
    r"/\u{110000}/u",
    r"/\x4/u",
    r"/\q/u",
    "/(/",
    "/a)/",
    "/[z-a]/",
    "/a{4,2}/",
    "/(?x:foo)/",
    "/(?<>foo)/",
    "/^*/",
    "/a++/",
    "/{2}b/",
    "/(?=a)+/u",
    "/(?<=a)+/",
    "/a{/u",
    "/}/v",
    "/x/uv",
    "/x/q",
    "/x/π",
    "/x/g1",
    "x / /unterminated",
    "/x/ = y",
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

const UNSUPPORTED: &[&str] = &["@dec class C{}", "import x from 'm'", "export const x=1"];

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
// Set NATIVE_JSC and run cargo test --lib parser:: -- --include-ignored.
#[test]
#[ignore = "requires the native JavaScriptCore shell and timeout"]
fn native_syntax() {
    use std::process::Command;
    let shell = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to a native jsc binary");
    let mut scripts: Vec<String> = VALID.iter().chain(INVALID).map(|s| s.to_string()).collect();
    scripts.extend(bindings::native_cases());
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
    for modifier in ["", "static "] {
        for name in [
            "m",
            "constructor",
            "prototype",
            "['constructor']",
            "#x",
            "#constructor",
            "static",
            "get",
            "1n",
        ] {
            for (prefix, suffix) in [
                ("", ";"),
                ("", " = 1;"),
                ("", "(){}"),
                ("get ", "(){}"),
                ("set ", "(v){}"),
                ("get ", "(a){}"),
                ("set ", "(){}"),
            ] {
                scripts.push(format!("class C {{{modifier}{prefix}{name}{suffix}}}"));
            }
        }
    }
    for heritage in ["", " extends B"] {
        for head in [
            "constructor()",
            "m()",
            "static m()",
            "get x()",
            "static",
            "static constructor()",
        ] {
            for expr in [
                "super()",
                "super.x",
                "super[0]()",
                "()=>super()",
                "function f(){super.x}",
                "new.target",
                "arguments",
            ] {
                scripts.push(format!("class C{heritage} {{ {head} {{ {expr}; }} }}"));
            }
        }
    }
    let private = [
        "#x;",
        "#x(){}",
        "get #x(){}",
        "set #x(v){}",
        "static #x;",
        "static get #x(){}",
        "static set #x(v){}",
    ];
    for first in private {
        for second in private {
            scripts.push(format!("class C {{ {first} {second} }}"));
        }
    }
    for a in ops {
        for b in ops {
            scripts.push(format!("x {a} y {b} z"));
        }
    }
    for prefix in ["", "'use strict'; "] {
        for left in [
            "x",
            "obj.x",
            "(x)",
            "obj[a,b]",
            "f()",
            "x++",
            "x+y",
            "eval",
            "arguments",
            "async",
            "let",
            "var x",
            "var x=1",
            "let x",
            "let x=1",
            "const x",
            "const x=1",
            "let of",
            "var x,y",
            "let x,y",
        ] {
            for separator in ["in", "of"] {
                for right in ["xs", "a,b", "(a,b)", "x in xs"] {
                    scripts.push(format!("{prefix}for ({left} {separator} {right}) {{}}"));
                }
            }
        }
    }
    for key in [
        "a", "true", "get", "set", "3.5", "123n", "'x'", "[k]", "[a,b]",
    ] {
        for modifier in ["", "get ", "set "] {
            for params in ["", "a", "a,b", "a,a", "a,"] {
                scripts.push(format!("({{{modifier}{key}({params}){{return 1}}}})"));
            }
        }
    }
    for param in ["x", "(x)", "(a,b,)", "()", "eval", "(x,x)"] {
        for gap in ["", "/*ok*/", "\n", "/*\r\n*/"] {
            for body in [
                "a+b",
                "x=>x",
                "{}",
                "{'use strict';return x}",
                "`${x}`",
                "/x/g",
            ] {
                scripts.push(format!("let f = {param}{gap}=>{body};"));
            }
        }
    }
    for a in "dgimsuvyq".chars() {
        for b in "dgimsuvyq".chars() {
            scripts.push(format!(r"const re = /=a[\\/]/{a}{b};"));
            scripts.push(format!(r"const re = /=a[\/]/{a}{b};"));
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
    let output = Command::new("timeout")
        .arg("30s")
        .arg(shell)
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

#[test]
fn regexp_rescan_keeps_pattern_flags_and_following_division() {
    use crate::regexp::Flags;
    let src = r"/* x */ /=𐐀[\/]a/yg / 2; a /= /b/u;";
    let p = script(src).unwrap();
    let (re, _) = binary(&p, expression(&p, p.body[0]), BinaryOp::Div);
    let literal = p.expr(re);
    assert_eq!(
        literal.kind,
        ExprKind::RegExp {
            pattern: r"=𐐀[\/]a".encode_utf16().collect(),
            flags: Flags::STICKY.union(Flags::GLOBAL),
        }
    );
    assert_eq!(literal.span.start.offset, 8);
    assert_eq!(
        literal.span.end.offset,
        src.split(" / 2").next().unwrap().encode_utf16().count()
    );
    let ExprKind::Assignment {
        op: AssignOp::Div,
        value,
        ..
    } = p.expr(expression(&p, p.body[1])).kind
    else {
        panic!("expected division assignment")
    };
    assert_eq!(
        p.expr(value).kind,
        ExprKind::RegExp {
            pattern: vec![98],
            flags: Flags::UNICODE
        }
    );
    let error = script("0;\r\n  /x/uu").unwrap_err();
    assert_eq!(error.span.range(), 6..11);
    assert_eq!(error.span.start.line, 2);
    let lone = parse(&[47, 0xd800, 47]).unwrap();
    assert_eq!(
        lone.expressions[0].kind,
        ExprKind::RegExp {
            pattern: vec![0xd800],
            flags: Flags::EMPTY
        }
    );
}

#[test]
fn template_chunks_nest_and_preserve_delimiters_and_cooking() {
    let src = "obj.tag`a\r\n${({x: `${x}`}).x /*}*/}\\xZ${a,b}\\n`.length";
    let p = script(src).unwrap();
    let ExprKind::Member { object, .. } = p.expr(expression(&p, p.body[0])).kind else {
        panic!()
    };
    let ExprKind::TaggedTemplate { tag, template } = p.expr(object).kind else {
        panic!()
    };
    assert_eq!(p.expr(tag).span.range(), 0..7);
    let ExprKind::Template {
        chunks,
        substitutions,
    } = &p.expr(template).kind
    else {
        panic!()
    };
    assert_eq!(chunks.len(), 3);
    assert_eq!(substitutions.len(), 2);
    let utf16 = |s: &str| s.encode_utf16().collect::<Vec<_>>();
    assert_eq!(chunks[0].raw, utf16("a\n"));
    assert_eq!(chunks[0].cooked, Some(utf16("a\n")));
    assert_eq!(chunks[0].span.start.offset, 7);
    assert_eq!(chunks[0].span.end.line, 2);
    assert_eq!(chunks[1].raw, utf16(r"\xZ"));
    assert_eq!(chunks[1].cooked, None);
    assert_eq!(&src[chunks[1].span.range()], r"}\xZ${");
    assert_eq!(chunks[2].raw, utf16(r"\n"));
    assert_eq!(chunks[2].cooked, Some(utf16("\n")));
    assert_eq!(chunks[2].span.end, p.expr(template).span.end);
    assert!(matches!(
        p.expr(substitutions[0]).kind,
        ExprKind::Member { .. }
    ));
    binary(&p, substitutions[1], BinaryOp::Comma);
    assert_eq!(
        p.expressions
            .iter()
            .filter(|e| matches!(e.kind, ExprKind::Template { .. }))
            .count(),
        2
    );
}

#[test]
fn arrow_arenas_keep_scopes_body_forms_and_comma_precedence() {
    let p = script("(a,b,) => x => { 'use strict'; return a + x; }, z; 077").unwrap();
    assert!(!p.strict);
    let (outer, z) = binary(&p, expression(&p, p.body[0]), BinaryOp::Comma);
    assert_eq!(p.expr(z).kind, ExprKind::Identifier("z".into()));
    let ExprKind::Arrow {
        function,
        expression_body: true,
    } = p.expr(outer).kind
    else {
        panic!()
    };
    let f = p.function(function);
    assert_eq!(f.params, ["a", "b"]);
    assert!(!f.strict);
    assert_eq!(f.span, p.expr(outer).span);
    let implicit = p.stmt(f.body[0]);
    let StmtKind::Return(Some(inner)) = implicit.kind else {
        panic!()
    };
    assert_eq!(implicit.span, p.expr(inner).span);
    let ExprKind::Arrow {
        function,
        expression_body: false,
    } = p.expr(inner).kind
    else {
        panic!()
    };
    let g = p.function(function);
    assert_eq!(g.params, ["x"]);
    assert!(g.strict);
    assert!(matches!(p.stmt(g.body[1]).kind, StmtKind::Return(Some(_))));
    let p = script("'use strict'; x=>y=>x;").unwrap();
    assert_eq!(p.functions.len(), 2);
    assert!(p.functions.iter().all(|f| f.strict));
    let p = script("x=>{'use strict'; return\n/x/}").unwrap();
    let f = &p.functions[0];
    assert_eq!(p.stmt(f.body[1]).kind, StmtKind::Return(None));
    assert!(matches!(
        p.expr(expression(&p, f.body[2])).kind,
        ExprKind::RegExp { .. }
    ));
}

#[test]
fn enumeration_heads_preserve_bindings_targets_and_rhs_precedence() {
    let src = "for (const x of (a,b)) for (obj[x] in first, last) continue;";
    let p = script(src).unwrap();
    let outer = p.stmt(p.body[0]);
    assert_eq!(outer.span.range(), 0..src.len());
    let StmtKind::ForOf {
        left: ForInit::Declaration(decl),
        right,
        body,
    } = &outer.kind
    else {
        panic!("expected for-of declaration")
    };
    assert_eq!(decl.kind, DeclKind::Const);
    let [binding] = decl.bindings.as_slice() else {
        panic!()
    };
    assert_eq!(binding.name, "x");
    assert_eq!(binding.init, None);
    assert_eq!(&src[binding.span.range()], "x");
    binary(&p, *right, BinaryOp::Comma);
    let StmtKind::ForIn {
        left: ForInit::Expression(target),
        right,
        body,
    } = p.stmt(*body).kind
    else {
        panic!("expected for-in target")
    };
    assert!(matches!(
        p.expr(target).kind,
        ExprKind::Member {
            property: Property::Computed(_),
            ..
        }
    ));
    assert_eq!(&src[p.expr(target).span.range()], "obj[x]");
    binary(&p, right, BinaryOp::Comma);
    assert_eq!(p.stmt(body).kind, StmtKind::Continue);

    let p = script("for (var k=42 in obj) {}").unwrap();
    let StmtKind::ForIn {
        left: ForInit::Declaration(ref decl),
        ..
    } = p.stmt(p.body[0]).kind
    else {
        panic!()
    };
    assert_eq!(decl.kind, DeclKind::Var);
    assert_eq!(
        p.expr(decl.bindings[0].init.unwrap()).kind,
        ExprKind::Number(42.0)
    );
}

#[test]
fn mixed_object_preserves_entry_order_keys_and_methods() {
    let src = "({a:1, x, 0x10:2, [k]:3, m(a){'use strict'; return a}, get [k](){return super.x}, set 1n(v){}, ...rest, __proto__:null, a:4})";
    let p = script(src).unwrap();
    let ExprKind::ObjectLiteral(entries) = &p.expr(expression(&p, p.body[0])).kind else {
        panic!()
    };
    use ObjectProperty::*;
    let [
        Data {
            key: ObjectKey::Named(first),
            value,
        },
        Shorthand(id),
        Data {
            key: ObjectKey::Numeric(number),
            ..
        },
        Data {
            key: ObjectKey::Computed(computed),
            ..
        },
        Method {
            key: ObjectKey::Named(name),
            kind: MethodKind::Ordinary,
            function: method,
        },
        Method {
            key: ObjectKey::Computed(_),
            kind: MethodKind::Getter,
            function: getter,
        },
        Method {
            key: ObjectKey::Numeric(bigint),
            kind: MethodKind::Setter,
            function: setter,
        },
        Spread(rest),
        Prototype(proto),
        Data {
            key: ObjectKey::Named(last),
            value: end,
        },
    ] = entries.as_slice()
    else {
        panic!("unexpected entries {entries:?}")
    };
    assert_eq!(first, last);
    assert_eq!(first, &[u16::from(b'a')]);
    assert_eq!(p.expr(*value).kind, ExprKind::Number(1.0));
    assert_eq!(p.expr(*id).kind, ExprKind::Identifier("x".into()));
    assert_eq!(p.expr(*number).kind, ExprKind::Number(16.0));
    assert_eq!(p.expr(*computed).kind, ExprKind::Identifier("k".into()));
    assert_eq!(name, &[u16::from(b'm')]);
    let f = p.function(*method);
    assert_eq!(&src[f.span.range()], "m(a){'use strict'; return a}");
    assert!(f.strict);
    assert_eq!(f.params, ["a"]);
    let g = p.function(*getter);
    assert!(!g.strict);
    assert!(g.params.is_empty());
    let StmtKind::Return(Some(id)) = p.stmt(g.body[0]).kind else {
        panic!()
    };
    let ExprKind::Member { object, .. } = p.expr(id).kind else {
        panic!()
    };
    assert_eq!(p.expr(object).kind, ExprKind::Super);
    assert_eq!(p.function(*setter).params, ["v"]);
    assert!(matches!(p.expr(*bigint).kind, ExprKind::BigInt { .. }));
    assert_eq!(p.expr(*rest).kind, ExprKind::Identifier("rest".into()));
    assert_eq!(p.expr(*proto).kind, ExprKind::Null);
    assert_eq!(p.expr(*end).kind, ExprKind::Number(4.0));
}

#[test]
fn spread_has_an_operand_and_does_not_consume_list_separators() {
    let src = "new C(...f(...xs), [,...ys,,])";
    let p = script(src).unwrap();
    let ExprKind::Construct { arguments, .. } = &p.expr(expression(&p, p.body[0])).kind else {
        panic!()
    };
    let [call, array] = arguments.as_slice() else {
        panic!()
    };
    assert_eq!(&src[p.expr(*call).span.range()], "...f(...xs)");
    let ExprKind::Spread(id) = p.expr(*call).kind else {
        panic!()
    };
    let ExprKind::Call { arguments, .. } = &p.expr(id).kind else {
        panic!()
    };
    assert!(matches!(p.expr(arguments[0]).kind, ExprKind::Spread(_)));
    let ExprKind::Array(elements) = &p.expr(*array).kind else {
        panic!()
    };
    let [None, Some(spread), None] = elements.as_slice() else {
        panic!()
    };
    let ExprKind::Spread(id) = p.expr(*spread).kind else {
        panic!()
    };
    assert_eq!(p.expr(id).kind, ExprKind::Identifier("ys".into()));
}

#[test]
fn native_collection_subclasses_compile_but_print_spread_is_unsupported() {
    use crate::compiler::{Error, compile};
    for src in [
        "class C { static {} }",
        "(class extends Array {})",
        "(class extends Map {})",
        "(class extends Set {})",
    ] {
        assert!(
            compile(&src.encode_utf16().collect::<Vec<_>>()).is_ok(),
            "{src}"
        );
    }
    assert!(matches!(
        compile(&"print(...xs)".encode_utf16().collect::<Vec<_>>()),
        Err(Error::Unsupported { .. })
    ));
}

#[test]
fn class_members_preserve_order_staticness_and_strict_method_scopes() {
    let src = "class C extends A.B { ; #x = 1; constructor(v){super(v)} get x(){return this.#x} static [k](a){return a} static {let n;} }";
    let p = script(src).unwrap();
    assert!(!p.strict);
    let stmt = p.stmt(p.body[0]);
    assert_eq!(stmt.span.range(), 0..src.len());
    let StmtKind::Class(class) = &stmt.kind else {
        panic!()
    };
    assert_eq!(class.name.as_deref(), Some("C"));
    assert_eq!(&src[p.expr(class.extends.unwrap()).span.range()], "A.B");
    let [field, ctor, getter, method, block] = &class.elements[..] else {
        panic!()
    };
    assert!(!field.is_static && !ctor.is_static && !getter.is_static);
    assert!(method.is_static && block.is_static);
    assert_eq!(&src[field.span.range()], "#x = 1;");
    let ClassElementKind::Field {
        key: ClassKey::Private(name),
        initializer: Some(init),
    } = &field.kind
    else {
        panic!()
    };
    assert_eq!(name, "#x");
    assert_eq!(p.expr(*init).kind, ExprKind::Number(1.0));
    assert_eq!(p.functions.len(), 3);
    assert!(p.functions.iter().all(|f| f.strict));
    let ClassElementKind::Constructor(id) = ctor.kind else {
        panic!()
    };
    let constructor = p.function(id);
    assert_eq!(constructor.params, ["v"]);
    let ExprKind::Call { callee, .. } = p.expr(expression(&p, constructor.body[0])).kind else {
        panic!()
    };
    assert_eq!(p.expr(callee).kind, ExprKind::Super);
    let ClassElementKind::Method {
        kind: MethodKind::Getter,
        function,
        ..
    } = getter.kind
    else {
        panic!()
    };
    let StmtKind::Return(Some(value)) = p.stmt(p.function(function).body[0]).kind else {
        panic!()
    };
    assert!(
        matches!(&p.expr(value).kind, ExprKind::Member {property: Property::Private(name), ..} if name == "#x")
    );
    assert_eq!(&src[method.span.range()], "static [k](a){return a}");
    let ClassElementKind::Method {
        key: ClassKey::Public(ObjectKey::Computed(key)),
        function,
        ..
    } = method.kind
    else {
        panic!()
    };
    assert_eq!(p.expr(key).kind, ExprKind::Identifier("k".into()));
    assert_eq!(p.function(function).params, ["a"]);
    let ClassElementKind::StaticBlock(body) = &block.kind else {
        panic!()
    };
    assert!(matches!(p.stmt(body[0]).kind, StmtKind::Declaration(_)));
}

#[test]
fn anonymous_class_and_private_in_keep_relational_precedence() {
    let p = script("(class { test(o){return ok && #x in o + 1} #x; })").unwrap();
    let ExprKind::Class(class) = &p.expr(expression(&p, p.body[0])).kind else {
        panic!()
    };
    assert!(class.name.is_none() && class.extends.is_none());
    let ClassElementKind::Method { function, .. } = class.elements[0].kind else {
        panic!()
    };
    let StmtKind::Return(Some(value)) = p.stmt(p.function(function).body[0]).kind else {
        panic!()
    };
    let (_, check) = binary(&p, value, BinaryOp::And);
    let ExprKind::PrivateIn { name, object } = &p.expr(check).kind else {
        panic!()
    };
    assert_eq!(name, "#x");
    binary(&p, *object, BinaryOp::Add);
}

#[test]
fn private_diagnostics_retain_utf16_spans_across_nested_classes() {
    for (prefix, suffix) in [
        ("class C { f(){return class { m(){return this.", "} }} }"),
        ("class C { #𐐀;\r\n  ", "; }"),
        ("class C extends obj.", " { #𐐀; }"),
    ] {
        let error = script(&format!("{prefix}#𐐀{suffix}")).unwrap_err();
        let start = prefix.encode_utf16().count();
        assert_eq!(error.span.range(), start..start + 3);
        assert!(error.message.contains("#𐐀"));
    }
}

/// Print the accepted filenames so coverage changes can be compared per script.
#[test]
#[ignore = "requires WEBKIT_SOURCE pointing to a WebKit checkout"]
fn stress_script_coverage() {
    let root =
        std::path::PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"));
    let mut files = std::fs::read_dir(root.join("JSTests/stress"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "js"))
        .collect::<Vec<_>>();
    files.sort();
    assert!(!files.is_empty());
    let mut accepted = 0;
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        if script(&text).is_ok() {
            accepted += 1;
            println!("accepted {}", file.file_name().unwrap().to_str().unwrap());
        }
    }
    println!("parsed {accepted} of {} stress scripts", files.len());
}
