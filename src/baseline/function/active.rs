// SPDX-License-Identifier: BSD-3-Clause
//! A bounded sequence of sealed thunk calls. No host, collection,
//! compilation or VM callback is possible between the two marshaling
//! boundaries. Only validated scalar arguments cross into a small leaf bank.
//! Machine offsets, synthetic handles and strong leases die here.
use super::*;
use crate::baseline::capacity::Lease;
use crate::baseline::is_valid_js_scalar;
use crate::baseline::runtime::capture::Guard;
use crate::interpreter::FIRST_ARGUMENT;

const WORDS: usize = 64;
const MAX_RETURNS: usize = 256;
type Owner = Lease<Result<CompiledBaselineBlock, CompileError>>;

#[derive(Clone, Copy)]
pub(in crate::baseline) struct Route {
    pub pc: usize,
    pub resume: usize,
    dst: usize,
    end: usize,
    count: usize,
    native: usize,
}

impl CompiledBaselineBlock {
    fn plain(&self) -> bool {
        !self.has_exception_handlers
            && self.property_sites.is_empty()
            && self.scope_sites.len() <= 8
            && self.inlined_callees.is_empty()
    }

    pub(in crate::baseline) fn has_inputs(&self) -> bool {
        !self.scope_sites.is_empty()
    }
    pub(in crate::baseline) fn inputs(&self) -> impl Iterator<Item = (usize, &ScopeSite)> {
        self.scope_sites.iter().map(|(&pc, site)| (pc, site))
    }

    pub(in crate::baseline) fn single_call(&self) -> Option<(usize, &CallSite)> {
        if self.call_sites.len() != 1 || !self.plain() {
            return None;
        }
        self.call_sites
            .first_key_value()
            .map(|(&pc, site)| (pc, site))
    }

    pub(in crate::baseline) fn route(&self, pc: usize, site: &CallSite) -> Option<Route> {
        let count = (site.arg_count_including_this as usize).checked_sub(1)?;
        let end = site.this_local as usize;
        let dst = site.dst_local as usize;
        if site.kind != CallSiteKind::Call
            || end >= self.locals
            || count > end
            || dst >= self.locals
        {
            return None;
        }
        Some(Route {
            pc,
            resume: site.resume_pc,
            dst,
            end,
            count,
            native: *self.call_resume_entries.get(&site.resume_pc)?,
        })
    }
}

pub(in crate::baseline) struct Target {
    pub id: usize,
    pub returns: usize,
    pub copies: usize,
    pub reused: usize,
    pub input: Option<Guard>,
    pub reads: usize,
    frame: usize,
    pub owner: Owner,
    token: Option<u64>,
    pub observed: Option<crate::handles::Value>,
    nargs: usize,
    depth: usize,
    bank: [u64; WORDS],
}

impl Target {
    pub(in crate::baseline) fn new(
        id: usize,
        owner: Owner,
        route: Route,
        available: usize,
        recursion: Option<usize>,
    ) -> Option<Self> {
        let body = owner.enter()?.as_ref().ok()?;
        if !body.plain() || (recursion.is_none() && !body.call_sites.is_empty()) {
            return None;
        }
        let nargs = FIRST_ARGUMENT.checked_add(body.parameters.max(route.count))?;
        let stack = body.locals.checked_add(nargs)?;
        if stack > available || stack.checked_add(body.constants.len())? > WORDS {
            return None;
        }
        let mut bank = [ValueBits::UNDEFINED.raw(); WORDS];
        // Captured sites can contain static TDZ messages. Admission
        // proves they are only used by the interpreter throw opcode.
        // Encode their normal synthetic indices without a second set of
        // staging vectors. No argument or local carries a cell token.
        let mut strings = 0;
        for (word, value) in bank.iter_mut().zip(&body.constants) {
            *word = match value {
                RuntimeValue::Scalar(bits) if is_valid_js_scalar(*bits) => bits.raw(),
                RuntimeValue::String(_) if body.has_inputs() => {
                    let token = FrameScratch::token(strings).ok()?;
                    strings += 1;
                    token
                }
                _ => return None,
            }
        }
        Some(Self {
            id,
            returns: 0,
            copies: 0,
            reused: 0,
            reads: 0,
            input: None,
            frame: stack,
            token: None,
            observed: None,
            owner,
            depth: recursion.map_or(0, |max| {
                max.min(available / stack).min(MAX_RECURSIVE_FRAMES)
            }),
            nargs,
            bank,
        })
    }
    pub(in crate::baseline) fn args(&self) -> usize {
        self.nargs
    }
}

// A committed side exit must use the exact child PC and remaining
// budget. Reconstructing the normal chain must never run its prefix again.
pub(in crate::baseline) struct Parked {
    pub input: Option<Guard>,
    pub id: usize,
    pub budget: usize,
    pub exit: NativeExecution,
    pub locals: Vec<u64>,
}

pub(in crate::baseline) struct Window<'a> {
    pub caller: &'a Owner,
    pub route: Route,
    pub target: Target,
    pub other: Option<Target>,
    pub reverse: Option<Route>,
    pub stack_avoided: usize,
    pub dynamic: Option<(VirtualRegister, (usize, usize))>,
    pub parked: Exits,
    pub stack: Stack,
}

impl Window<'_> {
    // Resolve from live typed owners only after entry liveness filtering.
    // The matching token may move to a temporary local during execution.
    // It names this exact marshal operation and is never cached at a site.
    pub(super) fn bind(&mut self, locals: &[RuntimeValue], args: &[RuntimeValue], words: &[u64]) {
        let Some((_, parent)) = self.dynamic else {
            return;
        };
        for (value, &token) in locals.iter().chain(args).zip(words).take(WORDS) {
            let RuntimeValue::Object(object) = value else {
                continue;
            };
            let Some((index, owner, version, identity)) = object.chainable_script_callback() else {
                continue;
            };
            if let Some(target) = std::iter::once(&mut self.target)
                .chain(&mut self.other)
                .find(|t| {
                    t.id == index
                        && t.token.is_none()
                        && match t.input {
                            Some(input) => input.matches(owner, version, identity),
                            None => (owner, version) == parent,
                        }
                })
            {
                target.token = Some(token);
                target.observed = Some(identity);
            }
        }
    }

    pub(super) fn run(
        &mut self,
        code: &CompiledBaselineBlock,
        ctx: &mut NativeFrameContext,
        locals: &mut [u64],
        args: &[u64],
        mut raw: u64,
    ) -> Result<u64, ExecError> {
        let route = self.route;
        let mut remaining = MAX_RETURNS;
        while ctx.exit_kind == EXIT_KIND_CALL_HANDOFF
            && ctx.exit_pc == route.pc as u64
            && ctx.exit_reason == route.resume as u64
            && ctx.remaining_budget > 0
            && remaining > 0
        {
            let second = if let Some((reg, _)) = self.dynamic {
                let token = match reg {
                    VirtualRegister::Local(i) => locals.get(i as usize),
                    VirtualRegister::Argument(i) => args.get(i as usize),
                    _ => None,
                }
                .copied();
                if token.is_none() {
                    break;
                }
                if self.target.token == token {
                    false
                } else if self.other.as_ref().is_some_and(|t| t.token == token) {
                    true
                } else {
                    break;
                }
            } else {
                false
            };
            remaining -= 1;
            let Some(actual) = route.scalars(locals) else {
                break;
            };
            if self.caller.enter().is_none() {
                break;
            }
            let Some((value, budget)) =
                self.drive(second, actual, ctx.remaining_budget - 1, &mut remaining)?
            else {
                break;
            };
            locals[route.dst] = value;
            ctx.locals_ptr = locals.as_mut_ptr();
            ctx.remaining_budget = budget;
            ctx.exit_kind = u64::MAX;
            ctx.exit_reason = 0;
            ctx.exit_pc = 0;
            raw = code
                .buffer
                .call(route.native, ctx)
                .map_err(ExecError::Platform)?;
        }
        Ok(raw)
    }
}

// Only statically linked recursive edges can descend beyond one frame.
// Frames contain validated scalar values and two exact budgets. There
// are no heap handles, VM pointers or addresses to recover at a pause.
const MAX_RECURSIVE_FRAMES: usize = 32;
#[derive(Default)]
pub(in crate::baseline) struct Stack {
    words: Vec<u64>,
    growths: usize,
}

impl Stack {
    pub(in crate::baseline) fn retained(&self) -> usize {
        self.words.capacity() * size_of::<u64>()
    }
    pub(in crate::baseline) fn recycle(&mut self) -> usize {
        self.words.clear();
        self.growths
    }
    fn prepare(&mut self, stride: usize, depth: usize) -> &mut [u64] {
        let needed = stride * depth;
        debug_assert!(needed <= (WORDS + 2) * MAX_RECURSIVE_FRAMES);
        if self.words.capacity() < needed {
            self.words.reserve_exact(needed - self.words.len());
            self.growths += 1;
        }
        if self.words.len() < needed {
            self.words.resize(needed, ValueBits::UNDEFINED.raw());
        }
        &mut self.words[..needed]
    }
}

pub(in crate::baseline) type Exits = std::collections::VecDeque<Parked>;

impl Route {
    fn scalars(self, locals: &[u64]) -> Option<&[u64]> {
        let actual = &locals[self.end - self.count..=self.end];
        (actual[self.count] == ValueBits::UNDEFINED.raw()
            && actual[..self.count]
                .iter()
                .all(|&v| is_valid_js_scalar(ValueBits::from_raw(v))))
        .then_some(&actual[..self.count])
    }

    fn handoff(self, budget: u64) -> NativeExecution {
        NativeExecution::CallHandoff {
            pc: self.pc,
            resume_pc: self.resume,
            remaining_budget: budget as usize,
        }
    }
}

impl Parked {
    fn capture(
        id: usize,
        budget: u64,
        exit: NativeExecution,
        words: &[u64],
    ) -> Result<Self, ExecError> {
        if let Some(&bad) = words
            .iter()
            .find(|&&v| !is_valid_js_scalar(ValueBits::from_raw(v)))
        {
            return Err(ExecError::InvalidScalarBits(bad));
        }
        let locals = words.to_vec();
        Ok(Self {
            input: None,
            id,
            exit,
            budget: budget as usize,
            locals,
        })
    }
}

impl Window<'_> {
    // No frame copy on descent or return. Each activation occupies its
    // own part of a pre-reserved scalar stack. The stride covers both
    // layouts but each native entry sees exactly its own bank lengths.
    fn drive(
        &mut self,
        second: bool,
        actual: &[u64],
        mut budget: u64,
        remaining: &mut usize,
    ) -> Result<Option<(u64, u64)>, ExecError> {
        let first = &self.target;
        let alt = self.other.as_ref();
        let depth = first
            .depth
            .max(1)
            .min(alt.map_or(usize::MAX, |t| t.depth.max(1)));
        let width = first.frame.max(alt.map_or(0, |t| t.frame));
        let stride = width + 2;
        // At a fixed depth a static edge always has the same shape.
        // Dynamic alternatives can overlap a previous local with a header.
        let layout_changes = self.reverse.is_none()
            && alt.is_some_and(|t| t.frame != first.frame || t.nargs != first.nargs);
        let words = self.stack.prepare(stride, depth);
        let mut at = 0;
        let mut entry = 0;
        let mut start = budget;
        // A dynamic pair selects exactly once. A two-way static link
        // alternates on every descent. Both endpoints have pinned code.
        let select = |at: usize| second || (self.reverse.is_some() && (at & 1) == 1);
        loop {
            let odd = select(at);
            let target = if odd {
                self.other.as_mut().ok_or(ExecError::ChainTransfer)?
            } else {
                &mut self.target
            };
            let (incoming, outgoing) = match (odd, self.reverse) {
                (true, Some(back)) => (back, self.route),
                (false, Some(back)) => (self.route, back),
                _ => (self.route, self.route),
            };
            let body = target
                .owner
                .enter()
                .ok_or(ExecError::ChainTransfer)?
                .as_ref()
                .map_err(|_| ExecError::ChainTransfer)?;
            let n = body.locals;
            let (parents, current) = words.split_at_mut(at * stride);
            let (child, args) = current[..target.frame].split_at_mut(n);
            if entry == 0 {
                let inputs = if at == 0 {
                    actual
                } else {
                    let prev = &parents[parents.len() - stride..];
                    &prev[incoming.end - incoming.count..incoming.end]
                };
                // A checked op_enter resets all locals. A zero budget
                // exits before op_enter and needs the initial bank too.
                if budget == 0 {
                    child.fill(ValueBits::UNDEFINED.raw());
                }
                if layout_changes {
                    args[..FIRST_ARGUMENT].fill(ValueBits::UNDEFINED.raw());
                    args[FIRST_ARGUMENT + inputs.len()..].fill(ValueBits::UNDEFINED.raw());
                }
                let mut copied = 0;
                for (word, &src) in args[FIRST_ARGUMENT..].iter_mut().zip(inputs.iter().rev()) {
                    // Preserve exact -0 and NaN encodings. Arguments
                    // are read-only, including across sibling resumes.
                    if *word != src {
                        *word = src;
                        copied += 1;
                    }
                }
                target.copies += copied;
                target.reused += inputs.len() - copied;
            }
            let mut next = NativeFrameContext {
                locals_ptr: child.as_mut_ptr(),
                locals_len: n,
                args_ptr: args.as_ptr(),
                args_len: args.len(),
                constants_ptr: target.bank.as_ptr(),
                constants_len: body.constants.len(),
                remaining_budget: budget,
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
            };
            let value = body
                .buffer
                .call(entry, &mut next)
                .map_err(ExecError::Platform)?;
            budget = next.remaining_budget;
            let pc = next.exit_pc as usize;
            let exit = match next.exit_kind {
                EXIT_KIND_RETURN => {
                    if !is_valid_js_scalar(ValueBits::from_raw(value)) {
                        return Err(ExecError::InvalidScalarBits(value));
                    }
                    target.returns += 1;
                    if at == 0 {
                        return Ok(Some((value, budget)));
                    }
                    at -= 1;
                    self.stack_avoided += if select(at) {
                        self.other.as_ref().ok_or(ExecError::ChainTransfer)?.frame
                    } else {
                        self.target.frame
                    };
                    let caller = &mut words[at * stride..];
                    caller[incoming.dst] = value;
                    entry = incoming.native;
                    start = caller[width];
                    continue;
                }
                EXIT_KIND_CALL_HANDOFF
                    if target.depth > 0
                        && pc == outgoing.pc
                        && next.exit_reason == outgoing.resume as u64 =>
                {
                    if at + 1 < depth
                        && *remaining > 0
                        && budget > 0
                        && outgoing.scalars(child).is_some()
                    {
                        current[width] = start;
                        current[width + 1] = budget;
                        self.stack_avoided += target.frame;
                        at += 1;
                        *remaining -= 1;
                        budget -= 1;
                        start = budget;
                        entry = 0;
                        continue;
                    }
                    outgoing.handoff(budget)
                }
                EXIT_KIND_SCOPE_HANDOFF => {
                    let guard = target.input.ok_or(ExecError::ChainTransfer)?;
                    let site = body.scope_sites.get(&pc).ok_or(ExecError::ChainTransfer)?;
                    let VirtualRegister::Local(dst) = site.local_vreg else {
                        return Err(ExecError::ChainTransfer);
                    };
                    if next.exit_reason != site.resume_pc as u64 {
                        return Err(ExecError::ChainTransfer);
                    }
                    if budget == 0 {
                        NativeExecution::ScopeHandoff {
                            pc,
                            resume_pc: site.resume_pc,
                            kind: site.kind,
                            remaining_budget: 0,
                        }
                    } else {
                        child[dst as usize] = if guard.slot == site.slot_index as usize {
                            guard.word
                        } else {
                            ValueBits::TRUE.raw()
                        };
                        entry = *body
                            .scope_resume_entries
                            .get(&site.resume_pc)
                            .ok_or(ExecError::ChainTransfer)?;
                        target.reads += 1;
                        budget -= 1;
                        continue;
                    }
                }
                EXIT_KIND_BUDGET_EXCEEDED => NativeExecution::BudgetExceeded { pc },
                EXIT_KIND_SLOW_EXIT => NativeExecution::SlowExit {
                    pc,
                    reason: SlowExitReason::from_code(next.exit_reason)
                        .ok_or(ExecError::ChainTransfer)?,
                    remaining_budget: budget as usize,
                },
                _ => return Err(ExecError::ChainTransfer),
            };
            let mut leaf = Parked::capture(target.id, start, exit, child)?;
            leaf.input = target.input;
            for (level, saved) in parents.chunks_exact(stride).enumerate() {
                let (owner, route) = if select(level) {
                    (
                        self.other.as_ref().ok_or(ExecError::ChainTransfer)?,
                        self.route,
                    )
                } else {
                    (&self.target, self.reverse.unwrap_or(self.route))
                };
                let locals = owner.frame - owner.nargs;
                self.parked.push_back(Parked::capture(
                    owner.id,
                    saved[width],
                    route.handoff(saved[width + 1]),
                    &saved[..locals],
                )?);
            }
            self.parked.push_back(leaf);
            return Ok(None);
        }
    }
}
