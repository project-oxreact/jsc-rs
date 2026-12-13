// SPDX-License-Identifier: BSD-3-Clause
//! A bounded sequence of sealed thunk calls. No host, collection,
//! compilation or VM callback is possible between the two marshaling
//! boundaries. Only numeric arguments cross into a small leaf bank.
//! Machine offsets, synthetic handles and strong leases die here.
use super::*;
use crate::baseline::capacity::Lease;
use crate::baseline::is_valid_js_scalar;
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
            && self.scope_sites.is_empty()
            && self.inlined_callees.is_empty()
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
    owner: Owner,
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
        for (word, value) in bank[stack..].iter_mut().zip(&body.constants) {
            let RuntimeValue::Scalar(bits) = value else {
                return None;
            };
            if !is_valid_js_scalar(*bits) {
                return None;
            }
            *word = bits.raw();
        }
        Some(Self {
            id,
            returns: 0,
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
            if (owner, version) != parent {
                continue;
            }
            if let Some(target) = std::iter::once(&mut self.target)
                .chain(&mut self.other)
                .find(|t| t.id == index && t.token.is_none())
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
            let target = if let Some((reg, _)) = self.dynamic {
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
                    &mut self.target
                } else if let Some(other) = self.other.as_mut().filter(|t| t.token == token) {
                    other
                } else {
                    break;
                }
            } else {
                &mut self.target
            };
            remaining -= 1;
            let Some(actual) = route.numeric(locals) else {
                break;
            };
            if self.caller.enter().is_none() || target.owner.enter().is_none() {
                break;
            }
            let Some((value, budget)) = target.drive(
                route,
                actual,
                ctx.remaining_budget - 1,
                &mut remaining,
                &mut self.parked,
                &mut self.stack,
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
        Ok(raw)
    }
}

// Only a statically linked self edge can use this stack. Caller
// locals and argument slots are all scalars, so an entry is a bank
// snapshot with exact budgets, never a borrowed frame or code pointer.
const MAX_RECURSIVE_FRAMES: usize = 32;
// One reusable scalar stack for a tier. Reserve at most
// (WORDS + 2) * (MAX_RECURSIVE_FRAMES - 1) words. Neither the constant
// pool nor unused padding is copied. The two suffix words record the
// original instruction budget and the budget at the suspended call.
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
    fn push(&mut self, bank: &[u64], start: u64, at_call: u64, limit: usize) {
        let needed = (bank.len() + 2) * limit;
        if self.words.capacity() < needed {
            self.words.reserve_exact(needed - self.words.len());
            self.growths += 1;
        }
        self.words.extend_from_slice(bank);
        self.words.extend_from_slice(&[start, at_call]);
    }
    fn pop(&mut self, bank: &mut [u64]) -> Option<u64> {
        let i = self.words.len().checked_sub(bank.len() + 2)?;
        bank.copy_from_slice(&self.words[i..i + bank.len()]);
        let budget = self.words[i + bank.len()];
        self.words.truncate(i);
        Some(budget)
    }
}

pub(in crate::baseline) type Exits = std::collections::VecDeque<Parked>;

impl Route {
    fn numeric(self, locals: &[u64]) -> Option<&[u64]> {
        let actual = &locals[self.end - self.count..=self.end];
        (actual[self.count] == ValueBits::UNDEFINED.raw()
            && actual[..self.count]
                .iter()
                .all(|&v| ValueBits::from_raw(v).is_number()))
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
            id,
            exit,
            budget: budget as usize,
            locals,
        })
    }
}

impl Target {
    // Iterative descent bounded by the VM stack, dispatch quota and a
    // private 32-frame ceiling. If even one guard fails at depth, hand
    // each committed frame to the normal chain in outer-to-inner order.
    fn drive(
        &mut self,
        route: Route,
        actual: &[u64],
        mut budget: u64,
        remaining: &mut usize,
        parked: &mut Exits,
        stack: &mut Stack,
    ) -> Result<Option<(u64, u64)>, ExecError> {
        let body = self
            .owner
            .enter()
            .ok_or(ExecError::ChainTransfer)?
            .as_ref()
            .map_err(|_| ExecError::ChainTransfer)?;
        debug_assert!(stack.words.is_empty());
        let frame = body.locals + self.nargs;
        let mut start = budget;
        let mut entry = 0;
        // The first caller has a separate bank. Deeper arguments come
        // from the current bank and are copied before locals are reset.
        let n = body.locals;
        let dst = n + FIRST_ARGUMENT;
        for (word, &src) in self.bank[dst..].iter_mut().zip(actual.iter().rev()) {
            *word = src;
        }
        loop {
            let (child, rest) = self.bank.split_at_mut(n);
            if entry == 0 {
                child.fill(ValueBits::UNDEFINED.raw())
            }
            let (args, constants) = rest.split_at_mut(self.nargs);
            let mut next = NativeFrameContext {
                locals_ptr: child.as_mut_ptr(),
                locals_len: n,
                args_ptr: args.as_ptr(),
                args_len: args.len(),
                constants_ptr: constants.as_ptr(),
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
                    self.returns += 1;
                    let Some(caller_start) = stack.pop(&mut self.bank[..frame]) else {
                        return Ok(Some((value, budget)));
                    };

                    self.bank[route.dst] = value;
                    entry = route.native;
                    start = caller_start;
                    continue;
                }
                EXIT_KIND_CALL_HANDOFF
                    if self.depth > 0
                        && pc == route.pc
                        && next.exit_reason == route.resume as u64 =>
                {
                    if stack.words.len() < (self.depth - 1) * (frame + 2)
                        && *remaining > 0
                        && budget > 0
                        && self.owner.enter().is_some()
                        && route.numeric(child).is_some()
                    {
                        stack.push(&self.bank[..frame], start, budget, self.depth - 1);
                        for i in 0..route.count {
                            self.bank[dst + i] = self.bank[route.end - 1 - i];
                        }
                        *remaining -= 1;
                        budget -= 1;
                        start = budget;
                        entry = 0;
                        continue;
                    }
                    route.handoff(budget)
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
            for saved in stack.words.chunks_exact(frame + 2) {
                parked.push_back(Parked::capture(
                    self.id,
                    saved[frame],
                    route.handoff(saved[frame + 1]),
                    &saved[..n],
                )?);
            }
            parked.push_back(Parked::capture(self.id, start, exit, &self.bank[..n])?);
            return Ok(None);
        }
    }
}
