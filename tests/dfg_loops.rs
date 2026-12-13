// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{Cfg, Dominators, NO_LOOP, NaturalLoops, build_cfg};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn func_loops(source: &str) -> (Cfg, NaturalLoops) {
    let program = script(source);
    let block = program.function_block(0).unwrap();
    let cfg = build_cfg(&block).unwrap();
    let dom = Dominators::new(&cfg).unwrap();
    let loops = NaturalLoops::new(&cfg, &dom);
    (cfg, loops)
}

/// Build a CFG from successor lists (entry = 0).
fn cfg_from(successors: &[Vec<usize>]) -> Cfg {
    let mut blocks = Vec::new();
    for (i, succ) in successors.iter().enumerate() {
        let preds: Vec<usize> = (0..successors.len())
            .filter(|&p| successors[p].contains(&i))
            .collect();
        blocks.push(jsc_rs::dfg::CfgBlock {
            index: i,
            bytes: i..i + 1,
            instruction_offsets: vec![i],
            terminator: "",
            successors: succ.clone(),
            predecessors: preds,
            reachable: true,
            live_in: Default::default(),
            live_out: Default::default(),
        });
    }
    Cfg { blocks }
}

fn loops_of(successors: &[Vec<usize>]) -> NaturalLoops {
    let cfg = cfg_from(successors);
    let dom = Dominators::new(&cfg).unwrap();
    NaturalLoops::new(&cfg, &dom)
}

#[test]
fn single_loop_header_body_backedge_preheader() {
    // 0 -> 1; 1 -> {2, 4}; 2 -> 3; 3 -> 1 (back edge); 4 -> {}.
    let succ: &[Vec<usize>] = &[vec![1], vec![2, 4], vec![3], vec![1], vec![]];
    let loops = loops_of(succ);
    assert_eq!(loops.len(), 1);
    let l = loops.loop_at(0);
    assert_eq!(l.header, 1);
    // Body = header + blocks that reach footer 3 without passing header: {1,2,3}.
    let mut body = l.body().to_vec();
    body.sort_unstable();
    assert_eq!(body, vec![1, 2, 3]);
    assert!(l.is_outermost() && l.is_innermost());
    assert_eq!(l.outer, NO_LOOP);
    assert_eq!(l.inner, NO_LOOP);

    let cfg = cfg_from(succ);
    let dom = Dominators::new(&cfg).unwrap();
    assert_eq!(loops.backedges(&cfg, &dom, 0), vec![3]);
    // Preheader: single outside predecessor of header 1 is block 0.
    assert_eq!(loops.preheader(&cfg, 0), Some(0));
    assert_eq!(loops.innermost_loop_of(2).unwrap().index, 0);
    assert!(loops.innermost_loop_of(4).is_none());
    assert_eq!(loops.loop_depth(3), 1);
    assert_eq!(loops.loop_depth(4), 0);
    assert!(loops.belongs_to(3, l));
    assert!(!loops.belongs_to(4, l));
}

#[test]
fn nested_loops_have_outer_and_inner_links() {
    // Outer loop header 1, inner loop header 3.
    // 0 -> 1; 1 -> {2, 6}; 2 -> 3; 3 -> {4, 5}; 4 -> 3; 5 -> 2? keep simple:
    // 0->1, 1->{2,6}, 2->3, 3->{4,1}? Let's do: outer back edge 5->1, inner 4->3.
    // 0->1; 1->{2,6}; 2->3; 3->{4,5}; 4->3 (inner back); 5->1 (outer back); 6->{}.
    let succ: &[Vec<usize>] = &[
        vec![1],
        vec![2, 6],
        vec![3],
        vec![4, 5],
        vec![3],
        vec![1],
        vec![],
    ];
    let loops = loops_of(succ);
    assert_eq!(loops.len(), 2);
    // Inner loop: header 3, body {3,4}. Outer: header 1, body {1,2,3,4,5}.
    let inner = loops.loops().iter().find(|l| l.header == 3).unwrap().index;
    let outer = loops.loops().iter().find(|l| l.header == 1).unwrap().index;
    assert_eq!(loops.loop_at(inner).outer, outer);
    assert_eq!(loops.loop_at(outer).inner, inner);
    assert!(!loops.loop_at(inner).is_outermost());
    assert!(loops.loop_at(inner).is_innermost());
    assert!(loops.loop_at(outer).is_outermost());
    // Block 4 is in both loops; innermost is the inner one.
    assert_eq!(loops.innermost_loop_of(4).unwrap().index, inner);
    assert_eq!(loops.loop_depth(4), 2);
    assert_eq!(loops.loop_depth(6), 0);
    let inner_body = loops.loop_at(inner).body().to_vec();
    let mut sorted = inner_body.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, vec![3, 4]);
    // loops_of returns innermost first.
    let chain: Vec<usize> = loops.loops_of(4).iter().map(|l| l.index).collect();
    assert_eq!(chain, vec![inner, outer]);

    let cfg = cfg_from(succ);
    let dom = Dominators::new(&cfg).unwrap();
    assert_eq!(loops.backedges(&cfg, &dom, inner), vec![4]);
    assert_eq!(loops.backedges(&cfg, &dom, outer), vec![5]);
    assert_eq!(loops.preheader(&cfg, outer), Some(0));
    assert_eq!(loops.preheader(&cfg, inner), Some(2));
}

#[test]
fn self_loop_is_its_own_body() {
    // 0 -> 1; 1 -> {1, 2}; 2 -> {}.
    let loops = loops_of(&[vec![1], vec![1, 2], vec![]]);
    assert_eq!(loops.len(), 1);
    let l = loops.loop_at(0);
    assert_eq!(l.header, 1);
    assert!(l.contains(1));
    let cfg = cfg_from(&[vec![1], vec![1, 2], vec![]]);
    let dom = Dominators::new(&cfg).unwrap();
    assert_eq!(loops.backedges(&cfg, &dom, 0), vec![1]);
    assert_eq!(loops.preheader(&cfg, 0), Some(0));
}

#[test]
fn no_loop_when_no_backedge() {
    // Diamond: 0 -> {1,2}; 1 -> 3; 2 -> 3; 3 -> {}.
    let loops = loops_of(&[vec![1, 2], vec![3], vec![3], vec![]]);
    assert!(loops.is_empty());
    assert_eq!(loops.len(), 0);
}

#[test]
fn real_bytecode_while_loop_is_one_natural_loop() {
    let (cfg, loops) =
        func_loops("function f(n){ let s=0; let i=0; while(i<n){ s=s+i; i=i+1 } return s } f(3)");
    assert_eq!(loops.len(), 1);
    let l = loops.loop_at(0);
    let header = l.header;
    // Header is the block with a back edge (a predecessor with a higher index).
    assert!(cfg.blocks[header].predecessors.iter().any(|&p| p > header));
    // Preheader is the block before the header (index header-1 in stream order
    // for this emitter layout) and outside the body.
    let pre = loops.preheader(&cfg, 0).expect("preheader exists");
    assert!(!l.contains(pre));
    assert!(cfg.blocks[pre].successors.contains(&header));
    // Every body block's loops_of chain includes loop 0.
    for &b in l.body() {
        assert!(loops.loops_of(b).iter().any(|x| x.index == 0));
    }
    // Backedges: footers = predecessors of header dominated by header.
    let dom = Dominators::new(&cfg).unwrap();
    let backedges = loops.backedges(&cfg, &dom, 0);
    assert_eq!(backedges.len(), 1);
    assert!(dom.dominates(header, backedges[0]));
}

#[test]
fn real_bytecode_nested_loops_nest_by_depth() {
    // Declare all locals up front so no block emits
    // op_create_lexical_environment (unsupported by the liveness analysis).
    let (_, loops) = func_loops(
        "function f(n){ let s=0; let i=0; let j=0; while(i<n){ j=0; while(j<i){ s=s+1; j=j+1 } i=i+1 } return s } f(3)",
    );
    // The emitter may or may not use lexical environments here; if the CFG
    // built cleanly there must be exactly 2 natural loops with a parent link.
    assert_eq!(loops.len(), 2);
    let headers: Vec<usize> = loops.loops().iter().map(|l| l.header).collect();
    let inner = loops
        .loops()
        .iter()
        .find(|l| !l.is_outermost())
        .unwrap()
        .index;
    let outer = loops
        .loops()
        .iter()
        .find(|l| l.is_outermost())
        .unwrap()
        .index;
    assert_ne!(inner, outer);
    assert!(headers.contains(&loops.loop_at(inner).header));
    assert_eq!(loops.loop_at(inner).outer, outer);
    assert_eq!(loops.loop_at(outer).inner, inner);
}
