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
fn checked_values_keep_their_procedure_identity() {
    let code = function("return a+b");
    let other = function("return a+b");
    let site = code.exits()[0].value;
    let procedure = code.procedure();
    let block = procedure.blocks().next().unwrap();
    assert!(procedure.block_values(block).contains(&site));
    assert_eq!(site.proc_id(), Some(procedure.id()));
    assert!(other.origin(site).is_none());
    assert!(matches!(
        check(&code, &[i32::MAX, 1]),
        Outcome::Exit {
            reason: Reason::Overflow,
            ..
        }
    ));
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
fn flow(body: &str) -> ftl::Lowered {
    let script = graph(&format!("function f(a,b){{{body}}}"));
    ftl::lower_block(script.function_block(0).unwrap()).unwrap()
}
#[test]
fn diamonds_and_parallel_backedges() {
    let d = flow("let x=0;if(a){x=b+2}else{x=b-2}return x");
    assert_eq!(check(&d, &[0, 8]), Outcome::Return(Scalar::Int32(6)));
    assert_eq!(check(&d, &[1, 8]), Outcome::Return(Scalar::Int32(10)));
    let code = flow("let i=0;let x=1;let y=b;let t=0;while(i<a){t=x;x=y;y=t;i=i+1}return x-y");
    let mut copies = 0;
    for block in code.procedure().blocks() {
        code.procedure().validate_block(block).unwrap();
        for &to in code.procedure().successors_of(block).unwrap() {
            for e in code.transfers(block, to) {
                assert_eq!(e.rep, Rep::Int32);
                assert_eq!(code.procedure().owner_of(e.phi), Some(to));
                copies += 1;
            }
        }
    }
    assert!(copies >= 6);
    for (i, x) in [(0, -5), (1, 5), (2, -5), (5, 5)] {
        assert_eq!(check(&code, &[i, 6]), Outcome::Return(Scalar::Int32(x)));
    }
    assert_eq!(code.eval_b3(&[1000, 2], 10), Err(Fault::Budget));
    assert_eq!(code.eval_dfg(&[1000, 2], 10), Err(Fault::Budget));
}
#[test]
fn precise_loop_exit() {
    let shifted = flow("return a>>>b");
    assert_eq!(
        check(&shifted, &[-1, 1]),
        Outcome::Return(Scalar::Int32(i32::MAX))
    );
    assert!(matches!(
        check(&shifted, &[-1, 0]),
        Outcome::Exit {
            reason: Reason::Overflow,
            ..
        }
    ));
    let code = flow("let s=0;let i=0;while(i<a){s=s+b;i=i+1}return s");
    assert_eq!(check(&code, &[5, 7]), Outcome::Return(Scalar::Int32(35)));
    let Outcome::Exit { reason, frame, .. } = check(&code, &[3, i32::MAX]) else {
        unreachable!()
    };
    assert_eq!(reason, Reason::Overflow);
    assert!(frame.locals.contains(&Some(Scalar::Int32(i32::MAX))));
    assert!(frame.locals.contains(&Some(Scalar::Int32(1))));
}

#[test]
fn conditional_edges_and_boolean_phis() {
    let d = flow("let x=a<b;if(a){x=a===b}return x");
    for (a, b, expected) in [(0, 4, true), (0, -1, false), (7, 7, true), (7, 8, false)] {
        assert_eq!(
            check(&d, &[a, b]),
            Outcome::Return(Scalar::Boolean(expected))
        );
    }
    let d = flow("let i=0;let s=0;while(i<a){if(i<b){s=s+1}else{s=s-1}i=i+1}return s");
    for (a, b, expected) in [(3, 2, 1), (4, 1, -2), (0, 0, 0)] {
        assert_eq!(check(&d, &[a, b]), Outcome::Return(Scalar::Int32(expected)));
    }
}

#[test]
fn refuse_environment_effects() {
    let script = graph(
        "function f(a,b){let i=0;let x=1;let y=b;while(i<a){let t=x;x=y;y=t;i=i+1}return x-y}",
    );
    assert!(
        matches!(ftl::lower_block(script.function_block(0).unwrap()),Err(Error::Cfg(dfg::CfgError::Analysis(jsc_rs::liveness::Error::Unsupported{opcode,..}))) if opcode.name=="op_create_lexical_environment")
    );
}
const LOOP: &str =
    "function f(a,b){let i=0;let s=0;while(i<a){if(i<b){s=s+i}else{s=s-1}i=i+1}return s}";
const CASES: [[i32; 2]; 4] = [[0, 1], [4, 4], [3, 0], [6, 3]];
fn vm_results() -> Vec<i32> {
    CASES
        .map(|[a, b]| {
            let script = graph(&format!("{LOOP} f({a},{b})"));
            let code = ftl::lower_block(script.function_block(0).unwrap()).unwrap();
            let word = script.execute(2000).unwrap().as_i32().unwrap();
            assert_eq!(check(&code, &[a, b]), Outcome::Return(Scalar::Int32(word)));
            word
        })
        .to_vec()
}
#[test]
fn compare_interpreter() {
    assert_eq!(vm_results(), [0, 6, -3, 0])
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn compare_jsc() {
    let mut script = LOOP.to_string();
    for [a, b] in CASES {
        script.push_str(&format!("print(f({a},{b}));"));
    }
    let out = std::process::Command::new("timeout")
        .arg("15s")
        .arg(std::env::var_os("NATIVE_JSC").unwrap())
        .args(["-e", &script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.status);
    let lines = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        vm_results(),
        lines
            .lines()
            .map(|s| s.parse::<i32>().unwrap())
            .collect::<Vec<_>>()
    );
}
