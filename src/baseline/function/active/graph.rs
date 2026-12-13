// SPDX-License-Identifier: BSD-3-Clause
//! Extra static routes for sealed scalar calls. Route zero is the
//! window's primary target. Each other edge has its own checked lease,
//! arity, destination and continuation, even on a second call to self.
use super::*;

pub(in crate::baseline) const MAX_EDGES: usize = 8;

#[derive(Default)]
pub(in crate::baseline) struct Graph {
    pub routes: Vec<(usize, Route)>,
    pub extra: Vec<Target>,
}

impl Graph {
    pub(in crate::baseline) fn clear(&mut self) {
        self.routes.clear();
        self.extra.clear(); // release every pin before VM reentry
    }
    pub(in crate::baseline) fn bytes(&self) -> usize {
        self.routes.capacity() * size_of::<(usize, Route)>()
            + self.extra.capacity() * size_of::<Target>()
    }
}

impl CompiledBaselineBlock {
    pub(in crate::baseline) fn call_count(&self) -> usize {
        self.call_sites.len()
    }
    pub(in crate::baseline) fn graph_sites(
        &self,
    ) -> Option<impl Iterator<Item = (usize, &CallSite)>> {
        if !self.plain() || self.call_count() > MAX_EDGES {
            return None;
        }
        Some(self.call_sites.iter().map(|(&pc, site)| (pc, site)))
    }
}

// The dispatch index is internal, never a callee identity or an address.
// It determines the argument window and the return destination together.
pub(super) fn lookup(
    routes: &[(usize, Route)],
    source: usize,
    pc: usize,
    resume: u64,
) -> Option<(usize, Route)> {
    routes.iter().enumerate().find_map(|(i, &(owner, route))| {
        (owner == source && route.pc == pc && route.resume as u64 == resume).then_some((i, route))
    })
}

pub(super) fn route_at(
    routes: &[(usize, Route)],
    primary: Route,
    back: Option<Route>,
    index: usize,
) -> Route {
    if routes.is_empty() {
        if index == 1 {
            back.unwrap_or(primary)
        } else {
            primary
        }
    } else {
        routes[index].1
    }
}
