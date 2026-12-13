// SPDX-License-Identifier: BSD-3-Clause
//! SysV leaf code. RDI is always the sealed context, RSI points to
//! compiler-sized scratch, R9 holds remaining bytecodes, R10 the tag.
//! R11 is the shared backedge countdown. RAX, RCX, RDX and R8 are temporaries. There are no calls, stack changes,
//! computed addresses or stores through pointers supplied by JavaScript.
use super::{
    platform::*,
    x86_64::{BranchSite, Condition as C, Gpr::*},
};
use crate::{
    b3::{self, Opcode as O, ValueId},
    ftl::{Completion, Lowered, NativeError as ErrKind, NativeRun, Rep, Scalar, native::Checked},
    interpreter::RuntimeValue,
    values::{NUMBER_TAG, VALUE_FALSE, ValueBits},
};
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "count.rs"]
mod count;
use count::Asm;
#[path = "inline_checks.rs"]
mod inline_checks;
#[path = "inline_moves.rs"]
mod inline_moves;
#[path = "layout.rs"]
mod layout;
use layout::Layout;
#[path = "edges.rs"]
mod edges;
#[path = "double_x86.rs"]
mod fp;
#[path = "induction.rs"]
mod induction;
#[path = "transfers.rs"]
mod transfers;
use transfers::Forward;
#[path = "motion.rs"]
mod motion;
#[path = "osr.rs"]
mod osr;
const GUARD: u64 = 6;
const BACKEDGE: u64 = 7;
type Result<T> = std::result::Result<T, ErrKind>;
fn slot(index: usize) -> Result<i32> {
    index
        .checked_mul(8)
        .and_then(|n| i32::try_from(n).ok())
        .ok_or(ErrKind::CodeSize)
}
fn link(a: &mut Asm, branch: BranchSite, target: usize) -> Result<()> {
    a.encoder
        .patch_rel32(branch, target)
        .map_err(|_| ErrKind::InvalidPlan)?;
    Ok(())
}
fn here(a: &mut Asm, b: BranchSite) -> Result<()> {
    let target = a.len();
    link(a, b, target)
}
fn finish(a: &mut Asm, kind: u64, detail: i32) {
    a.movq_rm(R9, CTX_BUDGET_OFFSET, Rdi);
    a.movq_rm(R11, CTX_EXIT_REASON_OFFSET, Rdi);
    a.movq_i32m(kind as i32, CTX_EXIT_KIND_OFFSET, Rdi);
    a.movq_i32m(detail, CTX_EXIT_PC_OFFSET, Rdi);
    a.ret();
}
fn prologue(a: &mut Asm) {
    a.movq_mr(CTX_LOCALS_PTR_OFFSET, Rdi, Rsi);
    a.movq_mr(CTX_BUDGET_OFFSET, Rdi, R9);
    a.movq_mr(CTX_EXIT_REASON_OFFSET, Rdi, R11);
    a.movq_i64r(NUMBER_TAG, R10);
}
fn guards(a: &mut Asm, code: &Lowered, layout: &Layout) -> Result<()> {
    a.movq_mr(CTX_ARGS_PTR_OFFSET, Rdi, Rdx);
    for (i, rep) in code.signature().iter().enumerate() {
        a.movq_mr(slot(i)?, Rdx, Rcx);
        a.movl_rr(Rcx, Rax);
        // Rebuild the entire word to reject malformed payloads as well as
        // other tags. No raw word can become an address.
        match rep {
            Rep::Double => {
                fp::guard(a, i)?;
                a.movq_rm(Rax, slot(layout.values + i)?, Rsi);
                continue;
            }
            Rep::Int32 => a.box_int32(Rax, Rax, R10),
            Rep::Boolean => {
                a.andl_ir(1, Rax);
                a.addl_ir(VALUE_FALSE as i32, Rax)
            }
            Rep::Void => return Err(ErrKind::InvalidPlan),
        }
        a.cmpq_rr(Rcx, Rax);
        let ok = a.je_rel32();
        finish(a, GUARD, i as i32);
        here(a, ok)?;
        if *rep == Rep::Boolean {
            a.andl_ir(1, Rax)
        } else {
            a.movl_rr(Rax, Rax);
            if let Some(gate) = layout.proofs.gate.as_ref().filter(|g| g.param == i) {
                a.cmpl_ir(gate.limit, Rax);
                let ok = a.jcc_rel32_cond(if gate.upper {
                    C::LessOrEqual
                } else {
                    C::GreaterOrEqual
                });
                finish(a, GUARD, i as i32);
                here(a, ok)?;
            }
        }
        a.movq_rm(Rax, slot(layout.values + i)?, Rsi);
    }
    Ok(())
}
// Put the budget epilogues out of line. The unsigned borrow after
// subtracting one detects exhaustion, including for budgets above i64::MAX.
fn charge(a: &mut Asm, step: crate::ftl::native::Step) -> BranchSite {
    if step.consumes {
        a.subq_ir(1, R9);
        a.jb_rel32()
    } else {
        a.testq_rr(R9, R9);
        a.je_rel32()
    }
}

/// B3 chill division defines both hardware traps. For -1 use a
/// wrapping negation (including MIN) and a zero remainder.
fn division(a: &mut Asm, modulo: bool) -> Result<()> {
    a.testl_rr(Rcx, Rcx);
    let nonzero = a.jne_rel32();
    a.xorl_rr(Rax, Rax);
    let zero_done = a.jmp_rel32();
    here(a, nonzero)?;
    a.cmpl_ir(-1, Rcx);
    let ordinary = a.jne_rel32();
    if modulo {
        a.xorl_rr(Rax, Rax)
    } else {
        a.negl_r(Rax)
    }
    let neg_done = a.jmp_rel32();
    here(a, ordinary)?;
    a.cdq();
    a.idivl_r(Rcx);
    if modulo {
        a.movl_rr(Rdx, Rax)
    }
    here(a, zero_done)?;
    here(a, neg_done)
}

fn emit_value(
    a: &mut Asm,
    code: &Lowered,
    id: ValueId,
    layout: &Layout,
    exits: &mut Vec<(BranchSite, ValueId)>,
    last: &mut Option<ValueId>,
) -> Result<()> {
    let p = code.procedure();
    let v = p.value(id);
    let op = v.opcode();
    // Only value-preserving copies can disappear on a lifetime
    // boundary. Bitwise narrowing of an arbitrary Int64 still needs
    // zero-extension even when the physical slot stays the same.
    let copy = matches!(op, O::Identity | O::BitwiseCast)
        || (op == O::Trunc && p.value(v.child(0)).opcode() == O::ArgumentReg);
    if copy && layout.disp(v.child(0))? == layout.disp(id)? {
        if *last == Some(v.child(0)) {
            *last = Some(id);
        }
        return Ok(());
    }
    if let Some(&x) = v.children().first()
        && *last != Some(x)
    {
        a.movq_mr(layout.disp(x)?, Rsi, Rax)
    }
    let update = &layout.proofs.updates[id.index() as usize];
    if let Some(&y) = v.children().get(1)
        && update.is_none()
    {
        a.movq_mr(layout.disp(y)?, Rsi, Rcx)
    }
    *last = None;
    match op {
        O::ArgumentReg => {
            let i = v.as_argument_reg().ok_or(ErrKind::InvalidPlan)?.index() as usize;
            a.movq_mr(slot(layout.values + i)?, Rsi, Rax);
        }
        O::Const32 => a.movl_i32r(v.as_const32().ok_or(ErrKind::InvalidPlan)?, Rax),
        O::ConstDouble => a.movq_i64r(
            v.as_const_double().ok_or(ErrKind::InvalidPlan)?.to_bits(),
            Rax,
        ),
        _ if copy => (),
        O::Trunc => a.movl_rr(Rax, Rax),
        O::CheckAdd | O::CheckSub if let Some(proof) = update => a.addl_ir(proof.step, Rax),
        O::CheckAdd | O::CheckSub | O::CheckMul => {
            match op {
                O::CheckAdd => a.addl_rr(Rcx, Rax),
                O::CheckSub => a.subl_rr(Rcx, Rax),
                _ => a.imull_rr(Rcx, Rax),
            }
            if let Some(flag) = layout.overflow[id.index() as usize] {
                // Capture OF immediately. A speculative preheader never
                // exits for a skipped iteration or an untaken branch.
                a.setcc_r(C::Overflow, Rcx);
                a.movzbl_rr(Rcx, Rcx);
                a.movq_rm(Rcx, flag, Rsi);
            } else {
                exits.push((a.jo_rel32(), id));
            }
        }
        O::Check => {
            a.testl_rr(Rax, Rax);
            exits.push((a.jne_rel32(), id));
            return Ok(());
        }
        O::Div | O::Mod if v.kind().is_chill() => division(a, op == O::Mod)?,
        O::BitAnd => a.andl_rr(Rcx, Rax),
        O::BitOr => a.orl_rr(Rcx, Rax),
        O::BitXor => a.xorl_rr(Rcx, Rax),
        O::Shl => a.shll_cl_r(Rax),
        O::SShr => a.sarl_cl_r(Rax),
        O::ZShr => a.shrl_cl_r(Rax),
        O::IToD => fp::convert(a),
        O::Mod if v.ty() == b3::Type::Double => fp::remainder(a)?,
        O::Add | O::Sub | O::Mul | O::Div | O::Neg if v.ty() == b3::Type::Double => {
            fp::arithmetic(a, op)?
        }
        O::EqualOrUnordered => fp::compare(a, op)?,
        O::Equal | O::NotEqual | O::LessThan | O::LessEqual | O::GreaterThan | O::GreaterEqual => {
            let cond = match op {
                O::Equal => C::Equal,
                O::NotEqual => C::NotEqual,
                O::LessThan => C::Less,
                O::LessEqual => C::LessOrEqual,
                O::GreaterThan => C::Greater,
                _ => C::GreaterOrEqual,
            };
            if p.value(v.child(0)).ty() == b3::Type::Int64 {
                a.cmpq_rr(Rcx, Rax);
            } else {
                a.cmpl_rr(Rcx, Rax);
            }
            a.setcc_r(cond, Rax);
            a.movzbl_rr(Rax, Rax);
        }
        O::Return => {
            let (owner, _) = code.origin(v.child(0)).ok_or(ErrKind::InvalidPlan)?;
            let (_, rep) = code.result(owner).ok_or(ErrKind::InvalidPlan)?;
            match rep {
                Rep::Int32 => {
                    a.movl_rr(Rax, Rax);
                    a.box_int32(Rax, Rax, R10)
                }
                Rep::Double => fp::box_result(a)?,
                Rep::Boolean => a.addl_ir(VALUE_FALSE as i32, Rax),
                Rep::Void => return Err(ErrKind::InvalidPlan),
            }
            finish(a, EXIT_KIND_RETURN, 0);
            return Ok(());
        }
        _ => return Err(ErrKind::UnsupportedControl),
    }
    if !layout.moves.transient[id.index() as usize] {
        a.movq_rm(Rax, layout.disp(id)?, Rsi);
    }
    *last = Some(id);
    Ok(())
}

pub(crate) struct Image {
    buffer: ExecutableBuffer,
    scratch: std::cell::Cell<Vec<u64>>,
    osr: osr::Sites,
    resumes: Vec<Option<usize>>,
    code: Lowered,
    size: usize,
    pub(crate) instructions: usize,
    layout: Layout,
}
impl Image {
    pub(crate) fn has_range_guard(&self) -> bool {
        self.layout.proofs.gate.is_some()
    }
    pub(crate) fn accepts_range(&self, args: &[RuntimeValue]) -> bool {
        self.layout
            .proofs
            .gate
            .as_ref()
            .is_none_or(|g| g.accepts(args.get(g.param)))
    }
    pub(crate) fn proved(&self) -> usize {
        self.layout.proofs.count
    }
    pub(crate) fn avoided_checks(&self) -> usize {
        self.layout.checks.count
    }
    pub(crate) fn avoided_moves(&self) -> (usize, usize) {
        (
            self.layout.moves.input_copies,
            self.layout.moves.transient.iter().filter(|&&v| v).count(),
        )
    }
    pub(crate) fn hoisted(&self) -> usize {
        self.layout.motion.arithmetic
    }
    pub(crate) fn scratch_slots(&self) -> usize {
        self.layout.words
    }
    pub(crate) fn size(&self) -> usize {
        self.size
    }
    pub(crate) fn program(&self) -> &Lowered {
        &self.code
    }
    pub(crate) fn compile(plan: Checked, stop: &AtomicBool) -> Result<Self> {
        let code = plan.program();
        let p = code.procedure();
        let layout = Layout::build(&plan, stop)?;
        let mut a = Asm::new();
        let osr = osr::Sites::prologue(&mut a, &plan, &layout)?;
        let mut exits = Vec::new();
        let mut budget_exits = Vec::new();
        let mut loop_sites = Vec::new();
        let mut edges = edges::Edges::default();
        let mut redirects = vec![None; layout.motion.headers.len()];
        for block in p.blocks() {
            let index = block.index() as usize;
            let start = a.len();
            if let Some(header) = &layout.motion.headers[index] {
                // Normal entries clear R8. A sealed OSR stub supplies its
                // nonzero discriminator and jumps directly to this code.
                // Backedges and poll resumptions bypass the preheader.
                a.movl_i32r(0, R8);
                let osr_start = a.len();
                let mut acc = None;
                for &id in &header.ops {
                    emit_value(&mut a, code, id, &layout, &mut exits, &mut acc)?;
                }
                a.testl_rr(R8, R8);
                redirects[header.hint] = Some((osr_start, a.jne_rel32()));
            }
            edges.label(&a, block, start)?;
            // Charges touch R9 and flags only. Every external entry
            // and control-flow join forgets the predecessor accumulator.
            let mut last = None;
            let mut values = p.block_values(block).iter();
            while let Some(&id) = values.next() {
                if stop.load(Ordering::Acquire) {
                    return Err(ErrKind::Lowering(crate::ftl::Error::Cancelled));
                }
                for &step in plan.charges(id) {
                    budget_exits.push((charge(&mut a, step), step.pc));
                    if !step.consumes {
                        let point = code.block_entry(block).ok_or(ErrKind::InvalidPlan)?;
                        if point.origin.offset == step.pc as usize {
                            if let Some((target, branch)) = redirects[index].take() {
                                here(&mut a, branch)?;
                                loop_sites.push(target);
                            } else {
                                loop_sites.push(a.len());
                            }
                            last = None;
                        }
                    }
                }
                // Materialization is shared across all iterations. The
                // original charge and optional hint still precede the use.
                if let Some(flag) = layout.overflow[id.index() as usize] {
                    // The recovery map, budget and PC still refer to the
                    // original arithmetic. Preserve a forwarded RAX.
                    a.movq_mr(flag, Rsi, Rcx);
                    a.testl_rr(Rcx, Rcx);
                    exits.push((a.jne_rel32(), id));
                }
                if let Some(src) = layout.checks.source[id.index() as usize] {
                    if last == Some(src) {
                        last = Some(id);
                    }
                    continue;
                }
                let word = layout.slots[id.index() as usize];
                if !matches!(layout.forward[id.index() as usize], Forward::None)
                    || layout.motion.moved[id.index() as usize]
                    || word < layout.constants.len()
                    || word >= layout.values
                {
                    continue;
                }
                if p.value(id).opcode() == O::FMin {
                    let &(op, result) = code.comparisons.get(&id).ok_or(ErrKind::InvalidPlan)?;
                    let first = p.value(id);
                    if last != Some(first.child(0)) {
                        a.movq_mr(layout.disp(first.child(0))?, Rsi, Rax);
                    }
                    a.movq_mr(layout.disp(first.child(1))?, Rsi, Rcx);
                    fp::compare(&mut a, op)?;
                    a.movq_rm(Rax, layout.disp(result)?, Rsi);
                    last = Some(result);
                    // Only skip the remaining pure nodes of this comparison.
                    loop {
                        let &part = values.next().ok_or(ErrKind::InvalidPlan)?;
                        if !plan.charges(part).is_empty() || code.origin(part) != code.origin(id) {
                            return Err(ErrKind::InvalidPlan);
                        }
                        if part == result {
                            break;
                        }
                    }
                } else if matches!(p.value(id).opcode(), O::Jump | O::Branch) {
                    edges.branch(&mut a, code, block, id, &layout, last)?;
                } else {
                    emit_value(&mut a, code, id, &layout, &mut exits, &mut last)?;
                }
                if a.len() > MAX_CODE_BYTES {
                    return Err(ErrKind::CodeSize);
                }
            }
        }
        if redirects.iter().any(Option::is_some) {
            return Err(ErrKind::InvalidPlan);
        }
        let resumes = edges.resolve(&mut a)?;
        osr.link(&mut a, &loop_sites)?;
        for (site, pc) in budget_exits {
            here(&mut a, site)?;
            a.movl_i32r(0, R9);
            finish(&mut a, EXIT_KIND_BUDGET_EXCEEDED, pc as i32);
        }
        // Keep original site numbers for every remaining exit.
        if exits.len() + layout.proofs.count + layout.checks.count != code.exits().len() {
            return Err(ErrKind::InvalidPlan);
        }
        let mut emitted = exits.into_iter();
        for (i, site) in code.exits().iter().enumerate() {
            if layout.proofs.updates[site.value.index() as usize].is_some()
                || layout.checks.source[site.value.index() as usize].is_some()
            {
                continue;
            }
            let (branch, id) = emitted.next().ok_or(ErrKind::InvalidPlan)?;
            if id != site.value {
                return Err(ErrKind::InvalidPlan);
            }
            here(&mut a, branch)?;
            // Re-execution in the interpreter charges this operation exactly once.
            a.addq_ir(1, R9);
            finish(&mut a, EXIT_KIND_SLOW_EXIT, i as i32);
        }
        if a.len() > MAX_CODE_BYTES {
            return Err(ErrKind::CodeSize);
        }
        let size = a.len();
        let mut entries = vec![0];
        entries.extend(resumes.iter().flatten().copied());
        entries.extend(osr.offsets());
        let instructions = a.instructions;
        let verified = VerifiedCode::from_compiler(a.encoder.into_bytes(), entries);
        let buffer = ExecutableBuffer::map(&verified)?;
        Ok(Self {
            buffer,
            scratch: std::cell::Cell::default(),
            osr,
            resumes,
            code: plan.into_program(),
            size,
            instructions,
            layout,
        })
    }

    pub(crate) fn run(
        &self,
        args: &[RuntimeValue],
        osr: Option<(usize, &[RuntimeValue])>,
        fuel: usize,
        interval: usize,
        mut cancelled: impl FnMut() -> bool,
    ) -> Result<NativeRun> {
        if !(1..=crate::ftl::POLL_INTERVAL).contains(&interval) {
            return Err(ErrKind::InvalidPlan);
        }
        if args.len() != self.code.signature().len() {
            return Err(ErrKind::Arity);
        }
        // Take ownership across polls. A callback can reenter this
        // image without borrowing or aliasing the outer activation.
        let mut slots = self.scratch.take();
        slots.resize(self.layout.words, 0);
        slots[..self.layout.constants.len()].copy_from_slice(&self.layout.constants);
        let mut entry = match osr {
            Some((pc, locals)) => self.osr.import(pc, locals, &mut slots, &self.layout)?,
            None => 0,
        };
        let mut words = [0; b3::GPR_COUNT as usize];
        for (word, arg) in words.iter_mut().zip(args) {
            *word = arg.as_scalar().unwrap_or(ValueBits::UNDEFINED).raw();
        }
        let mut ctx = NativeFrameContext {
            locals_ptr: slots.as_mut_ptr(),
            locals_len: slots.len(),
            args_ptr: words.as_ptr(),
            args_len: args.len(),
            constants_ptr: std::ptr::null(),
            constants_len: 0,
            property_bases_ptr: std::ptr::null(),
            property_values_ptr: std::ptr::null(),
            property_hits: 0,
            property_log_cursor: std::ptr::null_mut(),
            property_log_end: std::ptr::null_mut(),
            remaining_budget: fuel as u64,
            exit_kind: u64::MAX,
            exit_pc: 0,
            exit_reason: 0,
            typed_ptr: std::ptr::null_mut(),
            inlined_calls: 0,
            cells_ptr: std::ptr::null(),
            cells_len: 0,
            cell_data_ptr: std::ptr::null(),
            rope_nodes_ptr: std::ptr::null(),
            utf16_cache_ptr: std::ptr::null(),
            ascii_base: 0,
            empty_string_word: 0,
            string_methods_ptr: std::ptr::null(),
            global_this_word: 0,
            math_obj_word: 0,
            math_methods_ptr: std::ptr::null(),
            global_scope_mask: 0,
            math_intrinsic_hits: 0,
            math_lookup_hits: 0,
            math_scope_hits: 0,
            math_scope_fallbacks: 0,
        };
        let mut entries = 0usize;
        let mut backedges = 0usize;
        let completion = loop {
            if cancelled() {
                break Completion::Cancelled;
            }
            let before = ctx.remaining_budget;
            ctx.exit_kind = u64::MAX;
            // This context field is private to the image while a call
            // is in flight. Every epilogue exports the unused count.
            ctx.exit_reason = interval as u64;
            let raw = self.buffer.call(entry, &mut ctx)?;
            entries = entries.saturating_add(1);
            let detail = ctx.exit_pc as usize;
            let taken = interval
                .checked_sub(ctx.exit_reason as usize)
                .ok_or(ErrKind::InvalidExit)?;
            backedges = backedges.checked_add(taken).ok_or(ErrKind::InvalidExit)?;
            if ctx.remaining_budget > before {
                return Err(ErrKind::InvalidExit);
            }
            if ctx.exit_kind == BACKEDGE {
                // Every block pays at least one bytecode before any edge.
                // Refuse non-progress even if a future lowering violates that contract.
                if ctx.remaining_budget == before || taken != interval {
                    return Err(ErrKind::InvalidExit);
                }
                entry = self
                    .resumes
                    .get(detail)
                    .copied()
                    .flatten()
                    .ok_or(ErrKind::InvalidExit)?;
                continue;
            }
            break match ctx.exit_kind {
                EXIT_KIND_RETURN => {
                    let bits = ValueBits::from_raw(raw);
                    Completion::Return(
                        bits.as_i32()
                            .map(Scalar::Int32)
                            .or_else(|| bits.as_double().map(Scalar::double))
                            .or_else(|| bits.as_bool().map(Scalar::Boolean))
                            .ok_or(ErrKind::InvalidExit)?,
                    )
                }
                GUARD if detail < args.len() => Completion::Guard(detail),
                EXIT_KIND_SLOW_EXIT => Completion::Exit(self.code.recover_native(
                    detail,
                    &slots,
                    self.layout.values,
                    &self.layout.slots,
                )?),
                EXIT_KIND_BUDGET_EXCEEDED => Completion::Budget { pc: detail },
                _ => return Err(ErrKind::InvalidExit),
            };
        };
        slots.clear();
        self.scratch.set(slots);
        let remaining = ctx.remaining_budget as usize;
        Ok(NativeRun {
            completion,
            entries,
            backedges,
            steps: fuel.checked_sub(remaining).ok_or(ErrKind::InvalidExit)?,
            remaining,
        })
    }
}
