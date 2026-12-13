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
            self.delete_member(p, inner, depth, p.operation_span(inner))?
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

    pub(super) fn delete_member(
        &mut self,
        p: &Program,
        id: ExprId,
        depth: u16,
        span: (usize, usize),
    ) -> Result<i32> {
        let (base, key) = self.member(p, id, depth)?;
        let key = if matches!(
            p.expr(id).kind,
            ExprKind::Member {
                property: Property::Computed(_),
                ..
            }
        ) {
            self.computed_member_key(base, key, span)?
        } else {
            key
        };
        let dst = self.local()?;
        self.expression_spans.insert(self.out.position(), span);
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
            Property::Private(name) => self.identifier(name, p.expr(id).span.start.offset)?,
        };
        Ok((base, key))
    }

    /// `ToPropertyKey` for a computed member reference. A nullish base
    /// rejects the reference before the key conversion hooks run.
    pub(super) fn computed_member_key(
        &mut self,
        base: i32,
        key: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        if key >= FIRST_CONSTANT_REGISTER {
            return Ok(key);
        }
        let result = self.snapshot(key)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(base)], done)?;
        let primitive = self.primitive(key, call, conversion::Hint::KeyTag)?;
        let converted = self.property_key(primitive)?;
        self.mov(result, converted)?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn read_member(&mut self, p: &Program, id: ExprId, pair: (i32, i32)) -> Result<i32> {
        let expr = p.expr(id);
        if let ExprKind::Member {
            property: Property::Private(name),
            ..
        } = &expr.kind
        {
            return self.get_private(name, pair, (expr.span.start.offset, expr.span.end.offset));
        }
        let previous = self.mark_location(expr.divot);
        let span = p.operation_span(id);
        let value = if matches!(
            expr.kind,
            ExprKind::Member {
                property: Property::Computed(_),
                ..
            }
        ) {
            let (base, key) = pair;
            let key = self.computed_member_key(
                base,
                key,
                (expr.span.start.offset, expr.span.end.offset),
            )?;
            self.expression_spans.insert(self.out.position(), span);
            self.get_member((base, key))
        } else {
            self.expression_spans.insert(self.out.position(), span);
            self.get_member(pair)
        };
        self.mark_location(previous);
        value
    }

    pub(super) fn put_private(&mut self, base: i32, key: i32, value: i32, kind: u32) -> Result<()> {
        self.emit(
            "op_put_private_name",
            &[
                Register(base),
                Register(key),
                Register(value),
                Unsigned(kind),
            ],
        )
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

    /// `ToPropertyKey` with observable object conversion. `ToPrimitive` uses
    /// the string hint and may run `Symbol.toPrimitive`, `toString` or
    /// `valueOf`; the resulting primitive keeps a symbol identity.
    pub(super) fn property_key_with_hooks(
        &mut self,
        raw: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let primitive = self.primitive(raw, call, super::conversion::Hint::PropertyKey)?;
        self.property_key(primitive)
    }

    /// A class element key. Computed keys use observable `ToPropertyKey`, so
    /// script `toString`, `valueOf` and `Symbol.toPrimitive` hooks run while
    /// the class definition is evaluated.
    pub(super) fn class_key(&mut self, p: &Program, key: &ObjectKey, depth: u16) -> Result<i32> {
        match key {
            ObjectKey::Named(name) => self.constant(RuntimeValue::String(name.as_slice().into())),
            ObjectKey::Numeric(id) => self.expr(p, *id, depth),
            ObjectKey::Computed(id) => {
                let raw = self.expr(p, *id, depth)?;
                let span = p.expr(*id).span;
                self.property_key_with_hooks(raw, (span.start.offset, span.end.offset))
            }
        }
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

    // Define each half in source order. Even a computed key can update a
    // pair or replace an earlier data property.
    pub(super) fn put_accessor(
        &mut self,
        owner: i32,
        key: i32,
        function: i32,
        kind: MethodKind,
        attributes: u32,
    ) -> Result<()> {
        let op = match kind {
            MethodKind::Getter => "op_put_getter_by_val",
            MethodKind::Setter => "op_put_setter_by_val",
            MethodKind::Ordinary => unreachable!(),
        };
        self.emit(
            op,
            &[
                Register(owner),
                Register(key),
                Unsigned(attributes),
                Register(function),
            ],
        )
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
                            // JSC's bound name uses the static method name.
                            // A computed method has no such name.
                            let named = !matches!(key, ObjectKey::Computed(_));
                            let key = self.literal_key(p, key, depth)?;
                            // Only the method body sees its home. Copy the
                            // literal into a captured slot so loop re-entry
                            // cannot retarget an earlier method's super.
                            let needs_home =
                                self.argument_references.functions[function.0].uses_super;
                            if needs_home {
                                self.scopes.push(Scope::new());
                                if !self.controls.is_empty() {
                                    self.fresh_environment()?;
                                }
                                let home = self.snapshot(dst)?;
                                self.scopes.last_mut().unwrap().insert(
                                    "object.home".into(),
                                    Entry::local(self.level, home, false),
                                );
                            }
                            let index = self.direct_function(p, *function, None, depth)?;
                            if needs_home {
                                self.leave_scope();
                            }
                            let value = self.function_value(index, false)?;
                            if (named && *kind == MethodKind::Ordinary)
                                || p.function(*function).is_generator
                            {
                                self.emit(
                                    "op_set_function_name",
                                    &[Register(value), Register(key)],
                                )?;
                            }
                            if *kind != MethodKind::Ordinary {
                                self.put_accessor(
                                    dst,
                                    key,
                                    value,
                                    *kind,
                                    interpreter::ACCESSOR_ATTRIBUTE,
                                )?;
                                continue;
                            }
                            (key, value)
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
                            self.object_spread(dst, source, (span.start.offset, span.end.offset))?;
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
