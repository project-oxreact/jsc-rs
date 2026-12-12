// SPDX-License-Identifier: BSD-3-Clause

use super::*;

const VALID: &[&str] = &[
    "class C{static{(x=arguments)=>x}}",
    "class C{static{(x=arguments, y=await)=>x}}",
    "class C{static{(...await)=>0; ({await})=>1; ({x=await})=>2}}",
    "class C{x=function(a=new.target){return arguments}}",
    "class C{x=function(a=function(){return arguments}){}}",
    "class C extends B{constructor(x=super()){}}",
    "let {} = obj, [] = array;",
    "var {a, b: c = 0, [key()]: [d,,e=1], ...others} = src;",
    "const [,,foo,, ...[a, b=2]] = arr",
    "const [x = (a,b), {y} = {y:0}, ...{length}] = arr",
    "const {if:a, 'x': b, 1: c, 3n: d, [(k,v)]: e,} = obj",
    "let {__proto__:x, __proto__:y, await, yield} = obj",
    "var [x,x] = xs, {a:x} = obj",
    "var {let} = obj; let {let:x} = obj",
    "let {x=()=>1} = obj; {const [x]=xs}",
    "try {} catch(x){var {y:x}=obj}",
    "for (var [i] = [0]; i < 3; i++) {}",
    "for (let {x = a in b} of xs) {}",
    "for (const {[x in y]: [a,b]} in obj) {}",
    "for (var [x,,...tail] of (xs,ys)) {}",
    "function f(x, {p:[q=1],...r}={}, [a,b]=[], ...rest) {var q;return rest}",
    "function f(a=new.target,b=arguments[0],c=()=>a) {}",
    "function f(...[a,b]){}; function g(...{length}){}",
    "function f(a=1){'not strict';0;'use strict'}",
    "function f({x}){'use strict'+suffix; var x}",
    "'use strict'; function f({a},[b],...rest){}",
    "let f = function({a: x = /[)]/}, ...rest){return x}",
    "let f = (x, {a = (y=2)=>y, ...b}={}, ...[z]) => a(z)",
    "([a,,...r] = [],) => ({a,r})",
    "({[f(1,2)]:x = /[)]/, y = `a${foo(`)`)}`}) => x",
    "(a = (x => x)(1), b = (0,1), ...r) => b",
    "(a=1,b=2); ({x:y}); ([x=2,...z]);",
    "({m([a],...b){}, set x({a}={}){}, set y([v]){}})",
    "({m(a=super.x){return a}})",
    "class C extends B { constructor(...args){super(...args)} m({x=super.v}){} }",
    "class C { #x; m(o, a=o.#x, b=({v=o.#x})=>v){} }",
];

const INVALID: &[&str] = &[
    "class C {static {(x=await)=>x}}",
    "class C {static {([await])=>0}}",
    "class C {static {({x:await})=>0}}",
    "class C {static {({...await})=>0}}",
    "class C {static {await=>1}}",
    "class C {x=(v=arguments)=>v}",
    "class C {x=function(v=arguments){}}",
    "class C {x=function(v=()=>arguments){}}",
    "class C {x=({m(v=arguments){}})}",
    "class C {x=class D extends B {constructor(x=super()){}}}",
    "const {a}",
    "var [];",
    "let [x], y=1;",
    "let {};",
    "var ...x = o",
    "const [a,...r,] = o",
    "var [...a=0] = xs",
    "let {a,...r,x} = obj",
    "var {...{x}} = obj",
    "let {...[x]} = obj",
    "let {...a,} = obj",
    "let {...a=1} = obj",
    "let {a:...b} = obj",
    "const {x:y.z}=obj",
    "const {a(){}}=obj",
    "var {[key]}=obj",
    "let {[x,y]:a}=obj",
    "const {if} = obj",
    r"let {\u0069f}=obj",
    "let {let} = obj",
    "let [x,{y:x}] = xs",
    "let {x} = obj, x;",
    "let x; {var {x} = obj}",
    "{var [x] = xs} const {x} = obj",
    "try{}catch(x){let {a:x} = obj}",
    "'use strict'; let {x:arguments} = obj",
    "'use strict'; var [eval] = xs",
    "for(let [x];;){}",
    "for(var [x]=xs in obj);",
    "for(const {x}=o of xs);",
    "for(let [x],y of xs);",
    "for(var x, {y} in obj);",
    "for(let [x] of xs) {var x}",
    "function f(a, a, b=0){}",
    "function f(a, a, ...r){}",
    "function f(a, [a]){}",
    "function f({x:a, y:a}){}",
    "function f({a},{...a}){}",
    "function f(a=1){let a}",
    "function f([x]){class x{}}",
    "function f(...a,){}",
    "function f(...a=1){}",
    "function f({a}){'use strict'}",
    "function f(a=1){'other';'use strict';}",
    "'use strict';function f(...x){'use strict'}",
    "function f(x=super.a){}",
    "function f([x]=){}",
    "({get x([a]){}})",
    "({set x(...r){}})",
    "({set x([x],){}})",
    "({m([x],x){}})",
    "class C {m([arguments]){}}",
    "class C {m(x=0){'use strict'}}",
    "({a=1})",
    "({a}, a)=>a",
    "([a,a])=>a",
    "(x=0)=>{'use strict'}",
    "(...args,x)=>x",
    "([x])\n=>x",
    "({a} = b) /*\n*/ => a",
];

// Assignment patterns are still outside the parser subset. Only compare
// binding productions and ordinary parenthesized expressions with JSC.
pub(super) fn native_cases() -> Vec<String> {
    let mut cases: Vec<_> = VALID.iter().chain(INVALID).map(|s| s.to_string()).collect();
    for prefix in ["", "'use strict';"] {
        for pattern in [
            "x",
            "x=0",
            "[x]",
            "[x,x]",
            "[,x,,...y]",
            "[...x,]",
            "[...{x}]",
            "{x}",
            "{x = a in b}",
            "{x:[y] = []}",
            "{...x}",
            "{...x,}",
            "{a:eval}",
            "{default:x}",
            "{[key()]:x}",
            "{x:y,x:z}",
            "{x:arguments}",
            "...x",
            "...[x]",
            "...{x}",
            "...x=0",
            "...x,",
            "x,[x]",
            "x,x=0",
            "x,x,...r",
        ] {
            for suffix in ["", " = source"] {
                for kind in ["let", "const", "var"] {
                    let decl = format!("{kind} {pattern}{suffix}");
                    cases.push(format!("{prefix}{decl};"));
                    for separator in ["in", "of"] {
                        cases.push(format!("{prefix}for ({decl} {separator} list) {{}}"));
                    }
                }
            }
            for body in ["", "'use strict';", "let x;", "var x;"] {
                cases.push(format!("{prefix}function f({pattern}){{{body}}}"));
                cases.push(format!("{prefix}({pattern})=>{{{body}}}"));
                cases.push(format!("{prefix}({{m({pattern}){{{body}}}}})"));
                cases.push(format!("{prefix}({{set m({pattern}){{{body}}}}})"));
            }
        }
    }
    cases
}

#[test]
fn binding_syntax() {
    for src in VALID {
        script(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    }
    for src in INVALID {
        assert!(script(src).is_err(), "accepted {src}");
    }
}

#[test]
fn retains_declarator_order_keys_holes_defaults_and_rest() {
    let source = "const first=1, {k: [,v=2,...tail], [key()]:x, y, ...z} = obj, end=3;";
    let p = script(source).unwrap();
    let StmtKind::PatternDeclaration(d) = &p.stmt(p.body[0]).kind else {
        panic!()
    };
    assert_eq!(d.kind, DeclKind::Const);
    let [first, mid, end] = &d.bindings[..] else {
        panic!()
    };
    assert_eq!(&source[first.span.range()], "first=1");
    assert_eq!(&source[end.span.range()], "end=3");
    assert_eq!(&source[p.expr(mid.init.unwrap()).span.range()], "obj");
    let BindingPattern::Object(props) = &mid.pattern else {
        panic!()
    };
    let [k, computed, y, rest] = &props[..] else {
        panic!()
    };
    assert_eq!(k.key, Some(ObjectKey::Named(vec![107])));
    let BindingPattern::Array(items) = &k.value.pattern else {
        panic!()
    };
    let [None, Some(v), Some(tail)] = &items[..] else {
        panic!()
    };
    assert_eq!(v.pattern, BindingPattern::Identifier("v".into()));
    assert_eq!(p.expr(v.init.unwrap()).kind, ExprKind::Number(2.));
    assert!(tail.rest);
    assert_eq!(&source[tail.span.range()], "...tail");
    let Some(ObjectKey::Computed(id)) = computed.key else {
        panic!()
    };
    assert_eq!(&source[p.expr(id).span.range()], "key()");
    assert!(y.key.is_none() && !y.value.rest);
    assert!(rest.key.is_none() && rest.value.rest);
    assert_eq!(rest.value.pattern, BindingPattern::Identifier("z".into()));
}

#[test]
fn parameter_lists_are_keyed_by_function_and_probes_leave_no_nodes() {
    let source = "function simple(a,b){}; (x, {k} = {}, f=(y=1)=>y, ...[last])=>f(x)";
    let p = script(source).unwrap();
    assert_eq!(p.functions.len(), 3);
    assert_eq!(p.functions[0].params, ["a", "b"]);
    assert_eq!(p.parameter_patterns.len(), 2);
    let ExprKind::Arrow {
        function,
        expression_body: true,
    } = p.expr(expression(&p, p.body[2])).kind
    else {
        panic!()
    };
    let [x, obj, f, rest] = &p.parameter_patterns[&function][..] else {
        panic!()
    };
    assert_eq!(x.pattern, BindingPattern::Identifier("x".into()));
    assert!(matches!(obj.pattern, BindingPattern::Object(_)));
    assert_eq!(&source[p.expr(obj.init.unwrap()).span.range()], "{}");
    let ExprKind::Arrow {
        function: inner, ..
    } = p.expr(f.init.unwrap()).kind
    else {
        panic!()
    };
    assert_eq!(p.parameter_patterns[&inner].len(), 1);
    assert!(rest.rest && matches!(rest.pattern, BindingPattern::Array(_)));
    let group = script("(x = function f(a=0){})").unwrap();
    assert_eq!(group.functions.len(), 1);
    assert_eq!(group.parameter_patterns.len(), 1);
}

#[test]
fn bounded_patterns_and_nested_arrow_probes() {
    for prefix in ["[", "{x:"] {
        let err = script(&format!("let {}a", prefix.repeat(5000))).unwrap_err();
        assert!(err.message.contains("nesting limit"));
    }
    for prefix in ["(x=", "function f(x=function g(y=", "({x="] {
        assert!(script(&format!("{}1", prefix.repeat(2000))).is_err());
    }
    let src = format!("{}1{}", "(x=".repeat(36), ")=>x".repeat(36));
    assert_eq!(script(&src).unwrap().parameter_patterns.len(), 36);
}

#[test]
fn compile_rejects_patterns_before_execution() {
    use crate::compiler::{Error, compile};
    for source in [
        "const [x] = [1]",
        "var a=0, {}={};",
        "for(let [x]=[1];x;);",
        "for(let [x] of [[1]]);",
        "for(const {x} in {});",
        "function f(x=1){} f()",
        "function f([a]){} f([1])",
        "((...xs)=>xs)(1)",
        "if (false) { let {a}={a:1} }",
        "const f = function(x,...y){}",
    ] {
        assert!(
            matches!(
                compile(&source.encode_utf16().collect::<Vec<_>>()),
                Err(Error::Unsupported { .. })
            ),
            "{source}"
        );
    }
}
