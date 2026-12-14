// SPDX-License-Identifier: BSD-3-Clause
//! Lazy publication at charged entries and normalized loop headers.
//! Frames keep only a generation number. Invalidation drops the mapping
//! immediately and cannot leave an executable address in a suspension.

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[path = "direct.rs"]
pub(super) mod direct;
#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[path = "indirect.rs"]
pub(super) mod indirect;
use super::*;
use std::rc::Rc;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    pub last_osr: Option<OsrPoint>,
    pub last_trap: Option<TrapPoint>,
    pub native_backedges: u64,
    pub host_exits: u64,
    pub vm_exits: u64,
    pub entries: u64,
    pub backedges: u64,
    pub attempts: u64,
    pub rejections: u64,
    pub osr_entries: u64,
    pub invalidations: u64,
    pub stale_resumes: u64,
    pub traps: u64,
    pub heat: u32,
}

/// A translated instruction index and canonical slots, including locals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OsrPoint {
    pub pc: usize,
    pub slots: usize,
    pub fuel: u64,
    pub native: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrapPoint {
    /// None means that frame admission failed before the first instruction.
    pub pc: Option<usize>,
    pub trap: crate::wasm_exec::Trap,
    pub fuel: u64,
}

struct Pool {
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    turn: Cell<u64>,
    threshold: u32,
    types: Signatures,
    functions: Vec<u32>,
    work: Cell<usize>,
    nodes: Cell<usize>,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    native: Cell<usize>,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    memory: crate::wasm_exec::Memory,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    tables: Vec<Option<crate::wasm_exec::Table>>,
}

pub(crate) struct Hot {
    pool: Rc<Pool>,
    profile: Cell<Profile>,
    rejected: Cell<bool>,
}

impl std::fmt::Debug for Hot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.profile.get().fmt(f)
    }
}

pub(crate) fn configure(
    funcs: &mut [Func],
    types: &Signatures,
    imports: &[u32],
    threshold: u32,
    _memory: &crate::wasm_exec::Memory,
    _tables: (&[crate::wasm_exec::Table], usize),
) {
    let pool = Rc::new(Pool {
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        turn: Cell::new(0),
        threshold: threshold.max(1),
        types: types.clone(),
        functions: imports
            .iter()
            .copied()
            .chain(funcs.iter().map(|f| f.type_id))
            .collect(),
        work: Cell::new(MODULE_BUDGET),
        nodes: Cell::new(MODULE_BUDGET),
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        native: Cell::new(128),
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        memory: _memory.clone(),
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        tables: _tables
            .0
            .iter()
            .take(64)
            .enumerate()
            .map(|(i, t)| (i >= _tables.1).then(|| t.clone()))
            .collect(),
    });
    for f in funcs {
        f.invalidate();
        f.hot = Some(Box::new(Hot {
            pool: pool.clone(),
            profile: Cell::default(),
            rejected: Cell::new(false),
        }));
    }
}

impl Hot {
    pub(crate) fn cool(&self) {
        self.update(|p| p.heat = 0);
    }

    pub(crate) fn repeated(&self, count: u64) {
        self.update(|p| {
            p.backedges = p.backedges.saturating_add(count);
            p.native_backedges = p.native_backedges.saturating_add(count);
        });
    }

    pub(crate) fn handoff(&self, vm: bool) {
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        self.pool.turn.set(self.pool.turn.get().wrapping_add(1));
        self.update(|p| {
            p.host_exits = p.host_exits.saturating_add(1);
            if vm {
                p.vm_exits = p.vm_exits.saturating_add(1);
            }
        });
    }
    fn update(&self, change: impl FnOnce(&mut Profile)) {
        let mut p = self.profile.get();
        change(&mut p);
        self.profile.set(p);
    }

    // Runs once per function: keep it out of the dispatch loop.
    #[cold]
    #[inline(never)]
    fn compile(&self, f: &Func) -> Option<Box<Plan>> {
        let pool = &self.pool;
        let Some(work) = pool.work.get().checked_sub(f.code.len() + 1) else {
            f.declined.replace(Some(Decline::Budget));
            return None;
        };
        pool.work.set(work);
        let ctx = Context {
            types: &pool.types,
            functions: &pool.functions,
            #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
            inline: None,
        };
        if !crate::wasm::tier::compiles_all() && step_bound(f) {
            f.declined.replace(Some(Decline::Steps));
            return None;
        }
        let plan = match lower(f, &ctx) {
            Ok(plan) => plan,
            Err(why) => {
                f.declined.replace(Some(why));
                return None;
            }
        };
        let Some(left) = pool.nodes.get().checked_sub(plan.proc.len()) else {
            f.declined.replace(Some(Decline::Budget));
            return None;
        };
        pool.nodes.set(left);
        let mut result = Box::new(plan);
        self.emit(&mut result);
        Some(result)
    }

    fn emit(&self, _plan: &mut Plan) {
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        {
            let mut available = self.pool.native.get();
            emit_leaves(_plan, &mut available, &self.pool.memory);
            self.pool.native.set(available);
        }
    }
}

impl Func {
    pub(crate) fn profile(&self) -> Option<Profile> {
        self.hot.as_ref().map(|h| h.profile.get())
    }

    pub(crate) fn invalidate(&self) {
        self.plan.take();
        self.declined.take();
        self.generation.set(self.generation.get().wrapping_add(1));
        if let Some(h) = &self.hot {
            h.rejected.set(false);
            h.update(|p| {
                p.heat = 0;
                p.invalidations = p.invalidations.saturating_add(1);
            });
        }
    }

    pub(crate) fn trap(&self, trap: crate::wasm_exec::Trap, pc: Option<usize>, fuel: u64) {
        if let Some(h) = &self.hot {
            h.update(|p| {
                p.heat = 0;
                p.traps = p.traps.saturating_add(1);
                p.last_trap = Some(TrapPoint { pc, trap, fuel });
            });
        }
    }

    pub(crate) fn recover(&self, saved: Option<u64>) -> Option<u64> {
        if saved.is_some_and(|g| g != self.generation.get()) {
            if let Some(h) = &self.hot {
                h.update(|p| p.stale_resumes = p.stale_resumes.saturating_add(1));
            }
            None
        } else {
            saved
        }
    }

    /// Only called after successful frame admission or backedge charging.
    pub(crate) fn tier(
        &self,
        edge: Option<(usize, usize, u64, bool)>,
        active: Option<u64>,
    ) -> Option<u64> {
        let Some(h) = &self.hot else {
            return self.plan.borrow().is_some().then(|| self.generation.get());
        };
        h.update(|p| {
            if let Some((_, _, _, native)) = edge {
                if native {
                    p.native_backedges = p.native_backedges.saturating_add(1);
                }
                p.backedges = p.backedges.saturating_add(1)
            } else {
                p.entries = p.entries.saturating_add(1)
            }
        });
        if active.is_some() {
            return active;
        }
        if self.plan.borrow().is_none() {
            if h.rejected.get() {
                return None;
            }
            h.update(|p| p.heat = p.heat.saturating_add(1));
            if h.profile.get().heat < h.pool.threshold {
                return None;
            }
            h.update(|p| {
                p.attempts = p.attempts.saturating_add(1);
                p.heat = 0;
            });
            let Some(plan) = h.compile(self) else {
                h.rejected.set(true);
                h.update(|p| p.rejections = p.rejections.saturating_add(1));
                return None;
            };
            self.plan.replace(Some(plan));
        }
        if let Some((pc, slots, fuel, _)) = edge {
            let plan = self.plan.borrow();
            if plan.as_ref()?.blocks.get(&pc)?.inputs != slots {
                return None;
            }
            let native = plan.as_ref()?.is_native(pc);
            h.update(|p| {
                p.osr_entries = p.osr_entries.saturating_add(1);
                p.last_osr = Some(OsrPoint {
                    pc,
                    slots,
                    fuel,
                    native,
                });
            });
        }
        Some(self.generation.get())
    }
}
