// SPDX-License-Identifier: BSD-3-Clause
//! Optional JS type reflection. Instance methods report the current size,
//! while Module.imports and Module.exports describe the declaration.

use super::*;
use wasm_module::ValType;

enum Resource {
    Memory(bool),
    Table(ValType),
}

impl Runtime<'_> {
    fn reflected_name(&self, ty: ValType, error: &str, site: Site<'_>) -> Result<R, Error> {
        Ok(R::text(match ty {
            ValType::I32 => "i32",
            ValType::I64 => "i64",
            ValType::F32 => "f32",
            ValType::F64 => "f64",
            ValType::V128 => "v128",
            ValType::FuncRef => "funcref",
            ValType::ExternRef => "externref",
            _ => return Err(self.throw_type_error(error, site)),
        }))
    }

    fn reflected_list(&self, types: &[ValType], error: &str, site: Site<'_>) -> Result<R, Error> {
        self.wasm_charge(types.len() as u64, site)?;
        self.array(
            types
                .iter()
                .map(|&ty| self.reflected_name(ty, error, site))
                .collect::<Result<_, _>>()?,
        )
    }

    fn reflected_resource(
        &self,
        resource: Resource,
        min: u32,
        max: Option<u64>,
        wide: bool,
        error: &str,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let result = self.realm().create(None)?;
        if let Some(max) = max {
            self.wasm_define(&result, "maximum", &address_value(max, wide))?;
        }
        self.wasm_define(&result, "minimum", &address_value(min.into(), wide))?;
        match resource {
            Resource::Memory(shared) => {
                self.wasm_define(&result, "shared", &Word::from_bool(shared).into())?
            }
            Resource::Table(ty) => {
                self.wasm_define(&result, "element", &self.reflected_name(ty, error, site)?)?
            }
        }
        self.wasm_define(
            &result,
            "address",
            &R::text(if wide { "i64" } else { "i32" }),
        )?;
        Ok(result)
    }

    fn reflected_global(
        &self,
        mutable: bool,
        ty: ValType,
        error: &str,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let result = self.realm().create(None)?;
        self.wasm_define(&result, "mutable", &Word::from_bool(mutable).into())?;
        self.wasm_define(&result, "value", &self.reflected_name(ty, error, site)?)?;
        Ok(result)
    }

    pub(super) fn wasm_module_type(
        &self,
        item: &R,
        parsed: &wasm_module::Module<'_>,
        desc: ImportDesc,
        import: bool,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let error = if import {
            "WebAssembly.Module.imports unable to produce import descriptors for the given module"
        } else {
            "WebAssembly.Module.exports unable to produce export descriptors for the given module"
        };
        let limits = |resource, l: wasm_module::Limits| {
            self.reflected_resource(
                resource,
                l.initial,
                l.maximum.map(u64::from),
                l.is_64,
                error,
                site,
            )
        };
        let ty = match desc {
            ImportDesc::Func(index) => {
                let signature = parsed
                    .type_signatures
                    .get(index as usize)
                    .ok_or(Error::Heap)?;
                let result = self.realm().create(None)?;
                self.wasm_define(
                    &result,
                    "parameters",
                    &self.reflected_list(&signature.params, error, site)?,
                )?;
                self.wasm_define(
                    &result,
                    "results",
                    &self.reflected_list(&signature.results, error, site)?,
                )?;
                result
            }
            ImportDesc::Table(t) => limits(Resource::Table(t.element_type), t.limits)?,
            ImportDesc::Memory(m) => limits(Resource::Memory(m.shared), m)?,
            ImportDesc::Global(g) => self.reflected_global(g.mutable, g.precise, error, site)?,
            ImportDesc::Tag(_) => return Ok(()),
        };
        self.wasm_define(item, "type", &ty)
    }

    pub(super) fn wasm_type_descriptor(
        &self,
        kind: WasmFunction,
        this: &R,
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_not_constructor(construct, site)?;
        let receiver = this.object().ok();
        match kind {
            WasmFunction::MemoryType => {
                let data = receiver
                    .and_then(ObjectRef::wasm_memory_data)
                    .ok_or_else(|| self.throw_type_error(NOT_A_MEMORY, site))?;
                let m = &data.memory;
                self.reflected_resource(
                    Resource::Memory(m.is_shared()),
                    m.pages(),
                    m.reflected_maximum.or_else(|| m.maximum().map(u64::from)),
                    m.is_64,
                    NOT_A_MEMORY,
                    site,
                )
            }
            WasmFunction::TableType => {
                let data = receiver
                    .and_then(ObjectRef::wasm_table_data)
                    .ok_or_else(|| self.throw_type_error(table::NOT_A_TABLE, site))?;
                let t = &data.table;
                let error = "WebAssembly.Table.prototype.type unable to produce type descriptor for the given table";
                if !t.nullable() || t.contract().is_some() {
                    return Err(self.throw_type_error(error, site));
                }
                let ty = t
                    .exact()
                    .unwrap_or_else(|| ValType::from_value(ValueType::Ref(t.element())));
                self.reflected_resource(
                    Resource::Table(ty),
                    t.len(),
                    t.reflected_maximum.or_else(|| t.maximum().map(u64::from)),
                    t.is_64,
                    error,
                    site,
                )
            }
            WasmFunction::GlobalType => {
                let data = receiver
                    .and_then(ObjectRef::wasm_global_data)
                    .ok_or_else(|| self.throw_type_error(NOT_A_GLOBAL, site))?;
                let g = &data.global;
                let ty = if g.is_vector() {
                    ValType::V128
                } else {
                    g.exact().unwrap_or_else(|| ValType::from_value(g.ty()))
                };
                self.reflected_global(g.is_mutable(), ty, "WebAssembly.Global.prototype.type unable to produce type descriptor for the given global", site)
            }
            WasmFunction::TagType => {
                let tag = receiver.and_then(ObjectRef::tag).ok_or_else(|| {
                    self.throw_type_error(
                        "WebAssembly.Tag operation called on non-Tag object",
                        site,
                    )
                })?;
                let result = self.realm().create(None)?;
                self.wasm_define(&result, "parameters", &self.reflected_list(&tag.declared, "WebAssembly.Tag.prototype.type unable to produce type descriptor for the given tag", site)?)?;
                Ok(result)
            }
            _ => Err(Error::Heap),
        }
    }
}
