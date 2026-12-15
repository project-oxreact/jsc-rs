// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Tests for frontend script-block classification and analysis in
//! `jsc_rs::baseline::aarch64::script`.

use jsc_rs::baseline::aarch64::access::{
    AccessContext, AccessCounters, AccessDescriptor, AccessKind, AccessOutcome,
    DenseArrayDescriptor, DenseKind, PlanMode, StableGuard, compile_plan, compile_plan_with_mode,
};
use jsc_rs::baseline::aarch64::script::{
    BlockClass, ScriptError, UnsupportedEffect, ValueKind, analyze_block, classify_block,
};
use jsc_rs::bytecode::{METADATA_COUNT, WIDE16, WIDE32, instructions};
use jsc_rs::compiler::{BlockView, Script, compile};
use jsc_rs::emitter::Bytecode;
use jsc_rs::interpreter::RuntimeValue;
use std::collections::BTreeMap;

fn view(code: &Bytecode) -> BlockView<'_> {
    BlockView::new(code, &[], 0, 0, &[])
}

/// Assemble ARM64 source with Apple clang and return the `__TEXT,__text` words.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn assemble_arm64(name: &str, assembly: &str) -> Vec<u32> {
    use std::fs;
    use std::process::Command;

    let dir = std::env::temp_dir().join(format!(
        "jsc_rs_arm64_fixture_{}_{}",
        std::process::id(),
        name
    ));
    fs::create_dir_all(&dir).unwrap();
    let src = dir.join("f.s");
    let obj = dir.join("f.o");
    fs::write(&src, assembly).unwrap();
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
    let mut words = Vec::new();
    for line in text.lines() {
        for token in line.split_whitespace() {
            if token.len() == 8 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
                words.push(u32::from_str_radix(token, 16).unwrap());
            }
        }
    }
    let _ = fs::remove_dir_all(&dir);
    words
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
    // Unknown arguments may be Int32 or Double at runtime, so the result is a
    // guarded Number rather than a statically-int result.
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let analysis =
        analyze_block(script.function_block(0).unwrap(), BlockClass::Function(0)).unwrap();
    assert_eq!(analysis.kinds.get(&-6), Some(&ValueKind::Number));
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
    let script = compile_source("let o = {}; delete o.x;");
    let analysis = analyze_block(script.entry_block(), BlockClass::Entry).unwrap();
    let effects: Vec<_> = analysis.unsupported.iter().map(|op| op.effect).collect();
    assert!(effects.contains(&UnsupportedEffect::Allocation));
    assert!(effects.contains(&UnsupportedEffect::PropertyAccess));

    let script = compile_source("let x = 1; typeof x;");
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

    // A non-scalar value reaching an arithmetic fast path is rejected rather
    // than miscompiled; the move itself is a slow exit.
    let script = compile_source("let x = 'a'; x + 1;");
    assert!(matches!(
        compile_block(script.entry_block(), BlockClass::Entry),
        Err(ScriptError::Unsupported(_))
    ));
}

use jsc_rs::baseline::aarch64::double::decode_double_bits;
use jsc_rs::baseline::aarch64::script::{
    CallHandoffSite, CompiledScriptBlock, ScriptHome, ScriptSlowExitKind, compile_block,
    compile_entry, compile_function,
};
use jsc_rs::baseline::aarch64::{AddOp, DataSize, Gpr};
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use jsc_rs::baseline::aarch64::{
    Condition, MoveWideOp, Shift, add_sub_imm_flags_word, add_sub_reg_flags_word, compare_reg_word,
    cset_word, move_wide_word,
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
    access: Option<(usize, usize)>,
    steps: usize,
    trace: Vec<usize>,
    budget_exceeded: Option<usize>,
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

fn initial_machine(
    block: &CompiledScriptBlock,
    arguments: &[(Gpr, u64)],
    sp: u64,
    presets: &[(ScriptHome, u64)],
) -> MachineState {
    let mut x = [0u64; 32];
    let mut memory = BTreeMap::new();
    x[27] = ValueBits::from_i32(0).raw();
    // The backedge budget register; a huge default never side-exits.
    x[28] = 1 << 40;
    for &(reg, value) in arguments {
        x[reg.code() as usize] = value;
    }
    for &(home, value) in presets {
        apply_home(
            &mut x,
            &mut memory,
            sp,
            block.linked.frame.spill_offset,
            home,
            value,
        );
    }
    MachineState {
        x,
        fpr: [0.0; 32],
        memory,
        flags: Flags::default(),
        sp,
    }
}

fn apply_home(
    x: &mut [u64; 32],
    memory: &mut BTreeMap<u64, u64>,
    sp: u64,
    spill_offset: u32,
    home: ScriptHome,
    value: u64,
) {
    match home {
        ScriptHome::ArgReg(reg) | ScriptHome::Reg(reg) => x[reg.code() as usize] = value,
        ScriptHome::Slot(slot) => {
            memory.insert(sp + u64::from(spill_offset) + u64::from(slot) * 8, value);
        }
    }
}

/// Run from the function entry with a specific remaining backedge budget.
fn run_script_block_with_backedge_budget(
    block: &CompiledScriptBlock,
    arguments: &[(Gpr, u64)],
    sp: u64,
    budget: u64,
) -> ModelOutcome {
    let mut state = initial_machine(block, arguments, sp, &[]);
    state.x[28] = budget;
    run_script_block_state(block, 0, state, usize::MAX)
}

fn run_script_block_from(
    block: &CompiledScriptBlock,
    start_pc: usize,
    arguments: &[(Gpr, u64)],
    sp: u64,
    presets: &[(ScriptHome, u64)],
) -> ModelOutcome {
    let state = initial_machine(block, arguments, sp, presets);
    run_script_block_state(block, start_pc, state, usize::MAX)
}

fn run_script_block_state(
    block: &CompiledScriptBlock,
    start_pc: usize,
    state: MachineState,
    budget: usize,
) -> ModelOutcome {
    let bytes = block.linked.bytes();
    let code_size = block.linked.code_size;
    let slow_target = block.slow_exits.first().map(|exit| exit.target_offset);
    let mut x = state.x;
    let mut fpr = state.fpr;
    let mut memory = state.memory;
    let mut flags = state.flags;
    let mut sp = state.sp;
    let mut pc = start_pc;
    let mut steps = 0usize;
    let mut trace = Vec::new();
    let mut exited = false;
    let mut slow_branch: Option<usize> = None;
    let mut call_branch: Option<usize> = None;
    let mut access_branch: Option<usize> = None;
    while pc < code_size {
        if steps >= budget {
            return ModelOutcome {
                x0: x[0],
                sp,
                exited: true,
                slow: None,
                slow_branch: None,
                call: None,
                access: None,
                steps,
                trace,
                budget_exceeded: Some(pc),
                state: MachineState {
                    x,
                    fpr,
                    memory,
                    flags,
                    sp,
                },
            };
        }
        steps += 1;
        trace.push(pc);
        assert!(steps < 4096, "model exceeded its step bound");
        if pc == block.access_stub_offset {
            let site = access_branch.and_then(|offset| {
                block
                    .access_handoffs
                    .iter()
                    .find(|site| site.code_offset == offset)
            });
            return ModelOutcome {
                x0: x[0],
                sp,
                exited: false,
                slow: None,
                slow_branch: None,
                call: None,
                access: site.map(|site| (site.pc, site.resume_pc)),
                steps,
                trace,
                budget_exceeded: None,
                state: MachineState {
                    x,
                    fpr,
                    memory,
                    flags,
                    sp,
                },
            };
        }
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
                access: None,
                steps,
                trace,
                budget_exceeded: None,
                state: MachineState {
                    x,
                    fpr,
                    memory,
                    flags,
                    sp,
                },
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
            if target == block.access_stub_offset {
                access_branch = Some(pc);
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
                if target == block.access_stub_offset {
                    access_branch = Some(pc);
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
        if word & 0xFFC0_0000 == 0xA900_0000 || word & 0xFFC0_0000 == 0xA940_0000 {
            let load = word & 0xFFC0_0000 == 0xA940_0000;
            let offset = sign_extend((word >> 15) & 0x7f, 7) * 8;
            let rn = (word >> 5) & 0x1f;
            let rt = (word & 0x1f) as usize;
            let rt2 = ((word >> 10) & 0x1f) as usize;
            assert_eq!(rn, 31, "only stack-relative pairs are modelled");
            let address = (sp as i64 + offset) as u64;
            if load {
                x[rt] = *memory.get(&address).unwrap_or(&0);
                x[rt2] = *memory.get(&(address + 8)).unwrap_or(&0);
            } else {
                memory.insert(address, x[rt]);
                memory.insert(address + 8, x[rt2]);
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
            let left = if rn == 31 { 0 } else { x[rn as usize] };
            let (result, new_flags) = if op == 0 {
                add_flags(left, right, width)
            } else {
                sub_flags(left, right, width)
            };
            if set_flags == 1 {
                flags = new_flags;
            }
            if rd != 31 {
                if width == 32 {
                    x[rd] = result & 0xffff_ffff;
                } else {
                    x[rd] = result;
                }
            }
            pc += 4;
            continue;
        }
        if word & 0x1F00_0000 == 0x0A00_0000 {
            let sf = (word >> 31) & 1;
            let opc = (word >> 29) & 3;
            let negate = (word >> 21) & 1;
            let rm = (word >> 16) & 0x1f;
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            let left = if rn == 31 { 0 } else { x[rn as usize] };
            let right = if negate == 1 {
                !x[rm as usize]
            } else {
                x[rm as usize]
            };
            let full = match opc {
                0 | 3 => left & right,
                1 => left | right,
                2 => left ^ right,
                _ => unreachable!(),
            };
            let result = if sf == 1 { full } else { full & 0xffff_ffff };
            if opc == 3 {
                let negative = if sf == 1 {
                    (result as i64) < 0
                } else {
                    (result as u32 as i32) < 0
                };
                flags = Flags {
                    n: negative,
                    z: result == 0,
                    c: false,
                    v: false,
                };
            }
            if rd != 31 {
                x[rd] = result;
            }
            pc += 4;
            continue;
        }
        if word & 0x7FE0_FC00 == 0x1AC0_2000
            || word & 0x7FE0_FC00 == 0x1AC0_2400
            || word & 0x7FE0_FC00 == 0x1AC0_2800
        {
            let kind = word & 0x7FE0_FC00;
            let rm = (word >> 16) & 0x1f;
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            let left = (x[rn as usize] as u32) as i64;
            let amount = (x[rm as usize] as u32) & 31;
            let result = match kind {
                0x1AC0_2000 => (left as u32) << amount,
                0x1AC0_2400 => (left as u32) >> amount,
                _ => ((left as i32) >> amount) as u32,
            };
            x[rd] = u64::from(result);
            pc += 4;
            continue;
        }
        if word & 0xFFFF_FC00 == 0x1E61_4000 {
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            fpr[rd] = -fpr[rn as usize];
            pc += 4;
            continue;
        }
        if word & 0xFFFF_FC00 == 0x1E62_0000 {
            let rn = (word >> 5) & 0x1f;
            let rd = (word & 0x1f) as usize;
            fpr[rd] = ((x[rn as usize] as u32) as i32) as f64;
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
        access: None,
        steps,
        trace,
        budget_exceeded: None,
        state: MachineState {
            x,
            fpr,
            memory,
            flags,
            sp,
        },
    }
}

fn read_home(state: &MachineState, block: &CompiledScriptBlock, home: ScriptHome) -> u64 {
    match home {
        ScriptHome::ArgReg(reg) | ScriptHome::Reg(reg) => state.x[reg.code() as usize],
        ScriptHome::Slot(slot) => *state
            .memory
            .get(&(state.sp + u64::from(block.linked.frame.spill_offset) + u64::from(slot) * 8))
            .unwrap_or(&0),
    }
}

fn access_operand(
    state: &MachineState,
    block: &CompiledScriptBlock,
    register: i32,
    constants: &[RuntimeValue],
) -> u64 {
    use jsc_rs::bytecode::FIRST_CONSTANT_REGISTER;
    if register >= FIRST_CONSTANT_REGISTER {
        match constants[(register - FIRST_CONSTANT_REGISTER) as usize] {
            RuntimeValue::Scalar(bits) => bits.raw(),
            _ => 0,
        }
    } else {
        read_home(state, block, block.homes[&register])
    }
}

/// Run a real block, servicing indexed-access handoffs with a dense Int32
/// plan and the shared interpreter fallback when the plan is stale or a guard
/// fails. Backedge budget side exits re-enter at the loop OSR header.
fn run_script_with_access(
    block: &CompiledScriptBlock,
    arguments: &[(Gpr, u64)],
    sp: u64,
    array: &mut [u64],
    constants: &[RuntimeValue],
    epoch: u64,
    backedge_budget: u64,
) -> (ModelOutcome, usize, usize) {
    let spill_offset = block.linked.frame.spill_offset;
    let mut state = initial_machine(block, arguments, sp, &[]);
    state.x[28] = backedge_budget;
    let mut start = 0usize;
    let mut total_steps = 0usize;
    let mut total_trace = Vec::new();
    let mut fallbacks = 0usize;
    let mut osr_resumes = 0usize;
    loop {
        let out = run_script_block_state(block, start, state, usize::MAX);
        total_steps += out.steps;
        total_trace.extend_from_slice(&out.trace);
        if out.slow == Some(ScriptSlowExitKind::BudgetExceeded) {
            let osr = block.osr_entries.first().expect("OSR entry");
            state = out.state;
            state.x[28] = backedge_budget.max(1);
            start = osr.code_offset;
            osr_resumes += 1;
            continue;
        }
        if let Some((pc, _)) = out.call {
            let site = block
                .call_handoffs
                .iter()
                .find(|site| site.pc == pc)
                .expect("call site");
            let resume = block.call_resume(site).expect("call resume");
            state = out.state;
            apply_home(
                &mut state.x,
                &mut state.memory,
                state.sp,
                spill_offset,
                resume.dst_home.unwrap(),
                int(0),
            );
            start = resume.resume_entry;
            continue;
        }
        let Some((pc, _)) = out.access else {
            let mut final_out = out;
            final_out.steps = total_steps;
            final_out.trace = total_trace;
            return (final_out, fallbacks, osr_resumes);
        };
        let site = block
            .access_handoffs
            .iter()
            .find(|site| site.pc == pc)
            .expect("access site");
        let resume = block.access_resume(site).expect("access resume");
        let key = access_operand(&out.state, block, site.property, constants);
        let store_value = site
            .value
            .map(|register| access_operand(&out.state, block, register, constants))
            .unwrap_or(0);
        let descriptor = AccessDescriptor::Dense(
            DenseArrayDescriptor::new(
                0x1111,
                0x2222,
                array.len() as u32,
                DenseKind::Int32,
                false,
                0,
            )
            .unwrap(),
        );
        let plan = compile_plan(descriptor, site.kind, site.pc, 1).unwrap();
        let mut context = AccessContext::new(
            0x1000,
            array.len() as u64 * 4 + 8,
            0x1111,
            0x2222,
            array.len() as u32,
            key,
        );
        context.epoch = epoch;
        context.store_value = store_value;
        for (index, &value) in array.iter().enumerate() {
            context
                .memory
                .insert(0x1000 + index as u64 * 4, value as u32 as u64);
        }
        let outcome = plan.execute(&context, 64);
        state = out.state;
        // A plan or shared interpreter may clobber every caller-saved register.
        // Access-live values must already be in a callee-saved register or slot.
        for register in 0..=15 {
            state.x[register] = 0xDEAD_BEEF_0000_0000 | register as u64;
        }
        match outcome {
            AccessOutcome::Loaded { value, .. } => {
                apply_home(
                    &mut state.x,
                    &mut state.memory,
                    state.sp,
                    spill_offset,
                    resume.dst_home.expect("load destination home"),
                    value,
                );
            }
            AccessOutcome::Stored { memory, .. } => {
                for (index, slot) in array.iter_mut().enumerate() {
                    let raw = *memory.get(&(0x1000 + index as u64 * 4)).unwrap_or(&0);
                    *slot = ValueBits::from_i32(raw as u32 as i32).raw();
                }
            }
            AccessOutcome::GuardFailed { .. } | AccessOutcome::Fallback { .. } => {
                fallbacks += 1;
                let key = key as u32 as i32;
                if key >= 0 && (key as usize) < array.len() {
                    match site.kind {
                        AccessKind::Load => apply_home(
                            &mut state.x,
                            &mut state.memory,
                            state.sp,
                            spill_offset,
                            resume.dst_home.expect("load destination home"),
                            array[key as usize],
                        ),
                        AccessKind::Store => array[key as usize] = store_value,
                    }
                }
            }
            other => panic!("unexpected access outcome {other:?}"),
        }
        start = resume.resume_entry;
    }
}

/// Run a block to completion, handing each call to `callee` and re-entering at
/// the recorded continuation with the returned value stored in its home. The
/// full machine state (including reused spill slots) survives each handoff.
fn run_script_with_calls(
    block: &CompiledScriptBlock,
    arguments: &[(Gpr, u64)],
    sp: u64,
    mut callee: impl FnMut(&CallHandoffSite) -> u64,
) -> (ModelOutcome, usize) {
    let mut state = initial_machine(block, arguments, sp, &[]);
    let mut start = 0usize;
    let mut total_steps = 0usize;
    let mut total_trace = Vec::new();
    let mut calls = 0usize;
    loop {
        let out = run_script_block_state(block, start, state, usize::MAX);
        total_steps += out.steps;
        assert!(
            out.steps > 0 && total_steps < 8192,
            "model exceeded its call budget"
        );
        total_trace.extend_from_slice(&out.trace);
        let Some((pc, resume_pc)) = out.call else {
            let mut final_out = out;
            final_out.steps = total_steps;
            final_out.trace = total_trace;
            return (final_out, calls);
        };
        let site = block
            .call_handoffs
            .iter()
            .find(|site| site.pc == pc)
            .expect("call site at the reported PC");
        let resume = block.call_resume(site).expect("call continuation");
        assert_eq!(resume.resume_pc, resume_pc);
        let value = callee(site);
        let home = resume.dst_home.expect("call destination home");
        state = out.state;
        // A real VM call may clobber every caller-saved register. Values that
        // are live on both sides of the call must already be in a callee-saved
        // register or a spill slot.
        for register in 0..=15 {
            state.x[register] = 0xDEAD_BEEF_0000_0000 | register as u64;
        }
        // The prologue moved SP, so the call result belongs at the current
        // frame-relative slot address, not the function-entry SP.
        apply_home(
            &mut state.x,
            &mut state.memory,
            state.sp,
            block.linked.frame.spill_offset,
            home,
            value,
        );
        start = resume.resume_entry;
        calls += 1;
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
    assert!(block.linked.relocations.len() >= 3);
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
    let script = compile_source("let o = {};");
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
    let mut state = first.state;
    apply_home(
        &mut state.x,
        &mut state.memory,
        state.sp,
        block.linked.frame.spill_offset,
        home,
        int(3),
    );
    let resumed = run_script_block_state(&block, entry, state, 4096 - first.steps);
    assert!(resumed.steps > 0);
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
    assert_eq!(outcome.slow, Some(ScriptSlowExitKind::NonNumberOperand));
    let branch = outcome.slow_branch.expect("slow branch offset");
    assert_eq!(
        block.slow_exit_at(branch, 100),
        Some(ScriptExecution::SlowExit {
            pc: 13,
            reason: ScriptSlowExitKind::NonNumberOperand,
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
            reason: SlowExitReason::NonInt32OrBooleanCondition,
            remaining_budget: 9
        }
    );

    let script = compile_source("function f(){ var i=0; while(i<2){ i=i+1; } return i; } f();");
    let block = compile_function(&script, 0).unwrap();
    let exit = block.budget_exit().expect("budget exit");
    let mapped: NativeExecution = block.slow_exit_outcome(exit, 3).into();
    assert_eq!(
        mapped,
        NativeExecution::BudgetExceeded { pc: exit.resume_pc }
    );
}

fn double(value: f64) -> u64 {
    ValueBits::encode_double(value).unwrap().raw()
}

#[test]
fn script_runs_runtime_int_double_mixtures() {
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let left_int = run_script_block(&block, &[(Gpr::X0, int(1)), (Gpr::X1, double(1.5))], 0x1000);
    assert!(!left_int.exited);
    assert_eq!(decode_double_bits(left_int.x0), 2.5);

    let right_int = run_script_block(
        &block,
        &[(Gpr::X0, double(2.25)), (Gpr::X1, int(2))],
        0x1000,
    );
    assert!(!right_int.exited);
    assert_eq!(decode_double_bits(right_int.x0), 4.25);

    let both_double = run_script_block(
        &block,
        &[(Gpr::X0, double(0.5)), (Gpr::X1, double(0.25))],
        0x1000,
    );
    assert!(!both_double.exited);
    assert_eq!(decode_double_bits(both_double.x0), 0.75);

    let non_number = run_script_block(
        &block,
        &[(Gpr::X0, ValueBits::TRUE.raw()), (Gpr::X1, int(1))],
        0x1000,
    );
    assert!(non_number.exited);
    assert_eq!(non_number.slow, Some(ScriptSlowExitKind::NonNumberOperand));
}

#[test]
fn script_runtime_double_comparisons_are_exact() {
    let script = compile_source("function f(a,b){ return a<b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, double(1.5)), (Gpr::X1, int(2))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, ValueBits::TRUE.raw());

    // NaN is unordered: every ordered relational comparison is false.
    let nan = run_script_block(
        &block,
        &[(Gpr::X0, double(f64::NAN)), (Gpr::X1, int(2))],
        0x1000,
    );
    assert!(!nan.exited);
    assert_eq!(nan.x0, ValueBits::FALSE.raw());

    let script = compile_source("function f(a,b){ return a===b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    // -0 === 0 is true even though the raw encodings differ.
    let zero = run_script_block(
        &block,
        &[(Gpr::X0, double(-0.0)), (Gpr::X1, int(0))],
        0x1000,
    );
    assert!(!zero.exited);
    assert_eq!(zero.x0, ValueBits::TRUE.raw());

    // NaN !== NaN.
    let script = compile_source("function f(a,b){ return a!==b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let nan = run_script_block(
        &block,
        &[(Gpr::X0, double(f64::NAN)), (Gpr::X1, double(f64::NAN))],
        0x1000,
    );
    assert!(!nan.exited);
    assert_eq!(nan.x0, ValueBits::TRUE.raw());
}

#[test]
fn script_typed_stack_maps_describe_slow_exits() {
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    assert_eq!(block.typed_stack_maps.len(), block.slow_exits.len());
    for exit in &block.slow_exits {
        let map = block
            .typed_stack_map_at(exit.byte_offset)
            .expect("typed stack map at every slow exit");
        assert!(!map.values.is_empty());
        assert!(
            map.values
                .iter()
                .all(|value| value.kind != ValueKind::NonNumber)
        );
        let mut slots = BTreeMap::new();
        for value in &map.values {
            assert_eq!(block.homes.get(&value.register), Some(&value.home));
            if let ScriptHome::Slot(slot) = value.home {
                assert!(
                    slots.insert(slot, value.register).is_none(),
                    "two live values share a spill slot"
                );
            }
        }
    }
}

#[test]
fn script_runs_checked_bitwise_and_shifts() {
    let script = compile_source("function f(a,b){ return (a&b)|(a^b); } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, int(6)), (Gpr::X1, int(3))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(7));

    let script = compile_source("function f(a,b){ return (a<<b) + (a>>b) + (a>>>b); } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, int(8)), (Gpr::X1, int(2))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(36));

    // A double operand takes the checked slow exit instead of being truncated.
    let script = compile_source("function f(a){ return ~a; } f(1);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, double(1.5))], 0x1000);
    assert!(outcome.exited);
    assert_eq!(outcome.slow, Some(ScriptSlowExitKind::LhsNotInt32));
}

#[test]
fn script_runs_inc_dec_and_negate() {
    let script = compile_source("function f(){ let x=1; x++; x--; return x; } f();");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(1));

    let script = compile_source("function f(a){ return -a; } f(1);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, int(3))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(-3));
    // INT_MIN negation overflows int32 and takes the slow exit.
    let overflow = run_script_block(&block, &[(Gpr::X0, int(i32::MIN))], 0x1000);
    assert!(overflow.exited);
    assert_eq!(overflow.slow, Some(ScriptSlowExitKind::Int32Overflow));

    let script = compile_source("function f(a){ return -a; } f(1);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, double(1.5))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(decode_double_bits(outcome.x0), -1.5);
}

#[test]
fn script_runs_checked_conversions() {
    // Hand-encoded `function f(a){ return +a; }` body: enter, to_number, ret.
    let code = Bytecode {
        bytes: vec![135, 191, 0xfd, 6, 0, 107, 0xfd],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    let block = compile_block(
        BlockView::new(&code, &[], 3, 1, &[]),
        BlockClass::Function(0),
    )
    .unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, int(5))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(5));
    let outcome = run_script_block(&block, &[(Gpr::X0, double(2.5))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(decode_double_bits(outcome.x0), 2.5);
    // An unknown argument that is not a number takes the checked slow exit.
    let outcome = run_script_block(&block, &[(Gpr::X0, ValueBits::TRUE.raw())], 0x1000);
    assert!(outcome.exited);
    assert_eq!(outcome.slow, Some(ScriptSlowExitKind::NonNumberOperand));

    // A statically boolean constant converts on the fast path.
    let constants = [RuntimeValue::Scalar(ValueBits::TRUE)];
    let code = Bytecode {
        bytes: vec![135, 191, 0xfd, 16, 0, 107, 0xfd],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    let block = compile_block(
        BlockView::new(&code, &constants, 3, 0, &[]),
        BlockClass::Entry,
    )
    .unwrap();
    let outcome = run_script_block(&block, &[], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(1));

    // Hand-encoded `function f(a){ return a >>> 0; }`: enter, unsigned, ret.
    let code = Bytecode {
        bytes: vec![135, 194, 0xfd, 6, 0, 107, 0xfd],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    let block = compile_block(
        BlockView::new(&code, &[], 3, 1, &[]),
        BlockClass::Function(0),
    )
    .unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, int(7))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(7));
    let negative = run_script_block(&block, &[(Gpr::X0, int(-1))], 0x1000);
    assert!(negative.exited);
    assert_eq!(negative.slow, Some(ScriptSlowExitKind::NonNumberOperand));

    // `x >>> 0` in real bytecode emits op_unsigned after op_urshift.
    let script = compile_source("function f(a){ return a>>>0; } f(1);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, int(7))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(7));
}

#[test]
fn script_inc_on_double_takes_checked_slow_exit() {
    let script = compile_source("function f(){ let x=1.5; x++; return x; } f();");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[], 0x1000);
    assert!(outcome.exited);
    assert_eq!(outcome.slow, Some(ScriptSlowExitKind::LhsNotInt32));
}

#[test]
fn script_reuses_spill_slots_for_disjoint_liveness() {
    // Every `a + k` result is dead, so those temporaries have disjoint live
    // ranges even though there are far more than the seven home registers.
    let mut source = String::from("function f(){ let a=1;");
    for k in 0..30 {
        source.push_str(&format!("a+{k};"));
    }
    source.push_str("return a;} f();");
    let script = compile_source(&source);
    let block = compile_function(&script, 0).unwrap();
    let spilled = block
        .homes
        .values()
        .filter(|home| matches!(home, ScriptHome::Slot(_)))
        .count();
    assert!(spilled > 1);
    assert!(block.slot_reuse_is_sound());
    assert!(
        (block.spill_slot_count() as usize) < spilled,
        "expected reuse: {} slots for {spilled} spilled values",
        block.spill_slot_count()
    );
    let metrics = block.allocation_metrics();
    assert_eq!(metrics.spilled_registers, spilled);
    assert_eq!(metrics.unique_slot_baseline, spilled);
    assert!(metrics.spill_reduction > 0);
    assert_eq!(metrics.spill_slots, block.spill_slot_count());
    assert_eq!(metrics.instructions, block.linked.code_size / 4);
}

#[test]
fn script_slot_reuse_reconciles_live_edges() {
    // Values live across a loop back edge force multiple overlapping spill
    // candidates while shorter-lived temporaries still reuse slots.
    let script = compile_source(
        "function f(n){ var a=1,b=2,c=3,d=4,e=5,g=6,h=7,i=8,j=9,k=10,t=0; while(t<n){ a=a+b; c=c+d; e=e+g; h=h+i; j=j+k; t=t+1; } return a+c+e+h+j; } f(1);",
    );
    let block = compile_function(&script, 0).unwrap();
    assert!(block.slot_reuse_is_sound());
    let slots = block.spill_slot_count();
    let spilled = block
        .homes
        .values()
        .filter(|home| matches!(home, ScriptHome::Slot(_)))
        .count();
    assert!(spilled > 5);
    assert!(slots >= 2);
    assert!(slots as usize <= spilled);
}

#[test]
fn script_slot_reuse_reconciles_branch_edges() {
    let script = compile_source(
        "function f(n){ var a=1,b=2,c=3,d=4,e=5,g=6,h=7,i=8,j=9,k=10,t=0; while(t<n){ a=a+b; c=c+d; e=e+g; h=h+i; j=j+k; t=t+1; } return a+c+e+h+j; } f(1);",
    );
    let block = compile_function(&script, 0).unwrap();
    assert!(!block.analysis.branch_edges.is_empty());
    for (source, target) in &block.analysis.branch_edges {
        // Every target live-in value is live on the incoming edge.
        for register in &block.analysis.live_in[*target] {
            assert!(block.analysis.live_out[*source].contains(register));
        }
        // Distinct spilled values on the edge never share a slot.
        let mut owners: BTreeMap<u32, i32> = BTreeMap::new();
        for register in block.analysis.live_out[*source]
            .iter()
            .chain(block.analysis.live_in[*target].iter())
        {
            if let Some(ScriptHome::Slot(slot)) = block.homes.get(register) {
                match owners.get(slot) {
                    Some(&other) => assert_eq!(other, *register),
                    None => {
                        owners.insert(*slot, *register);
                    }
                }
            }
        }
    }
}

#[test]
fn script_call_in_loop_resumes_and_guards_result() {
    let script = compile_source(
        "function add1(x){return x+1;} function f(a){ var s=0,i=0; while(i<3){ s = s + add1(a); i=i+1; } return s; } f(2);",
    );
    let block = compile_function(&script, 1).unwrap();
    assert!(block.slot_reuse_is_sound());
    let expected = {
        let mut s = 0;
        let mut i = 0;
        while i < 3 {
            s += 2 + 1;
            i += 1;
        }
        s
    };
    let (outcome, calls) =
        run_script_with_calls(&block, &[(Gpr::X0, int(2))], 0x1000, |_site| int(3));
    assert_eq!(calls, 3);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(expected));
    assert_eq!(outcome.sp, 0x1000);

    let metrics = block.allocation_metrics();
    assert!(metrics.saved_gprs > 0);
    assert_eq!(metrics.call_live, block.analysis.call_live.len());
    assert!(metrics.loops >= 1);
    assert!(metrics.blocks >= 2);
    assert_eq!(metrics.instructions, block.linked.code_size / 4);

    // Each handoff resumes at the instruction after the call and types the
    // destination as unknown so the following add re-guards it.
    let site = block.call_handoffs[0];
    let resume = block.call_resume(&site).expect("call continuation");
    assert_eq!(resume.pc, site.pc);
    assert_eq!(resume.resume_entry, site.code_offset + 4);
    assert_eq!(resume.dst_kind, ValueKind::Unknown);
    assert!(resume.dst_home.is_some());
    assert!(!resume.live.is_empty());
    let destination = site.dst.expect("call destination");
    let entry = resume
        .live
        .iter()
        .find(|value| value.register == destination)
        .expect("destination in the post-call live set");
    assert_eq!(entry.kind, ValueKind::Unknown);
    assert_eq!(Some(entry.home), resume.dst_home);
    let mut slots = BTreeMap::new();
    for value in &resume.live {
        assert_eq!(block.homes.get(&value.register), Some(&value.home));
        if let ScriptHome::Slot(slot) = value.home {
            assert!(slots.insert(slot, value.register).is_none());
        }
    }
    assert_eq!(
        block.resume_entry(site.resume_pc),
        Some(site.code_offset + 4)
    );
}

#[test]
fn script_call_result_reloads_guarded() {
    let script = compile_source("function g(a){return a;} function f(a){ return g(a)+1; } f(1);");
    let block = compile_function(&script, 1).unwrap();
    let (outcome, calls) =
        run_script_with_calls(&block, &[(Gpr::X0, int(1))], 0x1000, |_site| double(1.5));
    assert_eq!(calls, 1);
    assert!(!outcome.exited);
    assert_eq!(decode_double_bits(outcome.x0), 2.5);

    let (slow, calls) = run_script_with_calls(&block, &[(Gpr::X0, int(1))], 0x1000, |_site| {
        ValueBits::TRUE.raw()
    });
    assert_eq!(calls, 1);
    assert!(slow.exited);
    assert_eq!(slow.slow, Some(ScriptSlowExitKind::NonNumberOperand));
}

#[test]
fn script_model_budget_stops_at_exact_instruction() {
    let script = compile_source("let s=0; for(let i=0;i<3;i=i+1) s=s+i;");
    let block = compile_entry(&script).unwrap();
    let full = run_script_block(&block, &[], 0x1000);
    assert!(!full.exited);
    assert_eq!(full.steps, full.trace.len());
    assert_eq!(full.x0, int(3));

    let last = *full.trace.last().expect("at least one instruction");
    let budgeted = run_script_block_state(
        &block,
        0,
        initial_machine(&block, &[], 0x1000, &[]),
        full.steps - 1,
    );
    assert_eq!(budgeted.steps, full.steps - 1);
    assert_eq!(budgeted.budget_exceeded, Some(last));

    // Re-entering exactly at the budget boundary executes one instruction and
    // reaches the same architectural state as the unbounded run.
    let resumed = run_script_block_state(&block, last, budgeted.state, 1);
    assert_eq!(resumed.steps, 1);
    assert_eq!(resumed.x0, full.x0);
    assert_eq!(resumed.state.x, full.state.x);
    assert_eq!(resumed.state.memory, full.state.memory);
    assert_eq!(resumed.state.sp, full.state.sp);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn script_double_compare_matches_clang() {
    use jsc_rs::baseline::aarch64::double::{Fpr, fcmp_word};

    let words = assemble_arm64(
        "fcmp",
        ".text\n.globl _f\n_f:\n  fcmp d16, d17\n  cset w16, mi\n",
    );
    assert_eq!(words[0], fcmp_word(Fpr::D16, Fpr::D17));
    assert_eq!(
        words[1],
        cset_word(DataSize::W, Gpr::X16, Condition::Mi).unwrap()
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn script_call_handoff_branch_matches_clang() {
    use jsc_rs::baseline::aarch64::ret_word;

    let script = compile_source("function g(a){return a;} function f(a){ return g(a)+1; } f(1);");
    let block = compile_function(&script, 1).unwrap();
    let site = block.call_handoffs[0];
    let stub = block.call_stub_offset;
    let displacement = (stub - site.code_offset) / 4;
    let mut assembly = String::from(".text\n.globl _f\n_f:\n");
    for _ in 0..site.code_offset / 4 {
        assembly.push_str("  nop\n");
    }
    assembly.push_str("  b Lstub\n");
    for _ in 0..displacement.saturating_sub(1) {
        assembly.push_str("  nop\n");
    }
    assembly.push_str("Lstub:\n  ret\n");
    let words = assemble_arm64("call_handoff", &assembly);
    let branch = u32::from_le_bytes(
        block.linked.bytes[site.code_offset..site.code_offset + 4]
            .try_into()
            .unwrap(),
    );
    assert_eq!(words[site.code_offset / 4], branch);
    assert_eq!(
        words[stub / 4],
        ret_word(Gpr::LR),
        "call handoff stub returns without a frame restore"
    );
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn script_slow_stub_matches_clang() {
    let script = compile_source(
        "function add1(x){return x+1;} function f(a){ var s=0,i=0; while(i<3){ s = s + add1(a); i=i+1; } return s; } f(2);",
    );
    let block = compile_function(&script, 1).unwrap();
    let frame = block.linked.frame.frame_size;
    assert!(frame > 0);
    let target = block.slow_exits[0].target_offset;
    let assembly = format!(".text\n.globl _f\n_f:\n  add sp, sp, #{frame}\n  ret\n");
    let words = assemble_arm64("slow_stub", &assembly);
    let mut expected = Vec::new();
    for word in words {
        expected.extend_from_slice(&word.to_le_bytes());
    }
    assert_eq!(
        &block.linked.bytes[target..target + expected.len()],
        expected.as_slice()
    );
}

#[test]
fn script_divides_with_ieee_semantics() {
    let script = compile_source("function f(a,b){ return a/b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, int(1)), (Gpr::X1, int(2))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(decode_double_bits(outcome.x0), 0.5);

    let exact = run_script_block(&block, &[(Gpr::X0, int(4)), (Gpr::X1, int(2))], 0x1000);
    assert!(!exact.exited);
    assert_eq!(decode_double_bits(exact.x0), 2.0);

    let mixed = run_script_block(&block, &[(Gpr::X0, double(1.5)), (Gpr::X1, int(2))], 0x1000);
    assert!(!mixed.exited);
    assert_eq!(decode_double_bits(mixed.x0), 0.75);

    let infinite = run_script_block(&block, &[(Gpr::X0, int(1)), (Gpr::X1, int(0))], 0x1000);
    assert!(!infinite.exited);
    assert_eq!(decode_double_bits(infinite.x0), f64::INFINITY);

    let nan = run_script_block(&block, &[(Gpr::X0, int(0)), (Gpr::X1, int(0))], 0x1000);
    assert!(!nan.exited);
    assert!(decode_double_bits(nan.x0).is_nan());

    let negative_zero = run_script_block(
        &block,
        &[(Gpr::X0, double(-0.0)), (Gpr::X1, int(1))],
        0x1000,
    );
    assert!(!negative_zero.exited);
    assert!(decode_double_bits(negative_zero.x0).is_sign_negative());

    let slow = run_script_block(
        &block,
        &[(Gpr::X0, ValueBits::TRUE.raw()), (Gpr::X1, int(1))],
        0x1000,
    );
    assert!(slow.exited);
    assert_eq!(slow.slow, Some(ScriptSlowExitKind::NonNumberOperand));
}

#[test]
fn script_dead_temporaries_do_not_clobber_live_slots() {
    // Ten locals stay live while several dead temporaries are defined. A dead
    // definition must still conflict with every value live at that point.
    let script = compile_source(
        "function f(){ var a=1,b=2,c=3,d=4,e=5,g=6,h=7,i=8,j=9,k=10; a+b; c+d; e+g; h+i; j+k; return a+b+c+d+e+g+h+i+j+k; } f();",
    );
    let block = compile_function(&script, 0).unwrap();
    assert!(block.slot_reuse_is_sound());
    let outcome = run_script_block(&block, &[], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(55));
}

#[test]
fn script_entry_edge_moves_call_live_parameter() {
    // Hand-encoded `function f(a){ call(); return a; }` with the parameter
    // live across the call. It must leave x0 at the entry edge.
    let code = Bytecode {
        bytes: vec![
            135, // op_enter
            27, 0xff, 0xfe, 0, 0, 0, 0, // op_call dst=-1 callee=-2 argc=0 argv=0
            107, 6, // op_ret a
        ],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    let block = compile_block(
        BlockView::new(&code, &[], 2, 1, &[]),
        BlockClass::Function(0),
    )
    .unwrap();
    assert!(block.analysis.call_live.contains(&6));
    assert_eq!(block.saved_gprs, vec![Gpr::X19]);
    assert_eq!(
        block.entry_moves,
        vec![jsc_rs::baseline::aarch64::script::EntryMove {
            source: Gpr::X0,
            destination: ScriptHome::Reg(Gpr::X19),
        }]
    );

    let (outcome, calls) =
        run_script_with_calls(&block, &[(Gpr::X0, int(5))], 0x1000, |_site| int(0));
    assert_eq!(calls, 1);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(5));
}

#[test]
fn script_join_allocation_is_sound_and_call_live_values_are_preserved() {
    let script = compile_source(
        "function f(a){ var x=1,y=2; if (a) { x=3; } else { y=4; } return x+y; } f(1);",
    );
    let block = compile_function(&script, 0).unwrap();
    assert!(block.analysis.blocks.len() >= 3);
    assert!(block.analysis.loops.is_empty());
    assert!(block.slot_reuse_is_sound());
    let outcome = run_script_block(&block, &[(Gpr::X0, int(0))], 0x1000);
    assert!(!outcome.exited);
    assert_eq!(outcome.x0, int(5));

    let script = compile_source(
        "function h(){return 1;} function f(a){ var s=0,i=0; while(i<4){ s=s+h()+a; i=i+1; } return s; } f(2);",
    );
    let block = compile_function(&script, 1).unwrap();
    assert!(!block.analysis.loops.is_empty());
    for register in &block.analysis.call_live {
        let Some(home) = block.homes.get(register).copied() else {
            continue;
        };
        match home {
            ScriptHome::Reg(reg) => {
                assert!(
                    (19..=28).contains(&reg.code()),
                    "call-live value in caller-saved {reg:?}"
                );
            }
            ScriptHome::Slot(_) => {}
            ScriptHome::ArgReg(_) => panic!("call-live value left in an argument register"),
        }
    }
}

#[test]
fn script_refuses_parameter_and_instruction_limits() {
    let code = Bytecode {
        bytes: vec![135, 107, 6],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    assert!(matches!(
        compile_block(
            BlockView::new(&code, &[], 0, 9, &[]),
            BlockClass::Function(0)
        ),
        Err(ScriptError::UnsupportedValue {
            reason: "more than 8 parameters",
            ..
        })
    ));

    let code = Bytecode {
        bytes: vec![135; 4097],
        out_of_line: BTreeMap::new(),
        metadata_counts: [0; METADATA_COUNT],
    };
    assert!(matches!(
        compile_block(BlockView::new(&code, &[], 0, 0, &[]), BlockClass::Entry),
        Err(ScriptError::TooLarge { limit: 4096 })
    ));
}

#[test]
fn script_loop_osr_and_backedge_budget() {
    let script =
        compile_source("function f(){ var s=0,i=0; while(i<3){ s=s+i; i=i+1; } return s; } f();");
    let block = compile_function(&script, 0).unwrap();
    assert!(!block.analysis.loops.is_empty());
    assert!(!block.osr_entries.is_empty());
    let osr = &block.osr_entries[0];
    assert_eq!(
        block.resume_entry(osr.bytecode_offset),
        Some(osr.code_offset)
    );
    assert!(
        !block
            .homes
            .values()
            .any(|home| matches!(home, ScriptHome::Reg(reg) if reg.code() == 28))
    );
    assert!(!block.saved_gprs.iter().any(|reg| reg.code() == 28));
    let exit = *block.budget_exit().expect("budget exit");
    assert_eq!(exit.resume_pc, osr.bytecode_offset);
    assert!(!exit.bytecode_offset > osr.bytecode_offset);
    let state = block
        .side_exit_state(&exit)
        .expect("precise budget side-exit state");
    assert_eq!(state.resume_pc, osr.bytecode_offset);
    assert_eq!(state.reason, ScriptSlowExitKind::BudgetExceeded);
    assert!(!state.live.is_empty());

    let full = run_script_block(&block, &[], 0x1000);
    assert!(!full.exited);
    assert_eq!(full.x0, int(3));

    for budget in 1..=3 {
        let outcome = run_script_block_with_backedge_budget(&block, &[], 0x1000, budget);
        assert!(outcome.exited);
        assert_eq!(outcome.slow, Some(ScriptSlowExitKind::BudgetExceeded));
        let hits = outcome
            .trace
            .iter()
            .filter(|&&pc| pc == exit.byte_offset)
            .count();
        assert_eq!(hits as u64, budget, "exact budget limit at the backedge");

        let mut resumed_state = outcome.state.clone();
        resumed_state.x[28] = 64;
        let resumed = run_script_block_state(&block, osr.code_offset, resumed_state, usize::MAX);
        assert!(!resumed.exited);
        assert_eq!(resumed.x0, int(3));
        assert_eq!(resumed.state.x[..28], full.state.x[..28]);
        assert_eq!(resumed.state.x[29..], full.state.x[29..]);
        assert_eq!(resumed.state.memory, full.state.memory);
    }

    // One more than the loop's three backedges never exits.
    let unlimited = run_script_block_with_backedge_budget(&block, &[], 0x1000, 4);
    assert!(!unlimited.exited);
    assert_eq!(unlimited.x0, int(3));
    assert_eq!(
        unlimited
            .trace
            .iter()
            .filter(|&&pc| pc == exit.byte_offset)
            .count(),
        3
    );
}

#[test]
fn script_budget_side_exit_maps_to_execution_outcome() {
    use jsc_rs::baseline::aarch64::script::ScriptExecution;

    let script =
        compile_source("function f(){ var s=0,i=0; while(i<2){ s=s+i; i=i+1; } return s; } f();");
    let block = compile_function(&script, 0).unwrap();
    let exit = block.budget_exit().expect("budget exit");
    assert_eq!(
        block.slow_exit_outcome(exit, 5),
        ScriptExecution::BudgetExceeded { pc: exit.resume_pc }
    );
    for value in &block.side_exit_state(exit).unwrap().live {
        assert_eq!(block.homes.get(&value.register), Some(&value.home));
    }
}

#[test]
fn script_guarded_arithmetic_side_exit_state_is_precise() {
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(
        &block,
        &[(Gpr::X0, ValueBits::TRUE.raw()), (Gpr::X1, int(2))],
        0x1000,
    );
    assert!(outcome.exited);
    assert_eq!(outcome.slow, Some(ScriptSlowExitKind::NonNumberOperand));
    let branch = outcome.slow_branch.expect("slow branch");
    let exit = block
        .slow_exits
        .iter()
        .find(|exit| exit.byte_offset == branch)
        .expect("slow exit at the branch");
    let state = block.side_exit_state(exit).expect("side exit state");
    assert_eq!(state.resume_pc, exit.bytecode_offset);
    assert!(!state.live.is_empty());
    for value in &state.live {
        assert_eq!(block.homes.get(&value.register), Some(&value.home));
        assert_ne!(value.kind, ValueKind::NonNumber);
    }

    // A double on the checked Int32 bitwise path reports LhsNotInt32 with the
    // live operand state intact.
    let script = compile_source("function f(a,b){ return a&b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(&block, &[(Gpr::X0, double(1.5)), (Gpr::X1, int(2))], 0x1000);
    assert_eq!(outcome.slow, Some(ScriptSlowExitKind::LhsNotInt32));
    let branch = outcome.slow_branch.expect("slow branch");
    let exit = block
        .slow_exits
        .iter()
        .find(|exit| exit.byte_offset == branch)
        .unwrap();
    let state = block
        .side_exit_state(exit)
        .expect("bitwise side exit state");
    assert_eq!(state.reason, ScriptSlowExitKind::LhsNotInt32);
    assert!(!state.live.is_empty());
    assert!(
        state
            .live
            .iter()
            .all(|value| block.homes.get(&value.register) == Some(&value.home))
    );

    // Integer overflow is also a precise guarded-arithmetic side exit.
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let outcome = run_script_block(
        &block,
        &[(Gpr::X0, int(i32::MAX)), (Gpr::X1, int(1))],
        0x1000,
    );
    assert_eq!(outcome.slow, Some(ScriptSlowExitKind::Int32Overflow));
    let branch = outcome.slow_branch.expect("slow branch");
    let exit = block
        .slow_exits
        .iter()
        .find(|exit| exit.byte_offset == branch)
        .unwrap();
    let state = block
        .side_exit_state(exit)
        .expect("overflow side exit state");
    assert_eq!(state.reason, ScriptSlowExitKind::Int32Overflow);
    assert!(!state.live.is_empty());
}

/// Small reference interpreter for the bytecode subset used by the model
/// comparison. It reads actual decoded bytecode, not the emitted words, and
/// treats a call as returning `call_value`.
fn reference_execute_plain(block: &BlockView<'_>, arguments: &[u64], call_value: u64) -> u64 {
    reference_execute(block, arguments, call_value, &mut [])
}

fn reference_execute(
    block: &BlockView<'_>,
    arguments: &[u64],
    call_value: u64,
    array: &mut [u64],
) -> u64 {
    use jsc_rs::bytecode::Value;

    const OP_ENTER: u8 = 135;
    const OP_MOV: u8 = 147;
    const OP_GET_ARGUMENT: u8 = 52;
    const OP_ADD: u8 = 161;
    const OP_SUB: u8 = 164;
    const OP_MUL: u8 = 162;
    const OP_DIV: u8 = 163;
    const OP_LESS: u8 = 152;
    const OP_LESSEQ: u8 = 153;
    const OP_GREATER: u8 = 154;
    const OP_GREATEREQ: u8 = 155;
    const OP_EQ: u8 = 148;
    const OP_NEQ: u8 = 149;
    const OP_STRICTEQ: u8 = 150;
    const OP_NSTRICTEQ: u8 = 151;
    const OP_JMP: u8 = 72;
    const OP_JTRUE: u8 = 73;
    const OP_JFALSE: u8 = 74;
    const OP_JEQ: u8 = 80;
    const OP_JNEQ: u8 = 82;
    const OP_JSTRICTEQ: u8 = 81;
    const OP_JNSTRICTEQ: u8 = 83;
    const OP_RET: u8 = 107;
    const OP_LOOP_HINT: u8 = 94;
    const OP_JUNDEFINED_OR_NULL: u8 = 77;
    const OP_IS_OBJECT: u8 = 180;
    const OP_IS_CALLABLE: u8 = 181;
    const OP_TO_PROPERTY_KEY: u8 = 110;
    const OP_TO_PROPERTY_KEY_OR_NUMBER: u8 = 111;
    const OP_THROW_STATIC_ERROR: u8 = 117;
    const OP_GET_BY_VAL: u8 = 39;
    const OP_PUT_BY_VAL: u8 = 40;
    const OP_PUT_BY_VAL_DIRECT: u8 = 41;
    const OP_CALL: u8 = 27;
    const OP_CALL_IGNORE_RESULT: u8 = 28;
    const FIRST_CONSTANT: i32 = 0x4000_0000;

    let decoded: Vec<_> = instructions(&block.bytecode().bytes)
        .collect::<Result<_, _>>()
        .expect("reference decode");
    let mut index_of = BTreeMap::new();
    for (index, instruction) in decoded.iter().enumerate() {
        index_of.insert(instruction.offset(), index);
    }
    let mut registers: BTreeMap<i32, u64> = BTreeMap::new();
    for (index, &value) in arguments.iter().enumerate() {
        registers.insert(6 + index as i32, value);
    }

    let raw = |value: Value, registers: &BTreeMap<i32, u64>| -> u64 {
        match value {
            Value::Register(register) if register >= FIRST_CONSTANT => {
                match block.constants()[(register - FIRST_CONSTANT) as usize] {
                    RuntimeValue::Scalar(bits) => bits.raw(),
                    _ => panic!("non-scalar constant"),
                }
            }
            Value::Register(register) => *registers.get(&register).unwrap_or(&0),
            Value::Int(value) => ValueBits::from_i32(value).raw(),
            _ => panic!("unsupported operand"),
        }
    };
    let int = |bits: u64| ValueBits::from_raw(bits).as_i32();
    let to_double = |bits: u64| {
        if let Some(value) = int(bits) {
            f64::from(value)
        } else {
            ValueBits::from_raw(bits)
                .as_double()
                .unwrap_or_else(|| panic!("not a number: {bits:#x}"))
        }
    };
    let number = |value: f64| ValueBits::encode_double(value).unwrap().raw();
    let truthy = |bits: u64| {
        if bits == ValueBits::TRUE.raw() {
            return true;
        }
        if bits == ValueBits::FALSE.raw()
            || bits == ValueBits::NULL.raw()
            || bits == ValueBits::UNDEFINED.raw()
        {
            return false;
        }
        if let Some(value) = int(bits) {
            value != 0
        } else {
            let value = to_double(bits);
            !value.is_nan() && value != 0.0
        }
    };
    let compare = |opcode: u8, left: u64, right: u64| -> bool {
        if let (Some(left_int), Some(right_int)) = (int(left), int(right)) {
            return match opcode {
                OP_LESS => left_int < right_int,
                OP_LESSEQ => left_int <= right_int,
                OP_GREATER => left_int > right_int,
                OP_GREATEREQ => left_int >= right_int,
                OP_EQ | OP_STRICTEQ => left_int == right_int,
                _ => left_int != right_int,
            };
        }
        let left = to_double(left);
        let right = to_double(right);
        match opcode {
            OP_LESS => left < right,
            OP_LESSEQ => left <= right,
            OP_GREATER => left > right,
            OP_GREATEREQ => left >= right,
            OP_EQ | OP_STRICTEQ => left == right,
            _ => left != right,
        }
    };
    let binary = |opcode: u8, left: u64, right: u64| -> u64 {
        if opcode == OP_DIV {
            return number(to_double(left) / to_double(right));
        }
        if let (Some(left_int), Some(right_int)) = (int(left), int(right)) {
            let result = match opcode {
                OP_ADD => left_int.checked_add(right_int),
                OP_SUB => left_int.checked_sub(right_int),
                OP_MUL => left_int.checked_mul(right_int),
                _ => unreachable!(),
            };
            if let Some(result) = result {
                return ValueBits::from_i32(result).raw();
            }
        }
        let value = match opcode {
            OP_ADD => to_double(left) + to_double(right),
            OP_SUB => to_double(left) - to_double(right),
            OP_MUL => to_double(left) * to_double(right),
            _ => unreachable!(),
        };
        number(value)
    };

    let mut pc = 0usize;
    let mut steps = 0usize;
    while pc < decoded.len() {
        steps += 1;
        assert!(steps < 100_000, "reference interpreter step limit");
        let instruction = decoded[pc];
        let opcode = instruction.opcode().id;
        let operands: Vec<Value> = instruction
            .operands()
            .map(|operand| operand.value)
            .collect();
        let register = |index: usize| match operands.get(index) {
            Some(Value::Register(value)) => *value,
            _ => panic!("expected register operand"),
        };
        match opcode {
            OP_ENTER | OP_LOOP_HINT => pc += 1,
            OP_MOV => {
                registers.insert(register(0), raw(operands[1], &registers));
                pc += 1;
            }
            OP_GET_ARGUMENT => {
                let argument = match operands.get(1) {
                    Some(Value::Int(value)) => *value as usize,
                    _ => panic!("argument index"),
                };
                registers.insert(register(0), arguments[argument]);
                pc += 1;
            }
            OP_ADD | OP_SUB | OP_MUL | OP_DIV => {
                let value = binary(
                    opcode,
                    raw(operands[1], &registers),
                    raw(operands[2], &registers),
                );
                registers.insert(register(0), value);
                pc += 1;
            }
            OP_LESS | OP_LESSEQ | OP_GREATER | OP_GREATEREQ | OP_EQ | OP_NEQ | OP_STRICTEQ
            | OP_NSTRICTEQ => {
                let value = compare(
                    opcode,
                    raw(operands[1], &registers),
                    raw(operands[2], &registers),
                );
                registers.insert(
                    register(0),
                    if value {
                        ValueBits::TRUE.raw()
                    } else {
                        ValueBits::FALSE.raw()
                    },
                );
                pc += 1;
            }
            OP_JMP => {
                let target = instruction
                    .branch_target(|offset| block.bytecode().out_of_line.get(&offset).copied())
                    .unwrap()
                    .unwrap();
                pc = index_of[&target];
            }
            OP_JUNDEFINED_OR_NULL => {
                let bits = raw(operands[0], &registers);
                let take = bits == ValueBits::UNDEFINED.raw() || bits == ValueBits::NULL.raw();
                if take {
                    let target = instruction
                        .branch_target(|offset| block.bytecode().out_of_line.get(&offset).copied())
                        .unwrap()
                        .unwrap();
                    pc = index_of[&target];
                } else {
                    pc += 1;
                }
            }
            OP_IS_OBJECT | OP_IS_CALLABLE => {
                let value = ValueBits::from_raw(raw(operands[1], &registers));
                let result = opcode == OP_IS_OBJECT && value.is_cell();
                registers.insert(
                    register(0),
                    if result {
                        ValueBits::TRUE.raw()
                    } else {
                        ValueBits::FALSE.raw()
                    },
                );
                pc += 1;
            }
            OP_TO_PROPERTY_KEY | OP_TO_PROPERTY_KEY_OR_NUMBER => {
                let value = raw(operands[1], &registers);
                if int(value).is_none() {
                    panic!("reference interpreter cannot convert a non-numeric property key");
                }
                registers.insert(register(0), value);
                pc += 1;
            }
            OP_THROW_STATIC_ERROR => {
                panic!("reference interpreter reached op_throw_static_error");
            }
            OP_JTRUE | OP_JFALSE => {
                let take = truthy(raw(operands[0], &registers)) == (opcode == OP_JTRUE);
                if take {
                    let target = instruction
                        .branch_target(|offset| block.bytecode().out_of_line.get(&offset).copied())
                        .unwrap()
                        .unwrap();
                    pc = index_of[&target];
                } else {
                    pc += 1;
                }
            }
            OP_JEQ | OP_JNEQ | OP_JSTRICTEQ | OP_JNSTRICTEQ => {
                let equal = compare(
                    OP_EQ,
                    raw(operands[0], &registers),
                    raw(operands[1], &registers),
                );
                let take = equal == (opcode == OP_JEQ || opcode == OP_JSTRICTEQ);
                if take {
                    let target = instruction
                        .branch_target(|offset| block.bytecode().out_of_line.get(&offset).copied())
                        .unwrap()
                        .unwrap();
                    pc = index_of[&target];
                } else {
                    pc += 1;
                }
            }
            84..=91 => {
                // The fused relational jumps: the comparison holds for
                // `jless`..`jgreatereq` and fails, a NaN included, for the rest.
                let held = compare(
                    OP_LESS + (opcode - 84) % 4,
                    raw(operands[0], &registers),
                    raw(operands[1], &registers),
                );
                if held == (opcode < 88) {
                    let target = instruction
                        .branch_target(|offset| block.bytecode().out_of_line.get(&offset).copied())
                        .unwrap()
                        .unwrap();
                    pc = index_of[&target];
                } else {
                    pc += 1;
                }
            }
            OP_GET_BY_VAL => {
                let property = raw(operands[2], &registers);
                let value = match int(property) {
                    Some(key) if key >= 0 && (key as usize) < array.len() => array[key as usize],
                    _ => ValueBits::UNDEFINED.raw(),
                };
                registers.insert(register(0), value);
                pc += 1;
            }
            OP_PUT_BY_VAL | OP_PUT_BY_VAL_DIRECT => {
                let property = raw(operands[1], &registers);
                let value = raw(operands[2], &registers);
                if let Some(key) = int(property)
                    && key >= 0
                    && (key as usize) < array.len()
                {
                    array[key as usize] = value;
                }
                pc += 1;
            }
            OP_CALL => {
                registers.insert(register(0), call_value);
                pc += 1;
            }
            OP_CALL_IGNORE_RESULT => {
                pc += 1;
            }
            OP_RET => return raw(operands[0], &registers),
            other => panic!("reference interpreter does not support opcode {other}"),
        }
    }
    panic!("reference interpreter fell off the end")
}

#[test]
fn script_model_matches_reference_interpreter_on_real_bytecode() {
    let script = compile_source(
        "function h(x){ return x; } function f(a,b){ var s=0,i=0; while(i<b){ s = s + a + h(i); i=i+1; } return s; } f(2,4);",
    );
    let block = compile_function(&script, 1).unwrap();
    let reference_block = script.function_block(1).unwrap();
    let args = [(Gpr::X0, int(2)), (Gpr::X1, int(4))];

    let (model, calls) = run_script_with_calls(&block, &args, 0x1000, |_site| int(3));
    let reference = reference_execute_plain(&reference_block, &[int(2), int(4)], int(3));
    assert_eq!(calls, 4);
    assert!(!model.exited);
    assert_eq!(model.x0, reference);

    let (model, calls) = run_script_with_calls(&block, &args, 0x1000, |_site| double(1.5));
    let reference = reference_execute_plain(&reference_block, &[int(2), int(4)], double(1.5));
    assert_eq!(calls, 4);
    assert!(!model.exited);
    assert_eq!(model.x0, reference);
    assert_eq!(decode_double_bits(model.x0), 14.0);

    // A join and a loop without calls compare directly too.
    let script = compile_source(
        "function f(a){ var x=0; if (a) { x=1; } else { x=2; } var i=0; while(i<3){ x=x+2; i=i+1; } return x; } f(1);",
    );
    let block = compile_function(&script, 0).unwrap();
    let reference_block = script.function_block(0).unwrap();
    let model = run_script_block(&block, &[(Gpr::X0, int(1))], 0x1000);
    let reference = reference_execute_plain(&reference_block, &[int(1)], int(0));
    assert!(!model.exited);
    assert_eq!(model.x0, reference);
}

#[test]
fn script_emission_metrics_are_measured() {
    let script = compile_source("function f(a,b){ return a+b; } f(1,2);");
    let block = compile_function(&script, 0).unwrap();
    let metrics = block.allocation_metrics();
    assert_eq!(metrics.instructions, 50);
    assert_eq!(metrics.instructions, block.linked.code_size / 4);
    assert_eq!(metrics.frame_size, 0);
    assert_eq!(metrics.blocks, 2);
    assert_eq!(metrics.loops, 0);

    let script =
        compile_source("function f(){ var s=0,i=0; while(i<3){ s=s+i; i=i+1; } return s; } f();");
    let block = compile_function(&script, 0).unwrap();
    let metrics = block.allocation_metrics();
    assert_eq!(metrics.instructions, 54);
    assert_eq!(metrics.frame_size, 16);
    assert_eq!(metrics.spilled_registers, 3);
    assert_eq!(metrics.spill_slots, 2);
    assert_eq!(metrics.unique_slot_baseline, 3);
    assert_eq!(metrics.spill_reduction, 1);
    assert_eq!(metrics.blocks, 5);
    assert_eq!(metrics.loops, 1);
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn script_backedge_budget_matches_clang() {
    let script =
        compile_source("function f(){ var s=0,i=0; while(i<3){ s=s+i; i=i+1; } return s; } f();");
    let block = compile_function(&script, 0).unwrap();
    let exit = block.budget_exit().expect("budget exit");
    let stub = block.slow_exits[0].target_offset;
    let displacement = (stub - exit.byte_offset) / 4;
    assert!(exit.byte_offset >= 4);
    let mut assembly = String::from(".text\n.globl _f\n_f:\n");
    for _ in 0..(exit.byte_offset / 4 - 1) {
        assembly.push_str("  nop\n");
    }
    assembly.push_str("  subs x28, x28, #1\n  b.eq Lstub\n");
    for _ in 0..displacement.saturating_sub(1) {
        assembly.push_str("  nop\n");
    }
    assembly.push_str("Lstub:\n  ret\n");
    let words = assemble_arm64("backedge_budget", &assembly);
    let position = exit.byte_offset / 4;
    assert_eq!(
        words[position - 1],
        add_sub_imm_flags_word(DataSize::X, AddOp::Sub, true, Gpr::X28, Gpr::X28, 1, 0).unwrap()
    );
    assert_eq!(
        words[position],
        u32::from_le_bytes(
            block.linked.bytes[exit.byte_offset..exit.byte_offset + 4]
                .try_into()
                .unwrap()
        )
    );
}

#[test]
fn script_loop_edge_moves_match_reference() {
    // Three swaps across the backedge exercise the frontend's explicit moves
    // and the fixed-home edge reconciliation.
    let script = compile_source(
        "function f(n){ var a=1,b=2,i=0,t=0; while(i<n){ t=a; a=b; b=t; i=i+1; } return a-b; } f(3);",
    );
    let block = compile_function(&script, 0).unwrap();
    let reference_block = script.function_block(0).unwrap();
    assert!(!block.analysis.loops.is_empty());
    assert!(block.analysis.blocks.len() >= 3);
    assert!(block.slot_reuse_is_sound());
    let model = run_script_block(&block, &[(Gpr::X0, int(3))], 0x1000);
    let reference = reference_execute_plain(&reference_block, &[int(3)], int(0));
    assert!(!model.exited);
    assert_eq!(model.x0, reference);
    assert_eq!(model.x0, int(1));
}

#[test]
fn script_array_loop_matches_reference_and_osr() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[1]; i=i+1; } return s; } f(0,3);",
    );
    let block = compile_function(&script, 0).unwrap();
    assert!(!block.access_handoffs.is_empty());
    assert!(!block.osr_entries.is_empty());
    assert!(!block.analysis.access_live.is_empty());
    assert_eq!(
        block.allocation_metrics().access_live,
        block.analysis.access_live.len()
    );
    for register in &block.analysis.access_live {
        let Some(home) = block.homes.get(register).copied() else {
            continue;
        };
        match home {
            ScriptHome::Reg(reg) => assert!((19..=28).contains(&reg.code())),
            ScriptHome::Slot(_) => {}
            ScriptHome::ArgReg(_) => panic!("access-live value left in an argument register"),
        }
    }
    for site in &block.access_handoffs {
        assert_eq!(block.access_fallback_pc(site), site.pc);
        assert_eq!(site.stub_offset, block.access_stub_offset);
        assert_eq!(
            block.access_resume(site).unwrap().resume_entry,
            site.code_offset + 4
        );
    }

    let mut array = vec![int(1), int(2), int(3)];
    let (model, fallbacks, osr_resumes) = run_script_with_access(
        &block,
        &[(Gpr::X0, int(0)), (Gpr::X1, int(3))],
        0x1000,
        &mut array,
        script.function_block(0).unwrap().constants(),
        1,
        1 << 40,
    );
    assert_eq!(fallbacks, 0);
    assert_eq!(osr_resumes, 0);
    assert!(!model.exited);
    assert_eq!(model.x0, int(6));

    let mut reference_array = vec![int(1), int(2), int(3)];
    let reference = reference_execute(
        &script.function_block(0).unwrap(),
        &[int(0), int(3)],
        int(0),
        &mut reference_array,
    );
    assert_eq!(model.x0, reference);
}

#[test]
fn script_array_invalidation_uses_exact_pc_fallback() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[1]; i=i+1; } return s; } f(0,3);",
    );
    let block = compile_function(&script, 0).unwrap();
    let mut array = vec![int(4), int(5), int(6)];
    let (model, fallbacks, _) = run_script_with_access(
        &block,
        &[(Gpr::X0, int(0)), (Gpr::X1, int(3))],
        0x1000,
        &mut array,
        script.function_block(0).unwrap().constants(),
        2,
        1 << 40,
    );
    assert_eq!(fallbacks, 3);
    assert!(!model.exited);
    assert_eq!(model.x0, int(15));
    for site in &block.access_handoffs {
        assert_eq!(block.access_fallback_pc(site), site.pc);
    }
}

#[test]
fn script_array_loop_osr_budget_is_exact() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[1]; i=i+1; } return s; } f(0,3);",
    );
    let block = compile_function(&script, 0).unwrap();
    for (budget, expected_resumes) in [(1u64, 3usize), (2, 1), (4, 0)] {
        let mut array = vec![int(7), int(8), int(9)];
        let (model, fallbacks, osr_resumes) = run_script_with_access(
            &block,
            &[(Gpr::X0, int(0)), (Gpr::X1, int(3))],
            0x1000,
            &mut array,
            script.function_block(0).unwrap().constants(),
            1,
            budget,
        );
        assert_eq!(fallbacks, 0);
        assert_eq!(osr_resumes, expected_resumes, "budget {budget}");
        assert!(!model.exited);
        assert_eq!(model.x0, int(24));
    }
}

#[test]
fn script_array_store_round_trip_matches_reference() {
    let script = compile_source("function f(a){ a[1]=7; return a[1]; } f(0);");
    let block = compile_function(&script, 0).unwrap();
    assert!(
        block
            .access_handoffs
            .iter()
            .any(|site| site.kind == AccessKind::Store)
    );
    let mut array = vec![int(1), int(2), int(3)];
    let (model, fallbacks, _) = run_script_with_access(
        &block,
        &[(Gpr::X0, int(0))],
        0x1000,
        &mut array,
        script.function_block(0).unwrap().constants(),
        1,
        1 << 40,
    );
    assert_eq!(fallbacks, 0);
    assert!(!model.exited);
    assert_eq!(model.x0, int(7));
    assert_eq!(array[1], int(7));

    let mut reference_array = vec![int(1), int(2), int(3)];
    let reference = reference_execute(
        &script.function_block(0).unwrap(),
        &[int(0)],
        int(0),
        &mut reference_array,
    );
    assert_eq!(model.x0, reference);
    assert_eq!(array, reference_array);
}

#[test]
fn script_dynamic_numeric_index_loop_matches_reference() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; i=i+1; } return s; } f(0,3);",
    );
    let block = compile_function(&script, 0).unwrap();
    assert!(!block.access_handoffs.is_empty());
    assert!(!block.osr_entries.is_empty());
    let mut array = vec![int(10), int(20), int(30)];
    let (model, fallbacks, osr_resumes) = run_script_with_access(
        &block,
        &[(Gpr::X0, int(0)), (Gpr::X1, int(3))],
        0x1000,
        &mut array,
        script.function_block(0).unwrap().constants(),
        1,
        1 << 40,
    );
    assert_eq!(fallbacks, 0);
    assert_eq!(osr_resumes, 0);
    assert!(!model.exited);
    assert_eq!(model.x0, int(60));

    let mut reference_array = vec![int(10), int(20), int(30)];
    let reference = reference_execute(
        &script.function_block(0).unwrap(),
        &[int(0), int(3)],
        int(0),
        &mut reference_array,
    );
    assert_eq!(model.x0, reference);

    // Invalidation falls back for each dynamic access at the real site PCs.
    let mut stale_array = vec![int(10), int(20), int(30)];
    let (stale, fallbacks, _) = run_script_with_access(
        &block,
        &[(Gpr::X0, int(0)), (Gpr::X1, int(3))],
        0x1000,
        &mut stale_array,
        script.function_block(0).unwrap().constants(),
        2,
        1 << 40,
    );
    assert_eq!(fallbacks, 3);
    assert_eq!(stale.x0, int(60));
}

#[test]
fn script_access_live_values_are_stack_visible() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; i=i+1; } return s; } f(0,3);",
    );
    let block = compile_function(&script, 0).unwrap();
    let site = block
        .access_handoffs
        .iter()
        .find(|site| {
            site.kind == AccessKind::Load
                && block.homes.contains_key(&site.base)
                && block.homes.contains_key(&site.property)
                && site.dst_home.is_some()
        })
        .expect("dynamic load site");
    let resume = block.access_resume(site).expect("access resume");
    let destination = site.dst.expect("load destination");
    assert!(
        resume
            .live
            .iter()
            .any(|value| value.register == destination && value.kind == ValueKind::Unknown)
    );
    assert_eq!(block.access_fallback_pc(site), site.pc);

    let map = block
        .linked
        .metadata
        .stack_maps
        .entries
        .iter()
        .find(|entry| entry.byte_offset == site.code_offset)
        .expect("stack map at the access branch");
    for register in [site.base, site.property] {
        match block.homes[&register] {
            ScriptHome::ArgReg(reg) | ScriptHome::Reg(reg) => {
                assert!(map.live_gprs.contains(&reg));
            }
            ScriptHome::Slot(slot) => {
                let absolute = block.linked.frame.spill_offset + slot * 8;
                assert!(map.spill_slots.contains(&absolute));
            }
        }
    }
}

#[test]
fn script_dynamic_access_loop_osr_budget_is_exact() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; i=i+1; } return s; } f(0,3);",
    );
    let block = compile_function(&script, 0).unwrap();
    for (budget, expected_resumes) in [(1u64, 3usize), (2, 1), (4, 0)] {
        let mut array = vec![int(10), int(20), int(30)];
        let (model, fallbacks, osr_resumes) = run_script_with_access(
            &block,
            &[(Gpr::X0, int(0)), (Gpr::X1, int(3))],
            0x1000,
            &mut array,
            script.function_block(0).unwrap().constants(),
            1,
            budget,
        );
        assert_eq!(fallbacks, 0);
        assert_eq!(osr_resumes, expected_resumes, "budget {budget}");
        assert!(!model.exited);
        assert_eq!(model.x0, int(60));
    }
}

#[test]
fn script_access_guard_counts_on_real_bytecode() {
    let script = compile_source(
        "function f(a,n){ var s=0,i=0; while(i<n){ s=s+a[i]; i=i+1; } return s; } f(0,3);",
    );
    let block = compile_function(&script, 0).unwrap();
    let site = block
        .access_handoffs
        .iter()
        .find(|site| site.kind == AccessKind::Load)
        .expect("real access site");
    let descriptor = AccessDescriptor::Dense(
        DenseArrayDescriptor::new(0x1111, 0x2222, 3, DenseKind::Int32, false, 0).unwrap(),
    );
    let full = compile_plan(descriptor, AccessKind::Load, site.pc, 1).unwrap();
    let reduced = compile_plan_with_mode(
        descriptor,
        AccessKind::Load,
        site.pc,
        1,
        PlanMode::StableShape,
    )
    .unwrap();
    assert_eq!(full.guards.len(), reduced.guards.len() + 3);
    assert_eq!(full.guard_branches.len(), full.guards.len());
    assert!(full.instruction_count() > reduced.instruction_count());
    assert!(StableGuard::new(descriptor, 1).check(&{
        let mut context = AccessContext::new(0x7000, 64, 0x1111, 0x2222, 3, int(0));
        context.epoch = 1;
        context
    }));

    let mut counters = AccessCounters::default();
    for index in 0..3 {
        let mut context = AccessContext::new(0x7000, 64, 0x1111, 0x2222, 3, int(index));
        context.epoch = 1;
        for element in 0..3 {
            context.memory.insert(
                0x7000 + element as u64 * 4,
                int(element + 1) as u32 as u64 & 0xff,
            );
        }
        counters.record(&reduced.execute(&context, 64));
    }
    assert_eq!(counters.validated_loads, 3);
    assert_eq!(counters.declined(), 0);
    assert!(
        full.instruction_count() - reduced.instruction_count() >= 6,
        "three guard comparisons and branches are removed from the loop"
    );
}
