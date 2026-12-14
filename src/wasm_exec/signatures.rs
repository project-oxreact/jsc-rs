// SPDX-License-Identifier: BSD-3-Clause
//! Type indices are local to the module that declared them, so a function's
//! signature outside its module names types by their process-wide identity.
use crate::wasm_module::{Module, ValType, ValueType, types};
use std::rc::Rc;

#[derive(Clone, Default)]
pub(crate) struct Signatures(Rc<Graph>);
#[derive(Default)]
struct Graph {
    ids: Vec<u32>,
    /// Whether some function type may have a proper subtype.
    open: bool,
    /// Parameter and result types of each type index, naming identities.
    types: Vec<Shape>,
}

#[derive(Default, PartialEq, Eq)]
struct Shape {
    params: Vec<ValType>,
    results: Vec<ValType>,
}

#[derive(Clone)]
pub(crate) struct Signature {
    id: u32,
    shape: Rc<Shape>,
}

impl Signatures {
    pub(crate) fn new(module: &Module<'_>) -> Self {
        Self(Rc::new(Graph {
            ids: module.type_ids.clone(),
            open: module
                .type_defs
                .iter()
                .any(|ty| ty.is_func() && (!ty.is_final || ty.supertype.is_some())),
            types: module
                .type_signatures
                .iter()
                .map(|ty| Shape::global(module, ty))
                .collect(),
        }))
    }

    pub(super) fn describes(&self, module: &Module<'_>) -> bool {
        self.0.ids == module.type_ids
    }

    /// The identity of type index `index`.
    pub(crate) fn id(&self, index: u32) -> u32 {
        self.0.ids.get(index as usize).copied().unwrap_or(u32::MAX)
    }

    /// Whether a call may admit a callee of another identity. The compiled
    /// tiers compare identities, so they decline such a module.
    pub(super) fn has_open_types(&self) -> bool {
        self.0.open
    }

    pub(crate) fn get(&self, index: u32) -> Option<Signature> {
        let index = index as usize;
        let shape = self.0.types.get(index)?;
        Some(Signature {
            id: *self.0.ids.get(index)?,
            shape: Rc::new(Shape {
                params: shape.params.clone(),
                results: shape.results.clone(),
            }),
        })
    }

    /// The signature of the module's first type with this identity.
    pub(crate) fn of(&self, id: u32) -> Option<Signature> {
        let index = self.0.ids.iter().position(|&known| known == id)?;
        self.get(u32::try_from(index).ok()?)
    }

    /// The identity of the module's first type with these coarse parameters
    /// and results, for a host function that declares none.
    pub(super) fn host_id(&self, params: &[ValueType], results: &[ValueType]) -> Option<u32> {
        let same = |precise: &[ValType], coarse: &[ValueType]| {
            precise.len() == coarse.len()
                && precise
                    .iter()
                    .zip(coarse)
                    .all(|(&a, &b)| a == ValType::from_value(b))
        };
        let index = self
            .0
            .types
            .iter()
            .position(|ty| same(&ty.params, params) && same(&ty.results, results))?;
        self.0.ids.get(index).copied()
    }
}

impl Shape {
    fn global(module: &Module<'_>, ty: &crate::wasm_module::FuncTypePrecise) -> Shape {
        let name = |index: u32| {
            module
                .type_ids
                .get(index as usize)
                .copied()
                .unwrap_or(u32::MAX)
        };
        Shape {
            params: ty.params.iter().map(|&v| types::rename(v, name)).collect(),
            results: ty.results.iter().map(|&v| types::rename(v, name)).collect(),
        }
    }
}

impl Signature {
    /// The function type's identity.
    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    /// The coarse parameter or result types, as the operand stack holds them.
    pub(crate) fn coarse(&self, result: bool) -> Vec<ValueType> {
        let types = if result {
            &self.shape.results
        } else {
            &self.shape.params
        };
        types
            .iter()
            .flat_map(|ty| match ty.coarse() {
                Some(ty) => [Some(ty), None],
                // A vector is two slots.
                None => [Some(ValueType::I64); 2],
            })
            .flatten()
            .collect()
    }

    /// Whether the signature may be called from, and passed to, JavaScript.
    pub(crate) fn allows_js(&self) -> bool {
        !self
            .shape
            .params
            .iter()
            .chain(&self.shape.results)
            .any(|&v| v == ValType::V128 || is_exception(v))
    }

    /// The declared parameter types.
    pub(crate) fn params(&self) -> &[ValType] {
        &self.shape.params
    }

    /// Whether a function of signature `other` may be used as one of this.
    pub(crate) fn matches(&self, other: &Self) -> bool {
        types::is_subtype_id(other.id, self.id)
    }

    /// The precise type of a parameter or result, naming identities.
    pub(crate) fn slot(&self, result: bool, index: usize) -> Option<ValType> {
        if result {
            self.shape.results.get(index).copied()
        } else {
            self.shape.params.get(index).copied()
        }
    }

    /// Whether a function of signature `other` is a value of `ty`, a function
    /// reference type naming identities.
    pub(crate) fn accepts(&self, ty: ValType, other: &Self) -> bool {
        match ty {
            ValType::NullableFuncRef(id) | ValType::NonNullFuncRef(id) => {
                types::is_subtype_id(other.id, id)
            }
            ValType::FuncRef | ValType::NonNullAbstractFuncRef => true,
            _ => false,
        }
    }
}

fn is_exception(ty: ValType) -> bool {
    ty.is_exception()
}

impl std::fmt::Debug for Signature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Signature").field(&self.id).finish()
    }
}
