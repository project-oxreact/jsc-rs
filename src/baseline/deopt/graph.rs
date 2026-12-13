// SPDX-License-Identifier: BSD-3-Clause
//! Derive recipes from the straight-line DFG *before* the exit bytecode.
//! Graph node numbers are script-local. A saved value cuts off the walk,
//! so an earlier coercion or other effect never needs to be replayed.

use super::{Banks, Error, Location, MAX_STEPS, Origin, Plan, Recipe, Write, plan::Site};
use crate::{
    baseline::{FIRST_ARGUMENT_REGISTER, THIS_ARGUMENT_REGISTER, VirtualRegister as Reg},
    compiler::Script,
    dfg::{NodeKind as Kind, build_graph},
};

impl<'a> Plan<'a> {
    /// Bind node IDs from the original graph to authoritative locations.
    /// Only arithmetic over already numeric operands may be rematerialized.
    pub fn from_dfg(
        script: &'a Script,
        origin: Origin,
        banks: Banks,
        saved: &[(usize, Location)],
    ) -> Result<Self, Error> {
        if saved.len() > MAX_STEPS {
            return Err(Error::Limit);
        }
        let site = Site::checked(script, origin)?;
        // Also bound graph construction itself, including the builder's
        // linear definition lookups, before allocating any DFG nodes.
        if site.block.bytecode().bytes.len() > MAX_STEPS {
            return Err(Error::Limit);
        }
        let graph = build_graph(&site.block).map_err(|_| Error::Unsupported)?;
        if graph.nodes.len() > MAX_STEPS {
            return Err(Error::Limit);
        }
        let end = graph
            .nodes
            .iter()
            .position(|n| n.origin.offset == origin.pc)
            .ok_or(Error::Unsupported)?;
        let nodes = &graph.nodes[..end];
        let mut locations = vec![None; end];
        for &(id, loc) in saved {
            let slot = locations.get_mut(id).ok_or(Error::Location)?;
            if slot.replace(loc).is_some() {
                return Err(Error::Duplicate);
            }
            match loc {
                Location::Register(k) if k >= banks.registers => return Err(Error::Location),
                Location::Spill(k) if k >= banks.spills => return Err(Error::Location),
                _ => {}
            }
        }
        // The graph's final definitions can include writes after the guard.
        let mut defs = vec![None; site.live.len()];
        for (id, node) in nodes.iter().enumerate() {
            if node.origin.offset >= origin.pc {
                return Err(Error::Origin);
            }
            if matches!(node.kind, Kind::NullishCheck(_) | Kind::Return) {
                return Err(Error::Unsupported);
            }
            match node.def {
                Some(Reg::Local(k)) => {
                    *defs.get_mut(k as usize).ok_or(Error::Destination)? = Some(id)
                }
                Some(Reg::Argument(_)) if node.kind != Kind::GetArgument => {
                    return Err(Error::Unsupported);
                }
                _ => {}
            }
        }
        let mut needed = vec![false; end];
        for (&live, &id) in site.live.iter().zip(&defs) {
            if live {
                needed[id.ok_or(Error::Unsupported)?] = true;
            }
        }
        for id in (0..end).rev() {
            if !needed[id] || locations[id].is_some() {
                continue;
            }
            for &child in &nodes[id].children {
                if child >= id {
                    return Err(Error::ForwardReference);
                }
                needed[child] = true;
            }
        }
        let mut steps = Vec::new();
        let mut indices = vec![None; end];
        for (id, node) in nodes.iter().enumerate() {
            if !needed[id] {
                continue;
            }
            let step = |k: usize| indices[k].ok_or(Error::ForwardReference);
            let recipe = if let Some(loc) = locations[id] {
                Recipe::Read(loc)
            } else {
                match (node.kind, node.def, node.children.as_slice()) {
                    (Kind::GetArgument, Some(Reg::Argument(k)), [])
                        if k == THIS_ARGUMENT_REGISTER as u32 =>
                    {
                        Recipe::Receiver
                    }
                    (Kind::GetArgument, Some(Reg::Argument(k)), []) => Recipe::Argument(
                        k.checked_sub(FIRST_ARGUMENT_REGISTER as u32)
                            .ok_or(Error::Location)? as usize,
                    ),
                    (Kind::Constant, Some(Reg::Constant(k)), []) => Recipe::Constant(k as usize),
                    (Kind::GetLocal, _, &[x]) => Recipe::Copy(step(x)?),
                    (Kind::ValueNegate, _, &[x]) => Recipe::Negate(step(x)?),
                    (Kind::ValueAdd, _, &[x, y]) => Recipe::Add(step(x)?, step(y)?),
                    (Kind::ValueSub, _, &[x, y]) => Recipe::Sub(step(x)?, step(y)?),
                    (Kind::ValueMul, _, &[x, y]) => Recipe::Mul(step(x)?, step(y)?),
                    _ => return Err(Error::Unsupported),
                }
            };
            indices[id] = Some(steps.len());
            steps.push(recipe);
        }
        let mut writes = Vec::new();
        for (local, &live) in site.live.iter().enumerate() {
            if live {
                let step = defs[local]
                    .and_then(|id| indices[id])
                    .ok_or(Error::Missing(local))?;
                writes.push(Write { local, step });
            }
        }
        Self::bind(site, banks, &steps, &writes)
    }
}
