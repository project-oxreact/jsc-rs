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

#[path = "inline_feedback.rs"]
mod feedback;
#[path = "inline_recovery.rs"]
mod restore;
pub(super) use feedback::Edge;
pub(crate) use restore::Restore;

pub(super) const MAX_SITES: usize = 6;
const MAX_DEPTH: usize = 2;
const MAX_OPS: usize = 192;
const MAX_BODY: usize = 48;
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
#[derive(Debug, PartialEq, Eq)]
pub struct Frame {
    /// Suspended callers point at their call, the leaf at its retry.
    pub location: Location,
    pub locals: Vec<Option<Scalar>>,
    pub arguments: Vec<Scalar>,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome<F = Frame> {
    Return(Scalar),
    Guard(usize),
    Budget(Location),
    Cancelled,
    Exit { reason: Reason, frames: Vec<F> },
}
#[derive(Debug, PartialEq, Eq)]
pub struct Run<F = Frame> {
    pub outcome: Outcome<F>,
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
    selection: Option<usize>,
    base: usize,
    count: usize,
    // Original caller locals, in argument order.
    args: Vec<usize>,
}
pub(super) struct Map {
    edge: Option<Edge>,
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
    fn recover<F: From<Restore>>(&self, snapshot: &Snapshot) -> Result<Vec<F>> {
        let mut at = *self
            .origins
            .get(&snapshot.site().origin.offset)
            .ok_or(Error::Invalid)?;
        let saved = snapshot.saved();
        let mut selected = None;
        let mut out = Vec::new();
        loop {
            let f = &self.frames[at.frame];
            let mut locals = saved
                .get(f.base..f.base + f.count)
                .ok_or(Error::Invalid)?
                .iter()
                .enumerate()
                .filter_map(|(slot, s)| s.map(|(_, value)| (slot, value)))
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
            let objects = if at.frame == 0
                && let Some(edge) = self.edge
            {
                edge.restore(at.pc, &mut locals, selected)?
            } else {
                Vec::new()
            };
            selected = f.selection;
            out.push(F::from(Restore {
                objects,
                count: f.count,
                location: self.location(at),
                locals,
                arguments,
            }));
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
    pub(super) fn stack_space(&self) -> (usize, usize) {
        let mut depth = 0;
        let mut words = 0;
        for f in self.map.frames.iter().skip(1) {
            let mut d = 0;
            let mut w = 0;
            let mut cursor = f;
            while let Some(parent) = cursor.caller {
                d += 1;
                w += cursor.count + FIRST as usize + cursor.args.len();
                cursor = &self.map.frames[parent.frame];
            }
            depth = depth.max(d);
            words = words.max(w);
        }
        (depth, words)
    }
    pub fn sites(&self) -> usize {
        self.map.frames.len() - 1
    }
    pub fn avoided_checks(&self) -> usize {
        self.image.avoided_checks()
    }
    /// Normalized argument copies and single-consumer stores removed.
    pub fn avoided_moves(&self) -> (usize, usize) {
        self.image.avoided_moves()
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
    pub fn run_batched(
        &self,
        args: &[RuntimeValue],
        budget: usize,
        cancelled: impl FnMut() -> bool,
    ) -> Result<Run> {
        self.finish(self.image.run_batched(args, budget, cancelled)?)
    }
    pub fn run_osr(
        &self,
        pc: usize,
        locals: &[RuntimeValue],
        args: &[RuntimeValue],
        budget: usize,
        stop: &AtomicBool,
    ) -> Result<Run> {
        self.finish(self.osr(pc, locals, args, budget, stop)?)
    }
    pub(super) fn dispatch(
        &self,
        osr: Option<(usize, &[RuntimeValue])>,
        args: &[RuntimeValue],
        budget: usize,
    ) -> Result<Run<Restore>> {
        let native = match osr {
            Some((pc, locals)) => self.osr(pc, locals, args, budget, &ACTIVE)?,
            None => self.image.run(args, budget, &ACTIVE)?,
        };
        self.finish(native)
    }
    fn osr(
        &self,
        pc: usize,
        locals: &[RuntimeValue],
        args: &[RuntimeValue],
        budget: usize,
        stop: &AtomicBool,
    ) -> Result<NativeRun> {
        let Some((&offset, _)) = self
            .map
            .origins
            .iter()
            .find(|(_, at)| at.frame == 0 && at.pc == pc)
        else {
            return Err(NativeError::MissingOsr(pc).into());
        };
        if locals.len() != self.map.frames[0].count {
            return Err(Error::Arity);
        }
        let mut flat = locals.to_vec();
        flat.resize(
            self.image.lowered().frame_size().1,
            RuntimeValue::Scalar(crate::values::ValueBits::UNDEFINED),
        );
        Ok(self.image.run_osr(offset, &flat, args, budget, stop)?)
    }
    fn finish<F: From<Restore>>(&self, r: NativeRun) -> Result<Run<F>> {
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
    guard: Option<(Edge, [usize; 2])>,
    map: Map,
    constants: Vec<RuntimeValue>,
    profiles: usize,
    loops: usize,
    uncharged: Vec<usize>,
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
    compile_guarded(script, index, signature, stop, None, false)
}

/// Same expansion and checks with cross-call native optimizations disabled.
pub fn compile_control(
    script: &Script,
    index: usize,
    signature: &[Rep],
    stop: &AtomicBool,
) -> Result<Code> {
    compile_guarded(script, index, signature, stop, None, true)
}

pub(super) fn compile_guarded(
    script: &Script,
    index: usize,
    signature: &[Rep],
    stop: &AtomicBool,
    guard: Option<(Edge, [usize; 2])>,
    control: bool,
) -> Result<Code> {
    let mut b = Builder {
        guard,
        script,
        out: Emitter::new(),
        map: Map {
            edge: guard.map(|(e, _)| e),
            frames: Vec::new(),
            origins: HashMap::new(),
        },
        constants: Vec::new(),
        profiles: 0,
        loops: 0,
        uncharged: Vec::new(),
        locals: 0,
        path: Vec::new(),
        stop,
    };
    let root = native::eligible_view(script, index)?;
    let width = guard.map_or(0, |(e, _)| e.width());
    if width == 2 {
        b.constants.extend(
            [false, true].map(|v| RuntimeValue::Scalar(crate::values::ValueBits::from_bool(v))),
        );
    }
    if root.parameters() != signature.len() + width {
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
        native::Specialization {
            uncharged: &b.uncharged,
            inline: Some(&b.map),
            control,
            ..Default::default()
        },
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
            selection: None,
            base,
            count: view.locals(),
            args,
        });
        self.path.push(function);
        let mut labels = HashMap::new();
        let loops_before = self.loops;
        for item in bytecode::instructions(&view.bytecode().bytes).take(MAX_BODY) {
            let ins = item.map_err(|_| Error::Invalid)?;
            labels.insert(ins.offset(), self.out.new_label());
            self.loops += usize::from(ins.opcode().name == "op_loop_hint");
            if ins.opcode().name == "op_ret" {
                break;
            }
        }
        let mut returned = false;
        for (i, item) in bytecode::instructions(&view.bytecode().bytes).enumerate() {
            if i >= MAX_BODY || self.map.origins.len() >= MAX_OPS {
                return Err(Error::Limit);
            }
            poll(self.stop).map_err(NativeError::Lowering)?;
            let ins = item.map_err(|_| Error::Invalid)?;
            self.out
                .bind(*labels.get(&ins.offset()).ok_or(Error::Invalid)?)
                .map_err(|_| Error::Invalid)?;
            let at = Origin {
                frame,
                pc: ins.offset(),
            };
            let position = self.out.position();
            self.map.origins.insert(position, at);
            let unsupported = Error::Unsupported(function, ins.offset());
            // Only moves may import formals. In particular never rewrite
            // a write to an argument as a write to its caller's window.
            if ins.operands().enumerate().any(|(i,o)|
                matches!(o.value,Register(raw) if matches!(Vr::from_offset(raw),Some(Vr::Argument(_))))
                    && !(ins.opcode().name=="op_mov" && i==1)
            ){
                return Err(unsupported);
            }
            let edge = self.guard.filter(|_| frame == 0);
            if edge.is_some_and(|(e, _)| e.erased(ins.offset())) {
                self.out
                    .emit(opcode_id("op_nop").ok_or(Error::Invalid)?, &[])
                    .map_err(|_| Error::Invalid)?;
                continue;
            }
            match ins.opcode().name {
                "op_jmp" | "op_jtrue" | "op_jfalse" => {
                    let target = ins
                        .branch_target(|pos| view.bytecode().out_of_line.get(&pos).copied())
                        .map_err(|_| Error::Invalid)?
                        .ok_or(Error::Invalid)?;
                    let label = *labels.get(&target).ok_or(unsupported)?;
                    let mut args = Vec::new();
                    if ins.opcode().name != "op_jmp" {
                        args.push(Register(self.reg(
                            frame,
                            pool,
                            ins.register(0).ok_or(Error::Invalid)?,
                        )?));
                    }
                    self.out
                        .branch(ins.opcode().id, &args, label)
                        .map_err(|_| Error::Invalid)?;
                }
                "op_call" => {
                    let operand = ins.register(1).ok_or(Error::Invalid)?;
                    let guarded = edge.filter(|(e, _)| e.pc == at.pc);
                    let target = guarded
                        .map(|(_, indices)| indices[0])
                        .or_else(|| self.script.inline_target(function, ins.offset(), operand))
                        .ok_or(Error::Indirect)?;
                    let count = ins.operands().nth(2).ok_or(Error::Invalid)?.raw as usize;
                    let end = (ins.operands().nth(3).ok_or(Error::Invalid)?.raw as usize)
                        .checked_sub(FIRST as usize)
                        .ok_or(Error::Invalid)?;
                    if count == 0 || count - 1 > end || end >= view.locals() {
                        return Err(Error::Invalid);
                    }
                    let dest = self.reg(frame, pool, ins.register(0).ok_or(Error::Invalid)?)?;
                    let args: Vec<_> = (end - (count - 1)..end).rev().collect();
                    if let Some((e, indices)) = guarded
                        && e.width() == 2
                    {
                        let right = self.out.new_label();
                        let join = self.out.new_label();
                        self.out
                            .branch(
                                opcode_id("op_jtrue").ok_or(Error::Invalid)?,
                                &[Register(operand)],
                                right,
                            )
                            .map_err(|_| Error::Invalid)?;
                        let left_frame = self.map.frames.len();
                        self.expand(target, Some(at), args.clone(), Some(dest))?;
                        self.map.frames[left_frame].selection = Some(0);
                        self.uncharged.push(self.out.position());
                        self.out
                            .branch(opcode_id("op_jmp").ok_or(Error::Invalid)?, &[], join)
                            .map_err(|_| Error::Invalid)?;
                        self.out.bind(right).map_err(|_| Error::Invalid)?;
                        let right_frame = self.map.frames.len();
                        self.expand(indices[1], Some(at), args, Some(dest))?;
                        self.map.frames[right_frame].selection = Some(1);
                        self.out.bind(join).map_err(|_| Error::Invalid)?;
                    } else {
                        self.out
                            .emit(opcode_id("op_nop").ok_or(Error::Invalid)?, &[])
                            .map_err(|_| Error::Invalid)?;
                        self.expand(target, Some(at), args, Some(dest))?;
                    }
                }
                "op_enter" if i == 0 && dst.is_some() => {
                    self.out
                        .emit(opcode_id("op_nop").ok_or(Error::Invalid)?, &[])
                        .map_err(|_| Error::Invalid)?;
                }
                "op_ret" => {
                    let value = self.reg(frame, pool, ins.register(0).ok_or(Error::Invalid)?)?;
                    if let Some(to) = dst {
                        // The interpreter keeps the original argument
                        // window through a callee loop. Make these reads
                        // visible to liveness without charging fake ops.
                        if self.loops != loops_before
                            && let Some(parent) = caller
                        {
                            let scratch = Vr::Local(self.locals as u32).offset();
                            self.locals += 1;
                            if self.locals > MAX_LOCALS {
                                return Err(Error::Limit);
                            }
                            for &arg in &self.map.frames[frame].args {
                                let src =
                                    Vr::Local((self.map.frames[parent.frame].base + arg) as u32)
                                        .offset();
                                self.uncharged.push(self.out.position());
                                self.out
                                    .emit(
                                        opcode_id("op_mov").ok_or(Error::Invalid)?,
                                        &[Register(scratch), Register(src)],
                                    )
                                    .map_err(|_| Error::Invalid)?;
                            }
                            self.map.origins.remove(&position);
                            self.map.origins.insert(self.out.position(), at);
                        }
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
                "op_loop_hint" | "op_enter" | "op_mov" | "op_add" | "op_sub" | "op_mul"
                | "op_div" | "op_mod" | "op_negate" | "op_bitand" | "op_bitor" | "op_bitxor"
                | "op_lshift" | "op_rshift" | "op_urshift" | "op_unsigned" | "op_bitnot"
                | "op_not" | "op_eq" | "op_neq" | "op_stricteq" | "op_nstricteq" | "op_less"
                | "op_lesseq" | "op_greater" | "op_greatereq" | "op_to_numeric" | "op_inc"
                | "op_dec" => self.emit(ins, frame, pool)?,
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
                    let width = self.guard.map_or(0, |(e, _)| e.width() as u32);
                    return if i >= FIRST + width {
                        Ok(Vr::Argument(i - width).offset())
                    } else if width == 2 {
                        Ok(Vr::Constant(i - FIRST).offset())
                    } else {
                        Err(Error::Invalid)
                    };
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
