// SPDX-License-Identifier: BSD-3-Clause
//! Compute the waits from InnerModuleEvaluation before emitting bytecode.
//! The DFS finishing order is also the tie breaker between ready ancestors.

use super::Unit;

impl Unit {
    pub(super) fn is_async(&self) -> bool {
        self.syntax.top_level_await || !self.async_dependencies.is_empty()
    }
}

pub(super) fn prepare(units: &mut [Unit], order: &[usize]) {
    // Kosaraju's second pass labels each strongly connected component
    // with the first module entered by the original depth-first traversal.
    let mut incoming = vec![Vec::new(); units.len()];
    for (parent, unit) in units.iter().enumerate() {
        for &dep in &unit.dependencies {
            incoming[dep].push(parent);
        }
    }
    let mut root = vec![None; units.len()];
    let mut stack = Vec::new();
    for &id in order.iter().rev() {
        stack.push(id);
        while let Some(next) = stack.pop() {
            if root[next].is_none() {
                root[next] = Some(id);
                stack.extend_from_slice(&incoming[next]);
            }
        }
    }

    // Within a cycle, a back edge reaches an unfinished DFS ancestor
    // with no evaluation order yet. Waiting on it would deadlock. After
    // leaving the cycle every incoming request waits on its root instead.
    let mut finished = vec![false; units.len()];
    let mut seen = vec![None; units.len()];
    for &id in order {
        let mut waits = Vec::new();
        for &dep in &units[id].dependencies {
            let target = if root[dep] == root[id] {
                dep
            } else {
                root[dep].unwrap()
            };
            if finished[target] && units[target].is_async() && seen[target] != Some(id) {
                seen[target] = Some(id);
                waits.push(target);
            }
        }
        units[id].cycle_root = root[id].unwrap();
        units[id].async_dependencies = waits;
        finished[id] = true;
    }
}

// Deferred imports link the whole graph, but only dependencies containing
// top-level await are eager. Walk through synchronous intermediates without
// evaluating them. Resolution has already consumed the original edge list.
pub(super) fn defer(units: &mut [Unit]) -> Result<(), super::Error> {
    let mut work = 1usize << 20;
    let mut changes = vec![];
    let mut targets = vec![];
    for (id, unit) in units.iter().enumerate() {
        if !unit.syntax.request_info.iter().any(|r| r.deferred) {
            continue;
        }
        let mut seen = vec![false; units.len()];
        let mut eager = vec![];
        for (&dep, request) in unit.dependencies.iter().zip(&unit.syntax.request_info) {
            if !request.deferred {
                eager.push(dep);
                continue;
            }
            targets.push(dep);
            let mut stack = vec![dep];
            while let Some(i) = stack.pop() {
                work = work.checked_sub(1).ok_or(super::Error::Limit)?;
                if std::mem::replace(&mut seen[i], true) {
                    continue;
                }
                if units[i].syntax.top_level_await {
                    eager.push(i);
                } else {
                    stack.extend(units[i].dependencies.iter().rev());
                }
            }
        }
        changes.push((id, eager));
    }
    for id in targets {
        units[id].deferred = true;
    }
    for (id, deps) in changes {
        units[id].requested = Some(std::mem::replace(&mut units[id].dependencies, deps));
    }
    // Expansion may duplicate the same async prerequisite across many
    // importing modules. Bound the materialized edges as well as DFS work.
    if units.iter().map(|u| u.dependencies.len()).sum::<usize>() > 16384 {
        return Err(super::Error::Limit);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::link;
    use std::collections::HashMap;

    #[test]
    fn wait_for_cycle_root_outside_and_skip_back_edges_inside() {
        let files = HashMap::from([
            ("entry", "import 'a';import 'b';import 'mid';import 'side'"),
            ("a", "import 'b';await 1"),
            ("b", "import 'a';await 2"),
            ("mid", "export * from 'b'"),
            ("side", "export async function f(){await 3}"),
        ]);
        let graph = link("entry", &files).unwrap();
        let waits = |name: &str| {
            graph
                .units
                .iter()
                .find(|m| m.id == name)
                .unwrap()
                .async_dependencies
                .iter()
                .map(|&d| graph.units[d].id.as_str())
                .collect::<Vec<_>>()
        };
        assert!(graph.is_async());
        assert_eq!(waits("entry"), ["a", "mid"]);
        assert_eq!(waits("mid"), ["a"]);
        assert_eq!(waits("a"), ["b"]);
        assert!(waits("b").is_empty());
        assert!(waits("side").is_empty());
    }
}
