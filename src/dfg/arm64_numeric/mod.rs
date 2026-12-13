// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGSpeculativeJIT.cpp,DFGSpeculativeJIT64.cpp}
//   Source/JavaScriptCore/assembler/{MacroAssemblerARM64.h,ARM64Assembler.h}
//   Source/JavaScriptCore/assembler/testmasm.cpp
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Pure ARM64 numeric code-generation plans for the optimizing DFG tier.
//!
//! This module models the instruction sequences the pinned ARM64 DFG emits for
//! double arithmetic, floating comparisons, integer conversions, checked Int32
//! arithmetic and a few numeric intrinsics. It also models exact speculation
//! bailouts. Nothing here emits executable memory, touches Air or Baseline, or
//! edits shared DFG internals; the model is a portable differential oracle and
//! the assembler text is Apple-syntax fixture material.

pub mod adapter;
pub mod bytecode_loop;
pub mod call_frame;
pub mod call_sim;
pub mod compare;
pub mod convert;
pub mod deopt;
pub mod double;
pub mod emitted;
pub mod encode;
pub mod exit;
pub mod hot_loop;
pub mod int32;
pub mod int52;
pub mod interval;
pub mod kernel;
pub mod loop_plan;

use std::fmt;

/// A general-purpose register number (`wN`/`xN`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Gpr(pub u8);

/// A double-precision floating-point register (`dN`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fpr(pub u8);

impl Gpr {
    fn w(self) -> String {
        format!("w{}", self.0)
    }
    fn x(self) -> String {
        format!("x{}", self.0)
    }
}

impl Fpr {
    fn d(self) -> String {
        format!("d{}", self.0)
    }
}

/// ARM64 condition codes used by the emitted sequences.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Condition {
    Eq,
    Ne,
    Hs,
    Lo,
    Mi,
    Pl,
    Hi,
    Ls,
    Ge,
    Lt,
    Gt,
    Le,
    Vs,
    Vc,
}

impl Condition {
    fn asm(self) -> &'static str {
        match self {
            Self::Eq => "eq",
            Self::Ne => "ne",
            Self::Hs => "hs",
            Self::Lo => "lo",
            Self::Mi => "mi",
            Self::Pl => "pl",
            Self::Hi => "hi",
            Self::Ls => "ls",
            Self::Ge => "ge",
            Self::Lt => "lt",
            Self::Gt => "gt",
            Self::Le => "le",
            Self::Vs => "vs",
            Self::Vc => "vc",
        }
    }
}

/// Why a speculation check exits to the baseline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BailoutKind {
    Overflow,
    NegativeZero,
    BadType,
    Int52Overflow,
    Truncation,
    Nan,
}

/// Register-recovery recipe attached to a bailout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Recovery {
    None,
    SpeculativeAdd,
    SpeculativeAddImmediate,
    SpeculativeAddSelf,
}

/// One exact speculation check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BailoutPlan {
    pub kind: BailoutKind,
    pub condition: Condition,
    pub recovery: Recovery,
}

/// A modelled ARM64 instruction. Operands are register numbers or labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Instruction {
    Fadd {
        dst: Fpr,
        lhs: Fpr,
        rhs: Fpr,
    },
    Fsub {
        dst: Fpr,
        lhs: Fpr,
        rhs: Fpr,
    },
    Fmul {
        dst: Fpr,
        lhs: Fpr,
        rhs: Fpr,
    },
    Fdiv {
        dst: Fpr,
        lhs: Fpr,
        rhs: Fpr,
    },
    Fabs {
        dst: Fpr,
        src: Fpr,
    },
    Fneg {
        dst: Fpr,
        src: Fpr,
    },
    Fsqrt {
        dst: Fpr,
        src: Fpr,
    },
    Fmin {
        dst: Fpr,
        lhs: Fpr,
        rhs: Fpr,
    },
    Fmax {
        dst: Fpr,
        lhs: Fpr,
        rhs: Fpr,
    },
    Frintn {
        dst: Fpr,
        src: Fpr,
    },
    Frintp {
        dst: Fpr,
        src: Fpr,
    },
    Frintm {
        dst: Fpr,
        src: Fpr,
    },
    Frintz {
        dst: Fpr,
        src: Fpr,
    },
    Fcmp {
        lhs: Fpr,
        rhs: Fpr,
    },
    FcmpZero {
        src: Fpr,
    },
    Cset {
        dst: Gpr,
        condition: Condition,
    },
    Csel {
        dst: Gpr,
        then: Gpr,
        otherwise: Gpr,
        condition: Condition,
    },
    MovImm32 {
        dst: Gpr,
        value: u32,
    },
    MovImm64 {
        dst: Gpr,
        value: u64,
    },
    FmovZero {
        dst: Fpr,
    },
    FmovBits {
        dst: Fpr,
        bits: u64,
    },
    FmovFromGpr {
        dst: Fpr,
        src: Gpr,
    },
    FmovToGpr {
        dst: Gpr,
        src: Fpr,
    },
    Lsr64 {
        dst: Gpr,
        src: Gpr,
        shift: u32,
    },
    Scvtf32 {
        dst: Fpr,
        src: Gpr,
    },
    Ucvtf32 {
        dst: Fpr,
        src: Gpr,
    },
    Scvtf64 {
        dst: Fpr,
        src: Gpr,
    },
    Ucvtf64 {
        dst: Fpr,
        src: Gpr,
    },
    Fcvtzs32 {
        dst: Gpr,
        src: Fpr,
    },
    Fcvtzs64 {
        dst: Gpr,
        src: Fpr,
    },
    Fcvtzu32 {
        dst: Gpr,
        src: Fpr,
    },
    Fcvtzu64 {
        dst: Gpr,
        src: Fpr,
    },
    Fjcvtzs {
        dst: Gpr,
        src: Fpr,
    },
    Mov32 {
        dst: Gpr,
        src: Gpr,
    },
    Mov64 {
        dst: Gpr,
        src: Gpr,
    },
    FmovFpr {
        dst: Fpr,
        src: Fpr,
    },
    LoadFrame32 {
        dst: Gpr,
        slot: u32,
    },
    LoadFrame64 {
        dst: Gpr,
        slot: u32,
    },
    LoadFrameFpr {
        dst: Fpr,
        slot: u32,
    },
    StoreFrame32 {
        src: Gpr,
        slot: u32,
    },
    StoreFrame64 {
        src: Gpr,
        slot: u32,
    },
    StoreFrameFpr {
        src: Fpr,
        slot: u32,
    },
    Call {
        builtin: u32,
    },
    Sxtw {
        dst: Gpr,
        src: Gpr,
    },
    Add32 {
        dst: Gpr,
        lhs: Gpr,
        rhs: Gpr,
    },
    Sub32 {
        dst: Gpr,
        lhs: Gpr,
        rhs: Gpr,
    },
    Mul32 {
        dst: Gpr,
        lhs: Gpr,
        rhs: Gpr,
    },
    Neg32 {
        dst: Gpr,
        src: Gpr,
    },
    And32 {
        dst: Gpr,
        lhs: Gpr,
        rhs: Gpr,
    },
    Eor32 {
        dst: Gpr,
        lhs: Gpr,
        rhs: Gpr,
    },
    Tst32 {
        lhs: Gpr,
        rhs: Gpr,
    },
    Lsl32 {
        dst: Gpr,
        src: Gpr,
        shift: u32,
    },
    Asr32 {
        dst: Gpr,
        src: Gpr,
        shift: u32,
    },
    Add64 {
        dst: Gpr,
        lhs: Gpr,
        rhs: Gpr,
    },
    Sub64 {
        dst: Gpr,
        lhs: Gpr,
        rhs: Gpr,
    },
    Cmp32 {
        lhs: Gpr,
        rhs: Gpr,
    },
    Cmp64 {
        lhs: Gpr,
        rhs: Gpr,
    },
    B {
        target: u32,
    },
    Bcond {
        condition: Condition,
        target: u32,
    },
    Label(u32),
    BailoutIf(BailoutPlan),
}

impl Instruction {
    /// Apple assembler syntax for fixture comparisons.
    pub fn apple_asm(&self) -> String {
        match self {
            Self::Fadd { dst, lhs, rhs } => format!("fadd {}, {}, {}", dst.d(), lhs.d(), rhs.d()),
            Self::Fsub { dst, lhs, rhs } => format!("fsub {}, {}, {}", dst.d(), lhs.d(), rhs.d()),
            Self::Fmul { dst, lhs, rhs } => format!("fmul {}, {}, {}", dst.d(), lhs.d(), rhs.d()),
            Self::Fdiv { dst, lhs, rhs } => format!("fdiv {}, {}, {}", dst.d(), lhs.d(), rhs.d()),
            Self::Fabs { dst, src } => format!("fabs {}, {}", dst.d(), src.d()),
            Self::Fneg { dst, src } => format!("fneg {}, {}", dst.d(), src.d()),
            Self::Fsqrt { dst, src } => format!("fsqrt {}, {}", dst.d(), src.d()),
            Self::Fmin { dst, lhs, rhs } => format!("fmin {}, {}, {}", dst.d(), lhs.d(), rhs.d()),
            Self::Fmax { dst, lhs, rhs } => format!("fmax {}, {}, {}", dst.d(), lhs.d(), rhs.d()),
            Self::Frintn { dst, src } => format!("frintn {}, {}", dst.d(), src.d()),
            Self::Frintp { dst, src } => format!("frintp {}, {}", dst.d(), src.d()),
            Self::Frintm { dst, src } => format!("frintm {}, {}", dst.d(), src.d()),
            Self::Frintz { dst, src } => format!("frintz {}, {}", dst.d(), src.d()),
            Self::Fcmp { lhs, rhs } => format!("fcmp {}, {}", lhs.d(), rhs.d()),
            Self::FcmpZero { src } => format!("fcmp {}, #0.0", src.d()),
            Self::Cset { dst, condition } => {
                format!("cset {}, {}", dst.w(), condition.asm())
            }
            Self::Csel {
                dst,
                then,
                otherwise,
                condition,
            } => format!(
                "csel {}, {}, {}, {}",
                dst.w(),
                then.w(),
                otherwise.w(),
                condition.asm()
            ),
            Self::MovImm32 { dst, value } => format!("mov {}, #{}", dst.w(), value),
            Self::MovImm64 { dst, value } => format!("mov {}, #{}", dst.x(), value),
            Self::FmovZero { dst } => format!("fmov {}, #0.0", dst.d()),
            Self::FmovBits { dst, bits } => format!("fmov {}, #bits(0x{bits:016x})", dst.d()),
            Self::FmovFromGpr { dst, src } => format!("fmov {}, {}", dst.d(), src.x()),
            Self::FmovToGpr { dst, src } => format!("fmov {}, {}", dst.x(), src.d()),
            Self::Lsr64 { dst, src, shift } => {
                format!("lsr {}, {}, #{}", dst.x(), src.x(), shift)
            }
            Self::Scvtf32 { dst, src } => format!("scvtf {}, {}", dst.d(), src.w()),
            Self::Ucvtf32 { dst, src } => format!("ucvtf {}, {}", dst.d(), src.w()),
            Self::Scvtf64 { dst, src } => format!("scvtf {}, {}", dst.d(), src.x()),
            Self::Ucvtf64 { dst, src } => format!("ucvtf {}, {}", dst.d(), src.x()),
            Self::Fcvtzs32 { dst, src } => format!("fcvtzs {}, {}", dst.w(), src.d()),
            Self::Fcvtzs64 { dst, src } => format!("fcvtzs {}, {}", dst.x(), src.d()),
            Self::Fcvtzu32 { dst, src } => format!("fcvtzu {}, {}", dst.w(), src.d()),
            Self::Fcvtzu64 { dst, src } => format!("fcvtzu {}, {}", dst.x(), src.d()),
            Self::Fjcvtzs { dst, src } => format!("fjcvtzs {}, {}", dst.w(), src.d()),
            Self::Mov32 { dst, src } => format!("mov {}, {}", dst.w(), src.w()),
            Self::Mov64 { dst, src } => format!("mov {}, {}", dst.x(), src.x()),
            Self::FmovFpr { dst, src } => format!("fmov {}, {}", dst.d(), src.d()),
            Self::LoadFrame32 { dst, slot } => {
                format!("ldr {}, [x28, #{}]", dst.w(), slot * 8)
            }
            Self::LoadFrame64 { dst, slot } => {
                format!("ldr {}, [x28, #{}]", dst.x(), slot * 8)
            }
            Self::LoadFrameFpr { dst, slot } => {
                format!("ldr {}, [x28, #{}]", dst.d(), slot * 8)
            }
            Self::StoreFrame32 { src, slot } => {
                format!("str {}, [x28, #{}]", src.w(), slot * 8)
            }
            Self::StoreFrame64 { src, slot } => {
                format!("str {}, [x28, #{}]", src.x(), slot * 8)
            }
            Self::StoreFrameFpr { src, slot } => {
                format!("str {}, [x28, #{}]", src.d(), slot * 8)
            }
            Self::Call { builtin } => format!("bl call_{builtin}"),
            Self::Sxtw { dst, src } => format!("sxtw {}, {}", dst.x(), src.w()),
            Self::Add32 { dst, lhs, rhs } => format!("add {}, {}, {}", dst.w(), lhs.w(), rhs.w()),
            Self::Sub32 { dst, lhs, rhs } => format!("sub {}, {}, {}", dst.w(), lhs.w(), rhs.w()),
            Self::Mul32 { dst, lhs, rhs } => format!("mul {}, {}, {}", dst.w(), lhs.w(), rhs.w()),
            Self::Neg32 { dst, src } => format!("neg {}, {}", dst.w(), src.w()),
            Self::And32 { dst, lhs, rhs } => format!("and {}, {}, {}", dst.w(), lhs.w(), rhs.w()),
            Self::Eor32 { dst, lhs, rhs } => format!("eor {}, {}, {}", dst.w(), lhs.w(), rhs.w()),
            Self::Tst32 { lhs, rhs } => format!("tst {}, {}", lhs.w(), rhs.w()),
            Self::Lsl32 { dst, src, shift } => format!("lsl {}, {}, #{}", dst.w(), src.w(), shift),
            Self::Asr32 { dst, src, shift } => format!("asr {}, {}, #{}", dst.w(), src.w(), shift),
            Self::Add64 { dst, lhs, rhs } => format!("add {}, {}, {}", dst.x(), lhs.x(), rhs.x()),
            Self::Sub64 { dst, lhs, rhs } => format!("sub {}, {}, {}", dst.x(), lhs.x(), rhs.x()),
            Self::Cmp32 { lhs, rhs } => format!("cmp {}, {}", lhs.w(), rhs.w()),
            Self::Cmp64 { lhs, rhs } => format!("cmp {}, {}", lhs.x(), rhs.x()),
            Self::B { target } => format!("b L{target}"),
            Self::Bcond { condition, target } => {
                format!("b.{} L{target}", condition.asm())
            }
            Self::Label(id) => format!("L{id}:"),
            Self::BailoutIf(plan) => {
                format!(
                    "b.{} Lbailout // {:?} {:?}",
                    plan.condition.asm(),
                    plan.kind,
                    plan.recovery
                )
            }
        }
    }
}

/// NZCV condition flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub n: bool,
    pub z: bool,
    pub c: bool,
    pub v: bool,
}

fn condition_holds(condition: Condition, flags: Flags) -> bool {
    match condition {
        Condition::Eq => flags.z,
        Condition::Ne => !flags.z,
        Condition::Hs => flags.c,
        Condition::Lo => !flags.c,
        Condition::Mi => flags.n,
        Condition::Pl => !flags.n,
        Condition::Hi => flags.c && !flags.z,
        Condition::Ls => !flags.c || flags.z,
        Condition::Ge => flags.n == flags.v,
        Condition::Lt => flags.n != flags.v,
        Condition::Gt => !flags.z && flags.n == flags.v,
        Condition::Le => flags.z || flags.n != flags.v,
        Condition::Vs => flags.v,
        Condition::Vc => !flags.v,
    }
}

/// The observable result of running a sequence in the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunOutcome {
    Completed,
    Bailed(BailoutKind),
}

/// A portable ARM64 register/flags machine for differential tests.
#[derive(Clone, Debug)]
pub struct Machine {
    pub gpr: [u64; 32],
    pub fpr: [u64; 32],
    pub frame: Vec<u64>,
    pub flags: Flags,
    pub pc: usize,
    pub outcome: RunOutcome,
    /// Instruction index that bailed out, when `outcome` is `Bailed`.
    pub bailout_pc: Option<usize>,
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

impl Machine {
    pub fn new() -> Self {
        Self {
            gpr: [0; 32],
            fpr: [0; 32],
            frame: Vec::new(),
            flags: Flags::default(),
            pc: 0,
            outcome: RunOutcome::Completed,
            bailout_pc: None,
        }
    }

    pub fn set_f64(&mut self, register: Fpr, value: f64) {
        self.fpr[register.0 as usize] = value.to_bits();
    }

    pub fn f64(&self, register: Fpr) -> f64 {
        f64::from_bits(self.fpr[register.0 as usize])
    }

    pub fn set_u64(&mut self, register: Gpr, value: u64) {
        self.gpr[register.0 as usize] = value;
    }

    pub fn u64(&self, register: Gpr) -> u64 {
        self.gpr[register.0 as usize]
    }

    pub fn ensure_frame(&mut self, slots: usize) {
        if self.frame.len() < slots {
            self.frame.resize(slots, 0);
        }
    }

    pub fn set_frame_u64(&mut self, slot: u32, value: u64) {
        self.ensure_frame(slot as usize + 1);
        self.frame[slot as usize] = value;
    }

    pub fn frame_u64(&self, slot: u32) -> u64 {
        self.frame.get(slot as usize).copied().unwrap_or(0)
    }

    pub fn set_frame_f64(&mut self, slot: u32, value: f64) {
        self.set_frame_u64(slot, value.to_bits());
    }

    pub fn frame_f64(&self, slot: u32) -> f64 {
        f64::from_bits(self.frame_u64(slot))
    }

    pub fn run(&mut self, code: &[Instruction]) -> RunOutcome {
        self.run_from(code, 0)
    }

    /// Run `code` starting at `start`, used for OSR entry at a loop header.
    pub fn run_from(&mut self, code: &[Instruction], start: usize) -> RunOutcome {
        self.try_run_from(code, start, 1_000_000)
            .expect("ARM64 model step limit")
    }

    /// Bounded variant of [`Machine::run_from`]. Returns `None` instead of
    /// panicking when the step budget is exhausted.
    pub fn try_run_from(
        &mut self,
        code: &[Instruction],
        start: usize,
        max_steps: usize,
    ) -> Option<RunOutcome> {
        self.pc = start;
        self.outcome = RunOutcome::Completed;
        self.bailout_pc = None;
        let labels: Vec<(u32, usize)> = code
            .iter()
            .enumerate()
            .filter_map(|(index, instruction)| match instruction {
                Instruction::Label(id) => Some((*id, index)),
                _ => None,
            })
            .collect();
        let label = |id: u32| {
            labels
                .iter()
                .find(|(candidate, _)| *candidate == id)
                .map(|(_, index)| *index)
                .expect("label exists")
        };
        let mut steps = 0usize;
        while self.pc < code.len() {
            steps += 1;
            if steps > max_steps {
                return None;
            }
            let instruction = &code[self.pc];
            match instruction {
                Instruction::Label(_) => {}
                Instruction::B { target } => {
                    self.pc = label(*target);
                    continue;
                }
                Instruction::Bcond { condition, target } => {
                    if condition_holds(*condition, self.flags) {
                        self.pc = label(*target);
                        continue;
                    }
                }
                Instruction::BailoutIf(plan) => {
                    if condition_holds(plan.condition, self.flags) {
                        self.outcome = RunOutcome::Bailed(plan.kind);
                        self.bailout_pc = Some(self.pc);
                        return Some(self.outcome);
                    }
                }
                Instruction::Fadd { dst, lhs, rhs } => {
                    self.set_f64(*dst, self.f64(*lhs) + self.f64(*rhs));
                }
                Instruction::Fsub { dst, lhs, rhs } => {
                    self.set_f64(*dst, self.f64(*lhs) - self.f64(*rhs));
                }
                Instruction::Fmul { dst, lhs, rhs } => {
                    self.set_f64(*dst, self.f64(*lhs) * self.f64(*rhs));
                }
                Instruction::Fdiv { dst, lhs, rhs } => {
                    self.set_f64(*dst, self.f64(*lhs) / self.f64(*rhs));
                }
                Instruction::Fabs { dst, src } => {
                    self.set_f64(*dst, self.f64(*src).abs());
                }
                Instruction::Fneg { dst, src } => {
                    self.set_f64(*dst, -self.f64(*src));
                }
                Instruction::Fsqrt { dst, src } => {
                    self.set_f64(*dst, self.f64(*src).sqrt());
                }
                Instruction::Fmin { dst, lhs, rhs } => {
                    self.set_f64(*dst, arm64_fmin(self.f64(*lhs), self.f64(*rhs)));
                }
                Instruction::Fmax { dst, lhs, rhs } => {
                    self.set_f64(*dst, arm64_fmax(self.f64(*lhs), self.f64(*rhs)));
                }
                Instruction::Frintn { dst, src } => {
                    self.set_f64(*dst, self.f64(*src).round_ties_even());
                }
                Instruction::Frintp { dst, src } => {
                    self.set_f64(*dst, self.f64(*src).ceil());
                }
                Instruction::Frintm { dst, src } => {
                    self.set_f64(*dst, self.f64(*src).floor());
                }
                Instruction::Frintz { dst, src } => {
                    self.set_f64(*dst, self.f64(*src).trunc());
                }
                Instruction::Fcmp { lhs, rhs } => {
                    self.flags = float_flags(self.f64(*lhs), self.f64(*rhs));
                }
                Instruction::FcmpZero { src } => {
                    self.flags = float_flags(self.f64(*src), 0.0);
                }
                Instruction::Cset { dst, condition } => {
                    self.gpr[dst.0 as usize] = u64::from(condition_holds(*condition, self.flags));
                }
                Instruction::Csel {
                    dst,
                    then,
                    otherwise,
                    condition,
                } => {
                    let value = if condition_holds(*condition, self.flags) {
                        self.gpr[then.0 as usize]
                    } else {
                        self.gpr[otherwise.0 as usize]
                    };
                    self.gpr[dst.0 as usize] = value;
                }
                Instruction::MovImm32 { dst, value } => {
                    self.gpr[dst.0 as usize] = u64::from(*value);
                }
                Instruction::MovImm64 { dst, value } => {
                    self.gpr[dst.0 as usize] = *value;
                }
                Instruction::FmovZero { dst } => {
                    self.fpr[dst.0 as usize] = 0.0f64.to_bits();
                }
                Instruction::FmovBits { dst, bits } => {
                    self.fpr[dst.0 as usize] = *bits;
                }
                Instruction::FmovFromGpr { dst, src } => {
                    self.fpr[dst.0 as usize] = self.gpr[src.0 as usize];
                }
                Instruction::FmovToGpr { dst, src } => {
                    self.gpr[dst.0 as usize] = self.fpr[src.0 as usize];
                }
                Instruction::Lsr64 { dst, src, shift } => {
                    self.gpr[dst.0 as usize] = self.gpr[src.0 as usize] >> (shift & 63);
                }
                Instruction::Scvtf32 { dst, src } => {
                    self.set_f64(*dst, f64::from(self.gpr[src.0 as usize] as i32));
                }
                Instruction::Ucvtf32 { dst, src } => {
                    self.set_f64(*dst, f64::from(self.gpr[src.0 as usize] as u32));
                }
                Instruction::Scvtf64 { dst, src } => {
                    self.set_f64(*dst, self.gpr[src.0 as usize] as i64 as f64);
                }
                Instruction::Ucvtf64 { dst, src } => {
                    self.set_f64(*dst, self.gpr[src.0 as usize] as f64);
                }
                Instruction::Fcvtzs32 { dst, src } => {
                    self.gpr[dst.0 as usize] = self.f64(*src) as i32 as u64;
                }
                Instruction::Fcvtzs64 { dst, src } => {
                    self.gpr[dst.0 as usize] = self.f64(*src) as i64 as u64;
                }
                Instruction::Fcvtzu32 { dst, src } => {
                    self.gpr[dst.0 as usize] = self.f64(*src) as u32 as u64;
                }
                Instruction::Fcvtzu64 { dst, src } => {
                    self.gpr[dst.0 as usize] = self.f64(*src) as u64;
                }
                Instruction::Fjcvtzs { dst, src } => {
                    self.gpr[dst.0 as usize] =
                        u64::from(to_int32_javascript(self.f64(*src)) as u32);
                }
                Instruction::Mov32 { dst, src } => {
                    self.gpr[dst.0 as usize] = self.gpr[src.0 as usize] & 0xffff_ffff;
                }
                Instruction::Mov64 { dst, src } => {
                    self.gpr[dst.0 as usize] = self.gpr[src.0 as usize];
                }
                Instruction::FmovFpr { dst, src } => {
                    self.fpr[dst.0 as usize] = self.fpr[src.0 as usize];
                }
                Instruction::LoadFrame32 { dst, slot } => {
                    self.gpr[dst.0 as usize] = self.frame_u64(*slot) & 0xffff_ffff;
                }
                Instruction::LoadFrame64 { dst, slot } => {
                    self.gpr[dst.0 as usize] = self.frame_u64(*slot);
                }
                Instruction::LoadFrameFpr { dst, slot } => {
                    self.fpr[dst.0 as usize] = self.frame_u64(*slot);
                }
                Instruction::StoreFrame32 { src, slot } => {
                    let value = self.gpr[src.0 as usize] & 0xffff_ffff;
                    self.set_frame_u64(*slot, value);
                }
                Instruction::StoreFrame64 { src, slot } => {
                    self.set_frame_u64(*slot, self.gpr[src.0 as usize]);
                }
                Instruction::StoreFrameFpr { src, slot } => {
                    self.set_frame_u64(*slot, self.fpr[src.0 as usize]);
                }
                Instruction::Call { builtin } => {
                    let gpr_result = match builtin {
                        1 => Some(u64::from(
                            (self.gpr[0] as u32).wrapping_add(self.gpr[1] as u32),
                        )),
                        _ => Some(self.gpr[0]),
                    };
                    let fpr_result = match builtin {
                        3 => Some(self.fpr[0].wrapping_add(self.fpr[1])),
                        _ => Some(self.fpr[0]),
                    };
                    let saved_gpr: [u64; 10] = std::array::from_fn(|index| self.gpr[19 + index]);
                    let saved_fpr: [u64; 8] = std::array::from_fn(|index| self.fpr[8 + index]);
                    self.gpr = [0; 32];
                    self.fpr = [0; 32];
                    for (index, value) in saved_gpr.into_iter().enumerate() {
                        self.gpr[19 + index] = value;
                    }
                    for (index, value) in saved_fpr.into_iter().enumerate() {
                        self.fpr[8 + index] = value;
                    }
                    if *builtin == 2 || *builtin == 3 {
                        self.fpr[0] = fpr_result.unwrap_or(0);
                    } else {
                        self.gpr[0] = gpr_result.unwrap_or(0);
                    }
                }
                Instruction::Sxtw { dst, src } => {
                    let value = self.gpr[src.0 as usize] as u32 as i32;
                    self.gpr[dst.0 as usize] = value as i64 as u64;
                }
                Instruction::Add32 { dst, lhs, rhs } => {
                    let left = self.gpr[lhs.0 as usize] as u32;
                    let right = self.gpr[rhs.0 as usize] as u32;
                    let (result, carry) = left.overflowing_add(right);
                    self.gpr[dst.0 as usize] = u64::from(result);
                    self.flags = add_flags(left, right, result, carry);
                }
                Instruction::Sub32 { dst, lhs, rhs } => {
                    let left = self.gpr[lhs.0 as usize] as u32;
                    let right = self.gpr[rhs.0 as usize] as u32;
                    let (result, borrow) = left.overflowing_sub(right);
                    self.gpr[dst.0 as usize] = u64::from(result);
                    self.flags = sub_flags(left, right, result, borrow);
                }
                Instruction::Mul32 { dst, lhs, rhs } => {
                    let left = self.gpr[lhs.0 as usize] as u32;
                    let right = self.gpr[rhs.0 as usize] as u32;
                    let result = left.wrapping_mul(right);
                    self.gpr[dst.0 as usize] = u64::from(result);
                    let wide = i64::from(left as i32) * i64::from(right as i32);
                    self.flags = Flags {
                        n: (result as i32) < 0,
                        z: result == 0,
                        c: false,
                        v: wide != i64::from(result as i32),
                    };
                }
                Instruction::Neg32 { dst, src } => {
                    let value = self.gpr[src.0 as usize] as u32;
                    let result = 0u32.wrapping_sub(value);
                    self.gpr[dst.0 as usize] = u64::from(result);
                    self.flags = Flags {
                        n: (result as i32) < 0,
                        z: result == 0,
                        c: value == 0,
                        v: value == 0x8000_0000,
                    };
                }
                Instruction::And32 { dst, lhs, rhs } => {
                    let result =
                        (self.gpr[lhs.0 as usize] as u32) & (self.gpr[rhs.0 as usize] as u32);
                    self.gpr[dst.0 as usize] = u64::from(result);
                    self.flags = Flags {
                        n: (result as i32) < 0,
                        z: result == 0,
                        c: false,
                        v: false,
                    };
                }
                Instruction::Eor32 { dst, lhs, rhs } => {
                    let result =
                        (self.gpr[lhs.0 as usize] as u32) ^ (self.gpr[rhs.0 as usize] as u32);
                    self.gpr[dst.0 as usize] = u64::from(result);
                    self.flags = Flags {
                        n: (result as i32) < 0,
                        z: result == 0,
                        c: false,
                        v: false,
                    };
                }
                Instruction::Tst32 { lhs, rhs } => {
                    let result =
                        (self.gpr[lhs.0 as usize] as u32) & (self.gpr[rhs.0 as usize] as u32);
                    self.flags = Flags {
                        n: (result as i32) < 0,
                        z: result == 0,
                        c: false,
                        v: false,
                    };
                }
                Instruction::Lsl32 { dst, src, shift } => {
                    let result = (self.gpr[src.0 as usize] as u32) << (shift & 31);
                    self.gpr[dst.0 as usize] = u64::from(result);
                    self.flags = Flags {
                        n: (result as i32) < 0,
                        z: result == 0,
                        c: false,
                        v: false,
                    };
                }
                Instruction::Asr32 { dst, src, shift } => {
                    let result = (self.gpr[src.0 as usize] as u32 as i32) >> (shift & 31);
                    self.gpr[dst.0 as usize] = result as u32 as u64;
                    self.flags = Flags {
                        n: result < 0,
                        z: result == 0,
                        c: false,
                        v: false,
                    };
                }
                Instruction::Add64 { dst, lhs, rhs } => {
                    let left = self.gpr[lhs.0 as usize];
                    let right = self.gpr[rhs.0 as usize];
                    let (result, carry) = left.overflowing_add(right);
                    self.gpr[dst.0 as usize] = result;
                    self.flags = add_flags64(left, right, result, carry);
                }
                Instruction::Sub64 { dst, lhs, rhs } => {
                    let left = self.gpr[lhs.0 as usize];
                    let right = self.gpr[rhs.0 as usize];
                    let (result, borrow) = left.overflowing_sub(right);
                    self.gpr[dst.0 as usize] = result;
                    self.flags = sub_flags64(left, right, result, borrow);
                }
                Instruction::Cmp32 { lhs, rhs } => {
                    let left = self.gpr[lhs.0 as usize] as u32;
                    let right = self.gpr[rhs.0 as usize] as u32;
                    let (result, borrow) = left.overflowing_sub(right);
                    self.flags = sub_flags(left, right, result, borrow);
                }
                Instruction::Cmp64 { lhs, rhs } => {
                    let left = self.gpr[lhs.0 as usize];
                    let right = self.gpr[rhs.0 as usize];
                    let (result, borrow) = left.overflowing_sub(right);
                    self.flags = sub_flags64(left, right, result, borrow);
                }
            }
            self.pc += 1;
        }
        Some(self.outcome)
    }
}

fn add_flags(left: u32, right: u32, result: u32, carry: bool) -> Flags {
    let (_, overflow) = (left as i32).overflowing_add(right as i32);
    Flags {
        n: (result as i32) < 0,
        z: result == 0,
        c: carry,
        v: overflow,
    }
}

fn sub_flags(left: u32, right: u32, result: u32, borrow: bool) -> Flags {
    let (_, overflow) = (left as i32).overflowing_sub(right as i32);
    Flags {
        n: (result as i32) < 0,
        z: result == 0,
        c: !borrow,
        v: overflow,
    }
}

fn add_flags64(left: u64, right: u64, result: u64, carry: bool) -> Flags {
    let (_, overflow) = (left as i64).overflowing_add(right as i64);
    Flags {
        n: (result as i64) < 0,
        z: result == 0,
        c: carry,
        v: overflow,
    }
}

fn sub_flags64(left: u64, right: u64, result: u64, borrow: bool) -> Flags {
    let (_, overflow) = (left as i64).overflowing_sub(right as i64);
    Flags {
        n: (result as i64) < 0,
        z: result == 0,
        c: !borrow,
        v: overflow,
    }
}

fn float_flags(left: f64, right: f64) -> Flags {
    if left.is_nan() || right.is_nan() {
        return Flags {
            n: false,
            z: false,
            c: true,
            v: true,
        };
    }
    if left < right {
        Flags {
            n: true,
            z: false,
            c: false,
            v: false,
        }
    } else if left == right {
        Flags {
            n: false,
            z: true,
            c: true,
            v: false,
        }
    } else {
        Flags {
            n: false,
            z: false,
            c: true,
            v: false,
        }
    }
}

/// ARM64 `fmin`: NaN propagates and signed zero is ordered.
pub fn arm64_fmin(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::from_bits(0x7ff8_0000_0000_0000)
    } else if left == right {
        if left.is_sign_negative() { left } else { right }
    } else if left < right {
        left
    } else {
        right
    }
}

/// ARM64 `fmax`: NaN propagates and signed zero is ordered.
pub fn arm64_fmax(left: f64, right: f64) -> f64 {
    if left.is_nan() || right.is_nan() {
        f64::from_bits(0x7ff8_0000_0000_0000)
    } else if left == right {
        if left.is_sign_positive() { left } else { right }
    } else if left > right {
        left
    } else {
        right
    }
}

/// JavaScript `ToInt32` as implemented by ARM64 `fjcvtzs`.
pub fn to_int32_javascript(value: f64) -> i32 {
    if !value.is_finite() || value == 0.0 {
        return 0;
    }
    let truncated = value.trunc();
    let modulo = truncated.rem_euclid(4_294_967_296.0);
    modulo as u32 as i32
}

/// Formats a sequence as Apple assembler lines.
pub fn apple_assembly(code: &[Instruction]) -> Vec<String> {
    code.iter().map(Instruction::apple_asm).collect()
}

impl fmt::Display for Gpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "x{}", self.0)
    }
}

impl fmt::Display for Fpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "d{}", self.0)
    }
}
