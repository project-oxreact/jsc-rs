// SPDX-License-Identifier: BSD-2-Clause
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/wasm/WasmSectionParser.cpp:
//
// Copyright (C) 2016-2023 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
// AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
// THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
// THE POSSIBILITY OF SUCH DAMAGE.
//
// Rust adaptation: Copyright (c) 2026, jsc-rs contributors.
//! The type section: function, struct and array types, recursion groups and
//! declared subtypes.

use std::collections::HashMap;

use super::super::types::{
    self, Composite, Field, Heap, MAX_SUBTYPE_DEPTH, Parent, Storage, TypeDef,
};
use super::super::{FuncType, FuncTypePrecise, MAX_FUNCTION_PARAMS, MAX_FUNCTION_RETURNS};
use super::{MAX_TYPES, ParseResult, SectionParser, ValType, ValueType};

/// `maxStructFieldCount`.
const MAX_STRUCT_FIELDS: u32 = 10_000;
/// `maxRecursionGroupCount` and `maxNumberOfRecursionGroups`.
const MAX_GROUP: u32 = 1_000_000;

/// A definition whose concrete references still name raw type indices, as
/// function references whatever they name.
struct Draft {
    signature: FuncTypePrecise,
    composite: Composite,
    supertype: Option<u32>,
    is_final: bool,
    self_referential: bool,
}

impl SectionParser<'_, '_> {
    pub(super) fn parse_type(&mut self) -> ParseResult<()> {
        let count = self.var_u32(|| "can't get Type section's count".into())?;
        if count as usize > MAX_TYPES {
            return Err(self.malformed(format!(
                "Type section's count is too big {count} maximum {MAX_TYPES}"
            )));
        }
        let capacity = self.capacity_for(count);
        self.module.types.reserve(capacity);
        self.module.type_signatures.reserve(capacity);
        self.module.canonical_types.reserve(capacity);
        // The first type index with each identity.
        let mut first: HashMap<u32, u32> = HashMap::new();
        let mut groups = 0;
        for i in 0..count {
            let Some(kind) = self.reader.parse_int7() else {
                return Err(self.malformed(format!("can't get {i}th Type's type")));
            };
            if kind == -0x32 {
                self.recursion_group(i, &mut first)?;
                groups += 1;
                if groups > MAX_GROUP {
                    return Err(self.malformed(format!(
                        "number of recursion groups exceeded the limit of {MAX_GROUP}"
                    )));
                }
                continue;
            }
            let start = self.module.type_defs.len() as u32;
            let draft = self.definition(i, kind, start + 1)?;
            let checks = [(draft.supertype.is_some(), i)];
            self.install(vec![draft], &mut first)?;
            self.check_group(start, &checks, "Type section's", true)?;
        }
        Ok(())
    }

    fn recursion_group(&mut self, position: u32, first: &mut HashMap<u32, u32>) -> ParseResult<()> {
        let count =
            self.var_u32(|| format!("can't get {position}th recursion group's type count"))?;
        if count > MAX_GROUP {
            return Err(self.malformed(format!(
                "number of types for recursion group at position {position} is too big {count} maximum {MAX_GROUP}"
            )));
        }
        if count == 0 {
            return Ok(());
        }
        let start = self.module.type_defs.len() as u32;
        let mut drafts = Vec::with_capacity(self.capacity_for(count));
        for i in 0..count {
            let Some(kind) = self.reader.parse_int7() else {
                return Err(
                    self.malformed(format!("can't get recursion group's {i}th Type's type"))
                );
            };
            // A supertype inside the group has to come before the subtype.
            drafts.push(self.definition_in(i, kind, start.saturating_add(count), start + i)?);
        }
        let checks: Vec<(bool, u32)> = drafts
            .iter()
            .enumerate()
            .map(|(i, draft)| (draft.supertype.is_some(), i as u32))
            .collect();
        // The engine does not bound the depth of a lone member that does not
        // name itself.
        let bounded = count > 1 || drafts.iter().any(|draft| draft.self_referential);
        self.install(drafts, first)?;
        self.check_group(start, &checks, "recursion group's", bounded)
    }

    fn definition(&mut self, position: u32, kind: i8, visible: u32) -> ParseResult<Draft> {
        let here = self.module.type_defs.len() as u32;
        self.definition_in(position, kind, visible, here)
    }

    /// Reads one definition. Types below `visible` may be named; a declared
    /// supertype has to be below `here`, this definition's own index.
    fn definition_in(
        &mut self,
        position: u32,
        kind: i8,
        visible: u32,
        here: u32,
    ) -> ParseResult<Draft> {
        match kind {
            // sub, sub final
            -0x30 | -0x31 => {
                let supertypes =
                    self.var_u32(|| format!("can't get {position}th subtype's supertype count"))?;
                if supertypes > 1 {
                    return Err(self.malformed(format!(
                        "number of supertypes for subtype at position {position} is too big {supertypes} maximum 1"
                    )));
                }
                let mut supertype = None;
                if supertypes == 1 {
                    let index = self.var_u32(|| "can't get subtype's supertype index".into())?;
                    if index >= here {
                        return Err(self.malformed("supertype index is a forward reference"));
                    }
                    supertype = Some(index);
                }
                let Some(underlying) = self.reader.parse_int7() else {
                    return Err(self.malformed("can't get subtype's underlying Type's type"));
                };
                if !matches!(underlying, -0x22..=-0x20) {
                    return Err(self.malformed(format!(
                        "invalid structural type definition for subtype {underlying}"
                    )));
                }
                let mut draft = self.structural(position, underlying, visible, here)?;
                draft.supertype = supertype;
                draft.is_final = kind == -0x31;
                Ok(draft)
            }
            -0x22..=-0x20 => self.structural(position, kind, visible, here),
            _ => Err(self.malformed(format!(
                "{position}th Type is non-Func, non-Struct, and non-Array {kind}"
            ))),
        }
    }

    fn structural(
        &mut self,
        position: u32,
        kind: i8,
        visible: u32,
        here: u32,
    ) -> ParseResult<Draft> {
        let mut draft = Draft {
            signature: FuncTypePrecise {
                params: Vec::new(),
                results: Vec::new(),
            },
            composite: Composite::Func,
            supertype: None,
            is_final: true,
            self_referential: false,
        };
        match kind {
            -0x20 => draft.signature = self.function_type(position, visible)?,
            // struct
            -0x21 => {
                let count =
                    self.var_u32(|| format!("can't get {position}th struct type's field count"))?;
                if count > MAX_STRUCT_FIELDS {
                    return Err(self.malformed(format!(
                        "number of fields for struct type at position {position} is too big {count} maximum {MAX_STRUCT_FIELDS}"
                    )));
                }
                let mut fields = Vec::with_capacity(self.capacity_for(count));
                for i in 0..count {
                    // The engine reports the outer read, whatever failed inside.
                    let Ok(Some(storage)) = self.storage_type(visible) else {
                        return Err(self.malformed(format!("can't get {i}th field Type")));
                    };
                    let Some(mutability) = self.reader.parse_uint8() else {
                        return Err(
                            self.malformed(format!("{position}can't get {i}th field mutability"))
                        );
                    };
                    if mutability > 1 {
                        return Err(self
                            .malformed(format!("invalid Field's mutability: 0x{mutability:02x}")));
                    }
                    fields.push(Field {
                        storage,
                        mutable: mutability == 1,
                    });
                }
                draft.composite = Composite::Struct(fields);
            }
            // array
            _ => {
                let Ok(Some(storage)) = self.storage_type(visible) else {
                    return Err(self.malformed("can't get array's element Type"));
                };
                let Some(mutability) = self.reader.parse_uint8() else {
                    return Err(self.malformed(format!("{position}can't get array's mutability")));
                };
                if mutability > 1 {
                    return Err(
                        self.malformed(format!("invalid array mutability: 0x{mutability:02x}"))
                    );
                }
                draft.composite = Composite::Array(Field {
                    storage,
                    mutable: mutability == 1,
                });
            }
        }
        let self_referential = draft_types(&draft)
            .filter_map(raw_reference)
            .any(|index| index >= here);
        draft.self_referential = self_referential;
        Ok(draft)
    }

    /// A value type that may name any type below `visible`.
    fn draft_value_type(&mut self, visible: u32) -> Option<ValType> {
        types::read_value_type(&mut self.reader, |index| {
            (index < visible).then_some(Heap::FuncType(index))
        })
    }

    /// A field's storage, or `None` when it cannot be read.
    fn storage_type(&mut self, visible: u32) -> ParseResult<Option<Storage>> {
        let Some(kind) = self.reader.peek_int7() else {
            return Err(self.malformed("invalid type in struct field or array element"));
        };
        if types::begins_value_type(kind) {
            return Ok(self.draft_value_type(visible).map(Storage::Value));
        }
        let _ = self.reader.parse_int7();
        Ok(match kind {
            -8 => Some(Storage::I8),
            -9 => Some(Storage::I16),
            _ => return Err(self.malformed(format!("expected a packed type but got {kind}"))),
        })
    }

    fn function_type(&mut self, position: u32, visible: u32) -> ParseResult<FuncTypePrecise> {
        let argument_count =
            self.var_u32(|| format!("can't get Type's argument count at index {position}"))?;
        if argument_count as usize > MAX_FUNCTION_PARAMS {
            return Err(self.malformed(format!(
                "argument count of Type at index {position} is too big {argument_count} maximum {MAX_FUNCTION_PARAMS}"
            )));
        }
        let mut params = Vec::with_capacity(self.capacity_for(argument_count));
        for i in 0..argument_count {
            let Some(ty) = self.draft_value_type(visible) else {
                return Err(self.malformed(format!("can't get {i}th argument Type")));
            };
            params.push(ty);
        }
        let return_count =
            self.var_u32(|| format!("can't get Type's return count at index {position}"))?;
        if return_count as usize > MAX_FUNCTION_RETURNS {
            return Err(self.malformed(format!(
                "return count of Type at index {position} is too big {return_count} maximum {MAX_FUNCTION_RETURNS}"
            )));
        }
        let mut results = Vec::with_capacity(self.capacity_for(return_count));
        for i in 0..return_count {
            let Some(ty) = self.draft_value_type(visible) else {
                return Err(self.malformed(format!("can't get {i}th Type's return value")));
            };
            results.push(ty);
        }
        Ok(FuncTypePrecise { params, results })
    }

    /// Gives one recursion group its identity and adds it to the module.
    fn install(
        &mut self,
        mut drafts: Vec<Draft>,
        first: &mut HashMap<u32, u32>,
    ) -> ParseResult<()> {
        let start = self.module.type_defs.len() as u32;
        let count = drafts.len() as u32;
        // Every reference names an earlier type or a member of this group, so
        // its kind is known now.
        let kinds: Vec<Composite> = drafts.iter().map(|draft| draft.composite.clone()).collect();
        let kind_of = |index: u32, earlier: &[TypeDef]| match index.checked_sub(start) {
            Some(member) => kinds.get(member as usize).map(composite_heap),
            None => earlier
                .get(index as usize)
                .map(|ty| composite_heap(&ty.composite)),
        };
        let earlier = &self.module.type_defs;
        for draft in &mut drafts {
            rewrite(draft, |index| {
                kind_of(index, earlier).map_or(Heap::Func, |kind| kind(index))
            });
        }

        let mut key = vec![u64::from(count)];
        let ids = &self.module.type_ids;
        let member = |index: u32| match index.checked_sub(start) {
            Some(position) => (true, position),
            None => (false, ids.get(index as usize).copied().unwrap_or(u32::MAX)),
        };
        let mut parents = Vec::with_capacity(drafts.len());
        for draft in &drafts {
            key.push(u64::from(draft.is_final));
            match draft.supertype {
                Some(parent) => {
                    let (inside, value) = member(parent);
                    key.push(1 + u64::from(inside));
                    key.push(u64::from(value));
                    parents.push(Some(if inside {
                        Parent::Member(value)
                    } else {
                        Parent::Id(value)
                    }));
                }
                None => {
                    key.push(0);
                    parents.push(None);
                }
            }
            spell_composite(&mut key, draft, &member);
        }
        let base = types::intern(key, &parents);
        for position in 0..count {
            let id = base + position;
            self.module.type_ids.push(id);
            let canonical = *first.entry(id).or_insert(start + position);
            self.module.canonical_types.push(canonical);
        }

        let canonical = &self.module.canonical_types;
        for draft in &mut drafts {
            rewrite_indices(draft, |index| {
                canonical.get(index as usize).copied().unwrap_or(index)
            });
        }
        for draft in drafts {
            let mut coarse = FuncType {
                params: Vec::new(),
                results: Vec::new(),
            };
            for (precise, widened) in [
                (&draft.signature.params, &mut coarse.params),
                (&draft.signature.results, &mut coarse.results),
            ] {
                for ty in precise {
                    match ty.coarse() {
                        Some(ty) => widened.push(ty),
                        // A vector is two slots.
                        None => widened.extend([ValueType::I64, ValueType::I64]),
                    }
                }
            }
            self.module.types.push(coarse);
            self.module.type_signatures.push(draft.signature);
            self.module.type_defs.push(TypeDef {
                composite: draft.composite,
                supertype: draft.supertype,
                is_final: draft.is_final,
            });
        }
        Ok(())
    }

    /// The rules for declared subtypes (`checkSubtypeValidity`).
    fn check_group(
        &self,
        start: u32,
        members: &[(bool, u32)],
        what: &str,
        bounded: bool,
    ) -> ParseResult<()> {
        let types = &self.module.type_defs;
        for (offset, &(declared, position)) in members.iter().enumerate() {
            if !declared {
                continue;
            }
            let index = start as usize + offset;
            let Some(sub) = types.get(index) else {
                continue;
            };
            let Some(parent_index) = sub.supertype else {
                continue;
            };
            let mut depth = 0;
            let mut at = Some(parent_index);
            while let Some(index) = at {
                depth += 1;
                if depth > MAX_SUBTYPE_DEPTH {
                    break;
                }
                at = types.get(index as usize).and_then(|ty| ty.supertype);
            }
            if bounded && depth > MAX_SUBTYPE_DEPTH {
                return Err(self.malformed(format!(
                    "subtype depth for {what} {position}th signature exceeded the limits of {MAX_SUBTYPE_DEPTH}"
                )));
            }
            let Some(parent) = types.get(parent_index as usize) else {
                continue;
            };
            if parent.is_final {
                return Err(self.malformed("cannot declare subtype of final supertype"));
            }
            if !self.structural_subtype(index, parent_index as usize) {
                return Err(
                    self.malformed("structural type is not a subtype of the specified supertype")
                );
            }
        }
        Ok(())
    }

    fn structural_subtype(&self, sub: usize, parent: usize) -> bool {
        let types = &self.module.type_defs;
        let matches = |a: ValType, b: ValType| a.is_subtype_of(b, types);
        let field = |sub: &Field, parent: &Field| {
            sub.mutable == parent.mutable
                && match (sub.storage, parent.storage) {
                    (a, b) if sub.mutable => a == b,
                    (Storage::Value(a), Storage::Value(b)) => matches(a, b),
                    (a, b) => a == b,
                }
        };
        match (&types[sub].composite, &types[parent].composite) {
            (Composite::Func, Composite::Func) => {
                let sub = &self.module.type_signatures[sub];
                let parent = &self.module.type_signatures[parent];
                sub.params.len() == parent.params.len()
                    && sub.results.len() == parent.results.len()
                    && parent
                        .params
                        .iter()
                        .zip(&sub.params)
                        .all(|(&a, &b)| matches(a, b))
                    && sub
                        .results
                        .iter()
                        .zip(&parent.results)
                        .all(|(&a, &b)| matches(a, b))
            }
            (Composite::Struct(sub), Composite::Struct(parent)) => {
                sub.len() >= parent.len() && sub.iter().zip(parent).all(|(a, b)| field(a, b))
            }
            (Composite::Array(sub), Composite::Array(parent)) => field(sub, parent),
            _ => false,
        }
    }
}

/// The abstract or concrete heap type a reference to a definition of this kind
/// has.
fn composite_heap(composite: &Composite) -> impl Fn(u32) -> Heap + use<> {
    use super::super::types::GcHeap;
    let kind = match composite {
        Composite::Func => 0,
        Composite::Struct(_) => 1,
        Composite::Array(_) => 2,
    };
    move |index| match kind {
        0 => Heap::FuncType(index),
        1 => Heap::Gc(GcHeap::StructType(index)),
        _ => Heap::Gc(GcHeap::ArrayType(index)),
    }
}

fn draft_types(draft: &Draft) -> impl Iterator<Item = ValType> + '_ {
    let fields: &[Field] = match &draft.composite {
        Composite::Func => &[],
        Composite::Struct(fields) => fields,
        Composite::Array(field) => std::slice::from_ref(field),
    };
    draft
        .signature
        .params
        .iter()
        .chain(&draft.signature.results)
        .copied()
        .chain(fields.iter().map(|field| field.storage.unpacked()))
}

/// The type index a concrete reference names.
fn raw_reference(ty: ValType) -> Option<u32> {
    use super::super::types::GcHeap;
    match ty.heap()?.1 {
        Heap::FuncType(index) | Heap::Gc(GcHeap::StructType(index) | GcHeap::ArrayType(index)) => {
            Some(index)
        }
        _ => None,
    }
}

fn for_each_type(draft: &mut Draft, mut change: impl FnMut(&mut ValType)) {
    draft.signature.params.iter_mut().for_each(&mut change);
    draft.signature.results.iter_mut().for_each(&mut change);
    let fields: &mut [Field] = match &mut draft.composite {
        Composite::Func => &mut [],
        Composite::Struct(fields) => fields,
        Composite::Array(field) => std::slice::from_mut(field),
    };
    for field in fields {
        if let Storage::Value(ty) = &mut field.storage {
            change(ty);
        }
    }
}

/// Gives every concrete reference the heap type of what it names.
fn rewrite(draft: &mut Draft, heap: impl Fn(u32) -> Heap) {
    for_each_type(draft, |ty| {
        if let (Some((nullable, _)), Some(index)) = (ty.heap(), raw_reference(*ty)) {
            *ty = ValType::reference(nullable, heap(index));
        }
    });
}

/// Renames the type indices of concrete references and of the supertype.
fn rewrite_indices(draft: &mut Draft, index_of: impl Fn(u32) -> u32) {
    use super::super::types::GcHeap;
    for_each_type(draft, |ty| {
        let Some((nullable, heap)) = ty.heap() else {
            return;
        };
        let heap = match heap {
            Heap::FuncType(i) => Heap::FuncType(index_of(i)),
            Heap::Gc(GcHeap::StructType(i)) => Heap::Gc(GcHeap::StructType(index_of(i))),
            Heap::Gc(GcHeap::ArrayType(i)) => Heap::Gc(GcHeap::ArrayType(index_of(i))),
            _ => return,
        };
        *ty = ValType::reference(nullable, heap);
    });
    draft.supertype = draft.supertype.map(index_of);
}

fn spell_composite(key: &mut Vec<u64>, draft: &Draft, member: &impl Fn(u32) -> (bool, u32)) {
    let field = |key: &mut Vec<u64>, field: &Field| {
        key.push(u64::from(field.mutable));
        match field.storage {
            Storage::I8 => key.push(6),
            Storage::I16 => key.push(7),
            Storage::Value(ty) => types::spell(key, ty, member),
        }
    };
    match &draft.composite {
        Composite::Func => {
            key.push(0);
            for list in [&draft.signature.params, &draft.signature.results] {
                key.push(list.len() as u64);
                for &ty in list {
                    types::spell(key, ty, member);
                }
            }
        }
        Composite::Struct(fields) => {
            key.push(1);
            key.push(fields.len() as u64);
            for each in fields {
                field(key, each);
            }
        }
        Composite::Array(element) => {
            key.push(2);
            field(key, element);
        }
    }
}
