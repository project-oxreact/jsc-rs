// SPDX-License-Identifier: BSD-3-Clause
//! The expansion map interns the caller chain once per site. Exit maps
//! reference it through the bytecode origin. A suspended call also needs
//! its original argument window, even if its last numeric use has passed.
use super::*;
use crate::liveness;

#[derive(Debug)]
pub(crate) struct Restore {
    pub(crate) location: Location,
    pub(crate) count: usize,
    pub(crate) objects: Vec<(usize, usize)>,
    pub(crate) locals: Vec<(usize, Scalar)>,
    pub(crate) arguments: Vec<Scalar>,
}
impl From<Restore> for Frame {
    fn from(frame: Restore) -> Self {
        let mut locals = vec![None; frame.count];
        for (i, x) in frame.locals {
            locals[i] = Some(x);
        }
        Frame {
            location: frame.location,
            arguments: frame.arguments,
            locals,
        }
    }
}

impl Map {
    pub(in crate::ftl) fn trim(
        &self,
        view: BlockView<'_>,
        code: &mut Lowered,
    ) -> std::result::Result<(), NativeError> {
        let count = view.locals() as u32;
        let analysis = liveness::analyze(
            view.bytecode(),
            liveness::Frame {
                num_vars: count,
                num_callee_locals: count,
            },
        )
        .map_err(|_| NativeError::InvalidPlan)?;
        for site in &code.sites {
            let offset = site.origin.offset;
            let mut live = analysis
                .at(offset)
                .ok_or(NativeError::InvalidPlan)?
                .before_use;
            let mut at = *self.origins.get(&offset).ok_or(NativeError::InvalidPlan)?;
            while let Some(parent) = self.frames[at.frame].caller {
                let base = self.frames[parent.frame].base;
                for &arg in &self.frames[at.frame].args {
                    live.insert((base + arg) as u32);
                }
                at = parent;
            }
            let slots = code
                .maps
                .get_mut(&site.node)
                .ok_or(NativeError::InvalidPlan)?;
            if live
                .iter()
                .any(|&i| slots.get(i as usize).is_none_or(Option::is_none))
            {
                return Err(NativeError::InvalidPlan);
            }
            for (i, slot) in slots.iter_mut().enumerate() {
                if !live.contains(&(i as u32)) {
                    *slot = None;
                }
            }
        }
        Ok(())
    }
}
