// SPDX-License-Identifier: BSD-3-Clause
//! Type indices are local to the module that declared them. Relocate
//! referenced signatures before comparing cross-instance functions.
use crate::wasm_module::{FuncTypePrecise, Module, ValType, ValueType};
use std::{
    collections::{BTreeSet, HashMap},
    rc::Rc,
};

#[derive(Clone, Default)]
pub(crate) struct Signatures(Rc<Graph>);
#[derive(Default)]
struct Graph {
    types: Vec<FuncTypePrecise>,
    canonical: Vec<u32>,
    indices: HashMap<FuncTypePrecise, u32>,
}

#[derive(Clone)]
pub(crate) struct Signature {
    types: Signatures,
    index: u32,
}

impl Signatures {
    pub(crate) fn new(module: &Module<'_>) -> Self {
        let types = module.type_signatures.clone();
        let canonical = module.canonical_types.clone();
        let indices = types
            .iter()
            .cloned()
            .zip(canonical.iter().copied())
            .collect();
        Self(Rc::new(Graph {
            types,
            canonical,
            indices,
        }))
    }

    pub(super) fn describes(&self, module: &Module<'_>) -> bool {
        self.0.types == module.type_signatures && self.0.canonical == module.canonical_types
    }

    pub(crate) fn get(&self, index: u32) -> Option<Signature> {
        Some(Signature {
            types: self.clone(),
            index: *self.0.canonical.get(index as usize)?,
        })
    }

    pub(super) fn host_id(&self, params: &[ValueType], results: &[ValueType]) -> Option<u32> {
        let convert =
            |values: &[ValueType]| values.iter().copied().map(ValType::from_value).collect();
        self.0
            .indices
            .get(&FuncTypePrecise {
                params: convert(params),
                results: convert(results),
            })
            .copied()
    }

    /// Each supported concrete reference names an earlier type. Visit
    /// dependencies once, in declaration order, without native recursion.
    pub(super) fn resolve(&self, source: &Signature) -> Option<u32> {
        if Rc::ptr_eq(&self.0, &source.types.0) {
            return Some(source.index);
        }
        let graph = &source.types.0;
        let root = graph.types.get(source.index as usize)?;
        let child = |v: &ValType| match *v {
            ValType::NullableFuncRef(i) | ValType::NonNullFuncRef(i) => Some(i),
            _ => None,
        };
        if !root
            .params
            .iter()
            .chain(&root.results)
            .any(|v| child(v).is_some())
        {
            return self.0.indices.get(root).copied();
        }
        let mut work = vec![source.index];
        let mut needed = BTreeSet::new();
        while let Some(index) = work.pop() {
            if !needed.insert(index) {
                continue;
            }
            let sig = graph.types.get(index as usize)?;
            for target in sig.params.iter().chain(&sig.results).filter_map(child) {
                if target >= index {
                    return None;
                }
                work.push(target);
            }
        }
        let mut mapped = HashMap::new();
        for index in needed {
            let mut key = graph.types.get(index as usize)?.clone();
            for slot in key.params.iter_mut().chain(&mut key.results) {
                if let ValType::NullableFuncRef(i) | ValType::NonNullFuncRef(i) = slot {
                    *i = *mapped.get(i)?;
                }
            }
            mapped.insert(index, *self.0.indices.get(&key)?);
        }
        mapped.get(&source.index).copied()
    }
}

impl Signature {
    pub(crate) fn allows_js(&self) -> bool {
        let ty = &self.types.0.types[self.index as usize];
        !ty.params
            .iter()
            .chain(&ty.results)
            .any(|v| v.is_exception())
    }

    pub(crate) fn matches(&self, other: &Self) -> bool {
        self.types.resolve(other) == Some(self.index)
    }

    pub(crate) fn slot(&self, result: bool, index: usize) -> Option<ValType> {
        let sig = self.types.0.types.get(self.index as usize)?;
        if result {
            sig.results.get(index).copied()
        } else {
            sig.params.get(index).copied()
        }
    }

    pub(crate) fn accepts(&self, ty: ValType, other: &Self) -> bool {
        match ty {
            ValType::NullableFuncRef(i) | ValType::NonNullFuncRef(i) => {
                self.types.resolve(other) == Some(i)
            }
            ValType::FuncRef | ValType::NonNullAbstractFuncRef => true,
            _ => false,
        }
    }
}

impl std::fmt::Debug for Signature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Signature").field(&self.index).finish()
    }
}
