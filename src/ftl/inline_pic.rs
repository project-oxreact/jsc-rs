// SPDX-License-Identifier: BSD-3-Clause
//! Small polymorphic call cache. Keys include a weak guard on each
//! observed object so neither a recycled heap ID nor a function sharing
//! another closure's bytecode is sufficient to select an image.
use super::*;
use crate::interpreter::InlineIdentity;

const WIDTH: usize = 3;
const RETRY_AFTER: usize = 12;

struct Target {
    indices: [usize; 2],
    first: InlineIdentity,
    second: Option<InlineIdentity>,
}
impl Target {
    fn read(input: &Request<'_>, width: usize) -> Option<Self> {
        let read = |slot: usize| {
            let RuntimeValue::Object(obj) = input.args.get(slot)? else {
                return None;
            };
            obj.inline_identity(input.realm)
        };
        let (a, first) = read(0)?;
        let (b, second) = if width == 2 {
            let (i, guard) = read(1)?;
            (i, Some(guard))
        } else {
            (a, None)
        };
        Some(Self {
            indices: [a, b],
            first,
            second,
        })
    }
    fn matches(&self, next: &Self, args: &[RuntimeValue]) -> bool {
        let same = |id: &InlineIdentity, v: &RuntimeValue| matches!(v,RuntimeValue::Object(obj) if id.matches(obj));
        self.indices == next.indices
            && same(&self.first, &args[0])
            && self.second.as_ref().is_none_or(|id| same(id, &args[1]))
    }
}
struct Entry {
    target: Target,
    variants: Vec<Variant>,
}
#[derive(Default)]
pub(super) struct Feedback {
    slots: Vec<Entry>,
    probation: Option<(Target, usize)>,
    cooling: bool,
}

impl Feedback {
    pub(super) fn reset(&mut self, stats: &mut Stats) {
        self.clear(stats);
        self.cooling = false;
        self.probation = None;
    }
    fn clear(&mut self, stats: &mut Stats) {
        for entry in self.slots.drain(..) {
            for mut v in entry.variants {
                v.retire(stats);
            }
        }
    }

    // Return only a previous observation. Interleaved targets may warm
    // independently. An unstable site gets no new code until one identity
    // has been stable for RETRY_AFTER observations.
    pub(super) fn observe(
        &mut self,
        input: &Request<'_>,
        width: usize,
        mono: bool,
        stats: &mut Stats,
    ) -> Option<([usize; 2], &mut Vec<Variant>, bool)> {
        let Some(target) = Target::read(input, width) else {
            if matches!(input.args.first(), Some(RuntimeValue::Object(_))) {
                self.cooling |= !self.slots.is_empty();
                self.clear(stats);
            }
            self.probation = None;
            return None;
        };
        if target.indices.contains(&input.index) {
            self.probation = None;
            stats.recursive_refusals += 1;
            return None;
        }
        if self.cooling && self.probation.is_none() {
            self.probation = Some((target, 1));
            return None;
        }
        if let Some((last, count)) = &mut self.probation {
            if last.matches(&target, input.args) {
                *count += 1;
            } else {
                *last = target;
                *count = 1;
                return None;
            }
            if *count < RETRY_AFTER {
                return None;
            }
            self.probation = None;
            self.cooling = false;
            stats.inline_retries += 1;
        } else if let Some(at) = self
            .slots
            .iter()
            .position(|s| s.target.matches(&target, input.args))
        {
            let poly = self.slots.len() > 1;
            return Some((
                target.indices,
                &mut self.slots[at].variants,
                poly || width == 2,
            ));
        }

        if !self.slots.is_empty() {
            stats.inline_replacements += 1;
        }
        if self.slots.len() == WIDTH {
            self.clear(stats);
            self.probation = Some((target, 1));
            self.cooling = true;
            stats.megamorphic_sites += 1;
            return None;
        }
        if mono {
            self.clear(stats);
        }
        self.slots.push(Entry {
            target,
            variants: Vec::new(),
        });
        None
    }
}
