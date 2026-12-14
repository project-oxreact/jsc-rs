// SPDX-License-Identifier: BSD-3-Clause
//! Admission for a small graph of already linked direct script calls.
//! No compilation or eviction is performed while its edges are acquired.

use super::*;
use crate::baseline::function::active::graph::{Graph, MAX_EDGES};

fn scalar_code(script: &Script, index: usize) -> Option<()> {
    let block = script.function_block(index)?;
    if block.bytecode().bytes.len() > 1024 || !script.chain_captures(index).is_empty() {
        return None;
    }
    for item in crate::bytecode::instructions(&block.bytecode().bytes) {
        let op = item.ok()?;
        match op.opcode().name {
            "op_enter"
            | "op_nop"
            | "op_loop_hint"
            | "op_mov"
            | "op_call"
            | "op_ret"
            | "op_throw"
            | "op_throw_static_error"
            | "op_get_from_scope"
            | "op_add"
            | "op_sub"
            | "op_mul"
            | "op_mod"
            | "op_div"
            | "op_inc"
            | "op_dec"
            | "op_negate"
            | "op_to_numeric"
            | "op_unsigned"
            | "op_not"
            | "op_bitnot"
            | "op_bitand"
            | "op_bitor"
            | "op_bitxor"
            | "op_lshift"
            | "op_rshift"
            | "op_urshift"
            | "op_less"
            | "op_lesseq"
            | "op_greater"
            | "op_greatereq"
            | "op_eq"
            | "op_neq"
            | "op_stricteq"
            | "op_nstricteq"
            | "op_jmp"
            | "op_jtrue"
            | "op_jfalse"
            | "op_jless"
            | "op_jlesseq"
            | "op_jgreater"
            | "op_jgreatereq"
            | "op_jnless"
            | "op_jnlesseq"
            | "op_jngreater"
            | "op_jngreatereq"
            | "op_jeq"
            | "op_jneq"
            | "op_jstricteq"
            | "op_jnstricteq" => {}
            _ => return None,
        }
    }
    Some(())
}

impl BaselineTier<'_> {
    pub(super) fn graph_window<'a>(
        &mut self,
        root: usize,
        caller: &'a Lease<Body>,
        frame: &NativeFrame<'_>,
        limits: ChainLimits,
    ) -> Option<Window<'a>> {
        let parent = limits.root_parent?;
        if self.session.profile().enabled() {
            return None;
        }
        let mut graph = std::mem::take(&mut self.graph);
        let result = self.plan_graph(root, caller, frame, limits, parent, &mut graph);
        let Some((first, limit)) = result else {
            graph.clear();
            self.graph = graph;
            return None;
        };
        Some(Window {
            caller,
            route: graph.routes[0].1,
            target: first,
            other: None,
            reverse: None,
            stack_avoided: 0,
            dynamic: None,
            parked: Default::default(),
            stack: std::mem::take(&mut self.recursion),
            work: depth::Work {
                limit,
                ..Default::default()
            },
            graph,
        })
    }

    fn plan_graph(
        &mut self,
        root: usize,
        caller: &Lease<Body>,
        frame: &NativeFrame<'_>,
        limits: ChainLimits,
        parent: (usize, usize),
        graph: &mut Graph,
    ) -> Option<(Target, usize)> {
        // Walk each owner once. A repeated edge may require a different
        // argument count, so it still gets its own target layout.
        let mut owners = [0; MAX_EDGES + 1];
        owners[0] = root;
        let mut count = 1;
        let mut cursor = 0;
        // If discovery order is topological, height is an exact
        // bound even when siblings share a callee. For back edges
        // retain the adaptive bound and the VM depth check.
        let mut forward = true;
        let mut height = [0usize; MAX_EDGES + 1];
        let mut first: Option<Target> = None;
        let mut limit = 0;
        while cursor < count {
            let id = owners[cursor];
            cursor += 1;
            // A code replacement destroys this proof. Even on a hit
            // every route below reacquires the current dependency and
            // checks the live frame and maps before the first transfer.
            let admission = self.cache.get_mut(&Some(id))?.admission()?;
            if !*admission.scalar.get_or_insert_with(|| {
                self.stats.graph_scans += 1;
                scalar_code(self.script, id).is_some()
            }) {
                return None;
            }
            let mut ordinal = 0;
            loop {
                let lease = if id == root {
                    caller
                } else {
                    &first.iter().chain(&graph.extra).find(|t| t.id == id)?.owner
                };
                let code = lease.enter()?.as_ref().ok()?;
                let Some((pc, site)) = code.graph_sites()?.nth(ordinal) else {
                    break;
                };
                ordinal += 1;
                if graph.routes.len() == MAX_EDGES {
                    return None;
                }
                let Some((reg, callee)) = self.script.block_call_target(Some(id), pc) else {
                    if id == root {
                        continue;
                    }
                    return None;
                };
                let Some(dest) = callee else {
                    if id == root {
                        continue;
                    }
                    return None;
                };
                if reg != site.callee_raw_reg || !self.script.is_direct_chain_callee(dest) {
                    if id == root {
                        continue;
                    }
                    return None;
                }
                let Some(link) = self.call_links.get_mut(&(Some(id), pc)) else {
                    if id == root {
                        continue;
                    }
                    return None;
                };
                if link.state != CallSiteState::Monomorphic {
                    if id == root {
                        continue;
                    }
                    return None;
                }
                let variant = link.variants.first_mut()?;
                if variant.callee_index != dest
                    || variant.is_bound
                    || variant.new_target_identity.is_some()
                {
                    return None;
                }
                let route = match link.route {
                    Some(r) => r,
                    None => {
                        let r = code.route(pc, site)?;
                        link.route = Some(r);
                        r
                    }
                };
                // Root maps cover at least the formals. Every activation
                // retains extra actuals, even when the leaf ignores them.
                let nargs = FIRST_ARGUMENT + code.parameters();
                if ![pc, route.resume]
                    .iter()
                    .all(|&offset| self.roots.mapped(Some(id), offset, code.locals(), nargs))
                {
                    return None;
                }
                if variant.dependency.is_none() {
                    variant.dependency = self.resident.call_dependency(&Some(id), &Some(dest));
                }
                let pin = self.resident.pin_call(
                    &Some(id),
                    lease,
                    &Some(dest),
                    variant.dependency.as_ref()?,
                )?;
                let n = pin.enter()?.as_ref().ok()?.locals();
                let mut target = Target::new(
                    dest,
                    pin,
                    route,
                    limits.available_words,
                    Some(limits.max_depth),
                    self.cache
                        .get_mut(&Some(dest))?
                        .constants(self.script, dest)?,
                )?;
                if !self.roots.mapped(Some(dest), 0, n, target.args()) {
                    return None;
                }
                capture::Inputs {
                    script: self.script,
                    caches: &self.scope_caches,
                    roots: &self.roots,
                }
                .check(&mut target, frame, parent, false)?;
                let child =
                    if let Some(pos) = owners[..count].iter().position(|&owner| owner == dest) {
                        pos
                    } else {
                        owners[count] = dest;
                        count += 1;
                        count - 1
                    };
                forward &= child >= cursor;
                height[child] = height[child].max(height[cursor - 1] + 1);
                graph.routes.push((id, route));
                if first.is_none() {
                    first = Some(target);
                    limit = link.policy.limit();
                } else {
                    graph.extra.push(target)
                }
            }
        }
        if forward {
            limit = limit.min(*height[..count].iter().max()?)
        }
        Some((first?, limit))
    }
}
