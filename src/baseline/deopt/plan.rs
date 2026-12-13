// SPDX-License-Identifier: BSD-3-Clause
//! The caller supplies typed locations captured before the failed op.
//! Plans borrow the originating script and never own machine addresses.
//! Evaluate an acyclic prefix in temporary rooted values. Only commit
//! after every input, type check and arithmetic operation succeeds.

use super::Origin;
use crate::{
    baseline::{
        FIRST_ARGUMENT_REGISTER, is_valid_js_scalar,
        safepoint::{FramePlan, MAX_FRAME_SLOTS, MAX_SAVED, Slot},
    },
    bytecode::instructions,
    compiler::{BlockView, Script},
    interpreter::RuntimeValue,
    values::{ValueBits, try_convert_to_int52},
};

pub const MAX_STEPS: usize = 4096;
const MAX_BYTES: usize = 65536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Limit,
    Origin,
    Shape,
    Location,
    ForwardReference,
    Destination,
    Duplicate,
    Missing(usize),
    BadValue,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Banks {
    pub registers: usize,
    pub spills: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    Register(usize),
    Spill(usize),
}

#[derive(Debug, Clone)]
pub enum Native {
    Boxed(RuntimeValue),
    Int32(i32),
    Int52(i64),
    Double(f64),
    Boolean(bool),
}

/// Argument indices here are zero-based formal indices, excluding this.
/// The interpreter already owns the argument bank across the transition.
pub struct Input<'a> {
    pub origin: Origin,
    pub registers: &'a [Native],
    pub spills: &'a [Native],
    pub arguments: &'a [RuntimeValue],
    pub receiver: Option<&'a RuntimeValue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipe {
    Read(Location),
    Argument(usize),
    Receiver,
    Constant(usize),
    Literal(ValueBits),
    Copy(usize),
    Add(usize, usize),
    Sub(usize, usize),
    Mul(usize, usize),
    Negate(usize),
    /// Undo destructive 32-bit addition modulo 2^32. This is distinct
    /// from JS subtraction, which promotes overflowing int32 operands.
    UndoAdd(usize, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Write {
    pub local: usize,
    pub step: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub origin: Origin,
    pub written: usize,
    pub unchanged: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    Planned(Outcome),
    Full(Outcome),
}

fn valid(value: &RuntimeValue) -> bool {
    !matches!(value, RuntimeValue::RegExp { .. })
        && value.as_scalar().is_none_or(is_valid_js_scalar)
}

pub(super) struct Site<'a> {
    pub(super) block: BlockView<'a>,
    pub(super) live: Vec<bool>,
    pub(super) origin: Origin,
}

impl<'a> Site<'a> {
    pub(super) fn checked(script: &'a Script, origin: Origin) -> Result<Self, Error> {
        let (block, captured, full) = script.deopt_block(origin.function).ok_or(Error::Origin)?;
        let n = block.locals();
        if block.bytecode().bytes.len() > MAX_BYTES
            || n.saturating_add(block.parameters())
                .saturating_add(FIRST_ARGUMENT_REGISTER as usize)
                > MAX_FRAME_SLOTS
            || captured.len() > MAX_FRAME_SLOTS
        {
            return Err(Error::Limit);
        }
        if !instructions(&block.bytecode().bytes)
            .take(MAX_BYTES)
            .any(|i| i.is_ok_and(|op| op.offset() == origin.pc))
        {
            return Err(Error::Origin);
        }
        let plan = (!full).then(|| FramePlan::build(block).ok()).flatten();
        let map = plan.as_ref().and_then(|p| p.at(origin.pc));
        let mut live: Vec<_> = (0..n)
            .map(|i| map.is_none_or(|m| m.contains(Slot::Local(i))))
            .collect();
        for &i in captured {
            if i < n {
                live[i] = true;
            }
        }
        Ok(Self {
            block,
            live,
            origin,
        })
    }
}

pub struct Plan<'a> {
    origin: Origin,
    block: BlockView<'a>,
    banks: Banks,
    steps: Box<[Recipe]>,
    writes: Box<[Write]>,
}

impl<'a> Plan<'a> {
    /// A tier with a verified local-indexed stack map can pack just
    /// the live spills in writes() order. No native values are retained
    /// in the plan. The frame owner must decline a missing live spill.
    pub fn for_spills(script: &'a Script, origin: Origin) -> Result<Self, Error> {
        let site = Site::checked(script, origin)?;
        let mut steps = Vec::new();
        let mut writes = Vec::new();
        for (local, &live) in site.live.iter().enumerate() {
            if live {
                let step = steps.len();
                steps.push(Recipe::Read(Location::Spill(step)));
                writes.push(Write { local, step });
            }
        }
        Self::bind(
            site,
            Banks {
                registers: 0,
                spills: steps.len(),
            },
            &steps,
            &writes,
        )
    }

    pub fn validate(
        script: &'a Script,
        origin: Origin,
        banks: Banks,
        steps: &[Recipe],
        writes: &[Write],
    ) -> Result<Self, Error> {
        if steps.len() > MAX_STEPS || writes.len() > MAX_FRAME_SLOTS {
            return Err(Error::Limit);
        }
        Self::bind(Site::checked(script, origin)?, banks, steps, writes)
    }

    pub(super) fn bind(
        site: Site<'a>,
        banks: Banks,
        steps: &[Recipe],
        writes: &[Write],
    ) -> Result<Self, Error> {
        if banks.registers > MAX_SAVED
            || banks.spills > MAX_FRAME_SLOTS
            || steps.len() > MAX_STEPS
            || writes.len() > MAX_FRAME_SLOTS
        {
            return Err(Error::Limit);
        }
        let block = site.block;
        for (i, &step) in steps.iter().enumerate() {
            match step {
                Recipe::Read(Location::Register(k)) if k >= banks.registers => {
                    return Err(Error::Location);
                }
                Recipe::Read(Location::Spill(k)) if k >= banks.spills => {
                    return Err(Error::Location);
                }
                Recipe::Constant(k) if k >= block.constants().len() => return Err(Error::Location),
                Recipe::Argument(k) if k >= block.parameters() => return Err(Error::Location),
                Recipe::Literal(v) if !is_valid_js_scalar(v) => return Err(Error::BadValue),
                Recipe::Copy(k) | Recipe::Negate(k) if k >= i => {
                    return Err(Error::ForwardReference);
                }
                Recipe::Add(x, y)
                | Recipe::Sub(x, y)
                | Recipe::Mul(x, y)
                | Recipe::UndoAdd(x, y)
                    if x >= i || y >= i =>
                {
                    return Err(Error::ForwardReference);
                }
                _ => {}
            }
        }
        let mut seen = vec![false; block.locals()];
        for w in writes {
            if w.local >= seen.len() || w.step >= steps.len() {
                return Err(Error::Destination);
            }
            if std::mem::replace(&mut seen[w.local], true) {
                return Err(Error::Duplicate);
            }
        }
        if let Some(i) = site
            .live
            .iter()
            .zip(seen)
            .position(|(live, present)| *live && !present)
        {
            return Err(Error::Missing(i));
        }
        Ok(Self {
            origin: site.origin,
            block,
            banks,
            steps: steps.into(),
            writes: writes.into(),
        })
    }

    #[must_use]
    pub fn steps(&self) -> &[Recipe] {
        &self.steps
    }

    #[must_use]
    pub fn writes(&self) -> &[Write] {
        &self.writes
    }

    fn source(&self, step: Recipe, input: &Input<'_>) -> Result<RuntimeValue, Error> {
        Ok(match step {
            Recipe::Read(Location::Register(i)) => input.registers[i].boxed()?,
            Recipe::Read(Location::Spill(i)) => input.spills[i].boxed()?,
            Recipe::Receiver => input.receiver.ok_or(Error::Shape)?.clone(),
            Recipe::Argument(i) => input.arguments.get(i).ok_or(Error::Shape)?.clone(),
            Recipe::Constant(i) => self.block.constants()[i].clone(),
            Recipe::Literal(v) => RuntimeValue::Scalar(v),
            _ => return Err(Error::Unsupported),
        })
    }

    /// Use an authoritative complete image of the same frame only when
    /// value types would require replaying JS. Never repair a broken map,
    /// bad bank layout or mismatched PC with a speculative result.
    pub fn apply_or_full(
        &self,
        input: &Input<'_>,
        locals: &mut [RuntimeValue],
        snapshot: &[RuntimeValue],
    ) -> Result<Recovery, Error> {
        match self.apply(input, locals) {
            Ok(out) => Ok(Recovery::Planned(out)),
            Err(Error::Unsupported) => {
                // An early speculation failure must not mask a later
                // missing input or invalid boxed word.
                for &step in &self.steps {
                    match self.source(step, input) {
                        Ok(value) if !valid(&value) => return Err(Error::BadValue),
                        Ok(_) | Err(Error::Unsupported) => (),
                        Err(err) => return Err(err),
                    }
                }
                if snapshot.len() != locals.len() {
                    return Err(Error::Shape);
                }
                if !snapshot.iter().all(valid) {
                    return Err(Error::BadValue);
                }
                locals.clone_from_slice(snapshot);
                Ok(Recovery::Full(Outcome {
                    origin: self.origin,
                    written: locals.len(),
                    unchanged: 0,
                }))
            }
            Err(error) => Err(error),
        }
    }

    /// On failure all destination values and their root guards are intact.
    /// The tier may use its authoritative full snapshot on Unsupported.
    pub fn apply(&self, input: &Input<'_>, locals: &mut [RuntimeValue]) -> Result<Outcome, Error> {
        if self.origin != input.origin {
            return Err(Error::Origin);
        }
        if self.banks.registers != input.registers.len()
            || self.banks.spills != input.spills.len()
            || self.block.locals() != locals.len()
        {
            return Err(Error::Shape);
        }
        let mut temp: Vec<RuntimeValue> = Vec::with_capacity(self.steps.len());
        for &step in &self.steps {
            let number = |i: usize| {
                temp[i]
                    .as_scalar()
                    .and_then(ValueBits::as_number)
                    .ok_or(Error::Unsupported)
            };
            let int = |i: usize| {
                temp[i]
                    .as_scalar()
                    .and_then(ValueBits::as_i32)
                    .ok_or(Error::Unsupported)
            };
            let scalar = |x| RuntimeValue::Scalar(ValueBits::from_number_purified(x));
            let value = match step {
                Recipe::Read(_)
                | Recipe::Receiver
                | Recipe::Argument(_)
                | Recipe::Constant(_)
                | Recipe::Literal(_) => self.source(step, input)?,
                Recipe::Copy(i) => temp[i].clone(),
                Recipe::Add(a, b) => scalar(number(a)? + number(b)?),
                Recipe::Sub(a, b) => scalar(number(a)? - number(b)?),
                Recipe::Mul(a, b) => scalar(number(a)? * number(b)?),
                Recipe::Negate(a) => scalar(-number(a)?),
                Recipe::UndoAdd(a, b) => {
                    RuntimeValue::Scalar(ValueBits::from_i32(int(a)?.wrapping_sub(int(b)?)))
                }
            };
            if !valid(&value) {
                return Err(Error::BadValue);
            }
            temp.push(value);
        }
        let mut written = 0;
        for w in &self.writes {
            let value = &temp[w.step];
            let slot = &mut locals[w.local];
            if let (Some(old), Some(new)) = (slot.as_scalar(), value.as_scalar())
                && old.raw() == new.raw()
            {
                continue;
            }
            *slot = value.clone();
            written += 1;
        }
        Ok(Outcome {
            origin: self.origin,
            written,
            unchanged: self.writes.len() - written,
        })
    }
}

impl Native {
    fn boxed(&self) -> Result<RuntimeValue, Error> {
        Ok(RuntimeValue::Scalar(match self {
            Self::Boxed(value) => return Ok(value.clone()),
            Self::Boolean(b) => ValueBits::from_bool(*b),
            Self::Int32(n) => ValueBits::from_i32(*n),
            Self::Int52(n) if try_convert_to_int52(*n as f64) == Some(*n) => {
                ValueBits::from_i64(*n)
            }
            Self::Int52(_) => return Err(Error::BadValue),
            Self::Double(n) => ValueBits::from_number_purified(*n),
        }))
    }
}
