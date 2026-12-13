// SPDX-License-Identifier: BSD-3-Clause
//! Exit descriptors for the numeric ABI. The capture owns all the
//! surviving bits, never a pointer into the evaluator or the VM heap.
//! Object IDs are local to the recovered arena. Allocation and property
//! population are separate so cyclic references need no recursion.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Execution {
    Return(Scalar),
    Exit(Snapshot),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub(super) site: Site,
    pub(super) arguments: Vec<i32>,
    pub(super) signature: Vec<Rep>,
    pub(super) saved: Vec<Option<(ValueId, Scalar)>>,
}
impl Snapshot {
    pub fn argument(&self, index: usize) -> Option<Scalar> {
        self.signature
            .get(index)?
            .decode(*self.arguments.get(index)?)
            .ok()
    }
    pub fn site(&self) -> Site {
        self.site
    }
    pub fn saved(&self) -> &[Option<(ValueId, Scalar)>] {
        &self.saved
    }
    pub fn frame(&self) -> Frame {
        Frame {
            arguments: self.arguments.clone(),
            locals: self.saved.iter().map(|s| s.map(|(_, v)| v)).collect(),
        }
    }
}
/// Exit inputs refer to the captured frame, never arbitrary procedure
/// indices. Computed values refer to earlier recovery operations only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Argument(usize),
    Local(usize),
    Constant(Scalar),
    Computed(usize),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    Add(Input, Input),
    Sub(Input, Input),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipe {
    Scalar(Input),
    Object(usize),
}
/// Promoted properties use stable numeric location IDs. A downstream
/// heap adapter supplies the mapping to actual structures and names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Materialization {
    pub fields: Vec<(u32, Recipe)>,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub recoveries: Vec<Recovery>,
    pub objects: Vec<Materialization>,
    pub roots: Vec<Recipe>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovered {
    Scalar(Scalar),
    Object(usize),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arena {
    pub roots: Vec<Recovered>,
    pub objects: Vec<Vec<(u32, Recovered)>>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryError {
    Limit,
    InvalidInput,
    NonInteger,
    UnknownObject,
    DuplicateField,
    UnreachableObject,
}

impl Snapshot {
    /// Resolve a bounded materialization plan atomically against this
    /// specific exit. Add/Sub undo machine arithmetic modulo 2^32 and
    /// cannot recursively speculate or invoke JavaScript.
    pub fn materialize(&self, plan: &Plan) -> Result<Arena, RecoveryError> {
        use RecoveryError::*;
        if plan.recoveries.len() > 256 || plan.roots.len() > 256 || plan.objects.len() > 128 {
            return Err(Limit);
        }
        let mut remaining = 1024usize;
        for object in &plan.objects {
            remaining = remaining.checked_sub(object.fields.len()).ok_or(Limit)?;
        }
        let input = |source, computed: &[Scalar]| match source {
            Input::Constant(v) => Ok(v),
            Input::Argument(i) => self.argument(i).ok_or(InvalidInput),
            Input::Local(i) => self
                .saved
                .get(i)
                .copied()
                .flatten()
                .map(|(_, v)| v)
                .ok_or(InvalidInput),
            Input::Computed(i) => computed.get(i).copied().ok_or(InvalidInput),
        };
        let mut computed = Vec::with_capacity(plan.recoveries.len());
        for op in &plan.recoveries {
            let (Recovery::Add(a, b) | Recovery::Sub(a, b)) = *op;
            let (Scalar::Int32(x), Scalar::Int32(y)) = (input(a, &computed)?, input(b, &computed)?)
            else {
                return Err(NonInteger);
            };
            computed.push(Scalar::Int32(match op {
                Recovery::Add(..) => x.wrapping_add(y),
                Recovery::Sub(..) => x.wrapping_sub(y),
            }));
        }
        let mut objects = vec![Vec::new(); plan.objects.len()];
        let mut seen = vec![false; objects.len()];
        let mut work = Vec::new();
        let mut resolve = |recipe, queue: &mut Vec<usize>| match recipe {
            Recipe::Scalar(v) => input(v, &computed).map(Recovered::Scalar),
            Recipe::Object(i) => {
                let marked = seen.get_mut(i).ok_or(UnknownObject)?;
                if !*marked {
                    *marked = true;
                    queue.push(i)
                }
                Ok(Recovered::Object(i))
            }
        };
        let roots = plan
            .roots
            .iter()
            .map(|&r| resolve(r, &mut work))
            .collect::<Result<_, _>>()?;
        while let Some(index) = work.pop() {
            let mut locations = std::collections::BTreeSet::new();
            for &(key, r) in &plan.objects[index].fields {
                if !locations.insert(key) {
                    return Err(DuplicateField);
                }
                objects[index].push((key, resolve(r, &mut work)?));
            }
        }
        if seen.contains(&false) {
            return Err(UnreachableObject);
        }
        Ok(Arena { roots, objects })
    }
}
