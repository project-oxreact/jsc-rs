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
