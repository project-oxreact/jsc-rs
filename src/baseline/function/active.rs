// SPDX-License-Identifier: BSD-3-Clause
//! A bounded sequence of sealed thunk calls. No host, collection,
//! compilation or VM callback is possible between the two marshaling
//! boundaries. Only validated scalar arguments cross into a small leaf bank.
//! Machine offsets, synthetic handles and strong leases die here.
pub(in crate::baseline) mod graph;
use super::*;
use crate::baseline::capacity::Lease;
use crate::baseline::is_valid_js_scalar;
use crate::baseline::runtime::capture::Guard;
use crate::baseline::runtime::depth::{MAX_DEPTH, MAX_WORDS, Work};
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
    pub(in crate::baseline) fn constants_len_for_admission(&self) -> usize {
        self.constants.len().min(WORDS)
    }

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
    bank: std::rc::Rc<[u64]>,
}

impl Target {
    pub(in crate::baseline) fn new(
        id: usize,
        owner: Owner,
        route: Route,
        available: usize,
        recursion: Option<usize>,
        cached: &mut Option<std::rc::Rc<[u64]>>,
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
        let bank = if let Some(words) = cached {
            std::rc::Rc::clone(words)
        } else {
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
            let words: std::rc::Rc<[u64]> = bank[..body.constants.len()].into();
            *cached = Some(words.clone());
            words
        };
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
            depth: recursion.map_or(0, |max| max.min(available / stack).min(MAX_DEPTH)),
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
    pub version: u64,
    pub bank: std::ops::Range<usize>,
    pub nargs: usize,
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
    pub work: Work,
    pub graph: graph::Graph,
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
        let mut remaining = MAX_RETURNS;
        let mut layout = None;
        while ctx.exit_kind == EXIT_KIND_CALL_HANDOFF && ctx.remaining_budget > 0 && remaining > 0 {
            let (mut slot, route) = if self.graph.routes.is_empty() {
                if ctx.exit_pc != self.route.pc as u64
                    || ctx.exit_reason != self.route.resume as u64
                {
                    break;
                }
                (0, self.route)
            } else {
                let Some(edge) = code.function_index.and_then(|id| {
                    graph::lookup(
                        &self.graph.routes,
                        id,
                        ctx.exit_pc as usize,
                        ctx.exit_reason,
                    )
                }) else {
                    break;
                };
                edge
            };
            if let Some((reg, _)) = self.dynamic {
                let token = match reg {
                    VirtualRegister::Local(i) => locals.get(i as usize),
                    VirtualRegister::Argument(i) => args.get(i as usize),
                    _ => None,
                }
                .copied();
                if token.is_none() {
                    break;
                }
                if self.target.token != token {
                    if !self.other.as_ref().is_some_and(|t| t.token == token) {
                        break;
                    }
                    slot = 1;
                }
            }
            remaining -= 1;
            let Some(actual) = route.scalars(locals) else {
                break;
            };
            if self.caller.enter().is_none() {
                break;
            }
            let banks = *layout.get_or_insert_with(|| self.reserve_layout());
            let Some((value, budget)) = self.drive(
                banks,
                slot,
                actual,
                ctx.remaining_budget - 1,
                &mut remaining,
            )?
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
        self.work.quota |= remaining == 0 && ctx.exit_kind == EXIT_KIND_CALL_HANDOFF;
        Ok(raw)
    }
}

// Only statically linked edges can descend beyond one frame.
// Frames contain scalar values, two exact budgets and a route index. There
// are no heap handles, VM pointers or addresses to recover at a pause.

#[derive(Default)]
pub(in crate::baseline) struct Stack {
    words: Vec<u64>,
    growths: usize,
}

impl Stack {
    pub(in crate::baseline) fn bank(&self, range: std::ops::Range<usize>) -> Option<&[u64]> {
        self.words.get(range)
    }
    pub(in crate::baseline) fn retained(&self) -> usize {
        self.words.capacity() * size_of::<u64>()
    }
    pub(in crate::baseline) fn recycle(&mut self) -> usize {
        // Banks contain only scalar bits. The next op_enter defines
        // locals before use and the argument bank is checked separately.
        // No raw pointer or cell handle is retained between entries.
        self.growths
    }
    fn reserve(&mut self, stride: usize, depth: usize) {
        let needed = stride * depth;
        debug_assert!(needed <= MAX_WORDS);
        if self.words.capacity() < needed {
            self.words.reserve_exact(needed - self.words.len());
            self.growths += 1;
        }
    }

    // Reserve a bounded batch once, initialize only reached activations.
    // Each slice lives for one thunk and ends before any length change.
    fn prefix(&mut self, needed: usize, work: &mut Work) -> &mut [u64] {
        debug_assert!(needed <= self.words.capacity());
        if self.words.len() < needed {
            work.cleared += needed - self.words.len();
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
    // These offsets are consumed before another sealed window can
    // write into the stack. A shadow never owns an executable mapping
    // or a reference into the VM. The whole bank, including extra
    // actuals, remains addressable until its checked reconstruction.
    fn capture(target: &Target, budget: u64, exit: NativeExecution, base: usize) -> Self {
        Self {
            input: target.input,
            id: target.id,
            version: target.owner.version(),
            exit,
            budget: budget as usize,
            bank: base..base + target.frame,
            nargs: target.nargs,
        }
    }
}

#[derive(Clone, Copy)]
struct Layout {
    width: usize,
    depth: usize,
}

impl Window<'_> {
    // A batch cannot switch its set of pinned targets. Compute the
    // largest layout and reserve the shared stack once, on its first hit.
    fn reserve_layout(&mut self) -> Layout {
        let mut width = self.target.frame;
        let mut depth = self.target.depth.max(1);
        for target in self.other.iter().chain(&self.graph.extra) {
            width = width.max(target.frame);
            depth = depth.min(target.depth.max(1));
        }
        let stride = width + 3;
        let depth = depth.min(self.work.limit).min(MAX_WORDS / stride);
        self.stack.reserve(stride, depth);
        Layout { width, depth }
    }

    // No frame copy on descent or return. Each activation occupies its
    // own part of a pre-reserved scalar stack. The stride covers both
    // layouts but each native entry sees exactly its own bank lengths.
    fn drive(
        &mut self,
        Layout { width, depth }: Layout,
        mut slot: usize,
        actual: &[u64],
        mut budget: u64,
        remaining: &mut usize,
    ) -> Result<Option<(u64, u64)>, ExecError> {
        let routes = &self.graph.routes;
        let stride = width + 3;
        let mut live = 0;
        let mut at = 0;
        let mut entry = 0;
        let mut start = budget;
        loop {
            let incoming = graph::route_at(routes, self.route, self.reverse, slot);
            let target = if slot == 0 {
                &mut self.target
            } else if routes.is_empty() {
                self.other.as_mut().ok_or(ExecError::ChainTransfer)?
            } else {
                &mut self.graph.extra[slot - 1]
            };
            let body = target
                .owner
                .enter()
                .ok_or(ExecError::ChainTransfer)?
                .as_ref()
                .map_err(|_| ExecError::ChainTransfer)?;
            let n = body.locals;
            let words = self.stack.prefix((at + 1) * stride, &mut self.work);
            let (parents, current) = words.split_at_mut(at * stride);
            let (child, args) = current[..target.frame].split_at_mut(n);
            if entry == 0 {
                live += target.frame;
                self.work.depth = self.work.depth.max(at + 1);
                self.work.live = self.work.live.max(live);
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
                    self.work.cleared += n;
                }
                // A different stride or arity can put an old scalar
                // under the receiver or a missing formal. These are the
                // only read-only slots not supplied by this call.
                let (header, tail) = args.split_at_mut(FIRST_ARGUMENT);
                for slot in header.iter_mut().chain(&mut tail[inputs.len()..]) {
                    if *slot != ValueBits::UNDEFINED.raw() {
                        *slot = ValueBits::UNDEFINED.raw();
                        self.work.cleared += 1;
                    }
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
                property_bases_ptr: std::ptr::null(),
                property_values_ptr: std::ptr::null(),
                property_hits: 0,
                property_log_cursor: std::ptr::null_mut(),
                property_log_end: std::ptr::null_mut(),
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
                    live -= target.frame;
                    if at == 0 {
                        return Ok(Some((value, budget)));
                    }
                    at -= 1;
                    let caller = &mut words[at * stride..];
                    slot = caller[width + 2] as usize;
                    self.stack_avoided += if slot == 0 {
                        self.target.frame
                    } else if routes.is_empty() {
                        self.other.as_ref().ok_or(ExecError::ChainTransfer)?.frame
                    } else {
                        self.graph.extra[slot - 1].frame
                    };
                    caller[incoming.dst] = value;
                    entry = incoming.native;
                    start = caller[width];
                    continue;
                }
                EXIT_KIND_CALL_HANDOFF if target.depth > 0 => {
                    let (next_slot, outgoing) = if routes.is_empty() {
                        let dest = if self.reverse.is_some() { 1 - slot } else { 0 };
                        let route = graph::route_at(routes, self.route, self.reverse, dest);
                        if pc != route.pc || next.exit_reason != route.resume as u64 {
                            return Err(ExecError::ChainTransfer);
                        }
                        (dest, route)
                    } else {
                        graph::lookup(routes, target.id, pc, next.exit_reason)
                            .ok_or(ExecError::ChainTransfer)?
                    };
                    if at + 1 < depth
                        && *remaining > 0
                        && budget > 0
                        && outgoing.scalars(child).is_some()
                    {
                        current[width] = start;
                        current[width + 1] = budget;
                        current[width + 2] = slot as u64;
                        slot = next_slot;
                        self.stack_avoided += target.frame;
                        at += 1;
                        *remaining -= 1;
                        budget -= 1;
                        start = budget;
                        entry = 0;
                        continue;
                    }
                    self.work.limited = at + 1 == depth && budget > 0 && *remaining > 0;
                    self.work.quota = *remaining == 0;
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
            let leaf = Parked::capture(target, start, exit, at * stride);
            for (level, saved) in parents.chunks_exact(stride).enumerate() {
                let incoming_slot = saved[width + 2] as usize;
                let owner = if incoming_slot == 0 {
                    &self.target
                } else if routes.is_empty() {
                    self.other.as_ref().ok_or(ExecError::ChainTransfer)?
                } else {
                    &self.graph.extra[incoming_slot - 1]
                };
                // The next suspended record names this parent's exact
                // outgoing call, including a second call after a return.
                let next_slot = parents
                    .get((level + 1) * stride + width + 2)
                    .map_or(slot, |i| *i as usize);
                let route = graph::route_at(routes, self.route, self.reverse, next_slot);
                self.parked.push_back(Parked::capture(
                    owner,
                    saved[width],
                    route.handoff(saved[width + 1]),
                    level * stride,
                ));
            }
            self.parked.push_back(leaf);
            return Ok(None);
        }
    }
}
