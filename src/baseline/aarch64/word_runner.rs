// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/{JIT.cpp,JITCall.cpp,JITArithmetic.cpp,AssemblyHelpers.h}
//   Source/JavaScriptCore/assembler/MacroAssemblerARM64.h
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Safe bounded decoder/executor for the ARM64 words emitted by the script
//! compiler. This executes real generated arithmetic, branches, frames and
//! handoff stubs; it never publishes code and is not wired into shared
//! dispatch. Indexed accesses use the checked access-plan words, with a
//! reference fallback for declined guards.

use std::collections::BTreeMap;

use crate::bytecode::{FIRST_CONSTANT_REGISTER, Value};
use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;

use super::access::{AccessError, AccessGuard, AccessKind, AccessOutcome, StableDescriptorCache};
use super::runner::{ObjectId, RunnerConfig, RunnerError, RuntimeObjects, descriptor_tag};
use super::script::{
    BlockClass, CompiledScriptBlock, OsrEntry, ScriptError, ScriptSlowExitKind, TypedStackValue,
    compile_block,
};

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

/// Bounded policy for a word runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WordConfig {
    pub runner: RunnerConfig,
    pub budget: u64,
    pub max_call_depth: usize,
    pub max_nested_steps: usize,
    pub safepoint_interval: Option<usize>,
}

impl Default for WordConfig {
    fn default() -> Self {
        Self {
            runner: RunnerConfig::default(),
            budget: 1 << 20,
            max_call_depth: 8,
            max_nested_steps: 4096,
            safepoint_interval: None,
        }
    }
}

/// One ABI argument for the word runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordArg {
    Number(u64),
    Object(ObjectId),
    Function(u64),
}

/// Deterministic word-runner counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WordCounters {
    pub steps: usize,
    pub nested_steps: usize,
    pub calls: usize,
    pub osr_resumes: usize,
    pub side_exits: usize,
    pub hot_loads: usize,
    pub hot_stores: usize,
    pub slow_loads: usize,
    pub slow_stores: usize,
    pub declines: usize,
    pub refreshes: usize,
    pub plans_compiled: usize,
    pub safepoints: usize,
    pub collections: usize,
    pub guard_failures: usize,
}

/// One pre-restore side exit with exact bytecode PC and live register state.
#[derive(Debug, Clone, PartialEq)]
pub struct WordSideExit {
    pub pc: usize,
    pub resume_pc: usize,
    pub reason: ScriptSlowExitKind,
    pub live: Vec<TypedStackValue>,
    pub state: WordState,
}

/// Flags carried between ARM64 integer instructions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WordFlags {
    pub n: bool,
    pub z: bool,
    pub c: bool,
    pub v: bool,
}

/// One access guard decline with exact plan metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordAccessSlow {
    pub pc: usize,
    pub guard: AccessGuard,
    pub slow_offset: usize,
}

/// Architectural state after a bounded decoded run.
#[derive(Debug, Clone, PartialEq)]
pub struct WordState {
    pub x: [u64; 32],
    pub fpr: [f64; 32],
    pub memory: BTreeMap<u64, u64>,
    pub flags: WordFlags,
    pub sp: u64,
}

/// Result of a bounded decoded run.
#[derive(Debug, Clone, PartialEq)]
pub struct WordOutcome {
    pub value: u64,
    pub steps: usize,
    pub counters: WordCounters,
    pub state: WordState,
    pub side_exit: Option<WordSideExit>,
    pub access_slows: Vec<WordAccessSlow>,
}

/// Failure from decoding or executing generated words.
#[derive(Debug, Clone, PartialEq)]
pub enum WordError {
    Runner(RunnerError),
    Limit {
        what: &'static str,
        limit: usize,
        actual: usize,
    },
    StepLimit {
        limit: usize,
    },
    SideExit(Box<WordSideExit>),
    Declined {
        pc: usize,
        reason: &'static str,
    },
    UnsupportedWord {
        pc: usize,
        word: u32,
    },
    CallDeclined {
        pc: usize,
        reason: &'static str,
    },
    AccessDeclined {
        pc: usize,
    },
}

impl From<RunnerError> for WordError {
    fn from(error: RunnerError) -> Self {
        Self::Runner(error)
    }
}

impl From<ScriptError> for WordError {
    fn from(error: ScriptError) -> Self {
        Self::Runner(RunnerError::Compile(error))
    }
}

impl From<AccessError> for WordError {
    fn from(error: AccessError) -> Self {
        Self::Runner(RunnerError::Access(error))
    }
}

#[derive(Clone)]
struct Leaf<'a> {
    block: crate::compiler::BlockView<'a>,
    compiled: CompiledScriptBlock,
    class: BlockClass,
}

/// Safe, opt-in executor for one compiled function's emitted words.
pub struct WordRunner<'a> {
    block: crate::compiler::BlockView<'a>,
    compiled: CompiledScriptBlock,
    class: BlockClass,
    constants: Vec<RuntimeValue>,
    config: WordConfig,
    leaves: BTreeMap<u64, Leaf<'a>>,
    caches: BTreeMap<(usize, u64), StableDescriptorCache>,
    counters: WordCounters,
    access_branch: Option<usize>,
    call_branch: Option<usize>,
    slow_branch: Option<usize>,
    abi_args: [u64; 8],
    access_slows: Vec<WordAccessSlow>,
}

impl<'a> WordRunner<'a> {
    pub fn new(
        block: crate::compiler::BlockView<'a>,
        class: BlockClass,
        config: WordConfig,
    ) -> Result<Self, WordError> {
        let compiled = compile_block(block, class)?;
        Self::from_compiled(block, compiled, class, config)
    }

    fn from_compiled(
        block: crate::compiler::BlockView<'a>,
        compiled: CompiledScriptBlock,
        class: BlockClass,
        config: WordConfig,
    ) -> Result<Self, WordError> {
        let words = compiled.linked.code_size / 4;
        if words > config.runner.max_instructions {
            return Err(WordError::Limit {
                what: "instructions",
                limit: config.runner.max_instructions,
                actual: words,
            });
        }
        if compiled.linked.frame.spill_bytes as usize > config.runner.max_scratch_bytes {
            return Err(WordError::Limit {
                what: "scratch-bytes",
                limit: config.runner.max_scratch_bytes,
                actual: compiled.linked.frame.spill_bytes as usize,
            });
        }
        let constants = block.constants().to_vec();
        Ok(Self {
            block,
            compiled,
            class,
            constants,
            config,
            leaves: BTreeMap::new(),
            caches: BTreeMap::new(),
            counters: WordCounters::default(),
            access_branch: None,
            call_branch: None,
            slow_branch: None,
            abi_args: [0; 8],
            access_slows: Vec::new(),
        })
    }

    /// Register an effect-free numeric leaf addressable by `handle`.
    #[must_use]
    pub fn osr_entries(&self) -> &[OsrEntry] {
        &self.compiled.osr_entries
    }

    #[must_use]
    pub fn access_sites(&self) -> &[super::script::AccessHandoffSite] {
        &self.compiled.access_handoffs
    }

    #[must_use]
    pub fn access_stub_offset(&self) -> usize {
        self.compiled.access_stub_offset
    }

    #[must_use]
    pub fn call_stub_offset(&self) -> usize {
        self.compiled.call_stub_offset
    }

    #[must_use]
    pub fn slow_stub_offset(&self) -> Option<usize> {
        self.compiled
            .slow_exits
            .first()
            .map(|exit| exit.target_offset)
    }

    #[must_use]
    pub fn call_sites(&self) -> &[super::script::CallHandoffSite] {
        &self.compiled.call_handoffs
    }

    #[must_use]
    pub fn code_bytes(&self) -> &[u8] {
        self.compiled.linked.bytes()
    }

    #[must_use]
    pub fn frame_size(&self) -> u32 {
        self.compiled.linked.frame.frame_size
    }

    pub fn add_leaf(
        &mut self,
        handle: u64,
        block: crate::compiler::BlockView<'a>,
        class: BlockClass,
    ) -> Result<(), WordError> {
        let compiled = compile_block(block, class)?;
        if !compiled.access_handoffs.is_empty() || !compiled.call_handoffs.is_empty() {
            return Err(WordError::CallDeclined {
                pc: 0,
                reason: "leaf has effects",
            });
        }
        self.leaves.insert(
            handle,
            Leaf {
                block,
                compiled,
                class,
            },
        );
        Ok(())
    }

    fn raw(&self, register: i32, state: &WordState) -> u64 {
        if register >= FIRST_CONSTANT_REGISTER {
            let index = (register - FIRST_CONSTANT_REGISTER) as usize;
            match self.constants.get(index) {
                Some(RuntimeValue::Scalar(bits)) => bits.raw(),
                _ => 0,
            }
        } else if let Some(home) = self.compiled.homes.get(&register) {
            self.read_home(state, *home)
        } else {
            0
        }
    }

    fn read_home(&self, state: &WordState, home: super::script::ScriptHome) -> u64 {
        match home {
            super::script::ScriptHome::ArgReg(reg) | super::script::ScriptHome::Reg(reg) => {
                state.x[reg.code() as usize]
            }
            super::script::ScriptHome::Slot(slot) => *state
                .memory
                .get(
                    &(state.sp
                        + u64::from(self.compiled.linked.frame.spill_offset)
                        + u64::from(slot) * 8),
                )
                .unwrap_or(&0),
        }
    }

    fn write_home(&self, state: &mut WordState, home: super::script::ScriptHome, value: u64) {
        match home {
            super::script::ScriptHome::ArgReg(reg) | super::script::ScriptHome::Reg(reg) => {
                state.x[reg.code() as usize] = value;
            }
            super::script::ScriptHome::Slot(slot) => {
                state.memory.insert(
                    state.sp
                        + u64::from(self.compiled.linked.frame.spill_offset)
                        + u64::from(slot) * 8,
                    value,
                );
            }
        }
    }

    fn snapshot(&self, state: &WordState) -> WordState {
        state.clone()
    }

    pub fn run(
        &mut self,
        arguments: &[WordArg],
        objects: &mut RuntimeObjects,
    ) -> Result<WordOutcome, WordError> {
        self.run_with_safepoint_hook(arguments, objects, &mut |_| Ok(()))
    }

    pub fn run_with_safepoint_hook<F>(
        &mut self,
        arguments: &[WordArg],
        objects: &mut RuntimeObjects,
        hook: &mut F,
    ) -> Result<WordOutcome, WordError>
    where
        F: FnMut(&mut RuntimeObjects) -> Result<(), WordError>,
    {
        self.counters = WordCounters::default();
        self.access_slows.clear();
        self.abi_args = [0; 8];
        let mut state = WordState {
            x: [0; 32],
            fpr: [0.0; 32],
            memory: BTreeMap::new(),
            flags: WordFlags::default(),
            sp: 0x1000,
        };
        state.x[27] = ValueBits::from_i32(0).raw();
        state.x[28] = self.config.budget;
        for (index, argument) in arguments.iter().enumerate() {
            if index >= 8 {
                return Err(WordError::Limit {
                    what: "abi-arguments",
                    limit: 8,
                    actual: index + 1,
                });
            }
            let value = match argument {
                WordArg::Number(value) => *value,
                WordArg::Object(id) => RuntimeObjects::handle(*id),
                WordArg::Function(handle) => *handle,
            };
            self.abi_args[index] = value;
            state.x[index] = value;
        }
        self.execute(state, 0, 0, objects, hook)
    }

    pub fn resume_osr(
        &mut self,
        osr: &OsrEntry,
        mut state: WordState,
        objects: &mut RuntimeObjects,
    ) -> Result<WordOutcome, WordError> {
        state.x[28] = self.config.budget;
        self.counters.osr_resumes += 1;
        self.execute(state, osr.code_offset, 0, objects, &mut |_| Ok(()))
    }

    fn execute<F>(
        &mut self,
        mut state: WordState,
        start_pc: usize,
        depth: usize,
        objects: &mut RuntimeObjects,
        hook: &mut F,
    ) -> Result<WordOutcome, WordError>
    where
        F: FnMut(&mut RuntimeObjects) -> Result<(), WordError>,
    {
        let bytes = self.compiled.linked.bytes().to_vec();
        let code_size = self.compiled.linked.code_size;
        let slow_target = self
            .compiled
            .slow_exits
            .first()
            .map(|exit| exit.target_offset);
        let mut pc = start_pc;
        let mut steps = 0usize;
        self.access_branch = None;
        self.call_branch = None;
        self.slow_branch = None;
        loop {
            if pc >= code_size {
                return Err(WordError::Declined {
                    pc,
                    reason: "fell off the compiled block",
                });
            }
            if steps >= self.config.runner.max_steps {
                return Err(WordError::StepLimit {
                    limit: self.config.runner.max_steps,
                });
            }
            if pc == self.compiled.access_stub_offset {
                let site = self
                    .access_branch
                    .and_then(|offset| {
                        self.compiled
                            .access_handoffs
                            .iter()
                            .find(|site| site.code_offset == offset)
                    })
                    .copied()
                    .ok_or(WordError::AccessDeclined { pc })?;
                self.service_access(site, &mut state, objects)?;
                pc = self
                    .compiled
                    .resume_entry(site.resume_pc)
                    .ok_or(WordError::AccessDeclined { pc })?;
                continue;
            }
            if pc == self.compiled.call_stub_offset {
                let site = self
                    .call_branch
                    .and_then(|offset| {
                        self.compiled
                            .call_handoffs
                            .iter()
                            .find(|site| site.code_offset == offset)
                    })
                    .copied()
                    .ok_or(WordError::CallDeclined {
                        pc,
                        reason: "missing call site",
                    })?;
                self.service_call(site, &mut state, depth, objects)?;
                pc = self
                    .compiled
                    .resume_entry(site.resume_pc)
                    .ok_or(WordError::CallDeclined {
                        pc,
                        reason: "missing call resume",
                    })?;
                continue;
            }
            if Some(pc) == slow_target {
                let exit = self
                    .slow_branch
                    .and_then(|offset| {
                        self.compiled
                            .slow_exits
                            .iter()
                            .find(|exit| exit.byte_offset == offset)
                    })
                    .copied()
                    .ok_or(WordError::Declined {
                        pc,
                        reason: "unknown slow exit",
                    })?;
                let live = self
                    .compiled
                    .side_exit_state(&exit)
                    .map(|state| state.live)
                    .unwrap_or_default();
                self.counters.side_exits += 1;
                return Ok(WordOutcome {
                    value: state.x[0],
                    steps,
                    counters: self.counters,
                    state: self.snapshot(&state),
                    side_exit: Some(WordSideExit {
                        pc: exit.resume_pc,
                        resume_pc: exit.bytecode_offset,
                        reason: exit.kind,
                        live,
                        state: self.snapshot(&state),
                    }),
                    access_slows: self.access_slows.clone(),
                });
            }

            if let Some(interval) = self.config.safepoint_interval
                && interval > 0
                && steps > 0
                && steps.is_multiple_of(interval)
            {
                objects.collector_safepoint();
                self.caches.clear();
                self.counters.safepoints += 1;
                self.counters.collections += 1;
                hook(objects)?;
            }
            let word = word_at(&bytes, pc);
            steps += 1;
            self.counters.steps += 1;
            if word == 0xD65F03C0 {
                return Ok(WordOutcome {
                    value: state.x[0],
                    steps,
                    counters: self.counters,
                    state: self.snapshot(&state),
                    side_exit: None,
                    access_slows: self.access_slows.clone(),
                });
            }
            if word == 0xD503201F {
                pc += 4;
                continue;
            }
            if word & 0xFC00_0000 == 0x1400_0000 {
                let target = (pc as i64 + sign_extend(word & 0x03ff_ffff, 26) * 4) as usize;
                if Some(target) == slow_target {
                    self.slow_branch = Some(pc);
                }
                if target == self.compiled.call_stub_offset {
                    self.call_branch = Some(pc);
                }
                if target == self.compiled.access_stub_offset {
                    self.access_branch = Some(pc);
                }
                pc = target;
                continue;
            }
            if word & 0xFF00_0010 == 0x5400_0000 {
                let condition = word & 0xf;
                let target = (pc as i64 + sign_extend((word >> 5) & 0x7ffff, 19) * 4) as usize;
                if eval_cond(condition, state.flags) {
                    if Some(target) == slow_target {
                        self.slow_branch = Some(pc);
                    }
                    if target == self.compiled.call_stub_offset {
                        self.call_branch = Some(pc);
                    }
                    if target == self.compiled.access_stub_offset {
                        self.access_branch = Some(pc);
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
                let imm16 = u64::from((word >> 5) & 0xffff);
                let rd = (word & 0x1f) as usize;
                let shift = hw * 16;
                let mask = 0xffffu64 << shift;
                match opc {
                    0 => state.x[rd] = !(imm16 << shift),
                    2 => state.x[rd] = imm16 << shift,
                    3 => state.x[rd] = (state.x[rd] & !mask) | (imm16 << shift),
                    _ => {
                        return Err(WordError::UnsupportedWord { pc, word });
                    }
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
                let left = if rn == 31 {
                    state.sp
                } else {
                    state.x[rn as usize]
                };
                let (result, flags) = if op == 0 {
                    add_flags(left, imm12, width)
                } else {
                    sub_flags(left, imm12, width)
                };
                if set_flags == 1 {
                    state.flags = flags;
                } else if rd == 31 {
                    state.sp = result;
                } else {
                    state.x[rd] = if width == 32 {
                        result & 0xffff_ffff
                    } else {
                        result
                    };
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
                    0 => state.x[rm as usize] << amount,
                    1 => state.x[rm as usize] >> amount,
                    2 => ((state.x[rm as usize] as i64) >> amount) as u64,
                    _ => return Err(WordError::UnsupportedWord { pc, word }),
                };
                let left = if rn == 31 { 0 } else { state.x[rn as usize] };
                let (result, flags) = if op == 0 {
                    add_flags(left, right, width)
                } else {
                    sub_flags(left, right, width)
                };
                if set_flags == 1 {
                    state.flags = flags;
                }
                if rd != 31 {
                    state.x[rd] = if width == 32 {
                        result & 0xffff_ffff
                    } else {
                        result
                    };
                }
                pc += 4;
                continue;
            }
            if word & 0x1F00_0000 == 0x0A00_0000 {
                let sf = (word >> 31) & 1;
                let opc = (word >> 29) & 3;
                let rm = (word >> 16) & 0x1f;
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                let left = if rn == 31 { 0 } else { state.x[rn as usize] };
                let full = match opc {
                    0 | 3 => left & state.x[rm as usize],
                    1 => left | state.x[rm as usize],
                    2 => left ^ state.x[rm as usize],
                    _ => unreachable!(),
                };
                let result = if sf == 1 { full } else { full & 0xffff_ffff };
                if opc == 3 {
                    state.flags = WordFlags {
                        n: if sf == 1 {
                            (result as i64) < 0
                        } else {
                            (result as u32 as i32) < 0
                        },
                        z: result == 0,
                        c: false,
                        v: false,
                    };
                } else if rd != 31 {
                    state.x[rd] = result;
                }
                pc += 4;
                continue;
            }
            if word & 0xFFE0_FC00 == 0x9B20_7C00 {
                let rm = (word >> 16) & 0x1f;
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                let a = (state.x[rn as usize] as u32) as i32 as i64;
                let b = (state.x[rm as usize] as u32) as i32 as i64;
                state.x[rd] = a.wrapping_mul(b) as u64;
                pc += 4;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x9340_7C00 {
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                state.x[rd] = ((state.x[rn as usize] as u32) as i32 as i64) as u64;
                pc += 4;
                continue;
            }
            if word & 0xFFC0_0000 == 0xF940_0000 || word & 0xFFC0_0000 == 0xF900_0000 {
                let load = word & 0xFFC0_0000 == 0xF940_0000;
                let imm12 = u64::from((word >> 10) & 0xfff) * 8;
                let rn = (word >> 5) & 0x1f;
                let rt = (word & 0x1f) as usize;
                let address = state.sp + imm12;
                assert_eq!(rn, 31, "only stack-relative accesses are modelled");
                if load {
                    state.x[rt] = *state.memory.get(&address).unwrap_or(&0);
                } else {
                    state.memory.insert(address, state.x[rt]);
                }
                pc += 4;
                continue;
            }
            if word & 0xFFC0_0000 == 0xA900_0000 || word & 0xFFC0_0000 == 0xA940_0000 {
                let load = word & 0xFFC0_0000 == 0xA940_0000;
                let offset = sign_extend((word >> 15) & 0x7f, 7) * 8;
                let rt = (word & 0x1f) as usize;
                let rt2 = ((word >> 10) & 0x1f) as usize;
                let address = (state.sp as i64 + offset) as u64;
                if load {
                    state.x[rt] = *state.memory.get(&address).unwrap_or(&0);
                    state.x[rt2] = *state.memory.get(&(address + 8)).unwrap_or(&0);
                } else {
                    state.memory.insert(address, state.x[rt]);
                    state.memory.insert(address + 8, state.x[rt2]);
                }
                pc += 4;
                continue;
            }
            if word & 0xFFFF_0FE0 == 0x1A9F_07E0 {
                let condition = ((word >> 12) & 0xf) ^ 1;
                let rd = (word & 0x1f) as usize;
                state.x[rd] = u64::from(eval_cond(condition, state.flags));
                pc += 4;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x9E67_0000 {
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                state.fpr[rd] = f64::from_bits(state.x[rn as usize]);
                pc += 4;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x9E66_0000 {
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                state.x[rd] = state.fpr[rn as usize].to_bits();
                pc += 4;
                continue;
            }
            if word & 0xFFE0_0C00 == 0x1E60_0800 {
                let opcode = (word >> 12) & 3;
                let rm = (word >> 16) & 0x1f;
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                state.fpr[rd] = match opcode {
                    0 => state.fpr[rn as usize] * state.fpr[rm as usize],
                    1 => state.fpr[rn as usize] / state.fpr[rm as usize],
                    2 => state.fpr[rn as usize] + state.fpr[rm as usize],
                    3 => state.fpr[rn as usize] - state.fpr[rm as usize],
                    _ => unreachable!(),
                };
                pc += 4;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x1E62_0000 {
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                state.fpr[rd] = (state.x[rn as usize] as u32 as i32) as f64;
                pc += 4;
                continue;
            }
            if word & 0xFFE0_0C00 == 0x1E60_0000 {
                let opcode2 = word & 0xf;
                let rn = (word >> 5) & 0x1f;
                let rm = (word >> 16) & 0x1f;
                state.flags = if opcode2 == 8 {
                    fp_flags(state.fpr[rn as usize], 0.0)
                } else {
                    fp_flags(state.fpr[rn as usize], state.fpr[rm as usize])
                };
                pc += 4;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x1E61_4000 {
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                state.fpr[rd] = -state.fpr[rn as usize];
                pc += 4;
                continue;
            }
            if word & 0xFFFF_FC00 == 0x9E60_0000 {
                let rn = (word >> 5) & 0x1f;
                let rd = (word & 0x1f) as usize;
                state.fpr[rd] = -state.fpr[rn as usize];
                pc += 4;
                continue;
            }
            return Err(WordError::UnsupportedWord { pc, word });
        }
    }

    fn service_access(
        &mut self,
        site: super::script::AccessHandoffSite,
        state: &mut WordState,
        objects: &mut RuntimeObjects,
    ) -> Result<(), WordError> {
        let base = self.raw(site.base, state);
        let Some(object_id) = RuntimeObjects::object_id(base) else {
            return Err(WordError::AccessDeclined { pc: site.pc });
        };
        let key = self.raw(site.property, state);
        let value = site.value.map(|register| self.raw(register, state));
        let descriptor = objects.descriptor(object_id)?;
        let context = objects.context(object_id, key, value.unwrap_or(0))?;
        let cache_key = (site.pc, descriptor_tag(descriptor));
        if !self.config.runner.force_fallback {
            if !self.caches.contains_key(&cache_key) {
                let cache = StableDescriptorCache::new(
                    descriptor,
                    context.epoch,
                    self.config.runner.max_plans,
                )?;
                self.caches.insert(cache_key, cache);
                self.counters.plans_compiled += 1;
            }
            let cache = self.caches.get_mut(&cache_key).expect("cache");
            if !cache.guard().check(&context) {
                cache.refresh(descriptor);
                self.counters.refreshes += 1;
            }
            let outcome = cache.execute(site.kind, site.pc, &context, 64);
            match outcome {
                AccessOutcome::Loaded { value, .. } => {
                    self.counters.hot_loads += 1;
                    if let Some(home) = site.dst_home {
                        self.write_home(state, home, value);
                    }
                    return Ok(());
                }
                AccessOutcome::Stored { memory, .. } => {
                    self.counters.hot_stores += 1;
                    objects.apply_store(object_id, &memory, descriptor)?;
                    return Ok(());
                }
                AccessOutcome::GuardFailed { reason, .. } => {
                    let slow_offset = cache
                        .plan(site.kind, site.pc)
                        .map(|plan| plan.slow_offset)
                        .unwrap_or(0);
                    self.counters.guard_failures += 1;
                    if self.access_slows.len() < self.config.runner.max_slow_events {
                        self.access_slows.push(WordAccessSlow {
                            pc: site.pc,
                            guard: reason,
                            slow_offset,
                        });
                    }
                }
                AccessOutcome::Fallback { .. } | AccessOutcome::BudgetExceeded { .. } => {
                    self.counters.guard_failures += 1;
                    if self.access_slows.len() < self.config.runner.max_slow_events {
                        self.access_slows.push(WordAccessSlow {
                            pc: site.pc,
                            guard: AccessGuard::Unknown,
                            slow_offset: 0,
                        });
                    }
                }
                AccessOutcome::ModelError { .. } => {}
            }
        }
        match site.kind {
            AccessKind::Load => {
                let loaded = objects.load(object_id, key)?;
                self.counters.slow_loads += 1;
                if let Some(home) = site.dst_home {
                    self.write_home(state, home, loaded);
                }
            }
            AccessKind::Store => {
                if let Some(value) = value {
                    objects.store(object_id, key, value)?;
                }
                self.counters.slow_stores += 1;
            }
        }
        self.counters.declines += 1;
        Ok(())
    }

    fn output_register(opcode: u8, operands: &[Value]) -> Option<i32> {
        match opcode {
            72 | 73 | 74 | 77 | 80 | 81 | 82 | 83 | 94 | 107 | 117 | 135 | 27 | 28 | 40 | 41
            | 38 | 46 | 63 => None,
            _ => operands.first().and_then(|value| match value {
                Value::Register(register) => Some(*register),
                _ => None,
            }),
        }
    }

    fn call_argument_registers(
        &self,
        site: super::script::CallHandoffSite,
    ) -> Result<Vec<i32>, WordError> {
        let count = site.argc.saturating_sub(1) as usize;
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut decoded = Vec::new();
        for instruction in crate::bytecode::instructions(&self.block.bytecode().bytes) {
            let instruction = instruction.map_err(|_| WordError::Declined {
                pc: site.pc,
                reason: "call argument decode",
            })?;
            if instruction.offset() >= site.pc {
                break;
            }
            decoded.push(instruction);
        }
        let mut registers = Vec::new();
        for instruction in decoded.iter().rev() {
            let operands: Vec<Value> = instruction
                .operands()
                .map(|operand| operand.value)
                .collect();
            let Some(destination) = Self::output_register(instruction.opcode().id, &operands)
            else {
                continue;
            };
            if destination == site.callee
                || destination == 5
                || destination >= FIRST_CONSTANT_REGISTER
                || registers.contains(&destination)
            {
                continue;
            }
            registers.push(destination);
            if registers.len() == count {
                break;
            }
        }
        if registers.len() != count {
            return Err(WordError::CallDeclined {
                pc: site.pc,
                reason: "call argument temporaries not found",
            });
        }
        registers.reverse();
        Ok(registers)
    }

    fn service_call(
        &mut self,
        site: super::script::CallHandoffSite,
        state: &mut WordState,
        depth: usize,
        objects: &mut RuntimeObjects,
    ) -> Result<(), WordError> {
        if depth >= self.config.max_call_depth {
            return Err(WordError::Limit {
                what: "call-depth",
                limit: self.config.max_call_depth,
                actual: depth + 1,
            });
        }
        let handle = self.raw(site.callee, state);
        let leaf = self
            .leaves
            .get(&handle)
            .cloned()
            .ok_or(WordError::CallDeclined {
                pc: site.pc,
                reason: "callee is not a registered numeric leaf",
            })?;
        if site.argc == 0 {
            return Err(WordError::CallDeclined {
                pc: site.pc,
                reason: "call has no receiver argument",
            });
        }
        let count = site.argc.saturating_sub(1) as usize;
        if count > 8 {
            return Err(WordError::Limit {
                what: "call-arguments",
                limit: 8,
                actual: count,
            });
        }
        let argument_registers = self.call_argument_registers(site)?;
        let mut arguments = Vec::with_capacity(count);
        for register in argument_registers {
            if !self.compiled.homes.contains_key(&register) && (register < FIRST_CONSTANT_REGISTER)
            {
                return Err(WordError::CallDeclined {
                    pc: site.pc,
                    reason: "call argument has no validated home",
                });
            }
            arguments.push(WordArg::Number(self.raw(register, state)));
        }
        let mut nested_config = self.config;
        nested_config.runner.max_steps = self.config.max_nested_steps;
        let mut leaf_runner =
            WordRunner::from_compiled(leaf.block, leaf.compiled, leaf.class, nested_config)?;
        let outcome = leaf_runner.run(&arguments, objects)?;
        self.counters.nested_steps += outcome.steps;
        self.counters.calls += 1;
        if let Some(home) = site.dst_home {
            self.write_home(state, home, outcome.value);
        }
        Ok(())
    }

    /// Recover a side exit through the bounded bytecode runner at the exact PC.
    pub fn recover(
        &self,
        side_exit: &WordSideExit,
        objects: &mut RuntimeObjects,
    ) -> Result<super::runner::RunnerOutcome, WordError> {
        let mut registers = BTreeMap::new();
        for value in &side_exit.live {
            registers.insert(value.register, self.read_home(&side_exit.state, value.home));
        }
        let mut runner =
            super::runner::ScriptRunner::new(self.block, self.class, self.config.runner)?;
        Ok(runner.run_from(side_exit.pc, registers, objects)?)
    }

    #[must_use]
    pub fn counters(&self) -> WordCounters {
        self.counters
    }
}

fn eval_cond(condition: u32, flags: WordFlags) -> bool {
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

fn add_flags(left: u64, right: u64, width: u32) -> (u64, WordFlags) {
    if width == 32 {
        let a = left as u32;
        let b = right as u32;
        let result = a.wrapping_add(b);
        (
            u64::from(result),
            WordFlags {
                n: (result as i32) < 0,
                z: result == 0,
                c: result < a,
                v: (a as i32).checked_add(b as i32).is_none(),
            },
        )
    } else {
        let result = left.wrapping_add(right);
        (
            result,
            WordFlags {
                n: (result as i64) < 0,
                z: result == 0,
                c: result < left,
                v: (left as i64).checked_add(right as i64).is_none(),
            },
        )
    }
}

fn sub_flags(left: u64, right: u64, width: u32) -> (u64, WordFlags) {
    if width == 32 {
        let a = left as u32;
        let b = right as u32;
        let result = a.wrapping_sub(b);
        (
            u64::from(result),
            WordFlags {
                n: (result as i32) < 0,
                z: result == 0,
                c: a >= b,
                v: (a as i32).checked_sub(b as i32).is_none(),
            },
        )
    } else {
        let result = left.wrapping_sub(right);
        (
            result,
            WordFlags {
                n: (result as i64) < 0,
                z: result == 0,
                c: left >= right,
                v: (left as i64).checked_sub(right as i64).is_none(),
            },
        )
    }
}

fn fp_flags(left: f64, right: f64) -> WordFlags {
    match left.partial_cmp(&right) {
        None => WordFlags {
            n: false,
            z: false,
            c: true,
            v: true,
        },
        Some(std::cmp::Ordering::Less) => WordFlags {
            n: true,
            z: false,
            c: false,
            v: false,
        },
        Some(std::cmp::Ordering::Equal) => WordFlags {
            n: false,
            z: true,
            c: true,
            v: false,
        },
        Some(std::cmp::Ordering::Greater) => WordFlags {
            n: false,
            z: false,
            c: true,
            v: false,
        },
    }
}
