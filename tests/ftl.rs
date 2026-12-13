// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    b3::{Opcode, ValueId},
    compiler::compile,
    dfg::{self, NodeKind},
    ftl::{self, Error, Reason, Rep},
};

fn graph(text: &str) -> jsc_rs::compiler::Script {
    compile(&text.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn lower_function_body() {
    let script = graph("function f(a,b){ let c=a+b; return c*2>=b }");
    let block = script.function_block(0).unwrap();
    let g = dfg::build_graph(&block).unwrap();
    let code = ftl::lower(&g, block.constants()).unwrap();
    let p = code.procedure();
    assert_eq!(code.frame_size(), (2, block.locals()));
    assert_eq!(p.block_len(), 1);
    p.validate_block(p.blocks().next().unwrap()).unwrap();
    assert_eq!(
        code.exits().iter().map(|s| s.reason).collect::<Vec<_>>(),
        [Reason::Overflow, Reason::Overflow, Reason::NegativeZero]
    );
    let cmp = g.nodes[g.return_node].children[0];
    let (id, rep) = code.result(cmp).unwrap();
    assert_eq!(rep, Rep::Boolean);
    assert_eq!(p.value(id).opcode(), Opcode::GreaterEqual);
    for value in p.values() {
        let (node, o) = code.origin(ValueId::new(value.index())).unwrap();
        assert_eq!(o, g.nodes[node].origin);
        assert_eq!(Some(o.offset as u32), value.origin().bytecode_index());
    }
    for site in code.exits() {
        assert!(p.value(site.value).exits_sideways());
    }
    assert_eq!(code.origin(ValueId::new(u32::MAX)), None);
}
#[test]
fn malformed_and_effectful_are_refused() {
    let script = graph("function f(a,b){return a+b}");
    let b = script.function_block(0).unwrap();
    let mut g = dfg::build_graph(&b).unwrap();
    let op = g
        .nodes
        .iter()
        .position(|n| n.kind == NodeKind::ValueAdd)
        .unwrap();
    g.nodes[op].kind = NodeKind::ToString;
    assert!(matches!(
        ftl::lower(&g, b.constants()),
        Err(Error::Unsupported(_, NodeKind::ToString))
    ));
    g.nodes[op].kind = NodeKind::ValueAdd;
    g.nodes[op].children[0] = op;
    assert!(matches!(
        ftl::lower(&g, b.constants()),
        Err(Error::InvalidNode(_))
    ));
    g.num_locals = usize::MAX;
    assert!(matches!(ftl::lower(&g, b.constants()), Err(Error::Limit)));
}

use ftl::{Fault, Outcome, Scalar};

fn function(body: &str) -> ftl::Lowered {
    let script = graph(&format!("function f(a,b){{{body}}}"));
    let b = script.function_block(0).unwrap();
    ftl::lower(&dfg::build_graph(&b).unwrap(), b.constants()).unwrap()
}
fn check(code: &ftl::Lowered, args: &[i32]) -> Outcome {
    let result = code.eval_dfg(args, 512).unwrap();
    assert_eq!(code.eval_b3(args, 1024).unwrap(), result, "{args:?}");
    result
}
#[test]
fn compare_integer_operations() {
    for op in [
        "+", "-", "*", "/", "%", "<<", ">>", ">>>", "|", "&", "^", "<", "<=", ">", ">=", "===",
        "!==", "==", "!=",
    ] {
        let code = function(&format!("return a{op}b"));
        for pair in [
            [17, 3],
            [0, -3],
            [-7, 0],
            [i32::MIN, -1],
            [i32::MAX, 1],
            [0, 0],
            [-5, 33],
        ] {
            check(&code, &pair);
        }
    }
    for op in ["-", "!", "~"] {
        let code = function(&format!("return {op}a"));
        for x in [0, 1, -2, i32::MIN] {
            check(&code, &[x, 0]);
        }
    }
}
#[test]
fn checked_exit_preserves_prior_values() {
    for (body, args, reason) in [
        (
            "let c=a<b;let d=a+1;return d*b",
            [1, i32::MAX],
            Reason::Overflow,
        ),
        ("return a/b", [1, 0], Reason::DivisionByZero),
        ("return a/b", [1, 2], Reason::Inexact),
        ("return a/b", [i32::MIN, -1], Reason::Overflow),
        ("return a%b", [i32::MIN, -1], Reason::NegativeZero),
        ("return a*b", [-1, 0], Reason::NegativeZero),
        ("return a>>>b", [-1, 0], Reason::Overflow),
    ] {
        let code = function(body);
        let Outcome::Exit {
            node,
            origin,
            frame,
            reason: actual,
        } = check(&code, &args)
        else {
            panic!("{body}")
        };
        assert_eq!(actual, reason);
        assert_eq!(frame.arguments, args);
        assert!(
            code.exits()
                .iter()
                .any(|s| s.node == node && s.origin == origin && s.reason == reason)
        );
        assert_eq!(code.stack_map(node).unwrap().len(), frame.locals.len());
        if body.starts_with("let") {
            assert!(frame.locals.contains(&Some(Scalar::Boolean(true))));
            assert!(frame.locals.contains(&Some(Scalar::Int32(2))));
        }
    }
    let code = function("return a*b");
    assert_eq!(check(&code, &[2, -3]), Outcome::Return(Scalar::Int32(-6)));
    assert_eq!(code.eval_b3(&[1, 2], 1), Err(Fault::Budget));
    assert_eq!(code.eval_dfg(&[1, 2], 1), Err(Fault::Budget));
    assert_eq!(code.eval_b3(&[1], 100), Err(Fault::Arguments));
}
