// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{CfgError, build_cfg, discover_blocks};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn func_cfg(source: &str) -> jsc_rs::dfg::Cfg {
    let program = script(source);
    let block = program.function_block(0).unwrap();
    build_cfg(&block).unwrap()
}

#[test]
fn cfg_conditional_branch_has_two_successors_and_mutual_edges() {
    // if (a) return 1; return 2
    let cfg = func_cfg("function f(a){ if (a) return 1; return 2 } f(1)");
    assert!(cfg.len() >= 4);
    let entry = &cfg.blocks[cfg.entry()];
    assert_eq!(entry.terminator, "op_jfalse");
    // Conditional: exactly two successors (taken + fallthrough), both real.
    assert_eq!(entry.successors.len(), 2);
    let taken = entry.successors[0];
    let fallthrough = entry.successors[1];
    assert_ne!(taken, fallthrough);
    // Mutual edges.
    assert!(cfg.blocks[taken].predecessors.contains(&cfg.entry()));
    assert!(cfg.blocks[fallthrough].predecessors.contains(&cfg.entry()));
    // Both arms end in op_ret with no successors.
    for &s in &entry.successors {
        assert_eq!(cfg.blocks[s].terminator, "op_ret");
        assert!(cfg.blocks[s].successors.is_empty());
    }
}

#[test]
fn cfg_loop_has_back_edge_and_live_in() {
    // while (i<n) { s=s+i; i=i+1 }
    let cfg =
        func_cfg("function f(n){ let s=0; let i=0; while(i<n){ s=s+i; i=i+1 } return s } f(3)");
    // Find the loop header: the block whose predecessors include a later block.
    let header = cfg
        .blocks
        .iter()
        .find(|b| b.predecessors.iter().any(|&p| p > b.index))
        .expect("loop header exists");
    assert_eq!(header.terminator, "op_jfalse");
    assert!(header.successors.contains(&(header.index + 1)));
    let back_from = header
        .predecessors
        .iter()
        .copied()
        .find(|&p| p > header.index)
        .unwrap();
    assert!(cfg.blocks[back_from].successors.contains(&header.index));
    assert!(cfg.blocks[back_from].terminator == "op_jmp");
    // The header's live_in is non-empty (the loop variables are live).
    assert!(!header.live_in.is_empty());
}

#[test]
fn cfg_unreachable_instructions_form_dead_blocks() {
    // return 1; return 2 — the trailing return block is unreachable.
    let cfg = func_cfg("function f(){ return 1; return 2 } f()");
    assert!(cfg.len() >= 2);
    let last = cfg.blocks.last().unwrap();
    assert!(!last.reachable);
    assert!(last.predecessors.is_empty());
    assert_eq!(last.terminator, "op_ret");
    // The entry block is reachable and terminal.
    assert!(cfg.blocks[cfg.entry()].reachable);
    assert!(cfg.blocks[cfg.entry()].successors.is_empty());
}

#[test]
fn cfg_entry_block_starts_at_zero_and_fallthrough_validated() {
    let program = script("1 + 2");
    let cfg = build_cfg(&program.entry_block()).unwrap();
    assert_eq!(cfg.blocks[cfg.entry()].bytes.start, 0);
    for b in &cfg.blocks {
        // Every successor edge is mutual.
        for &s in &b.successors {
            assert!(cfg.blocks[s].predecessors.contains(&b.index));
        }
        for &p in &b.predecessors {
            assert!(cfg.blocks[p].successors.contains(&b.index));
        }
    }
}

#[test]
fn cfg_switch_chains_conditional_branches() {
    let cfg = func_cfg("function f(a){ switch(a){ case 1: return 10; default: return 20 } } f(1)");
    let entry = &cfg.blocks[cfg.entry()];
    assert!(entry.terminator.starts_with("op_j"));
    assert_eq!(entry.successors.len(), 2);
}

#[test]
fn cfg_unsupported_opcode_is_a_structured_error() {
    // Calls are outside the liveness-supported set: the error must surface,
    // never be skipped silently.
    let program = script("function f(){ return print('dead') } f()");
    let block = program.function_block(0).unwrap();
    let err = discover_blocks(&block).unwrap_err();
    assert!(matches!(err, CfgError::Analysis(_)), "got {err:?}");
}

#[test]
fn cfg_while_loop_structure_matches_stream_order() {
    let cfg = func_cfg("function f(a){ while(a>0) a=a-1; return a } f(3)");
    // Stream order: entry -> header -> body -> exit-ret, plus dead tail.
    assert!(cfg.len() >= 4);
    let header = cfg
        .blocks
        .iter()
        .find(|b| b.terminator == "op_jfalse")
        .unwrap();
    assert!(header.successors.len() == 2);
    // The body jumps back to the header.
    let body = header
        .successors
        .iter()
        .copied()
        .find(|&s| s > header.index)
        .unwrap();
    assert_eq!(cfg.blocks[body].terminator, "op_jmp");
    assert!(cfg.blocks[body].successors.contains(&header.index));
}

#[test]
fn cfg_block_at_finds_containing_block() {
    let cfg = func_cfg("function f(a){ if (a) return 1; return 2 } f(1)");
    let entry = &cfg.blocks[cfg.entry()];
    assert_eq!(cfg.block_at(entry.bytes.start), Some(cfg.entry()));
    assert_eq!(cfg.block_at(entry.bytes.end - 1), Some(cfg.entry()));
    let second = cfg.blocks[1].bytes.start;
    assert_eq!(cfg.block_at(second), Some(1));
}
