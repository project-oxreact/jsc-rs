// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp (ArrayPatternNode,
// ObjectPatternNode and assignDefaultValueIfUndefined) and BytecodeGenerator.cpp
// (emitRequireObjectCoercibleForDestructuring). See WEBKIT-LICENSES and
// ../interpreter/COPYING.LIB.

use super::*;
use parser::{BindingElement, BindingPattern, ObjectBinding, ObjectKey, PatternDeclaration};

// Only for hoisting and slot reservation. Preserve top-level initializers
// for direct const functions in a mixed list. Defaults on nested bindings
// are conditional expressions, never statically bound functions.
pub(super) fn declarations(pattern: &PatternDeclaration) -> Declaration {
    let mut bindings = Vec::new();
    for element in &pattern.bindings {
        let mut names = Vec::new();
        element.names(&mut names);
        let init = match element.pattern {
            BindingPattern::Identifier(_) => element.init,
            _ if pattern.kind == DeclKind::Var => element.init,
            _ => None,
        };
        bindings.extend(names.into_iter().map(|(name, span)| parser::Binding {
            name: name.into(),
            init,
            span,
        }));
    }
    Declaration {
        kind: pattern.kind,
        bindings,
    }
}

impl Compiler<'_> {
    pub(super) fn pattern_declaration(
        &mut self,
        p: &Program,
        decl: &PatternDeclaration,
        depth: u16,
    ) -> Result<()> {
        for element in &decl.bindings {
            if let BindingPattern::Identifier(name) = &element.pattern {
                self.declarator(
                    p,
                    decl.kind,
                    name,
                    element.span.start.offset,
                    element.init,
                    depth,
                )?;
            } else {
                let init = element.init.expect("pattern declarator has an initializer");
                let value = self.expr(p, init, depth)?;
                self.bind_pattern(p, decl.kind, element, value, depth)?;
            }
        }
        Ok(())
    }

    // Values with defaults must be in writable temporaries. An initializer
    // runs only for undefined, before the destination leaves its TDZ.
    pub(super) fn bind_element(
        &mut self,
        p: &Program,
        kind: DeclKind,
        element: &BindingElement,
        value: i32,
        depth: u16,
    ) -> Result<()> {
        if let Some(id) = element.init {
            let skip = self.out.new_label();
            let undefined = self.constant(Word::UNDEFINED)?;
            self.out.branch(
                opcode("op_jnstricteq"),
                &[Register(value), Register(undefined)],
                skip,
            )?;
            let fallback = match &element.pattern {
                BindingPattern::Identifier(name) => {
                    self.expr_with_name(p, id, depth, InferredName::Binding(name))?
                }
                _ => self.expr(p, id, depth)?,
            };
            self.mov(value, fallback)?;
            self.out.bind(skip)?;
        }
        self.bind_pattern(p, kind, element, value, depth)
    }

    pub(super) fn bind_pattern(
        &mut self,
        p: &Program,
        kind: DeclKind,
        element: &BindingElement,
        value: i32,
        depth: u16,
    ) -> Result<()> {
        if depth > 96 {
            return Err(Error::Limit);
        }
        match &element.pattern {
            BindingPattern::Identifier(name) => {
                self.initialize_name(kind, name, element.span.start.offset, value)
            }
            BindingPattern::Array(items) => self.array_pattern(p, kind, items, value, depth + 1),
            BindingPattern::Object(props) => self.object_pattern(p, kind, props, value, depth + 1),
        }
    }

    fn array_pattern(
        &mut self,
        p: &Program,
        kind: DeclKind,
        items: &[Option<BindingElement>],
        source: i32,
        depth: u16,
    ) -> Result<()> {
        let iter = self.open_iterator(source, false)?;
        let no = self.constant(Word::FALSE)?;
        self.mov(iter.done, no)?;
        for element in items {
            if let Some(rest) = element
                && rest.rest
            {
                let array = self.pattern_rest(&iter, false)?;
                self.bind_element(p, kind, rest, array, depth)?;
                break;
            }
            self.pattern_step(&iter, false)?;
            if let Some(element) = element {
                let guard = self.protect_iterator(None)?;
                self.bind_element(p, kind, element, iter.item, depth)?;
                let next = self.out.new_label();
                self.finish_iterator(guard, &iter, next)?;
                self.out.bind(next)?;
            }
        }
        self.pattern_close(&iter)
    }

    fn pattern_next(&mut self, iter: &enumeration::IteratorRegs, guarded: bool) -> Result<()> {
        if !guarded {
            return self.iterator_next(iter);
        }
        // Pinned op_iterator_next commits done before reading the result
        // value. A throw from next or done sees the initial true flag.
        // Intrinsic cursor reads have no separate result getter, so an
        // exception there is still a failure of next itself.
        let yes = self.constant(Word::TRUE)?;
        self.mov(iter.done, yes)?;
        self.emit(
            "op_is_undefined_or_null",
            &[Register(iter.script), Register(iter.cursor_mode)],
        )?;
        self.iterator_next(iter)?;
        self.mov(iter.script, yes)
    }

    pub(super) fn pattern_rest(
        &mut self,
        iter: &enumeration::IteratorRegs,
        guarded: bool,
    ) -> Result<i32> {
        let array = self.local()?;
        let zero = self.constant(Word::from_i32(0))?;
        self.emit("op_new_array_with_size", &[Register(array), Register(zero)])?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let stop = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], stop)?;
        self.out.bind(step)?;
        self.pattern_next(iter, guarded)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], stop)?;
        // Even holes materialize as own data properties.
        self.set_member((array, index), iter.item, true)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(stop)?;
        Ok(array)
    }

    pub(super) fn pattern_step(
        &mut self,
        iter: &enumeration::IteratorRegs,
        guarded: bool,
    ) -> Result<()> {
        let undefined = self.constant(Word::UNDEFINED)?;
        // Exhaustion is sticky even when a default extends the array.
        // A hole, on the other hand, is a successful step.
        let exhausted = self.out.new_label();
        let ready = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], exhausted)?;
        // Pinned JSC emits IteratorNext, including the value read,
        // for both an elision and an element.
        self.pattern_next(iter, guarded)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(iter.done)], ready)?;
        self.out.bind(exhausted)?;
        self.mov(iter.item, undefined)?;
        self.out.bind(ready)?;
        Ok(())
    }

    pub(super) fn pattern_close(&mut self, iter: &enumeration::IteratorRegs) -> Result<()> {
        let closed = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(iter.script)], closed)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], closed)?;
        self.close_iterator(iter.state, (0, 0))?;
        self.out.bind(closed)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.mov(iter.state, undefined)
    }

    fn object_pattern(
        &mut self,
        p: &Program,
        kind: DeclKind,
        props: &[ObjectBinding],
        source: i32,
        depth: u16,
    ) -> Result<()> {
        let first = props.first().and_then(|prop| match &prop.key {
            Some(ObjectKey::Named(name)) => String::from_utf16(name).ok(),
            Some(ObjectKey::Numeric(id)) => match p.expr(*id).kind {
                ExprKind::Number(n) => {
                    Some(RuntimeValue::from(Word::from_number_purified(n)).to_string())
                }
                _ => None,
            },
            None if !prop.value.rest => match &prop.value.pattern {
                BindingPattern::Identifier(name) => Some(name.clone()),
                _ => None,
            },
            _ => None,
        });
        self.require_destructurable(source, first)?;
        let mut excluded = Vec::new();
        for prop in props {
            if prop.value.rest {
                let object = self.object_rest(source, &excluded)?;
                self.bind_element(p, kind, &prop.value, object, depth)?;
                break;
            }
            let key = match &prop.key {
                None => {
                    let BindingPattern::Identifier(name) = &prop.value.pattern else {
                        unreachable!("shorthand binding")
                    };
                    self.constant(RuntimeValue::text(name))?
                }
                Some(ObjectKey::Named(name)) => {
                    self.constant(RuntimeValue::String(name.as_slice().into()))?
                }
                Some(ObjectKey::Numeric(id) | ObjectKey::Computed(id)) => {
                    let raw = self.expr(p, *id, depth)?;
                    let key = self.local()?;
                    self.emit("op_to_property_key", &[Register(key), Register(raw)])?;
                    key
                }
            };
            let value = self.get_member((source, key))?;
            excluded.push(key);
            self.bind_element(p, kind, &prop.value, value, depth)?;
        }
        Ok(())
    }

    pub(super) fn require_destructurable(
        &mut self,
        source: i32,
        first: Option<String>,
    ) -> Result<()> {
        // Even {} and rest-only patterns must check before any key expression.
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jnundefined_or_null"), &[Register(source)], valid)?;
        if let Some(name) = first {
            self.throw_error(
                "TypeError",
                &format!("Cannot destructure property '{name}' from null or undefined value"),
            )?;
        } else {
            self.throw_error("TypeError", "Cannot destructure null or undefined value")?;
        }
        self.out.bind(valid)?;
        Ok(())
    }

    // CopyDataProperties over the VM's enumerable string keys. Snapshot
    // after earlier defaults and computed keys, filter inherited names,
    // and define directly so an own "__proto__" never invokes the setter.
    fn object_rest(&mut self, source: i32, excluded: &[i32]) -> Result<i32> {
        let dst = self.local()?;
        self.emit("op_new_object", &[Register(dst), Unsigned(0)])?;
        let keys = self.open_keys(source)?;
        let step = self.out.new_label();
        let stop = self.out.new_label();
        self.out.bind(step)?;
        self.next_key(&keys, stop)?;
        let own = self.is_own_key(&keys)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(own)], step)?;
        for &key in excluded {
            self.out.branch(
                opcode("op_jstricteq"),
                &[Register(keys.key), Register(key)],
                step,
            )?;
        }
        let value = self.get_member((source, keys.key))?;
        self.set_member((dst, keys.key), value, true)?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(stop)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.mov(keys.state, undefined)?;
        Ok(dst)
    }
}
