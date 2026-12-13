// SPDX-License-Identifier: BSD-3-Clause
//! Property references retain both operands across evaluation of the RHS.

use super::*;
use crate::parser::{MethodKind, ObjectKey, ObjectProperty, Property};

impl Compiler<'_> {
    // Each optional step skips the entire remaining chain. Nested chains
    // (including those in keys and arguments) have independent exits.
    pub(super) fn optional_chain(
        &mut self,
        p: &Program,
        inner: ExprId,
        depth: u16,
        delete: bool,
    ) -> Result<i32> {
        let short = self.out.new_label();
        let outer = self.optional_target.replace(short);
        let value = if delete && matches!(p.expr(inner).kind, ExprKind::Member { .. }) {
            self.delete_member(p, inner, depth)?
        } else {
            let value = self.expr(p, inner, depth)?;
            if delete {
                self.constant(Word::TRUE)?
            } else {
                value
            }
        };
        self.optional_target = outer;
        let result = self.snapshot(value)?;
        let end = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], end)?;
        self.out.bind(short)?;
        let fallback = self.constant(if delete { Word::TRUE } else { Word::UNDEFINED })?;
        self.mov(result, fallback)?;
        self.out.bind(end)?;
        Ok(result)
    }

    pub(super) fn guard_nullish(&mut self, value: i32) -> Result<()> {
        let target = self.optional_target.expect("optional step inside a chain");
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(value)], target)?;
        Ok(())
    }

    pub(super) fn delete_member(&mut self, p: &Program, id: ExprId, depth: u16) -> Result<i32> {
        let (base, key) = self.member(p, id, depth)?;
        let dst = self.local()?;
        self.emit(
            "op_del_by_val",
            &[
                Register(dst),
                Register(base),
                Register(key),
                Unsigned(u32::from(!self.strict)),
            ],
        )?;
        Ok(dst)
    }

    pub(super) fn member(&mut self, p: &Program, id: ExprId, depth: u16) -> Result<(i32, i32)> {
        let ExprKind::Member {
            object,
            property: key,
            optional,
        } = &p.expr(id).kind
        else {
            unreachable!()
        };
        let base = self.expr(p, *object, depth)?;
        if *optional {
            self.guard_nullish(base)?;
        }
        let key = match key {
            Property::Named(key) => self.constant(RuntimeValue::text(key))?,
            Property::Computed(id) => self.expr(p, *id, depth)?,
            Property::Private(_) => {
                return Err(Error::Unsupported {
                    offset: p.expr(*object).span.start.offset,
                    feature: "private field access",
                });
            }
        };
        Ok((base, key))
    }

    pub(super) fn get_member(&mut self, (base, key): (i32, i32)) -> Result<i32> {
        let dst = self.local()?;
        self.emit(
            "op_get_by_val",
            &[Register(dst), Register(base), Register(key), Unsigned(0)],
        )?;
        Ok(dst)
    }

    pub(super) fn set_member(
        &mut self,
        (base, key): (i32, i32),
        value: i32,
        direct: bool,
    ) -> Result<()> {
        // Strict is zero in WebKit runtime/ECMAMode.h. See WEBKIT-LICENSES.
        let op = if direct {
            "op_put_by_val_direct"
        } else {
            "op_put_by_val"
        };
        self.emit(
            op,
            &[
                Register(base),
                Register(key),
                Register(value),
                Unsigned(u32::from(!self.strict)),
            ],
        )
    }

    pub(super) fn property_key(&mut self, raw: i32) -> Result<i32> {
        let dst = self.local()?;
        self.emit("op_to_property_key", &[Register(dst), Register(raw)])?;
        Ok(dst)
    }

    pub(super) fn literal_key(&mut self, p: &Program, key: &ObjectKey, depth: u16) -> Result<i32> {
        match key {
            ObjectKey::Named(name) => self.constant(RuntimeValue::String(name.as_slice().into())),
            ObjectKey::Numeric(id) => self.expr(p, *id, depth),
            ObjectKey::Computed(id) => {
                let raw = self.expr(p, *id, depth)?;
                self.property_key(raw)
            }
        }
    }

    pub(super) fn literal(&mut self, p: &Program, e: &parser::Expr, depth: u16) -> Result<i32> {
        let offset = e.span.start.offset;
        if let ExprKind::Array(items) = &e.kind {
            if spread::contains(p, items.iter().flatten()) {
                let elisions = items.iter().any(Option::is_none);
                return self.spread_list(
                    p,
                    items.iter().copied(),
                    depth,
                    spread::List::Array { elisions },
                );
            }
            let dst = self.local()?;
            let len = self.constant(Word::from_u32(
                items.len().try_into().map_err(|_| Error::Limit)?,
            ))?;
            self.emit("op_new_array_with_size", &[Register(dst), Register(len)])?;
            for (i, item) in items.iter().enumerate() {
                if let Some(id) = item {
                    let value = self.expr(p, *id, depth)?;
                    let key = self.constant(Word::from_u32(i as u32))?;
                    self.set_member((dst, key), value, true)?;
                }
            }
            return Ok(dst);
        }
        let dst = self.local()?;
        self.emit("op_new_object", &[Register(dst), Unsigned(0)])?;
        match &e.kind {
            ExprKind::Object(items) => {
                for (name, id) in items {
                    let key = self.constant(RuntimeValue::String(name.as_slice().into()))?;
                    let value = self.expr_with_name(p, *id, depth, InferredName::Property(key))?;
                    self.set_member((dst, key), value, true)?;
                }
            }
            ExprKind::ObjectLiteral(items) => {
                for item in items {
                    let (key, value) = match item {
                        ObjectProperty::Data { key, value } => {
                            let reg = self.literal_key(p, key, depth)?;
                            let name = InferredName::property(key, reg);
                            (reg, self.expr_with_name(p, *value, depth, name)?)
                        }
                        ObjectProperty::Method {
                            key,
                            kind,
                            function,
                        } => {
                            let key = self.literal_key(p, key, depth)?;
                            let index = self.direct_function(p, *function, None, depth)?;
                            let value = self.function_value(index, false)?;
                            let op = match kind {
                                MethodKind::Ordinary => {
                                    self.set_member((dst, key), value, true)?;
                                    continue;
                                }
                                MethodKind::Getter => "op_put_getter_by_val",
                                MethodKind::Setter => "op_put_setter_by_val",
                            };
                            // Define each half in source order. Even a computed
                            // key can update a pair or replace a data property.
                            self.emit(
                                op,
                                &[
                                    Register(dst),
                                    Register(key),
                                    Unsigned(interpreter::ACCESSOR_ATTRIBUTE),
                                    Register(value),
                                ],
                            )?;
                            continue;
                        }
                        ObjectProperty::Prototype(id) => {
                            let value = self.expr(p, *id, depth)?;
                            // Prototype syntax changes the link even when an
                            // earlier property defines its own __proto__ setter.
                            self.emit_call(
                                Callee::Host(Host::LiteralPrototype),
                                &[dst, value],
                                (offset, e.span.end.offset),
                                false,
                            )?;
                            continue;
                        }
                        ObjectProperty::Shorthand(id) => {
                            let ExprKind::Identifier(name) = &p.expr(*id).kind else {
                                unreachable!()
                            };
                            (
                                self.constant(RuntimeValue::text(name))?,
                                self.expr(p, *id, depth)?,
                            )
                        }
                        ObjectProperty::Spread(id) => {
                            let source = self.expr(p, *id, depth)?;
                            let span = p.expr(*id).span;
                            self.emit_call(
                                Callee::Host(Host::CopyDataProperties),
                                &[dst, source],
                                (span.start.offset, span.end.offset),
                                false,
                            )?;
                            continue;
                        }
                    };
                    self.set_member((dst, key), value, true)?;
                }
            }
            _ => unreachable!(),
        }
        Ok(dst)
    }
}
