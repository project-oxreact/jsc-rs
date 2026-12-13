// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Tests for frontend script-block classification and analysis in
//! `jsc_rs::baseline::aarch64::script`.

use jsc_rs::baseline::aarch64::script::{
    BlockClass, ScriptError, UnsupportedEffect, ValueKind, analyze_block, classify_block,
};
use jsc_rs::bytecode::{METADATA_COUNT, WIDE16, WIDE32};
use jsc_rs::compiler::{BlockView, Script, compile};
use jsc_rs::emitter::Bytecode;
use std::collections::BTreeMap;

fn view(code: &Bytecode) -> BlockView<'_> {
    BlockView::new(code, &[], 0, 0, &[])
}

fn compile_source(source: &str) -> Script {
    let utf16: Vec<u16> = source.encode_utf16().collect();
    compile(&utf16).expect("compile test script")
}

#[test]
fn script_classifies_entry_and_function_blocks() {
    let script = compile_source("let x = 1; let y = 2; x + y;");
    let info = classify_block(script.entry_block(), BlockClass::Entry).unwrap();
    assert_eq!(info.class, BlockClass::Entry);
    assert_eq!(info.parameters, 0);
    assert!(info.locals >= 2);
    assert!(info.constants >= 2);
    assert!(info.widths.narrow);
    assert!(!info.widths.wide16 && !info.widths.wide32);
    assert_eq!(info.profiles_used, 1);
    assert_eq!(info.branches, 0);

    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let info = classify_block(script.function_block(0).unwrap(), BlockClass::Function(0)).unwrap();
    assert_eq!(info.class, BlockClass::Function(0));
    assert_eq!(info.parameters, 2);
    assert_eq!(info.profiles_used, 1);
    assert!(info.instructions > 0);
}

#[test]
fn script_classifies_wide_widths() {
    let narrow = Bytecode {
        bytes: vec![135],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    let wide16 = Bytecode {
        bytes: vec![WIDE16, 135],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    let wide32 = Bytecode {
        bytes: vec![WIDE32, 135],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    let mixed = Bytecode {
        bytes: vec![WIDE16, 135, 135],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };

    assert!(
        classify_block(view(&narrow), BlockClass::Entry)
            .unwrap()
            .widths
            .narrow
    );
    let info = classify_block(view(&wide16), BlockClass::Entry).unwrap();
    assert!(info.widths.wide16 && !info.widths.narrow);
    let info = classify_block(view(&wide32), BlockClass::Entry).unwrap();
    assert!(info.widths.wide32 && !info.widths.narrow);
    let info = classify_block(view(&mixed), BlockClass::Entry).unwrap();
    assert!(info.widths.is_mixed());
}

#[test]
fn script_infers_scalar_kinds() {
    // Unknown arguments select the guarded int32 path, whose fast result is Int32.
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let analysis =
        analyze_block(script.function_block(0).unwrap(), BlockClass::Function(0)).unwrap();
    assert_eq!(analysis.kinds.get(&-6), Some(&ValueKind::Int32));
    assert_eq!(analysis.unsupported, Vec::new());

    // Double locals flow through moves into a double add.
    let script = compile_source("function f(){ let x=1.5; let y=2.5; return x+y; } f();");
    let analysis =
        analyze_block(script.function_block(0).unwrap(), BlockClass::Function(0)).unwrap();
    assert_eq!(analysis.kinds.get(&-8), Some(&ValueKind::Double));

    // Loop induction and accumulator stay Int32; the comparison is Boolean.
    let script = compile_source("let s=0; for(let i=0;i<3;i=i+1) s=s+i;");
    let analysis = analyze_block(script.entry_block(), BlockClass::Entry).unwrap();
    assert_eq!(analysis.kinds.get(&-2), Some(&ValueKind::Int32)); // s
    assert_eq!(analysis.kinds.get(&-4), Some(&ValueKind::Int32)); // i
    assert_eq!(analysis.kinds.get(&-7), Some(&ValueKind::Boolean)); // i < 3
    assert!(analysis.arithmetic_feedback.len() >= 2);
    // s and the i copy are live across the loop back edge.
    assert!(
        analysis
            .live_in
            .iter()
            .any(|set| set.contains(&-2) && set.contains(&-6))
    );
}

#[test]
fn script_reports_unsupported_effects() {
    let script = compile_source("let o = {}; o.x = 1;");
    let analysis = analyze_block(script.entry_block(), BlockClass::Entry).unwrap();
    let effects: Vec<_> = analysis.unsupported.iter().map(|op| op.effect).collect();
    assert!(effects.contains(&UnsupportedEffect::Allocation));
    assert!(effects.contains(&UnsupportedEffect::PropertyAccess));

    let script = compile_source("let x = 1; x++;");
    let analysis = analyze_block(script.entry_block(), BlockClass::Entry).unwrap();
    assert!(
        analysis
            .unsupported
            .iter()
            .any(|op| op.effect == UnsupportedEffect::TypeConversion)
    );

    let script = compile_source("throw 1;");
    let analysis = analyze_block(script.entry_block(), BlockClass::Entry).unwrap();
    assert!(
        analysis
            .unsupported
            .iter()
            .any(|op| op.effect == UnsupportedEffect::Exception)
    );

    // Calls are now supported as safe handoffs rather than rejected.
    let script = compile_source("function f(a){ return a+1; } f(1);");
    let block = compile_entry(&script).unwrap();
    assert_eq!(block.call_handoffs.len(), 1);

    // Non-scalar constants are rejected rather than miscompiled.
    let script = compile_source("let x = 'a'; x + 1;");
    assert!(matches!(
        analyze_block(script.entry_block(), BlockClass::Entry),
        Err(ScriptError::InvalidConstant { .. })
    ));
}

use jsc_rs::baseline::aarch64::Gpr;
use jsc_rs::baseline::aarch64::double::decode_double_bits;
use jsc_rs::baseline::aarch64::script::{
    CompiledScriptBlock, ScriptHome, ScriptSlowExitKind, compile_block, compile_entry,
    compile_function,
};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::{
    AddOp, Condition, DataSize, MoveWideOp, Shift, add_sub_reg_flags_word, compare_imm_word,
    compare_reg_word, cset_word, move_wide_word,
};
use jsc_rs::values::ValueBits;

#[derive(Clone, Copy, Default)]
struct Flags {
    n: bool,
    z: bool,
    c: bool,
    v: bool,
}

#[derive(Clone)]
struct MachineState {
    x: [u64; 32],
    fpr: [f64; 32],
    memory: BTreeMap<u64, u64>,
    flags: Flags,
    sp: u64,
}

struct ModelOutcome {
    x0: u64,
    sp: u64,
    exited: bool,
    slow: Option<ScriptSlowExitKind>,
    slow_branch: Option<usize>,
    call: Option<(usize, usize)>,
    steps: usize,
    state: MachineState,
}

fn word_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn sign_extend(value: u32, bits: u32) -> i64 {
    (((value << (32 - bits)) as i32) >> (32 - bits)) as i64
}

fn eval_cond(condition: u32, flags: Flags) -> bool {
    match condition {
        0x0 => flags.z,
        0x1 => !flags.z,
        0x2 => flags.c,
        0x3 => !flags.c,
        0x4 => flags.n,
        0x5 => !flags.n,
        0x6 => flags.v,
        0x7 => !flags.v,
        0x8 => flags.c && !flags.z,
        0x9 => !flags.c || flags.z,
        0xa => flags.n == flags.v,
        0xb => flags.n != flags.v,
        0xc => !flags.z && flags.n == flags.v,
        0xd => flags.z || flags.n != flags.v,
        _ => false,
    }
}

fn add_flags(left: u64, right: u64, width: u32) -> (u64, Flags) {
    if width == 32 {
        let a = left as u32;
        let b = right as u32;
        let result = a.wrapping_add(b);
        let flags = Flags {
            n: (result as i32) < 0,
            z: result == 0,
            c: result < a,
            v: (a as i32).checked_add(b as i32).is_none(),
        };
        (u64::from(result), flags)
    } else {
        let result = left.wrapping_add(right);
        let flags = Flags {
            n: (result as i64) < 0,
            z: result == 0,
            c: result < left,
            v: (left as i64).checked_add(right as i64).is_none(),
        };
        (result, flags)
    }
}

fn sub_flags(left: u64, right: u64, width: u32) -> (u64, Flags) {
    if width == 32 {
        let a = left as u32;
        let b = right as u32;
        let result = a.wrapping_sub(b);
        let flags = Flags {
            n: (result as i32) < 0,
            z: result == 0,
            c: a >= b,
            v: (a as i32).checked_sub(b as i32).is_none(),
        };
        (u64::from(result), flags)
    } else {
        let result = left.wrapping_sub(right);
        let flags = Flags {
            n: (result as i64) < 0,
            z: result == 0,
            c: left >= right,
            v: (left as i64).checked_sub(right as i64).is_none(),
        };
        (result, flags)
    }
}

fn fp_flags(left: f64, right: f64) -> Flags {
    match left.partial_cmp(&right) {
        None => Flags {
            n: false,
            z: false,
            c: true,
            v: true,
        },
        Some(std::cmp::Ordering::Less) => Flags {
            n: true,
            z: false,
            c: false,
            v: false,
        },
        Some(std::cmp::Ordering::Equal) => Flags {
            n: false,
            z: true,
            c: true,
            v: false,
        },
        Some(std::cmp::Ordering::Greater) => Flags {
            n: false,
            z: false,
            c: true,
            v: false,
        },
    }
}

/// Bounded software model of the instruction subset the script compiler emits.
fn run_script_block(
    block: &CompiledScriptBlock,
    arguments: &[(Gpr, u64)],
    sp: u64,
) -> ModelOutcome {
    run_script_block_from(block, 0, arguments, sp, &[])
}

fn run_script_block_from(
    block: &CompiledScriptBlock,
    start_pc: usize,
    arguments: &[(Gpr, u64)],
    mut sp: u64,
    presets: &[(ScriptHome, u64)],
) -> ModelOutcome {
    let bytes = block.linked.bytes();
    let code_size = block.linked.code_size;
    let slow_target = block.slow_exits.first().map(|exit| exit.target_offset);
    let mut x = [0u64; 32];
    let mut fpr = [0.0f64; 32];
    let mut memory: BTreeMap<u64, u64> = BTreeMap::new();
    x[27] = ValueBits::from_i32(0).raw();
    for &(reg, value) in arguments {
        x[reg.code() as usize] = value;
    }
    for &(home, value) in presets {
        match home {
            ScriptHome::ArgReg(reg) | ScriptHome::Reg(reg) => x[reg.code() as usize] = value,
            ScriptHome::Slot(slot) => {
                memory.insert(sp + u64::from(slot) * 8, value);
            }
        }
    }
    let mut flags = Flags::default();
    let mut pc = start_pc;
    let mut steps = 0usize;
    let mut exited = false;
    let mut slow_branch: Option<usize> = None;
    let mut call_branch: Option<usize> = None;
    let snapshot =
        |x: &[u64; 32], fpr: &[f64; 32], memory: &BTreeMap<u64, u64>, flags: Flags, sp: u64| {
            MachineState {
                x: *x,
                fpr: *fpr,
                memory: memory.clone(),
                flags,
                sp,
            }
        };

    while pc < code_size {
        steps += 1;
        assert!(steps < 4096, "model exceeded its step bound");
        if pc == block.call_stub_offset {
            let site = call_branch.and_then(|offset| {
                block
                    .call_handoffs
                    .iter()
                    .find(|site| site.code_offset == offset)
            });
            return ModelOutcome {
                x0: x[0],
                sp,
                exited: false,
                slow: None,
                slow_branch: None,
                call: site.map(|site| (site.pc, site.resume_pc)),
                steps,
                state: snapshot(&x, &fpr, &memory, flags, sp),
            };
        }
        if Some(pc) == slow_target {
            exited = true;
            break;
        }
        let word = word_at(bytes, pc);
        if word == 0xD65F03C0 {
            break;
        }
        if word == 0xD503201F {
            pc += 4;
            continue;
        }
        if word & 0xFC00_0000 == 0x1400_0000 {
            let imm = sign_extend(word & 0x03ff_ffff, 26);
            let target = (pc as i64 + imm * 4) as usize;
            if Some(target) == slow_target {
                slow_branch = Some(pc);
            }
            if target == block.call_stub_offset {
                call_branch = Some(pc);
            }
            pc = target;
            continue;
        }
        if word & 0xFF00_0010 == 0x5400_0000 {
            let condition = word & 0xf;
            let imm = sign_extend((word >> 5) & 0x7ffff, 19);
            if eval_cond(condition, flags) {
                let target = (pc as i64 + imm * 4) as usize;
                if Some(target) == slow_target {
                    slow_branch = Some(pc);
                }
                if target == block.call_stub_offset {
                    call_branch = Some(pc);
                }
                pc = target;
            } else {
                pc += 4;
            }
            continue;
        }
        if word & 0x1F00_0000 == 0x1200_0000 {
            let opc = (word >> 29) & 3;
            let hw = (word >> 21) & 3;
            let imm16 = ((word >> 5) & 0xffff) as u64;
            let rd = (word & 0x1f) as usize;
            let shift = hw * 16;
            let mask = 0xffffu64 << shift;
            match opc {
                0 => x[rd] = !(imm16 << shift),
                2 => x[rd] = imm16 << shift,
                3 => x[rd] = (x[rd] & !mask) | (imm16 << shift),
                _ => panic!("unexpected move-wide opc {opc}"),
            }
            pc += 4;
            continue;
        }
        if word & 0xFFC0_0000 == 0xF900_0000 || word & 0xFFC0_0000 == 0xF940_0000 {
            let load = word & 0xFFC0_0000 == 0xF940_0000;
            let imm12 = u64::from((word >> 10) & 0xfff) * 8;
            let rn = (word >> 5) & 0x1f;
            let rt = (word & 0x1f) as usize;
            assert_eq!(rn, 31, "only stack-relative accesses are modelled");
            let address = sp + imm12;
            if load {
                x[rt] = *memory.get(&address).unwrap_or(&0);
            } else {
                memory.insert(address, x[rt]);
            }
            pc += 4;
            continue;
        }
        if word & 0x1F00_0000 == 0x1100_0000 {
            let sf = (word >> 31) & 1;
            let op = (word >> 30) & 1;
            let set_flags = (word >> 29) & 1;
            let shift = (word >> 22) & 1;
            let imm12 = u64::from((word >> 10) & 0xfff) << (shift * 12);
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            let width = if sf == 1 { 64 } else { 32 };
            let left = if rn == 31 { sp } else { x[rn as usize] };
            let (result, new_flags) = if op == 0 {
                add_flags(left, imm12, width)
            } else {
                sub_flags(left, imm12, width)
            };
            if set_flags == 1 {
                flags = new_flags;
            }
            if rd == 31 {
                if set_flags == 0 {
                    sp = result;
                }
            } else {
                x[rd] = result;
            }
            pc += 4;
            continue;
        }
        if word & 0x1F00_0000 == 0x0B00_0000 {
            let sf = (word >> 31) & 1;
            let op = (word >> 30) & 1;
            let set_flags = (word >> 29) & 1;
            let shift = (word >> 22) & 3;
            let amount = (word >> 10) & 0x3f;
            let rm = (word >> 16) & 0x1f;
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            let width = if sf == 1 { 64 } else { 32 };
            let right = match shift {
                0 => x[rm as usize] << amount,
                1 => x[rm as usize] >> amount,
                2 => ((x[rm as usize] as i64) >> amount) as u64,
                _ => panic!("unexpected shift"),
            };
            let left = if rn == 31 { sp } else { x[rn as usize] };
            let (result, new_flags) = if op == 0 {
                add_flags(left, right, width)
            } else {
                sub_flags(left, right, width)
            };
            if set_flags == 1 {
                flags = new_flags;
            }
            if rd == 31 {
                if set_flags == 0 {
                    sp = result;
                }
            } else {
                x[rd] = result;
            }
            pc += 4;
            continue;
        }
        if word & 0x1F00_0000 == 0x0A00_0000 {
            let opc = (word >> 29) & 3;
            let rm = (word >> 16) & 0x1f;
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            assert_eq!(opc, 1, "only ORR is modelled");
            x[rd] = if rn == 31 {
                x[rm as usize]
            } else {
                x[rn as usize] | x[rm as usize]
            };
            pc += 4;
            continue;
        }
        if word & 0xFFE0_FC00 == 0x9B20_7C00 {
            let rm = (word >> 16) & 0x1f;
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            let a = (x[rn as usize] as u32) as i32 as i64;
            let b = (x[rm as usize] as u32) as i32 as i64;
            x[rd] = a.wrapping_mul(b) as u64;
            pc += 4;
            continue;
        }
        if word & 0xFFFF_FC00 == 0x9340_7C00 {
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            x[rd] = ((x[rn as usize] as u32) as i32 as i64) as u64;
            pc += 4;
            continue;
        }
        if word & 0xFFE0_FC1F == 0xEB00_001F || word & 0xFFE0_FC1F == 0x6B00_001F {
            let width = if word & 0xFFE0_FC1F == 0xEB00_001F {
                64
            } else {
                32
            };
            let rm = (word >> 16) & 0x1f;
            let rn = (word >> 5) & 0x1f;
            let (_, new_flags) = sub_flags(x[rn as usize], x[rm as usize], width);
            flags = new_flags;
            pc += 4;
            continue;
        }
        if word & 0xFFFF_0FE0 == 0x1A9F_07E0 {
            let inverted = (word >> 12) & 0xf;
            let condition = inverted ^ 1;
            let rd = (word & 0x1f) as usize;
            x[rd] = u64::from(eval_cond(condition, flags));
            pc += 4;
            continue;
        }
        if word & 0xFFFF_FC00 == 0x9E67_0000 {
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            fpr[rd] = f64::from_bits(x[rn as usize]);
            pc += 4;
            continue;
        }
        if word & 0xFFFF_FC00 == 0x9E66_0000 {
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            x[rd] = fpr[rn as usize].to_bits();
            pc += 4;
            continue;
        }
        if word & 0xFFE0_0C00 == 0x1E60_0800 {
            let opcode = (word >> 12) & 3;
            let rm = (word >> 16) & 0x1f;
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            fpr[rd] = match opcode {
                0 => fpr[rn as usize] * fpr[rm as usize],
                1 => fpr[rn as usize] / fpr[rm as usize],
                2 => fpr[rn as usize] + fpr[rm as usize],
                3 => fpr[rn as usize] - fpr[rm as usize],
                _ => unreachable!(),
            };
            pc += 4;
            continue;
        }
        if word & 0xFFE0_0C00 == 0x1E60_0000 {
            let opcode2 = word & 0xf;
            let rn = (word >> 5) & 0x1f;
            let rm = (word >> 16) & 0x1f;
            flags = if opcode2 == 8 {
                fp_flags(fpr[rn as usize], 0.0)
            } else {
                fp_flags(fpr[rn as usize], fpr[rm as usize])
            };
            pc += 4;
            continue;
        }
        panic!("unexpected instruction word {word:#010x} at {pc:#x}");
    }

    let exit = slow_branch.and_then(|offset| {
        block
            .slow_exits
            .iter()
            .find(|exit| exit.byte_offset == offset)
            .map(|exit| exit.kind)
    });
    ModelOutcome {
        x0: x[0],
        sp,
        exited,
        slow: exit,
        slow_branch,
        call: None,
        steps,
        state: snapshot(&x, &fpr, &memory, flags, sp),
    }
}

fn int(value: i32) -> u64 {
    ValueBits::from_i32(value).raw()
}

#[test]
fn script_compiles_and_runs_add_function() {
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    assert_eq!(block.slow_exits.len(), 3);
    block.linked.validate().unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, int(1)), (Gpr::X1, int(2))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(3));
    assert_eq!(outcome.sp, 0x1000);
}

#[test]
fn script_add_overflow_takes_slow_exit() {
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(
        &block,
        &[(Gpr::X0, int(i32::MAX)), (Gpr::X1, int(1))],
        0x1000,
    );
    assert!(outcome.exited);
}

#[test]
fn script_compiles_and_runs_entry_add() {
    let script = compile_source("let x = 1; let y = 2; x + y;");
    let block = compile_entry(&script).unwrap();
    assert_eq!(block.slow_exits.len(), 1);
    let outcome = run_script_block(&block, &[], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(3));
}

#[test]
fn script_compiles_and_runs_double_function() {
    let script = compile_source("function f(){ let x=1.5; let y=2.5; return x+y; } f();");
    let block = compile_function(&script, 0).unwrap();
    assert!(block.slow_exits.is_empty());
    let outcome = run_script_block(&block, &[], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(decode_double_bits(outcome.x0), 4.0);
}

#[test]
fn script_compiles_and_runs_loop() {
    let script = compile_source("let s=0; for(let i=0;i<3;i=i+1) s=s+i;");
    let block = compile_entry(&script).unwrap();
    let outcome = run_script_block(&block, &[], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(3));
    assert_eq!(outcome.sp, 0x1000);
    assert!(!block.linked.metadata.stack_maps.entries.is_empty());
    assert!(
        block
            .linked
            .metadata
            .stack_maps
            .entries
            .iter()
            .any(|entry| !entry.spill_slots.is_empty())
    );
}

#[test]
fn script_compiles_and_runs_if() {
    let script = compile_source("let x=5; if (x<10) { x } else { 0 }");
    let block = compile_entry(&script).unwrap();
    let outcome = run_script_block(&block, &[], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(5));
}

#[test]
fn script_compiles_and_runs_swap_with_parallel_moves() {
    let script = compile_source("function f(a,b){ let t=a; a=b; b=t; return a-b; } f(5,2);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, int(5)), (Gpr::X1, int(2))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(-3));
    assert_eq!(outcome.sp, 0x1000);
    assert_eq!(block.slow_exits.len(), 3);
}

#[test]
fn script_rejects_out_of_line_branch_form() {
    // op_jmp with a zero displacement requires an out-of-line table entry.
    let code = Bytecode {
        bytes: vec![72, 0],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    assert!(matches!(
        analyze_block(view(&code), BlockClass::Entry),
        Err(ScriptError::UnsupportedBranch { .. })
    ));
}

#[test]
fn script_metadata_covers_sites_resumes_and_stack_maps() {
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    assert!(block.linked.metadata.code_size() > 0);
    assert_eq!(block.linked.relocations.len(), 3);
    assert_eq!(
        block.linked.metadata.resumes.edges.len(),
        block.slow_exits.len()
    );
    assert_eq!(
        block.linked.metadata.stack_maps.entries.len(),
        block.slow_exits.len()
    );
    for exit in &block.slow_exits {
        assert!(block.linked.metadata.origins.contains_site(exit.site));
    }
}

#[test]
fn script_unsupported_block_is_rejected() {
    let script = compile_source("let o = {}; o.x = 1;");
    assert!(matches!(
        compile_block(script.entry_block(), BlockClass::Entry),
        Err(ScriptError::Unsupported(_))
    ));
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn script_comparison_sequence_matches_clang() {
    use std::fs;
    use std::process::Command;

    let dir = std::env::temp_dir().join(format!("jsc_rs_script_cset_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let src = dir.join("f.s");
    let obj = dir.join("f.o");
    fs::write(
        &src,
        ".text\n.globl _f\n_f:\n  cmp w16, w17\n  cset w16, mi\n  movz x17, #6\n  add x16, x17, x16\n",
    )
    .unwrap();
    let status = Command::new("clang")
        .args(["-arch", "arm64", "-c"])
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .status()
        .unwrap();
    assert!(status.success());
    let out = Command::new("otool").arg("-t").arg(&obj).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let mut expected = Vec::new();
    for line in text.lines() {
        for token in line.split_whitespace() {
            if token.len() == 8 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
                let word = u32::from_str_radix(token, 16).unwrap();
                expected.extend_from_slice(&word.to_le_bytes());
            }
        }
    }
    let _ = fs::remove_dir_all(&dir);

    let mut words = Vec::new();
    for word in [
        compare_reg_word(DataSize::W, AddOp::Sub, Gpr::X16, Gpr::X17, Shift::Lsl, 0).unwrap(),
        cset_word(DataSize::W, Gpr::X16, Condition::Mi).unwrap(),
        move_wide_word(DataSize::X, MoveWideOp::Movz, 0, 6, Gpr::X17).unwrap(),
        add_sub_reg_flags_word(
            DataSize::X,
            AddOp::Add,
            false,
            Gpr::X16,
            Gpr::X17,
            Gpr::X16,
            Shift::Lsl,
            0,
        )
        .unwrap(),
    ] {
        words.extend_from_slice(&word.to_le_bytes());
    }
    assert_eq!(words, expected);
}

#[test]
fn script_compiles_and_runs_int_multiply() {
    let script = compile_source("function f(a,b){ return a*b; } f(3,4);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, int(3)), (Gpr::X1, int(4))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(12));

    let overflow = run_script_block(
        &block,
        &[(Gpr::X0, int(i32::MAX)), (Gpr::X1, int(2))],
        0x1000,
    );
    assert!(overflow.exited);
}

#[test]
fn script_compiles_and_runs_double_multiply_and_compare() {
    let script = compile_source("function f(){ let x=1.5; let y=2.5; return x*y; } f();");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(decode_double_bits(outcome.x0), 3.75);

    let script = compile_source("function f(){ let x=1.5; let y=2.5; return x<y; } f();");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, ValueBits::TRUE.raw());
}

#[test]
fn script_compiles_and_runs_equality_branch() {
    let script = compile_source("let x=5; if (x===5) { 7 } else { 9 }");
    let block = compile_entry(&script).unwrap();
    let outcome = run_script_block(&block, &[], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(7));
}

#[test]
fn script_call_handoff_and_resume() {
    use jsc_rs::baseline::aarch64::ret_word;
    use jsc_rs::baseline::aarch64::script::ScriptExecution;

    let script = compile_source("function g(a){ return a+1; } function f(a){ return g(a); } f(2);");
    let block = compile_function(&script, 1).unwrap();
    assert_eq!(block.call_handoffs.len(), 1);
    let first = run_script_block(&block, &[(Gpr::X0, int(2))], 0x1000);
    let (pc, resume_pc) = first.call.expect("call handoff");
    let site = block.call_handoffs[0];
    assert_eq!(site.pc, pc);
    assert_eq!(site.resume_pc, resume_pc);
    assert_eq!(
        block.call_handoff_outcome(&site, 100),
        ScriptExecution::CallHandoff {
            pc,
            resume_pc,
            remaining_budget: 100
        }
    );
    assert_eq!(site.argc, 2);
    assert_eq!(site.dst, Some(-5));

    let entry = block.resume_entry(resume_pc).unwrap();
    assert_eq!(entry, site.code_offset + 4);
    // The handoff site is an actual branch, and the shared stub is a return.
    let call_word = u32::from_le_bytes(
        block.linked.bytes[site.code_offset..site.code_offset + 4]
            .try_into()
            .unwrap(),
    );
    assert_eq!(call_word & 0xFC00_0000, 0x1400_0000);
    let stub_word = u32::from_le_bytes(
        block.linked.bytes[block.call_stub_offset..block.call_stub_offset + 4]
            .try_into()
            .unwrap(),
    );
    assert_eq!(stub_word, ret_word(Gpr::LR));
    let home = site.dst_home.expect("call destination home");
    let resumed = run_script_block_from(
        &block,
        entry,
        &[(Gpr::X0, int(2))],
        first.sp,
        &[(home, int(3))],
    );
    assert!(resumed.call.is_none());
    assert_eq!(resumed.x0, int(3));

    // The block's slow stub restores the frame using Apple-verified encoders.
    let frame = block.linked.frame.frame_size;
    let target = block.slow_exits.first().map(|exit| exit.target_offset);
    if let Some(target) = target {
        let expected = [
            jsc_rs::baseline::aarch64::add_sub_imm_word(
                DataSize::X,
                AddOp::Add,
                Gpr::SP,
                Gpr::SP,
                frame,
                0,
            )
            .unwrap(),
            ret_word(Gpr::LR),
        ];
        let mut bytes = Vec::new();
        for word in expected {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        assert_eq!(&block.linked.bytes[target..target + 8], bytes.as_slice());
    }
}

#[test]
fn script_slow_exit_recovery_metadata() {
    use jsc_rs::baseline::aarch64::script::ScriptExecution;

    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(
        &block,
        &[(Gpr::X0, ValueBits::TRUE.raw()), (Gpr::X1, int(2))],
        0x1000,
    );
    assert!(outcome.exited);
    assert_eq!(outcome.slow, Some(ScriptSlowExitKind::LhsNotInt32));
    let branch = outcome.slow_branch.expect("slow branch offset");
    assert_eq!(
        block.slow_exit_at(branch, 100),
        Some(ScriptExecution::SlowExit {
            pc: 13,
            reason: ScriptSlowExitKind::LhsNotInt32,
            remaining_budget: 100
        })
    );
    assert!(block.resume_entry(13).is_some());
}

#[cfg(feature = "baseline-jit")]
#[test]
fn script_outcomes_map_to_native_execution_seam() {
    use jsc_rs::baseline::{NativeExecution, SlowExitReason};

    let script = compile_source("function g(a){ return a+1; } function f(a){ return g(a); } f(2);");
    let block = compile_function(&script, 1).unwrap();
    let site = block.call_handoffs[0];
    let mapped: NativeExecution = block.call_handoff_outcome(&site, 7).into();
    assert_eq!(
        mapped,
        NativeExecution::CallHandoff {
            pc: site.pc,
            resume_pc: site.resume_pc,
            remaining_budget: 7
        }
    );

    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let exit = block.slow_exits[0];
    let mapped: NativeExecution = block.slow_exit_outcome(&exit, 9).into();
    assert_eq!(
        mapped,
        NativeExecution::SlowExit {
            pc: exit.bytecode_offset,
            reason: SlowExitReason::LhsNotInt32,
            remaining_budget: 9
        }
    );
}
