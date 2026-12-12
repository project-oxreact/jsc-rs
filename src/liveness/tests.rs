// SPDX-License-Identifier: BSD-3-Clause

use super::*;
use crate::bytecode::{FIRST_CONSTANT_REGISTER as K, OPCODES, Value::*};
use crate::emitter::{Emitter, opcode_id};

const FRAME: Frame = Frame {
    num_vars: 3,
    num_callee_locals: 8,
};
const ENTER: u8 = 135;
const MOV: u8 = 147;
const RET: u8 = 107;
const NOP: u8 = 130;
const JMP: u8 = 72;
const JFALSE: u8 = 74;
const UNKNOWN: crate::bytecode::Value = OperandTypes {
    first: 126,
    second: 126,
};

fn run(e: Emitter) -> Analysis {
    analyze(&e.finish().unwrap(), FRAME).unwrap()
}

#[test]
fn enter_kills_variables_but_not_temporaries() {
    let mut e = Emitter::new();
    e.emit(ENTER, &[]).unwrap();
    let cmp = e
        .emit(
            opcode_id("op_less").unwrap(),
            &[Register(-1), Register(-2), Register(-5)],
        )
        .unwrap();
    let pred = e
        .emit(
            opcode_id("op_is_number").unwrap(),
            &[Register(-1), Register(-1)],
        )
        .unwrap();
    e.emit(RET, &[Register(-1)]).unwrap();
    let g = run(e);
    let enter = g.at(0).unwrap();
    assert_eq!(enter.operation.defs, 0..3);
    assert_eq!(enter.before_use, Locals::from([4]));
    assert_eq!(enter.live_out, Locals::from([1, 4]));
    let cmp = g.at(cmp.offset()).unwrap();
    assert_eq!(cmp.operation.uses, [1, 4]);
    assert!(cmp.after_use.is_empty());
    let pred = g.at(pred.offset()).unwrap();
    assert_eq!(pred.before_use, Locals::from([0]));
    assert!(pred.after_use.is_empty());
    assert_eq!(pred.live_out, Locals::from([0]));
    assert!(g.at(2).is_none());
    assert!(g.block_at(2).is_some());
    assert!(g.at(usize::MAX).is_none());
}

#[test]
fn diamond_joins_by_union_and_deduplicates_edges() {
    let mut e = Emitter::new();
    let yes = e.new_label();
    let done = e.new_label();
    e.branch(JFALSE, &[Register(-3)], yes).unwrap();
    e.emit(MOV, &[Register(-1), Register(-2)]).unwrap();
    e.branch(JMP, &[], done).unwrap();
    e.bind(yes).unwrap();
    e.emit(MOV, &[Register(-1), Register(-4)]).unwrap();
    e.branch(JFALSE, &[Register(6)], done).unwrap();
    e.bind(done).unwrap();
    e.emit(RET, &[Register(-1)]).unwrap();
    let g = run(e);
    let b = g.blocks();
    assert_eq!(b[1].successors, [2, 3]);
    assert_eq!(b[1].live_out, Locals::from([1, 3]));
    assert_eq!(b[1].live_in, Locals::from([1, 2, 3]));
    assert_eq!(b[2].successors, [4]);
    assert_eq!(b[3].successors, [4]);
    assert_eq!(b[4].predecessors, [2, 3]);
    assert_eq!(b[4].live_in, Locals::from([0]));
    assert!(b.iter().all(|b| b.reachable));
}

#[test]
fn backedge_revisits_a_separate_wide_loop_body() {
    let mut e = Emitter::new();
    let head = e.new_label();
    let done = e.new_label();
    e.bind(head).unwrap();
    e.branch(JFALSE, &[Register(-129)], done).unwrap();
    let body = e.emit(MOV, &[Register(-129), Register(-3)]).unwrap();
    e.branch(JMP, &[], head).unwrap();
    e.bind(done).unwrap();
    e.emit(RET, &[Register(6)]).unwrap();
    let frame = Frame {
        num_vars: 0,
        num_callee_locals: 129,
    };
    let g = analyze(&e.finish().unwrap(), frame).unwrap();
    assert_eq!(body.offset(), 6);
    assert_eq!(g.blocks()[1].live_in, Locals::from([2, 128]));
    assert_eq!(g.blocks()[2].live_in, Locals::from([2]));
    assert_eq!(g.blocks()[2].live_out, Locals::from([2, 128]));
    assert_eq!(g.at(body.offset()).unwrap().after_use, Locals::from([2]));
    assert!(g.blocks()[3].live_in.is_empty());
}

#[test]
fn unreachable_cycle_is_analyzed_in_isolation() {
    let mut e = Emitter::new();
    e.emit(RET, &[Register(-1)]).unwrap();
    let dead = e.new_label();
    e.bind(dead).unwrap();
    e.emit(183, &[Register(-2), Unsigned(0)]).unwrap(); // inc
    e.branch(JMP, &[], dead).unwrap();
    e.emit(120, &[]).unwrap(); // unreachable
    let g = run(e);
    let b = g.blocks();
    assert_eq!(b[1].successors, [4]);
    assert_eq!(b[1].live_in, Locals::from([0]));
    assert!(b[1].live_out.is_empty());
    assert!(!b[2].reachable);
    assert_eq!(b[2].successors, [2]);
    assert_eq!(b[2].live_in, Locals::from([1]));
    assert_eq!(b[2].live_out, Locals::from([1]));
    assert!(!b[3].reachable);
    assert_eq!(b[3].successors, [4]);
    assert!(b[4].reachable);
}

#[test]
fn empty_stream_and_loop_at_byte_zero() {
    let empty = run(Emitter::new());
    assert_eq!(empty.blocks().len(), 2);
    assert!(empty.at(0).is_none());
    assert_eq!(empty.blocks()[0].successors, [1]);
    let mut e = Emitter::new();
    let head = e.new_label();
    e.bind(head).unwrap();
    e.emit(NOP, &[]).unwrap();
    e.branch(JMP, &[], head).unwrap();
    let graph = run(e);
    assert_eq!(graph.blocks()[1].predecessors, [0, 1]);
    assert_eq!(graph.blocks()[1].successors, [1]);
    assert!(!graph.blocks()[2].reachable);
}

#[test]
fn out_of_line_branch_over_dead_code_and_sparse_wide_registers() {
    let mut e = Emitter::new();
    let end = e.new_label();
    e.branch(JMP, &[], end).unwrap();
    for _ in 0..128 {
        e.emit(NOP, &[]).unwrap();
    }
    e.bind(end).unwrap();
    let site = e.emit(MOV, &[Register(-200), Register(i32::MIN)]).unwrap();
    e.emit(RET, &[Register(-200)]).unwrap();
    let code = e.finish().unwrap();
    assert_eq!(code.out_of_line[&0], 130);
    let g = analyze(
        &code,
        Frame {
            num_vars: 1,
            num_callee_locals: 1 << 31,
        },
    )
    .unwrap();
    assert_eq!(g.blocks()[1].successors, [3]);
    assert!(!g.blocks()[2].reachable);
    assert_eq!(g.at(0).unwrap().operation.target, Some(site.offset()));
    assert_eq!(g.at(0).unwrap().before_use, Locals::from([i32::MAX as u32]));
    assert_eq!(g.at(site.offset()).unwrap().live_out, Locals::from([199]));
    assert!(g.at(site.offset() + 1).is_none());
}

#[test]
fn malformed_streams_and_unsupported_dead_code_are_errors() {
    for bytes in [
        &[JMP, 1][..],
        &[JMP, 2],
        &[JMP, 0],
        &[132],
        &[134, 147, 0],
        &[255],
    ] {
        assert!(matches!(
            analyze_bytes(bytes, FRAME, |_| None),
            Err(Error::Decode(_))
        ));
    }
    assert!(matches!(
        analyze_bytes(&[JMP, 0], FRAME, |_| Some(0)),
        Err(Error::Decode(DecodeError::MissingJumpOffset { .. }))
    ));
    assert!(matches!(
        analyze_bytes(&[RET, 247], FRAME, |_| None),
        Err(Error::LocalOutOfRange {
            offset: 0,
            local: 8
        })
    ));
    assert!(matches!(
        analyze_bytes(
            &[],
            Frame {
                num_vars: 2,
                num_callee_locals: 1
            },
            |_| None
        ),
        Err(Error::InvalidFrame(_))
    ));
    for id in [0, 27, 95, 116] {
        let mut bytes = vec![RET, 6, id];
        bytes.resize(3 + OPCODES[id as usize].operands.len(), 0);
        assert_eq!(
            analyze_bytes(&bytes, FRAME, |_| None).unwrap_err(),
            Error::Unsupported {
                offset: 2,
                opcode: &OPCODES[id as usize]
            }
        );
    }
}

#[test]
fn every_declared_rule_matches_its_generated_register_slots() {
    let mut count = 0;
    for op in OPCODES.iter().filter(|op| supports(op.id)) {
        count += 1;
        let mut stream = vec![op.id];
        for slot in op.operands {
            stream.push(match slot.kind {
                crate::bytecode::OperandKind::VirtualRegister => 255,
                crate::bytecode::OperandKind::BoundLabel => 1 + op.operands.len() as u8,
                _ => 0,
            });
        }
        stream.push(NOP);
        let graph = analyze_bytes(&stream, FRAME, |_| None).unwrap();
        let point = graph.at(0).unwrap();
        assert_eq!(point.operation.opcode, op);
        assert!(point.operation.uses.len() <= 1);
    }
    assert_eq!(count, 87);
}

fn sum_loop() -> Analysis {
    let mut e = Emitter::new();
    let head = e.new_label();
    let done = e.new_label();
    e.emit(ENTER, &[]).unwrap();
    e.emit(MOV, &[Register(-6), Register(7)]).unwrap();
    e.emit(MOV, &[Register(-7), Register(K)]).unwrap();
    e.branch(90, &[Register(6), Register(K + 1)], done).unwrap();
    e.bind(head).unwrap();
    e.emit(94, &[]).unwrap(); // loop_hint
    e.emit(125, &[]).unwrap(); // check_traps
    e.emit(
        161,
        &[
            Register(-6),
            Register(-6),
            Register(-7),
            Unsigned(0),
            UNKNOWN,
        ],
    )
    .unwrap();
    e.emit(
        161,
        &[
            Register(-7),
            Register(-7),
            Register(K),
            Unsigned(1),
            OperandTypes {
                first: 126,
                second: 3,
            },
        ],
    )
    .unwrap();
    e.emit(184, &[Register(6), Unsigned(0)]).unwrap();
    e.branch(86, &[Register(6), Register(K + 1)], head).unwrap();
    e.bind(done).unwrap();
    e.emit(RET, &[Register(-6)]).unwrap();
    analyze(
        &e.finish().unwrap(),
        Frame {
            num_vars: 7,
            num_callee_locals: 8,
        },
    )
    .unwrap()
}

fn choose() -> Analysis {
    let mut e = Emitter::new();
    let otherwise = e.new_label();
    let join = e.new_label();
    e.emit(ENTER, &[]).unwrap();
    let arithmetic = |dst, lhs, rhs, profile| {
        [
            Register(dst),
            Register(lhs),
            Register(rhs),
            Unsigned(profile),
            UNKNOWN,
        ]
    };
    e.emit(161, &arithmetic(-6, 6, 7, 0)).unwrap();
    e.emit(164, &arithmetic(-7, 6, 7, 1)).unwrap();
    e.branch(JFALSE, &[Register(8)], otherwise).unwrap();
    e.emit(162, &arithmetic(-6, -6, -7, 2)).unwrap();
    e.branch(JMP, &[], join).unwrap();
    e.bind(otherwise).unwrap();
    e.emit(161, &arithmetic(-7, -6, -7, 3)).unwrap();
    e.bind(join).unwrap();
    e.emit(164, &arithmetic(-8, -6, -7, 4)).unwrap();
    e.emit(RET, &[Register(-8)]).unwrap();
    analyze(
        &e.finish().unwrap(),
        Frame {
            num_vars: 7,
            num_callee_locals: 8,
        },
    )
    .unwrap()
}

#[test]
fn differential_jsc_cfg_and_liveness() {
    let sum = sum_loop();
    let branch = choose();
    // loc6 at the loop tail is needed only along the self-edge.
    assert_eq!(sum.blocks()[2].bytes, 11..32);
    assert_eq!(sum.blocks()[2].live_out, Locals::from([5, 6]));
    assert_eq!(sum.at(28).unwrap().before_use, Locals::from([5, 6]));
    assert_eq!(sum.at(32).unwrap().before_use, Locals::from([5]));
    assert_eq!(branch.at(30).unwrap().before_use, Locals::from([5, 6]));
    assert_eq!(branch.at(36).unwrap().before_use, Locals::from([7]));

    // Set NATIVE_JSC to the pinned JSCOnly shell for a fresh native comparison.
    if let Some(shell) = std::env::var_os("NATIVE_JSC") {
        let result = std::process::Command::new(shell).args([
            "--dumpBytecodeLivenessResults=true", "--useConcurrentJIT=false",
            "--thresholdForJITAfterWarmUp=1", "--thresholdForOptimizeAfterWarmUp=2",
            "--useFTLJIT=false", "-e",
            "function loop(n,seed) { var x=seed, y=1; while(n>0) { x=x+y; y=y+1; --n; } return x; }
             function choose(a,b,c) { var x=a+b, y=a-b; if (c) x=x*y; else y=x+y; return x-y; }
             for(let i=0;i<1000;i++) { loop(5,i);choose(i,3,i%2); }",
        ]).output().unwrap();
        let dump = String::from_utf8_lossy(&result.stderr);
        assert!(result.status.success(), "{dump}");
        compare_dump(&sum, &dump, "loop");
        compare_dump(&branch, &dump, "choose");
    }
}

fn compare_dump(graph: &Analysis, dump: &str, name: &str) {
    let marker = format!("Dumping bytecode liveness for {name}#");
    let (_, text) = dump
        .split_once(&marker)
        .unwrap_or_else(|| panic!("missing {name} in {dump}"));
    let (text, _) = text.split_once("Exit block:").unwrap();
    let mut lines = text.lines().skip(1).filter(|s| !s.is_empty());
    let numbers = |line: &str, label: &str| {
        line.strip_prefix(label)
            .unwrap()
            .split_whitespace()
            .map(|n| n.parse::<usize>().unwrap())
            .collect::<Vec<_>>()
    };
    for (i, b) in graph.blocks().iter().enumerate() {
        let header = lines.next().unwrap();
        assert!(header.starts_with(&format!("Bytecode basic block {i}:")));
        assert_eq!(
            b.predecessors,
            numbers(lines.next().unwrap(), "Predecessors:")
        );
        assert_eq!(b.successors, numbers(lines.next().unwrap(), "Successors:"));
        if b.kind == BlockKind::Entry {
            assert!(lines.next().unwrap().starts_with("Entry block"));
        } else if b.kind == BlockKind::Code {
            assert!(header.ends_with(&format!(
                "(offset: {}, length: {})",
                b.bytes.start,
                b.bytes.len()
            )));
            let check_live = |live: &Locals, line: &str| {
                assert_eq!(
                    live.iter().map(|&n| n as usize).collect::<Vec<_>>(),
                    numbers(line, "Live variables:")
                );
            };
            for op in &b.operations {
                check_live(
                    &graph.at(op.offset).unwrap().before_use,
                    lines.next().unwrap(),
                );
                let (position, instruction) = lines.next().unwrap().split_once(']').unwrap();
                assert_eq!(op.offset, position[1..].trim().parse::<usize>().unwrap());
                assert_eq!(
                    op.opcode.name,
                    format!("op_{}", instruction.split_whitespace().next().unwrap())
                );
            }
            check_live(&b.live_out, lines.next().unwrap());
        }
    }
    assert_eq!(lines.next(), None);
}
