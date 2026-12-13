// SPDX-License-Identifier: BSD-3-Clause
//! A private member reference resolves its brand and its function in the
//! same lexical class. Only the brand is installed on instances. Functions
//! live in captured slots, so repeated reads preserve function identity.

use super::*;
use parser::{Class, ClassElementKind, ClassKey, MethodKind};

#[derive(Default)]
pub(super) struct Brands {
    pub instance: Option<i32>,
    pub constructor: Option<i32>,
}

#[derive(Clone, Copy, Default)]
pub(super) struct PrivateMember {
    is_static: bool,
    read: Option<MethodKind>,
    setter: bool,
}

// Synthetic names cannot clash with identifiers or with private spellings.
// The declaration determines which halves exist, so a missing accessor
// never falls through to a same-named member of an outer class.
fn function_slot(name: &str, kind: MethodKind) -> String {
    match kind {
        MethodKind::Setter => format!("set.{name}"),
        _ => format!("get.{name}"),
    }
}

impl Compiler<'_> {
    pub(super) fn reserve_private_names(&mut self, class: &Class) -> Result<Brands> {
        let mut brands = Brands::default();
        for element in &class.elements {
            match &element.kind {
                ClassElementKind::Field {
                    key: ClassKey::Private(name),
                    ..
                } => {
                    let identity = self.local()?;
                    self.emit("op_new_object", &[Register(identity), Unsigned(0)])?;
                    self.scopes
                        .last_mut()
                        .unwrap()
                        .insert(name.clone(), Entry::local(self.level, identity, false));
                }
                ClassElementKind::Method {
                    key: ClassKey::Private(name),
                    kind,
                    ..
                } => {
                    let brand = if element.is_static {
                        &mut brands.constructor
                    } else {
                        &mut brands.instance
                    };
                    let brand = match *brand {
                        Some(reg) => reg,
                        None => {
                            let reg = self.local()?;
                            if !element.is_static {
                                self.emit("op_new_object", &[Register(reg), Unsigned(0)])?;
                                self.scopes.last_mut().unwrap().insert(
                                    "class.brand".into(),
                                    Entry::local(self.level, reg, false),
                                );
                            }
                            *brand = Some(reg);
                            reg
                        }
                    };
                    let slot = self.local()?;
                    let scope = self.scopes.last_mut().unwrap();
                    scope.insert(
                        function_slot(name, *kind),
                        Entry::local(self.level, slot, false),
                    );
                    let binding = scope
                        .entry(name.clone())
                        .or_insert_with(|| Entry::local(self.level, brand, false));
                    let member = binding.private_member.get_or_insert_default();
                    member.is_static = element.is_static;
                    if *kind == MethodKind::Setter {
                        member.setter = true;
                    } else {
                        member.read = Some(*kind);
                    }
                }
                _ => {}
            }
        }
        Ok(brands)
    }

    pub(super) fn initialize_private_method(
        &mut self,
        name: &str,
        kind: MethodKind,
        value: i32,
    ) -> Result<()> {
        let Some(Binding::Local { slot, .. }) = self.binding(&function_slot(name, kind)) else {
            unreachable!("private function reserved before compiling the class")
        };
        self.store(slot, value)
    }

    fn private_member(&self, name: &str) -> Option<PrivateMember> {
        self.scopes[self.scope_index(name)?][name].private_member
    }

    pub(super) fn has_private(&mut self, name: &str, base: i32, brand: i32) -> Result<i32> {
        let dst = self.local()?;
        let op = match self.private_member(name) {
            None => "op_has_private_name",
            Some(member) if member.is_static => {
                let valid = self.out.new_label();
                self.emit("op_is_object", &[Register(dst), Register(base)])?;
                self.out
                    .branch(opcode("op_jtrue"), &[Register(dst)], valid)?;
                self.throw_error(
                    "TypeError",
                    "Cannot access static private method or accessor of a non-Object",
                )?;
                self.out.bind(valid)?;
                "op_stricteq"
            }
            Some(_) => "op_has_private_brand",
        };
        self.emit(op, &[Register(dst), Register(base), Register(brand)])?;
        Ok(dst)
    }

    fn check_brand(
        &mut self,
        member: PrivateMember,
        base: i32,
        brand: i32,
        span: (usize, usize),
    ) -> Result<()> {
        if member.is_static {
            let valid = self.out.new_label();
            self.out.branch(
                opcode("op_jstricteq"),
                &[Register(base), Register(brand)],
                valid,
            )?;
            self.throw_error(
                "TypeError",
                "Cannot access static private method or accessor",
            )?;
            self.out.bind(valid)?;
        } else {
            self.expression_spans.insert(self.out.position(), span);
            self.emit("op_check_private_brand", &[Register(base), Register(brand)])?;
        }
        Ok(())
    }

    pub(super) fn get_private(
        &mut self,
        name: &str,
        (base, key): (i32, i32),
        span: (usize, usize),
    ) -> Result<i32> {
        let Some(member) = self.private_member(name) else {
            let dst = self.local()?;
            self.expression_spans.insert(self.out.position(), span);
            self.emit(
                "op_get_private_name",
                &[Register(dst), Register(base), Register(key), Unsigned(0)],
            )?;
            return Ok(dst);
        };
        self.check_brand(member, base, key, span)?;
        let Some(kind) = member.read else {
            self.throw_error("TypeError", "Trying to access an undefined private getter")?;
            return self.constant(Word::UNDEFINED);
        };
        let function = self.identifier(&function_slot(name, kind), span.0)?;
        if kind == MethodKind::Ordinary {
            Ok(function)
        } else {
            self.emit_call_with_receiver(Callee::Register(function), &[], span, false, Some(base))
        }
    }

    pub(super) fn set_private(
        &mut self,
        name: &str,
        (base, key): (i32, i32),
        span: (usize, usize),
        value: i32,
    ) -> Result<()> {
        let Some(member) = self.private_member(name) else {
            self.expression_spans.insert(self.out.position(), span);
            return self.put_private(base, key, value, interpreter::PRIVATE_SET);
        };
        self.check_brand(member, base, key, span)?;
        if !member.setter {
            return self.throw_error("TypeError", "Trying to access an undefined private setter");
        }
        let function = self.identifier(&function_slot(name, MethodKind::Setter), span.0)?;
        self.emit_call_with_receiver(
            Callee::Register(function),
            &[value],
            span,
            false,
            Some(base),
        )?;
        Ok(())
    }
}
