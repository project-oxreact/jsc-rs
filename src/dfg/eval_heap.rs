// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! Deterministic JS object, dense/holey array, and callable heap model for pure
//! Stage 8 DFG IR differential evaluation.
//!
//! Models hidden-class structures, prototype chains, accessor getters/setters,
//! writable flags, structure transitions, dense vs holey arrays, and re-entrant
//! function calls completely deterministically without touching the live VM GC
//! heap or allocating executable memory.

use super::eval::EvalValue;
use super::heap::{ArrayShape, CalleeId, PropertyOffset, PrototypeChainId, StructureId};
use super::ir::{ByteOffset, NodeId, SsaGraph};
use super::osr::CompiledDfgPlan;
use super::plan::ExitKind;
use std::collections::{BTreeMap, BTreeSet};

/// Handle to one [`HeapObject`] inside [`EvalHeap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjId(pub u32);

/// Handle to one [`HeapArray`] inside [`EvalHeap`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArrId(pub u32);

/// Own property descriptor on a [`HeapObject`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropertySlot {
    Data {
        value: EvalValue,
        writable: bool,
        offset: PropertyOffset,
    },
    Accessor {
        getter: Option<CalleeId>,
        setter: Option<CalleeId>,
    },
}

/// One deterministic JS object in [`EvalHeap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeapObject {
    pub structure: StructureId,
    pub prototype: Option<ObjId>,
    pub prototype_chain: PrototypeChainId,
    pub own_properties: BTreeMap<String, PropertySlot>,
}

/// One deterministic JS array in [`EvalHeap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeapArray {
    pub shape: ArrayShape,
    /// Element storage (`None` represents a real JS array hole).
    pub elements: Vec<Option<EvalValue>>,
    pub prototype: Option<ObjId>,
    /// True when the array's prototype chain has no indexed properties (`SaneChain`).
    pub sane_chain: bool,
}

/// Deterministic built-in effect used to test re-entrant JS mutations,
/// structure transitions, prototype invalidation, and exceptions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeEffectKind {
    /// Mutate `property` on fixed `target` object (optionally transitioning structure).
    MutateProperty {
        target: ObjId,
        property: String,
        value: EvalValue,
        transition_to: Option<StructureId>,
        return_value: EvalValue,
    },
    /// Mutate `property` on `args[0]` (or `this` if no args) when it is an `Object`.
    MutateArg0Property {
        property: String,
        value: EvalValue,
        transition_to: Option<StructureId>,
        return_value: EvalValue,
    },
    /// Mutate `args[0][index]` when `args[0]` is an `Array` (`None` punches a hole).
    MutateArg0ArrayElement {
        index: usize,
        value: Option<EvalValue>,
        new_shape: Option<ArrayShape>,
        return_value: EvalValue,
    },
    /// Throw an observable JS exception value.
    ThrowValue(EvalValue),
    /// Return a constant without mutating heap.
    ReturnConstant(EvalValue),
}

/// Callable implementation registered under a [`CalleeId`] in [`EvalHeap`].
#[derive(Debug, Clone)]
pub enum CallableBody {
    /// Execute a raw [`SsaGraph`] sharing the caller's [`EvalHeap`].
    Graph(Box<SsaGraph>),
    /// Execute a [`CompiledDfgPlan`]'s transformed graph with its OSR exit table.
    CompiledPlan(Box<CompiledDfgPlan>),
    /// Execute a deterministic native side-effect / exception body.
    NativeEffect(NativeEffectKind),
}

/// Deterministic observable effect event recorded in [`super::eval::EvalTrace::effects`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectEvent {
    GuardPassed {
        node: NodeId,
        origin: ByteOffset,
        guard: &'static str,
    },
    GuardFailed {
        node: NodeId,
        origin: ByteOffset,
        exit_kind: ExitKind,
    },
    PropertyLoad {
        node: NodeId,
        base: ObjId,
        property: String,
        via_offset: bool,
    },
    PropertyStore {
        node: NodeId,
        base: ObjId,
        property: String,
        via_offset: bool,
        transitioned_to: Option<StructureId>,
    },
    ArrayLoad {
        node: NodeId,
        array: ArrId,
        index: i32,
        dense: bool,
    },
    ArrayStore {
        node: NodeId,
        array: ArrId,
        index: i32,
        dense: bool,
    },
    CallEntered {
        node: NodeId,
        callee: CalleeId,
        argc: usize,
        monomorphic: bool,
    },
    CallReturned {
        node: NodeId,
        callee: CalleeId,
    },
    ExceptionThrown {
        node: NodeId,
        value: EvalValue,
    },
}

/// Deterministic JS heap state used by [`super::eval::evaluate_ssa_graph_with_heap`].
#[derive(Debug, Clone)]
pub struct EvalHeap {
    pub objects: Vec<HeapObject>,
    pub arrays: Vec<HeapArray>,
    pub callables: BTreeMap<CalleeId, CallableBody>,
    pub invalidated_chains: BTreeSet<PrototypeChainId>,
    next_structure_id: u32,
}

impl Default for EvalHeap {
    fn default() -> Self {
        Self {
            objects: Vec::new(),
            arrays: Vec::new(),
            callables: BTreeMap::new(),
            invalidated_chains: BTreeSet::new(),
            next_structure_id: 1_000,
        }
    }
}

impl EvalHeap {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Allocate a fresh [`StructureId`] for a dynamic property addition transition.
    pub fn alloc_structure_id(&mut self) -> StructureId {
        let id = StructureId(self.next_structure_id);
        self.next_structure_id = self.next_structure_id.saturating_add(1);
        id
    }

    /// Allocate a new [`HeapObject`] and return its handle.
    pub fn alloc_object(
        &mut self,
        structure: StructureId,
        prototype_chain: PrototypeChainId,
        prototype: Option<ObjId>,
    ) -> ObjId {
        let id = ObjId(self.objects.len() as u32);
        self.objects.push(HeapObject {
            structure,
            prototype,
            prototype_chain,
            own_properties: BTreeMap::new(),
        });
        id
    }

    /// Define an own data property at fixed `offset` on `obj`.
    pub fn define_data_prop(
        &mut self,
        obj: ObjId,
        name: &str,
        value: EvalValue,
        writable: bool,
        offset: PropertyOffset,
    ) {
        self.objects[obj.0 as usize].own_properties.insert(
            name.to_owned(),
            PropertySlot::Data {
                value,
                writable,
                offset,
            },
        );
    }

    /// Define an own accessor property (getter/setter) on `obj`.
    pub fn define_accessor_prop(
        &mut self,
        obj: ObjId,
        name: &str,
        getter: Option<CalleeId>,
        setter: Option<CalleeId>,
    ) {
        self.objects[obj.0 as usize]
            .own_properties
            .insert(name.to_owned(), PropertySlot::Accessor { getter, setter });
    }

    /// Allocate a new [`HeapArray`] and return its handle.
    pub fn alloc_array(
        &mut self,
        shape: ArrayShape,
        elements: Vec<Option<EvalValue>>,
        prototype: Option<ObjId>,
        sane_chain: bool,
    ) -> ArrId {
        let id = ArrId(self.arrays.len() as u32);
        self.arrays.push(HeapArray {
            shape,
            elements,
            prototype,
            sane_chain,
        });
        id
    }

    /// Register a callable body under `id`.
    pub fn register_callable(&mut self, id: CalleeId, body: CallableBody) {
        self.callables.insert(id, body);
    }

    /// Mark `chain` as mutated so any `CheckStructure` depending on it triggers OSR exit.
    pub fn invalidate_prototype_chain(&mut self, chain: PrototypeChainId) {
        self.invalidated_chains.insert(chain);
    }

    #[must_use]
    pub fn object(&self, id: ObjId) -> Option<&HeapObject> {
        self.objects.get(id.0 as usize)
    }

    #[must_use]
    pub fn object_mut(&mut self, id: ObjId) -> Option<&mut HeapObject> {
        self.objects.get_mut(id.0 as usize)
    }

    #[must_use]
    pub fn array(&self, id: ArrId) -> Option<&HeapArray> {
        self.arrays.get(id.0 as usize)
    }

    #[must_use]
    pub fn array_mut(&mut self, id: ArrId) -> Option<&mut HeapArray> {
        self.arrays.get_mut(id.0 as usize)
    }
}
