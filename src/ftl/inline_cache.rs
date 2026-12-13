// SPDX-License-Identifier: BSD-3-Clause
//! Script-local machine images. VM limits are checked on every entry,
//! including cache hits. A failed compile never partially runs a plan.
use super::*;
use crate::interpreter::{InlineIdentity, Realm};
use crate::{baseline::NativeExecution, compiler::Script};
use inline::{Code, Edge, Outcome};

pub(crate) struct Request<'a> {
    pub realm: &'a std::rc::Rc<Realm>,
    pub index: usize,
    pub osr: Option<(usize, &'a [RuntimeValue])>,
    pub args: &'a [RuntimeValue],
    pub budget: usize,
    pub depth: usize,
    pub available: usize,
}

pub(crate) enum Action {
    Completed(NativeExecution),
    Resume {
        remaining: usize,
        frames: Vec<inline::Frame>,
        copies: Option<[(usize, usize); 2]>,
    },
    Interpret,
}

#[derive(Default)]
pub(super) struct Cache {
    families: HashMap<usize, Family>,
}
#[derive(Default)]
struct Family {
    variants: Vec<Variant>,
    edge: Option<Option<Edge>>,
    observation: Option<(usize, InlineIdentity)>,
    replacements: usize,
}
impl Family {
    // Only a second consecutive observation may install an image.
    // A mismatch first retires every signature for the previous object.
    fn observe(&mut self, input: &Request<'_>, stats: &mut Stats) -> Option<usize> {
        if self.replacements >= 3 {
            return None;
        }
        let object = match input.args.first() {
            Some(RuntimeValue::Object(o)) => Some(o),
            _ => None,
        };
        let next = object.and_then(|o| o.inline_identity(input.realm));
        if let Some((prior, guard)) = &self.observation {
            if let (Some(obj), Some((index, _))) = (object, &next)
                && index == prior
                && guard.matches(obj)
            {
                return Some(*index);
            }
            self.replacements += 1;
            stats.inline_replacements += 1;
            for mut v in self.variants.drain(..) {
                v.retire(stats);
            }
        }
        self.observation = next;
        None
    }
}
struct Variant {
    signature: Vec<Rep>,
    code: Option<Code>,
    failures: usize,
}
impl Variant {
    fn retire(&mut self, stats: &mut Stats) {
        if let Some(code) = self.code.take() {
            stats.resident_bytes -= code.code_size();
            stats.retired += 1;
            stats.inline_retired += 1;
        }
    }
}

impl Cache {
    pub(super) fn run(
        &mut self,
        script: &Script,
        input: Request<'_>,
        stats: &mut Stats,
    ) -> Option<Action> {
        let index = input.index;
        let view = script.function_block(index)?;
        if view.parameters() > b3::GPR_COUNT as usize
            || (self.families.len() >= select::MAX_PLANS && !self.families.contains_key(&index))
        {
            return None;
        }
        let all = input.args.get(..view.parameters())?;
        let direct = script.has_direct_calls(index, inline::MAX_SITES);
        if !direct && script.inline_register(index).is_none() {
            return None;
        }
        let family = self.families.entry(index).or_default();
        let (args, guard) = if direct {
            (all, None)
        } else {
            let edge = (*family
                .edge
                .get_or_insert_with(|| Edge::prove(script, index)))?;
            if let Some((_, locals)) = input.osr
                && locals.get(edge.copies[0].1) != all.first()
            {
                return None;
            }
            let Some(target) = family.observe(&input, stats) else {
                return Some(Action::Interpret);
            };
            (&all[1..], Some((edge, target)))
        };
        let signature = args
            .iter()
            .map(|v| literal(v).map(Scalar::rep))
            .collect::<Option<Vec<_>>>()?;
        let variants = &mut family.variants;
        let at = if let Some(at) = variants.iter().position(|v| v.signature == signature) {
            stats.cache_hits += 1;
            at
        } else {
            if variants.len() >= 3
                || stats.compiled + stats.refused + stats.inline_refusals >= select::MAX_PLANS
                || stats.code_bytes >= select::MAX_BYTES
            {
                return None;
            }
            let code = inline::compile_guarded(script, index, &signature, &ACTIVE, guard)
                .ok()
                .filter(|c| c.code_size() <= select::MAX_BYTES - stats.code_bytes);
            if let Some(c) = &code {
                stats.compiled += 1;
                stats.inlined_sites += c.sites();
                stats.code_bytes += c.code_size();
                stats.resident_bytes += c.code_size();
            } else {
                stats.inline_refusals += 1;
            }
            variants.push(Variant {
                signature,
                code,
                failures: 0,
            });
            variants.len() - 1
        };
        let code = variants[at].code.as_ref()?;
        let (depth, words) = code.stack_space();
        if depth > input.depth || words > input.available {
            stats.inline_stack_refusals += 1;
            return Some(Action::Interpret);
        }
        let result = match input.osr {
            Some((pc, locals)) => code.run_osr(pc, locals, args, input.budget, &ACTIVE),
            None => code.run(args, input.budget, &ACTIVE),
        };
        let r = match result {
            Ok(r) => r,
            Err(inline::Error::Native(NativeError::MissingOsr(_) | NativeError::OsrLocal(_))) => {
                return None;
            }
            Err(_) => {
                stats.errors += 1;
                return Some(Action::Interpret);
            }
        };
        if input.osr.is_some() {
            stats.osr_attempts += 1;
            stats.osr_entries += 1;
            stats.inline_osr += 1;
        }
        stats.guarded_entries += usize::from(guard.is_some() && r.entries != 0);
        stats.inline_entries += usize::from(r.entries != 0);
        stats.native_calls += usize::from(r.entries != 0);
        stats.machine_entries = stats.machine_entries.saturating_add(r.entries);
        stats.native_steps = stats.native_steps.saturating_add(r.steps);
        stats.backedges = stats.backedges.saturating_add(r.backedges);
        let remaining_budget = r.remaining;
        Some(match r.outcome {
            Outcome::Return(x) => {
                variants[at].failures = 0;
                stats.native_returns += 1;
                Action::Completed(NativeExecution::Return {
                    value: RuntimeValue::Scalar(x.boxed()),
                    remaining_budget,
                })
            }
            Outcome::Budget(at) => {
                stats.budget_exits += 1;
                stats.last_inline_budget = Some(at);
                Action::Completed(NativeExecution::BudgetExceeded { pc: at.pc })
            }
            Outcome::Exit { reason, frames } => {
                // Repeated failures leave a negative entry so the next call
                // cannot immediately reinstall the same failing image.
                let variant = &mut variants[at];
                variant.failures += 1;
                if variant.failures >= 8 {
                    variant.retire(stats);
                }
                stats.exits += 1;
                stats.recovered_frames += frames.len() - 1;
                stats.last_inline_exit =
                    Some((reason, frames.iter().map(|f| f.location).collect()));
                Action::Resume {
                    copies: guard.map(|(edge, _)| edge.copies),
                    remaining: remaining_budget,
                    frames,
                }
            }
            Outcome::Guard(_) => {
                stats.guards += 1;
                Action::Interpret
            }
            Outcome::Cancelled => Action::Interpret,
        })
    }
}
