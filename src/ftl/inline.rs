// SPDX-License-Identifier: BSD-3-Clause
//! Bounded numeric call expansion. The private instruction stream gives
//! each activation disjoint locals and each original bytecode exactly one
//! charge. No host calls, closure reads or user conversions are speculated.
use super::*;
use crate::{
    bytecode::{
        self, Instruction,
        Value::{self, Register},
    },
    compiler::{BlockView, Script},
    emitter::{Emitter, opcode_id},
    interpreter::BinaryArithProfile,
};

const MAX_SITES: usize = 6;
const MAX_DEPTH: usize = 1;
const MAX_OPS: usize = 192;
const MAX_BODY: usize = 32;
const MAX_CONSTANTS: usize = 256;

#[derive(Debug)]
pub enum Error {
    Native(NativeError),
    NoSites,
    Indirect,
    Recursive,
    Arity,
    Limit,
    Unsupported(usize, usize),
    Invalid,
}
impl From<NativeError> for Error {
    fn from(e: NativeError) -> Self {
        Self::Native(e)
    }
}
type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    pub function: usize,
    pub pc: usize,
}
#[derive(Debug)]
pub struct Frame {
    /// Suspended callers point at their call, the leaf at its retry.
    pub location: Location,
    pub locals: Vec<Option<Scalar>>,
    pub arguments: Vec<Scalar>,
}
#[derive(Debug)]
pub enum Outcome {
    Return(Scalar),
    Guard(usize),
    Budget(Location),
    Cancelled,
    Exit { reason: Reason, frames: Vec<Frame> },
}
#[derive(Debug)]
pub struct Run {
    pub outcome: Outcome,
    pub entries: usize,
    pub backedges: usize,
    pub steps: usize,
    pub remaining: usize,
}

#[derive(Clone, Copy)]
struct Origin {
    frame: usize,
    pc: usize,
}
struct Activation {
    function: usize,
    caller: Option<Origin>,
    base: usize,
    count: usize,
    // Original caller locals, in argument order.
    args: Vec<usize>,
}
struct Map {
    frames: Vec<Activation>,
    origins: HashMap<usize, Origin>,
}
impl Map {
    fn location(&self, at: Origin) -> Location {
        Location {
            function: self.frames[at.frame].function,
            pc: at.pc,
        }
    }
    fn recover(&self, snapshot: &Snapshot) -> Result<Vec<Frame>> {
        let mut at = *self
            .origins
            .get(&snapshot.site().origin.offset)
            .ok_or(Error::Invalid)?;
        let saved = snapshot.saved();
        let mut out = Vec::new();
        loop {
            let f = &self.frames[at.frame];
            let locals = saved
                .get(f.base..f.base + f.count)
                .ok_or(Error::Invalid)?
                .iter()
                .map(|s| s.map(|(_, value)| value))
                .collect();
            let arguments = if let Some(parent) = f.caller {
                let base = self.frames[parent.frame].base;
                f.args
                    .iter()
                    .map(|arg| {
                        saved
                            .get(base + arg)
                            .copied()
                            .flatten()
                            .map(|(_, x)| x)
                            .ok_or(Error::Invalid)
                    })
                    .collect::<Result<Vec<_>>>()?
            } else {
                snapshot.arguments.clone()
            };
            out.push(Frame {
                location: self.location(at),
                locals,
                arguments,
            });
            let Some(parent) = f.caller else { break };
            at = parent;
        }
        out.reverse();
        Ok(out)
    }
}

/// A self-contained image for testing or running a scope-free direct
/// call tree. VM dispatch also checks the actual remaining stack space.
pub struct Code {
    image: NativeFunction,
    map: Map,
}
impl Code {
    pub fn sites(&self) -> usize {
        self.map.frames.len() - 1
    }
    pub fn code_size(&self) -> usize {
        self.image.code_size()
    }
    pub fn instruction_count(&self) -> usize {
        self.image.instruction_count()
    }
    pub fn run(&self, args: &[RuntimeValue], budget: usize, stop: &AtomicBool) -> Result<Run> {
        self.finish(self.image.run(args, budget, stop)?)
    }
    fn finish(&self, r: NativeRun) -> Result<Run> {
        let outcome = match r.completion {
            Completion::Return(x) => Outcome::Return(x),
            Completion::Cancelled => Outcome::Cancelled,
            Completion::Guard(i) => Outcome::Guard(i),
            Completion::Budget { pc } => Outcome::Budget(
                self.map
                    .location(*self.map.origins.get(&pc).ok_or(Error::Invalid)?),
            ),
            Completion::Exit(s) => Outcome::Exit {
                reason: s.site().reason,
                frames: self.map.recover(&s)?,
            },
        };
        Ok(Run {
            outcome,
            entries: r.entries,
            backedges: r.backedges,
            steps: r.steps,
            remaining: r.remaining,
        })
    }
}

struct Builder<'a> {
    script: &'a Script,
    out: Emitter,
    map: Map,
    constants: Vec<RuntimeValue>,
    profiles: usize,
    locals: usize,
    path: Vec<usize>,
    stop: &'a AtomicBool,
}

pub fn compile(
    script: &Script,
    index: usize,
    signature: &[Rep],
    stop: &AtomicBool,
) -> Result<Code> {
    let mut b = Builder {
        script,
        out: Emitter::new(),
        map: Map {
            frames: Vec::new(),
            origins: HashMap::new(),
        },
        constants: Vec::new(),
        profiles: 0,
        locals: 0,
        path: Vec::new(),
        stop,
    };
    let root = native::eligible_view(script, index)?;
    if root.parameters() != signature.len() {
        return Err(Error::Arity);
    }
    b.expand(index, None, Vec::new(), None)?;
    if b.map.frames.len() == 1 {
        return Err(Error::NoSites);
    }
    let bytes = b.out.finish().map_err(|_| Error::Invalid)?;
    // Profile indices are private hints. Never mutate a caller or
    // callee's profiling table while preparing this image.
    let profiles: Vec<_> = (0..b.profiles).map(BinaryArithProfile::new).collect();
    let view = BlockView::new(&bytes, &b.constants, b.locals, signature.len(), &profiles);
    let plan = prepare_typed_block(view, signature, stop).map_err(NativeError::Lowering)?;
    let image = native::seal(
        view,
        index,
        plan,
        stop,
        native::Specialization::default(),
        false,
    )?;
    Ok(Code { image, map: b.map })
}

impl Builder<'_> {
    fn expand(
        &mut self,
        function: usize,
        caller: Option<Origin>,
        args: Vec<usize>,
        dst: Option<i32>,
    ) -> Result<()> {
        if self.path.contains(&function) {
            return Err(Error::Recursive);
        }
        if self.path.len() > MAX_DEPTH || self.map.frames.len() > MAX_SITES {
            return Err(Error::Limit);
        }
        let view = native::eligible_view(self.script, function)?;
        if !self.script.inline_body(function) {
            return Err(Error::Unsupported(function, 0));
        }
        if caller.is_some() && args.len() != view.parameters() {
            return Err(Error::Arity);
        }
        let base = self.locals;
        self.locals += view.locals();
        let pool = self.constants.len();
        if self.locals > MAX_LOCALS
            || pool + view.constants().len() > MAX_CONSTANTS
            || view.arithmetic_profiles().len() > MAX_OPS
        {
            return Err(Error::Limit);
        }
        self.profiles = self.profiles.max(view.arithmetic_profiles().len());
        self.constants.extend_from_slice(view.constants());
        let frame = self.map.frames.len();
        self.map.frames.push(Activation {
            function,
            caller,
            base,
            count: view.locals(),
            args,
        });
        self.path.push(function);
        let mut returned = false;
        for (i, item) in bytecode::instructions(&view.bytecode().bytes).enumerate() {
            if i >= MAX_BODY || self.map.origins.len() >= MAX_OPS {
                return Err(Error::Limit);
            }
            poll(self.stop).map_err(NativeError::Lowering)?;
            let ins = item.map_err(|_| Error::Invalid)?;
            let at = Origin {
                frame,
                pc: ins.offset(),
            };
            self.map.origins.insert(self.out.position(), at);
            let unsupported = Error::Unsupported(function, ins.offset());
            match ins.opcode().name {
                "op_call" => {
                    let operand = ins.register(1).ok_or(Error::Invalid)?;
                    let target = self
                        .script
                        .inline_target(function, ins.offset(), operand)
                        .ok_or(Error::Indirect)?;
                    let count = ins.operands().nth(2).ok_or(Error::Invalid)?.raw as usize;
                    let end = (ins.operands().nth(3).ok_or(Error::Invalid)?.raw as usize)
                        .checked_sub(FIRST as usize)
                        .ok_or(Error::Invalid)?;
                    if count == 0 || count - 1 > end || end >= view.locals() {
                        return Err(Error::Invalid);
                    }
                    let dest = self.reg(frame, pool, ins.register(0).ok_or(Error::Invalid)?)?;
                    self.out
                        .emit(opcode_id("op_nop").ok_or(Error::Invalid)?, &[])
                        .map_err(|_| Error::Invalid)?;
                    self.expand(
                        target,
                        Some(at),
                        (end - (count - 1)..end).rev().collect(),
                        Some(dest),
                    )?;
                }
                "op_enter" if i == 0 && dst.is_some() => {
                    self.out
                        .emit(opcode_id("op_nop").ok_or(Error::Invalid)?, &[])
                        .map_err(|_| Error::Invalid)?;
                }
                "op_ret" => {
                    let value = self.reg(frame, pool, ins.register(0).ok_or(Error::Invalid)?)?;
                    if let Some(to) = dst {
                        self.out
                            .emit(
                                opcode_id("op_mov").ok_or(Error::Invalid)?,
                                &[Register(to), Register(value)],
                            )
                            .map_err(|_| Error::Invalid)?;
                    } else {
                        self.out
                            .emit(ins.opcode().id, &[Register(value)])
                            .map_err(|_| Error::Invalid)?;
                    }
                    returned = true;
                    break;
                }
                "op_enter" | "op_mov" | "op_add" | "op_sub" | "op_mul" | "op_div" | "op_mod"
                | "op_negate" | "op_bitand" | "op_bitor" | "op_bitxor" | "op_lshift"
                | "op_rshift" | "op_urshift" | "op_unsigned" | "op_bitnot" | "op_not" | "op_eq"
                | "op_neq" | "op_stricteq" | "op_nstricteq" | "op_less" | "op_lesseq"
                | "op_greater" | "op_greatereq" | "op_to_numeric" | "op_inc" | "op_dec" => {
                    self.emit(ins, frame, pool)?
                }
                _ => return Err(unsupported),
            }
        }
        self.path.pop();
        if !returned {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    fn reg(&self, frame: usize, pool: usize, raw: i32) -> Result<i32> {
        let f = &self.map.frames[frame];
        let reg = match Vr::from_offset(raw) {
            Some(Vr::Constant(i)) if pool + (i as usize) < self.constants.len() => {
                Vr::Constant(pool as u32 + i)
            }
            Some(Vr::Local(i)) if (i as usize) < f.count => Vr::Local(f.base as u32 + i),
            Some(Vr::Argument(i)) if i >= FIRST => {
                let Some(parent) = f.caller else {
                    return Ok(raw);
                };
                let src = *f.args.get((i - FIRST) as usize).ok_or(Error::Invalid)?;
                Vr::Local((self.map.frames[parent.frame].base + src) as u32)
            }
            _ => return Err(Error::Invalid),
        };
        Ok(reg.offset())
    }
    fn emit(&mut self, ins: Instruction<'_>, frame: usize, pool: usize) -> Result<()> {
        let op = ins.opcode();
        let operands = ins
            .operands()
            .take(op.operands.len() - usize::from(op.has_metadata()))
            .map(|o| match o.value {
                Register(raw) => self.reg(frame, pool, raw).map(Register),
                value => Ok(value),
            })
            .collect::<Result<Vec<Value>>>()?;
        self.out
            .emit(op.id, &operands)
            .map_err(|_| Error::Invalid)?;
        Ok(())
    }
}
