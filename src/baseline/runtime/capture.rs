// SPDX-License-Identifier: BSD-3-Clause
//! Evidence comes from successful ordinary scope reads. The compiler
//! proves the binding has a single immutable lifetime. No pointer to
//! an activation or owned callback survives a VM turn. Scope caches are
//! cleared with their code version and at every new realm.

use super::*;
use crate::baseline::function::active::Target;
use crate::handles::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::baseline) struct Guard {
    pub owner: ScopeIdentity,
    pub callback: Option<Value>,
    pub word: u64,
    pub slot: usize,
}

impl Guard {
    fn present(self, frame: &NativeFrame<'_>) -> bool {
        frame
            .locals
            .iter()
            .chain(frame.arguments.iter())
            .take(64)
            .any(|v| matches!(v,RuntimeValue::Object(o) if Some(o.identity())==self.callback))
    }

    pub(in crate::baseline) fn matches(
        self,
        owner: usize,
        version: usize,
        identity: Value,
    ) -> bool {
        self.callback == Some(identity)
            && (self.owner.frame, self.owner.version) == (owner, version)
    }
}

impl ScopeCase {
    fn sample(&self, index: usize, scope: &dyn ScopeAccess, dst: VirtualRegister) -> Option<Guard> {
        if self.owner != self.parent || !scope.is_direct_owner_valid(self.owner, self.slot_index) {
            return None;
        }
        let RuntimeValue::Scalar(bits) = scope.read_active_vreg(dst)? else {
            return None;
        };
        if !crate::baseline::is_valid_js_scalar(bits) {
            return None;
        }
        let callback = match scope.read_active_vreg(VirtualRegister::Argument(CALLEE as u32))? {
            RuntimeValue::Object(obj) => {
                let (id, frame, version, key) = obj.chainable_script_callback()?;
                if id != index || (frame, version) != (self.owner.frame, self.owner.version) {
                    return None;
                }
                Some(key)
            }
            _ if self.owner.activation_id == 0 => None,
            _ => return None,
        };
        Some(Guard {
            owner: self.owner,
            callback,
            word: bits.raw(),
            slot: self.slot_index,
        })
    }
}

impl BaselineTier<'_> {
    pub(super) fn sample_input(
        &mut self,
        id: Option<usize>,
        pc: usize,
        parent: ScopeIdentity,
        scope: &dyn ScopeAccess,
        dst: VirtualRegister,
    ) {
        let Some(index) = id else { return };
        let Some(layout) = self.script.chain_input(index) else {
            return;
        };
        if let Some(case) = self
            .scope_caches
            .get_mut(&(id, pc))
            .and_then(|cache| cache.cases.iter_mut().find(|c| c.parent == parent))
            && (case.slot_index == layout.slot || Some(case.slot_index) == layout.ready)
        {
            let observed = case
                .sample(index, scope, dst)
                .filter(|g| g.slot == layout.slot || g.word == ValueBits::TRUE.raw());
            if let (Some(old), Some(new)) = (case.guard, observed)
                && old.word != new.word
            {
                case.changed = true;
            }
            case.guard = observed;
        }
    }
}

// Every compiled scope exit must have the same proven binding or its
// initialization flag. A TDZ read is never predicted from a false flag.
pub(super) struct Inputs<'a> {
    pub script: &'a Script,
    pub caches: &'a HashMap<(Option<usize>, usize), ScopeInlineCache>,
    pub roots: &'a gc::Maps,
}
impl Inputs<'_> {
    pub(super) fn check(
        &self,
        target: &mut Target,
        frame: &NativeFrame<'_>,
        parent: (usize, usize),
        dynamic: bool,
    ) -> Option<()> {
        let id = Some(target.id);
        let code = target.owner.enter()?.as_ref().ok()?;
        let block = self.script.function_block(target.id)?;
        if crate::bytecode::instructions(&block.bytecode().bytes)
            .next()?
            .ok()?
            .opcode()
            .name
            != "op_enter"
        {
            return None;
        }
        if !code.has_inputs() {
            return self.script.is_direct_chain_callee(target.id).then_some(());
        }
        let layout = self.script.chain_input(target.id)?;
        let mut chosen = None;
        let mut ready = false;
        let mut initialized = None;
        let mut identity = None;
        for (pc, site) in code.inputs() {
            if site.hops != 1
                || site.kind != ScopeAccessKind::GetFromScope
                || !self.roots.mapped(id, pc, code.locals(), target.args())
                || !self
                    .roots
                    .mapped(id, site.resume_pc, code.locals(), target.args())
                || !code.has_scope_resume_offset(site.resume_pc)
            {
                return None;
            }
            let slot = site.slot_index as usize;
            if slot != layout.slot && Some(slot) != layout.ready {
                return None;
            }
            ready |= Some(slot) == layout.ready;
            let Some(cache) = self.caches.get(&(id, pc)) else {
                continue;
            };
            for sample in cache
                .cases
                .iter()
                .filter(|c| !c.changed)
                .filter_map(|c| c.guard)
            {
                if dynamic {
                    if !sample.present(frame) {
                        continue;
                    }
                } else if sample.owner.activation_id != 0
                    || (sample.owner.frame, sample.owner.version) != parent
                {
                    continue;
                }
                // Never combine a ready flag from one activation with a
                // value from another, even if both closures share code.
                let key = (sample.owner, sample.callback);
                if identity.is_some_and(|prev| prev != key) {
                    continue;
                }
                identity = Some(key);
                if sample.slot == layout.slot {
                    if chosen.is_some_and(|old: Guard| old.word != sample.word) {
                        return None;
                    }
                    chosen = Some(sample);
                } else if sample.word == ValueBits::TRUE.raw() {
                    initialized = Some(key);
                }
            }
        }
        if ready && initialized != identity {
            return None;
        }
        target.input = Some(chosen?);
        Some(())
    }
}
