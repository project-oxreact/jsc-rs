// SPDX-License-Identifier: BSD-3-Clause
//! Property references retain both operands across evaluation of the RHS.

use super::*;
use crate::parser::{MethodKind, ObjectKey, ObjectProperty, Property};

impl Compiler<'_> {
    pub(super) fn member(
        &mut self,
        p: &Program,
        object: ExprId,
        key: &Property,
        depth: u16,
    ) -> Result<(i32, i32)> {
        let base = self.expr(p, object, depth)?;
        let key = match key {
            Property::Named(key) => self.constant(RuntimeValue::text(key))?,
            Property::Computed(id) => self.expr(p, *id, depth)?,
            Property::Private(_) => {
                return Err(Error::Unsupported {
                    offset: p.expr(object).span.start.offset,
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
                if let ExprKind::Member { object, .. } = p.expr(*id).kind
                    && matches!(&p.expr(object).kind, ExprKind::Identifier(name) if name == "Symbol")
                    && self.binding("Symbol").is_none()
                {
                    return Err(Error::Unsupported {
                        offset: p.expr(*id).span.start.offset,
                        feature: "symbol property key",
                    });
                }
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
                    let value = self.expr(p, *id, depth)?;
                    self.set_member((dst, key), value, true)?;
                }
            }
            ExprKind::ObjectLiteral(items) => {
                for item in items {
                    let (key, value) = match item {
                        ObjectProperty::Data { key, value } => {
                            let key = self.literal_key(p, key, depth)?;
                            (key, self.expr(p, *value, depth)?)
                        }
                        ObjectProperty::Method {
                            key,
                            kind: MethodKind::Ordinary,
                            function,
                        } => {
                            let key = self.literal_key(p, key, depth)?;
                            let index = self.direct_function(p, *function, None, depth)?;
                            (key, self.function_value(index, false)?)
                        }
                        ObjectProperty::Prototype(id) => {
                            let value = self.expr(p, *id, depth)?;
                            let key = self.constant(RuntimeValue::text("__proto__"))?;
                            self.set_member((dst, key), value, false)?;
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
                        ObjectProperty::Method { .. } | ObjectProperty::Spread(_) => {
                            return Err(Error::Unsupported {
                                offset,
                                feature: "object property",
                            });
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
