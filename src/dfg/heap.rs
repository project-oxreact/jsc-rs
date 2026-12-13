// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGAbstractHeap.h,DFGClobberSet.h,
//     DFGClobberize.h,DFGArrayMode.h}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Abstract heap lattice, clobber sets, `clobberize`, array-mode metadata, and
//! inline-cache profile descriptors for Stage 8 DFG effect modeling.
//!
//! Mirrors WebKit's four-level `AbstractHeap` hierarchy:
//! - `World` is the supertype of all heaps (`Stack`, `Heap`, `SideState`);
//! - `Stack(Top)` > `Stack(Exact(vreg))`;
//! - `Heap` is the supertype of all concrete heap kinds;
//! - `IndexedProperties(Top)` is the supertype of dense typed/contiguous
//!   indexed storage heaps (`IndexedInt32Properties`, `IndexedDoubleProperties`,
//!   `IndexedContiguousProperties`);
//! - Any concrete kind with `Top` payload is the supertype of the same kind
//!   with an `Exact(payload)` payload.
//!
//! No executable memory, GC cells, or VM pointers are stored here: structures,
//! prototype chains, property slots, and callees are represented purely by
//! stable numeric IDs so analysis, optimization, and OSR invalidation remain
//! deterministic and GC-safe.

use super::ir::{ByteOffset, IrOp, NodeId, SsaGraph, UseKind};
use super::speculated_type::SpeculatedType;
use std::collections::BTreeMap;

/// Stable identifier of an object's hidden class / `Structure`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StructureId(pub u32);

/// Stable identifier of a prototype-chain watchpoint epoch / shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PrototypeChainId(pub u32);

/// Fixed property storage slot offset within a [`StructureId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PropertyOffset(pub u32);

/// Interned property-name identifier inside [`SsaGraph::property_names`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PropertyId(pub u32);

/// Stable identifier of a callable function target (monomorphic call feedback).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalleeId(pub u32);

/// Concrete abstract heap kind (`DFGAbstractHeap.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AbstractHeapKind {
    World,
    Stack,
    Heap,
    SideState,
    WatchpointFire,
    MiscFields,
    JSCellStructureId,
    JSCellIndexingType,
    JSObjectButterfly,
    ButterflyPublicLength,
    ButterflyVectorLength,
    NamedProperties,
    IndexedProperties,
    IndexedInt32Properties,
    IndexedDoubleProperties,
    IndexedContiguousProperties,
}

impl AbstractHeapKind {
    /// Whether this kind lives under `Heap` (i.e. not `World`, `Stack`, or `SideState`).
    #[must_use]
    pub const fn is_heap_subtype(self) -> bool {
        !matches!(self, Self::World | Self::Stack | Self::SideState)
    }

    /// Whether this kind is a concrete subtype of `IndexedProperties`.
    #[must_use]
    pub const fn is_indexed_subtype(self) -> bool {
        matches!(
            self,
            Self::IndexedProperties
                | Self::IndexedInt32Properties
                | Self::IndexedDoubleProperties
                | Self::IndexedContiguousProperties
        )
    }
}

/// Optional payload refining an [`AbstractHeapKind`] (`TOP` vs exact slot/key).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeapPayload {
    Top,
    Exact(i64),
}

/// One element of WebKit's four-level abstract heap lattice (`AbstractHeap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AbstractHeap {
    pub kind: AbstractHeapKind,
    pub payload: HeapPayload,
}

impl AbstractHeap {
    pub const WORLD: Self = Self::top(AbstractHeapKind::World);
    pub const HEAP: Self = Self::top(AbstractHeapKind::Heap);
    pub const STACK: Self = Self::top(AbstractHeapKind::Stack);
    pub const SIDE_STATE: Self = Self::top(AbstractHeapKind::SideState);
    pub const WATCHPOINT_FIRE: Self = Self::top(AbstractHeapKind::WatchpointFire);
    pub const MISC_FIELDS: Self = Self::top(AbstractHeapKind::MiscFields);
    pub const JSCELL_STRUCTURE_ID: Self = Self::top(AbstractHeapKind::JSCellStructureId);
    pub const JSCELL_INDEXING_TYPE: Self = Self::top(AbstractHeapKind::JSCellIndexingType);
    pub const JSOBJECT_BUTTERFLY: Self = Self::top(AbstractHeapKind::JSObjectButterfly);
    pub const BUTTERFLY_PUBLIC_LENGTH: Self = Self::top(AbstractHeapKind::ButterflyPublicLength);
    pub const BUTTERFLY_VECTOR_LENGTH: Self = Self::top(AbstractHeapKind::ButterflyVectorLength);
    pub const NAMED_PROPERTIES: Self = Self::top(AbstractHeapKind::NamedProperties);
    pub const INDEXED_PROPERTIES: Self = Self::top(AbstractHeapKind::IndexedProperties);
    pub const INDEXED_INT32_PROPERTIES: Self = Self::top(AbstractHeapKind::IndexedInt32Properties);
    pub const INDEXED_DOUBLE_PROPERTIES: Self =
        Self::top(AbstractHeapKind::IndexedDoubleProperties);
    pub const INDEXED_CONTIGUOUS_PROPERTIES: Self =
        Self::top(AbstractHeapKind::IndexedContiguousProperties);

    #[must_use]
    pub const fn top(kind: AbstractHeapKind) -> Self {
        Self {
            kind,
            payload: HeapPayload::Top,
        }
    }

    #[must_use]
    pub const fn exact(kind: AbstractHeapKind, payload: i64) -> Self {
        match kind {
            AbstractHeapKind::World | AbstractHeapKind::Heap | AbstractHeapKind::SideState => {
                Self::top(kind)
            }
            _ => Self {
                kind,
                payload: HeapPayload::Exact(payload),
            },
        }
    }

    /// Abstract heap representing one specific named property key (`NamedProperties(id)`).
    #[must_use]
    pub const fn named_property(id: PropertyId) -> Self {
        Self::exact(AbstractHeapKind::NamedProperties, id.0 as i64)
    }

    /// Abstract heap representing one specific stack virtual register (`Stack(vreg)`).
    #[must_use]
    pub const fn stack_slot(vreg_offset: i32) -> Self {
        Self::exact(AbstractHeapKind::Stack, vreg_offset as i64)
    }

    /// Whether `self` is a supertype of (subsumes) `other` in the abstract heap lattice.
    #[must_use]
    pub const fn is_supertype_of(self, other: Self) -> bool {
        if matches!(self.kind, AbstractHeapKind::World) {
            return true;
        }
        if matches!(other.kind, AbstractHeapKind::World) {
            return false;
        }
        if matches!(self.kind, AbstractHeapKind::Heap) {
            return other.kind.is_heap_subtype();
        }
        if matches!(other.kind, AbstractHeapKind::Heap) {
            return false;
        }
        if matches!(self.kind, AbstractHeapKind::IndexedProperties)
            && matches!(self.payload, HeapPayload::Top)
            && other.kind.is_indexed_subtype()
        {
            return true;
        }
        if self.kind as u8 != other.kind as u8 {
            return false;
        }
        match (self.payload, other.payload) {
            (HeapPayload::Top, _) => true,
            (HeapPayload::Exact(_), HeapPayload::Top) => false,
            (HeapPayload::Exact(a), HeapPayload::Exact(b)) => a == b,
        }
    }

    /// Symmetric overlap relation: true iff there exists a concrete heap location
    /// covered by both `self` and `other`.
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        self.is_supertype_of(other) || other.is_supertype_of(self)
    }
}

/// Set of abstract heaps read and written by one IR node or pass region (`DFGClobberSet.h`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClobberSet {
    reads: Vec<AbstractHeap>,
    writes: Vec<AbstractHeap>,
}

impl ClobberSet {
    /// Empty (pure) clobber set: reads nothing, writes nothing.
    #[must_use]
    pub const fn pure() -> Self {
        Self {
            reads: Vec::new(),
            writes: Vec::new(),
        }
    }

    /// Conservative top clobber set: reads `World`, writes `World`.
    #[must_use]
    pub fn world() -> Self {
        Self {
            reads: vec![AbstractHeap::WORLD],
            writes: vec![AbstractHeap::WORLD],
        }
    }

    /// Add `heap` to the read set, maintaining lattice minimality.
    pub fn add_read(&mut self, heap: AbstractHeap) {
        insert_heap(&mut self.reads, heap);
    }

    /// Add `heap` to the write set, maintaining lattice minimality.
    pub fn add_write(&mut self, heap: AbstractHeap) {
        insert_heap(&mut self.writes, heap);
    }

    /// Mark both reads and writes as `World` (arbitrary JS side effects,
    /// getters/setters, exceptions, or re-entry).
    pub fn clobber_world(&mut self) {
        self.add_read(AbstractHeap::WORLD);
        self.add_write(AbstractHeap::WORLD);
    }

    /// Merge another clobber set's reads and writes into `self`.
    pub fn merge(&mut self, other: &Self) {
        for &r in &other.reads {
            self.add_read(r);
        }
        for &w in &other.writes {
            self.add_write(w);
        }
    }

    #[must_use]
    pub fn reads(&self) -> &[AbstractHeap] {
        &self.reads
    }

    #[must_use]
    pub fn writes(&self) -> &[AbstractHeap] {
        &self.writes
    }

    /// True when the node neither reads nor writes any abstract heap.
    #[must_use]
    pub fn is_pure(&self) -> bool {
        self.reads.is_empty() && self.writes.is_empty()
    }

    /// True when any heap in `self.reads` overlaps `target`.
    #[must_use]
    pub fn reads_heap(&self, target: AbstractHeap) -> bool {
        self.reads.iter().any(|h| h.overlaps(target))
    }

    /// True when any heap in `self.writes` overlaps `target`.
    #[must_use]
    pub fn writes_heap(&self, target: AbstractHeap) -> bool {
        self.writes.iter().any(|h| h.overlaps(target))
    }

    /// True when any heap read by `self` overlaps any heap written by `writer`.
    #[must_use]
    pub fn reads_clobbered_by(&self, writer: &Self) -> bool {
        self.reads
            .iter()
            .any(|r| writer.writes.iter().any(|w| r.overlaps(*w)))
    }

    /// True when `self` writes `World` (clobbers everything including watchpoints).
    #[must_use]
    pub fn writes_world(&self) -> bool {
        self.writes
            .iter()
            .any(|h| h.kind == AbstractHeapKind::World)
    }

    /// True when `self` reads `World`.
    #[must_use]
    pub fn reads_world(&self) -> bool {
        self.reads.iter().any(|h| h.kind == AbstractHeapKind::World)
    }

    /// True when `self` writes `SideState` (blocks hoisting / DCE).
    #[must_use]
    pub fn writes_side_state(&self) -> bool {
        self.writes_heap(AbstractHeap::SIDE_STATE)
    }

    /// True when `self` may mutate object structures (`JSCell_structureID`).
    #[must_use]
    pub fn clobbers_structure(&self) -> bool {
        self.writes_heap(AbstractHeap::JSCELL_STRUCTURE_ID)
    }

    /// True when `self` may mutate indexing types (`JSCell_indexingType`).
    #[must_use]
    pub fn clobbers_indexing_type(&self) -> bool {
        self.writes_heap(AbstractHeap::JSCELL_INDEXING_TYPE)
    }

    /// True when `self` may mutate named property `prop` (or `NamedProperties(Top)` / `Heap` / `World`).
    #[must_use]
    pub fn clobbers_named_property(&self, prop: PropertyId) -> bool {
        self.writes_heap(AbstractHeap::named_property(prop))
    }

    /// True when `self` may mutate any dense indexed element storage.
    #[must_use]
    pub fn clobbers_indexed(&self) -> bool {
        self.writes_heap(AbstractHeap::INDEXED_PROPERTIES)
    }

    /// True when `self` may mutate `Butterfly_publicLength`.
    #[must_use]
    pub fn clobbers_public_length(&self) -> bool {
        self.writes_heap(AbstractHeap::BUTTERFLY_PUBLIC_LENGTH)
    }

    /// True when `self` and `other` have any RAW, WAR, or WAW heap conflict.
    #[must_use]
    pub fn conflicts_with(&self, other: &Self) -> bool {
        for &w in &self.writes {
            if other.reads_heap(w) || other.writes_heap(w) {
                return true;
            }
        }
        for &w in &other.writes {
            if self.reads_heap(w) {
                return true;
            }
        }
        false
    }
}

fn insert_heap(list: &mut Vec<AbstractHeap>, heap: AbstractHeap) {
    if list.iter().any(|existing| existing.is_supertype_of(heap)) {
        return;
    }
    list.retain(|existing| !heap.is_supertype_of(*existing));
    list.push(heap);
}

/// Storage shape of an indexed array access (`DFGArrayMode.h` `Array::Type` subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ArrayShape {
    /// Generic / unprofiled / non-dense: may coerce key, walk prototype, invoke getters/setters.
    #[default]
    Generic,
    /// Dense `ArrayWithInt32` storage.
    Int32,
    /// Dense `ArrayWithDouble` storage.
    Double,
    /// Dense `ArrayWithContiguous` storage.
    Contiguous,
}

/// Bounds and hole speculation mode (`DFGArrayMode.h` `Array::Speculation` subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ArrayBoundsMode {
    /// Out-of-bounds access permitted; anything can happen (prototype walk, growth).
    #[default]
    OutOfBounds,
    /// In-bounds access assuming no hole at the target index; holes trigger OSR exit.
    InBounds,
    /// In-bounds access with intact `Array.prototype` chain; holes read as `undefined` cleanly.
    InBoundsSaneChain,
    /// In-bounds store that may write into an existing hole slot without changing length.
    ToHole,
}

/// Array access specialization mode (`DFGArrayMode.h` subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ArrayMode {
    pub shape: ArrayShape,
    pub bounds: ArrayBoundsMode,
    pub is_original_array: bool,
    pub sane_chain: bool,
    pub hole_check_required: bool,
}

impl Default for ArrayMode {
    fn default() -> Self {
        Self::generic()
    }
}

impl ArrayMode {
    /// Unprofiled / conservative generic mode (`clobbers_world = true`).
    #[must_use]
    pub const fn generic() -> Self {
        Self {
            shape: ArrayShape::Generic,
            bounds: ArrayBoundsMode::OutOfBounds,
            is_original_array: false,
            sane_chain: false,
            hole_check_required: true,
        }
    }

    /// Dense in-bounds `Int32` array mode (holes trigger OSR exit).
    #[must_use]
    pub const fn dense_int32_in_bounds() -> Self {
        Self {
            shape: ArrayShape::Int32,
            bounds: ArrayBoundsMode::InBounds,
            is_original_array: true,
            sane_chain: false,
            hole_check_required: true,
        }
    }

    /// Dense in-bounds `Double` array mode (holes trigger OSR exit).
    #[must_use]
    pub const fn dense_double_in_bounds() -> Self {
        Self {
            shape: ArrayShape::Double,
            bounds: ArrayBoundsMode::InBounds,
            is_original_array: true,
            sane_chain: false,
            hole_check_required: true,
        }
    }

    /// Dense in-bounds `Contiguous` array mode (holes trigger OSR exit).
    #[must_use]
    pub const fn dense_contiguous_in_bounds() -> Self {
        Self {
            shape: ArrayShape::Contiguous,
            bounds: ArrayBoundsMode::InBounds,
            is_original_array: true,
            sane_chain: false,
            hole_check_required: true,
        }
    }

    /// Dense in-bounds array mode with sane prototype chain (`InBoundsSaneChain`).
    #[must_use]
    pub const fn with_sane_chain(self) -> Self {
        Self {
            bounds: ArrayBoundsMode::InBoundsSaneChain,
            sane_chain: true,
            hole_check_required: false,
            ..self
        }
    }

    /// Allow storing into an in-bounds hole (`ToHole`).
    #[must_use]
    pub const fn with_to_hole(self) -> Self {
        Self {
            bounds: ArrayBoundsMode::ToHole,
            hole_check_required: false,
            ..self
        }
    }

    /// Whether this mode represents a dense fast-path array shape (`Int32`/`Double`/`Contiguous`).
    #[must_use]
    pub const fn is_dense(self) -> bool {
        !matches!(self.shape, ArrayShape::Generic)
    }

    /// Whether bounds are checked to stay strictly `< publicLength`.
    #[must_use]
    pub const fn is_in_bounds(self) -> bool {
        matches!(
            self.bounds,
            ArrayBoundsMode::InBounds
                | ArrayBoundsMode::InBoundsSaneChain
                | ArrayBoundsMode::ToHole
        )
    }

    /// Abstract heap storing elements for this array shape.
    #[must_use]
    pub const fn indexed_heap(self) -> AbstractHeap {
        match self.shape {
            ArrayShape::Generic => AbstractHeap::WORLD,
            ArrayShape::Int32 => AbstractHeap::INDEXED_INT32_PROPERTIES,
            ArrayShape::Double => AbstractHeap::INDEXED_DOUBLE_PROPERTIES,
            ArrayShape::Contiguous => AbstractHeap::INDEXED_CONTIGUOUS_PROPERTIES,
        }
    }

    /// Required `UseKind` for stored values on a dense `PutByVal`.
    #[must_use]
    pub const fn store_value_use_kind(self) -> UseKind {
        match self.shape {
            ArrayShape::Int32 => UseKind::Int32,
            ArrayShape::Double => UseKind::DoubleRep,
            ArrayShape::Contiguous | ArrayShape::Generic => UseKind::Untyped,
        }
    }

    /// Result prediction for a dense `GetByVal`.
    #[must_use]
    pub const fn load_prediction(self) -> SpeculatedType {
        match self.shape {
            ArrayShape::Int32 => {
                if self.sane_chain {
                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY | SpeculatedType::OTHER)
                } else {
                    SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
                }
            }
            ArrayShape::Double => {
                if self.sane_chain {
                    SpeculatedType::from_bits(
                        SpeculatedType::BYTECODE_DOUBLE | SpeculatedType::OTHER,
                    )
                } else {
                    SpeculatedType::from_bits(SpeculatedType::BYTECODE_DOUBLE)
                }
            }
            ArrayShape::Contiguous | ArrayShape::Generic => {
                SpeculatedType::from_bits(SpeculatedType::BYTECODE_TOP)
            }
        }
    }
}

/// Inline-cache feedback for a named property load or store (`StructureStubInfo` model).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropertyAccessFeedback {
    /// Monomorphic own-property load on `structure` at fixed `offset`.
    StructureLoad {
        structure: StructureId,
        offset: PropertyOffset,
        prototype_chain: Option<PrototypeChainId>,
        watchpoint_valid: bool,
        result_prediction: SpeculatedType,
    },
    /// Monomorphic prototype-chain load: receiver matches `receiver_structure`,
    /// prototype chain watchpoint is intact, and property lives at `holder_offset`
    /// on `holder_structure`.
    PrototypeLoad {
        receiver_structure: StructureId,
        holder_structure: StructureId,
        holder_offset: PropertyOffset,
        prototype_chain: PrototypeChainId,
        watchpoint_valid: bool,
        result_prediction: SpeculatedType,
    },
    /// Monomorphic own-property store on `structure` at `offset`, optionally
    /// transitioning the receiver to `transition_to`.
    StructureStore {
        structure: StructureId,
        offset: PropertyOffset,
        transition_to: Option<StructureId>,
        prototype_chain: Option<PrototypeChainId>,
        watchpoint_valid: bool,
    },
    /// Polymorphic / megamorphic / accessor site: stays conservative generic.
    Generic,
}

/// Inline-cache feedback for an indexed array load/store (`ArrayProfile` model).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrayAccessFeedback {
    Dense {
        mode: ArrayMode,
        result_prediction: SpeculatedType,
    },
    Generic,
}

/// Inline-cache feedback for a call site (`CallLinkInfo` model).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallFeedback {
    /// Monomorphic direct callee speculation (`CheckFunction` + `Call`).
    Monomorphic {
        callee: CalleeId,
        expected_argc: Option<usize>,
        result_prediction: SpeculatedType,
    },
    /// Polymorphic / megamorphic call: stays generic `Call`.
    Generic,
}

/// External inline-cache / profiling bundle fed into [`super::DfgPlan`].
///
/// Because `compiler::BlockView` currently exposes only `BinaryArithProfile`
/// slots (and not `StructureStubInfo`, `ArrayProfile`, or `CallLinkInfo`),
/// property/array/call feedback is carried explicitly through this table. When
/// empty, every property, array, and call site remains conservatively generic.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DfgProfileData {
    pub property_sites: BTreeMap<ByteOffset, PropertyAccessFeedback>,
    pub array_sites: BTreeMap<ByteOffset, ArrayAccessFeedback>,
    pub call_sites: BTreeMap<ByteOffset, CallFeedback>,
    pub watchpoint_epoch: u64,
}

impl DfgProfileData {
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn insert_property(&mut self, offset: ByteOffset, feedback: PropertyAccessFeedback) {
        self.property_sites.insert(offset, feedback);
    }

    pub fn insert_array(&mut self, offset: ByteOffset, feedback: ArrayAccessFeedback) {
        self.array_sites.insert(offset, feedback);
    }

    pub fn insert_call(&mut self, offset: ByteOffset, feedback: CallFeedback) {
        self.call_sites.insert(offset, feedback);
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.property_sites.is_empty() && self.array_sites.is_empty() && self.call_sites.is_empty()
    }
}

/// Compute the [`ClobberSet`] (abstract heap reads and writes) for `nid` in
/// `graph`, mirroring `DFGClobberize.h`.
#[must_use]
pub fn clobberize(graph: &SsaGraph, nid: NodeId) -> ClobberSet {
    let node = graph.node(nid);
    let mut set = ClobberSet::pure();
    if !node.alive {
        return set;
    }

    match &node.op {
        IrOp::GetArgument { .. }
        | IrOp::JSConstant(_)
        | IrOp::Phi { .. }
        | IrOp::Identity(_)
        | IrOp::Check(_)
        | IrOp::LogicalNot(_)
        | IrOp::CompareStrictEq(_, _)
        | IrOp::CompareEqNull(_)
        | IrOp::TypeTest(_, _)
        | IrOp::Pred(_, _)
        | IrOp::TypeOf(_)
        | IrOp::CompareBelow(_, _)
        | IrOp::CompareBelowEq(_, _) => {
            // Pure value computation or speculation check on SSA edges only.
        }
        IrOp::Upsilon { .. }
        | IrOp::LoopHint
        | IrOp::Jump { .. }
        | IrOp::Branch { .. }
        | IrOp::Return(_)
        | IrOp::Unreachable => {
            // Control flow / SSA edge transfer writes SideState so it is never hoisted or DCE'd.
            set.add_write(AbstractHeap::SIDE_STATE);
        }
        IrOp::ArithAdd(_, _)
        | IrOp::ArithSub(_, _)
        | IrOp::ArithMul(_, _)
        | IrOp::ArithDiv(_, _)
        | IrOp::ArithMod(_, _)
        | IrOp::ArithPow(_, _)
        | IrOp::ArithNegate(_)
        | IrOp::ArithBitwise(_, _, _)
        | IrOp::ArithShift(_, _, _)
        | IrOp::ArithBitNot(_)
        | IrOp::UInt32ToNumber(_) => {
            // Specialized arithmetic/bitwise nodes operate on checked primitives without heap effects.
        }
        IrOp::ValueAdd(_, _)
        | IrOp::ValueSub(_, _)
        | IrOp::ValueMul(_, _)
        | IrOp::ValueDiv(_, _)
        | IrOp::ValueMod(_, _)
        | IrOp::ValuePow(_, _)
        | IrOp::ValueNegate(_)
        | IrOp::Inc(_)
        | IrOp::Dec(_)
        | IrOp::ValueBitwise(_, _, _)
        | IrOp::ValueShift(_, _, _)
        | IrOp::ValueBitNot(_)
        | IrOp::CompareEq(_, _)
        | IrOp::CompareRel(_, _, _)
        | IrOp::ToNumber(_)
        | IrOp::ToNumeric(_)
        | IrOp::ToString(_)
        | IrOp::ToPrimitive(_, _)
        | IrOp::ToPropKeyOrNumber(_) => {
            // Unspecialized JS value ops can invoke valueOf/toString/Symbol.toPrimitive or throw.
            if node.effects.clobbers_world {
                set.clobber_world();
            }
        }
        IrOp::CheckStructure { .. } => {
            set.add_read(AbstractHeap::JSCELL_STRUCTURE_ID);
        }
        IrOp::CheckArray { .. } => {
            set.add_read(AbstractHeap::JSCELL_INDEXING_TYPE);
            set.add_read(AbstractHeap::JSCELL_STRUCTURE_ID);
        }
        IrOp::CheckInBounds { .. } | IrOp::CheckNotHole(_) | IrOp::CheckFunction { .. } => {
            // Pure SSA edge checks (never write heap; function identity is immutable).
        }
        IrOp::GetByOffset {
            property,
            prototype_holder,
            ..
        } => {
            set.add_read(AbstractHeap::named_property(*property));
            if prototype_holder.is_some() {
                set.add_read(AbstractHeap::MISC_FIELDS);
            }
        }
        IrOp::PutByOffset {
            property,
            transition_to,
            ..
        } => {
            set.add_write(AbstractHeap::named_property(*property));
            if transition_to.is_some() {
                set.add_write(AbstractHeap::JSCELL_STRUCTURE_ID);
                set.add_write(AbstractHeap::JSOBJECT_BUTTERFLY);
            }
        }
        IrOp::GetArrayLength { array_mode, .. } => {
            if array_mode.is_dense() {
                set.add_read(AbstractHeap::JSOBJECT_BUTTERFLY);
                set.add_read(AbstractHeap::BUTTERFLY_PUBLIC_LENGTH);
            } else {
                set.clobber_world();
            }
        }
        IrOp::GetByVal { array_mode, .. } => {
            if array_mode.is_dense() && array_mode.is_in_bounds() {
                set.add_read(AbstractHeap::JSOBJECT_BUTTERFLY);
                set.add_read(AbstractHeap::BUTTERFLY_PUBLIC_LENGTH);
                set.add_read(array_mode.indexed_heap());
            } else {
                set.clobber_world();
            }
        }
        IrOp::PutByVal { array_mode, .. } => {
            if array_mode.is_dense() && array_mode.is_in_bounds() {
                set.add_read(AbstractHeap::JSOBJECT_BUTTERFLY);
                set.add_read(AbstractHeap::BUTTERFLY_PUBLIC_LENGTH);
                set.add_write(array_mode.indexed_heap());
            } else {
                set.clobber_world();
            }
        }
        IrOp::GetById { .. }
        | IrOp::PutById { .. }
        | IrOp::Call { .. }
        | IrOp::Throw(_)
        | IrOp::ThrowStaticError { .. } => {
            // Generic property accesses (getters/setters/proxies), JS calls, and throws
            // can observe and mutate arbitrary heap state, throw, or re-enter.
            set.clobber_world();
        }
    }
    set
}
