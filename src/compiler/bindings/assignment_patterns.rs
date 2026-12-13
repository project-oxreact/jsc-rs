// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Evaluation order adapted from WebKit
// Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp (ArrayPatternNode,
// ObjectPatternNode and AssignmentElementNode). See ../WEBKIT-LICENSES
// and ../../interpreter/COPYING.LIB.

use super::*;
use parser::{ObjectKey, ObjectProperty};

// Function declarations targeted by a pattern need mutable slots. A
// write to an unresolved name can also introduce a sloppy global that
// other expressions must find. Member bases and keys are reads only.
pub(in crate::compiler) fn pattern_writes(p: &Program) -> std::collections::HashSet<&str> {
    let mut names = std::collections::HashSet::new();
    let mut pending = Vec::new();
    for expr in &p.expressions {
        if let ExprKind::Assignment { target, .. } = expr.kind
            && p.expr(target).kind.is_pattern()
        {
            pending.push(target);
        }
    }
    for stmt in &p.statements {
        if let StmtKind::ForIn { left, .. }
        | StmtKind::ForOf { left, .. }
        | StmtKind::ForAwaitOf { left, .. } = &stmt.kind
            && let ForInit::Expression(id) = left
            && p.expr(*id).kind.is_pattern()
        {
            pending.push(*id);
        }
    }
    while let Some(id) = pending.pop() {
        match &p.expr(id).kind {
            ExprKind::Identifier(name) => {
                names.insert(name.as_str());
            }
            ExprKind::Spread(target) => pending.push(*target),
            ExprKind::Assignment { target, .. } => {
                // A nested default with a pattern on its left already
                // contributed that pattern in the expression scan.
                if !p.expr(*target).kind.is_pattern() {
                    pending.push(*target);
                }
            }
            ExprKind::Array(items) => pending.extend(items.iter().flatten()),
            ExprKind::Object(props) => pending.extend(props.iter().map(|(_, id)| *id)),
            ExprKind::ObjectLiteral(props) => {
                for prop in props {
                    match *prop {
                        ObjectProperty::Shorthand(id)
                        | ObjectProperty::Spread(id)
                        | ObjectProperty::Prototype(id)
                        | ObjectProperty::Data { value: id, .. } => pending.push(id),
                        ObjectProperty::Method { .. } => unreachable!("validated pattern"),
                    }
                }
            }
            _ => {}
        }
    }
    names
}

// Resolve a simple reference before taking the next item. A nested
// pattern starts only once its input (including any default) is ready.
enum Destination<'p> {
    Reference(Target<'p>),
    Nested(ExprId),
}

impl Compiler<'_> {
    fn destination<'p>(
        &mut self,
        p: &'p Program,
        id: ExprId,
        depth: u16,
    ) -> Result<Destination<'p>> {
        if let ExprKind::Identifier(name) = &p.expr(id).kind {
            // Resolve names at PutValue. An initializer can introduce a
            // closer binding through direct eval before the write.
            Ok(Destination::Reference(Target::Name(
                name,
                p.expr(id).span.start.offset,
            )))
        } else if p.expr(id).kind.is_pattern() {
            Ok(Destination::Nested(id))
        } else {
            Ok(Destination::Reference(self.target(p, id, depth)?))
        }
    }

    fn put_element(
        &mut self,
        p: &Program,
        destination: Destination<'_>,
        init: Option<ExprId>,
        value: i32,
        depth: u16,
    ) -> Result<()> {
        if let Some(id) = init {
            let ready = self.out.new_label();
            let undefined = self.constant(Word::UNDEFINED)?;
            self.out.branch(
                opcode("op_jnstricteq"),
                &[Register(value), Register(undefined)],
                ready,
            )?;
            let fallback = match destination {
                Destination::Reference(Target::Name(name, _)) => {
                    if let ExprKind::Function(function) | ExprKind::Arrow { function, .. } =
                        p.expr(id).kind
                    {
                        let index = self.direct_function(p, function, None, depth + 1)?;
                        let name = p.function(function).name.as_deref().unwrap_or(name);
                        let key = self.constant(RuntimeValue::text(name))?;
                        self.named_function(p, Some(function), index, key)?
                    } else {
                        self.expr_with_name(p, id, depth, InferredName::Binding(name))?
                    }
                }
                _ => self.expr(p, id, depth)?,
            };
            self.mov(value, fallback)?;
            self.out.bind(ready)?;
        }
        let mut target = match destination {
            Destination::Nested(id) => return self.assign_pattern(p, id, value, depth),
            Destination::Reference(target) => target,
        };
        match target {
            Target::Name(name, _) => {
                // A pattern assigns, it never initializes a lexical slot.
                // Check readiness at PutValue, after the getter and default.
                if self.dynamic_name(name) {
                    let object = self.resolve_object(name)?;
                    return self.write_object_name(name, object, value);
                }
                let binding = self.resolve(name)?;
                if self.is_private_function(name) && !self.strict {
                    return Ok(());
                }
                if matches!(binding, Some(Binding::Function(_)))
                    || self.is_private_function(name)
                    || (binding.is_none() && matches!(name, "undefined" | "NaN" | "Infinity"))
                {
                    if !self.strict && binding.is_none() {
                        return Ok(());
                    }
                    return self
                        .throw_error("TypeError", "Attempted to assign to readonly property.");
                }
                if binding.is_none() && self.strict && !self.host_global(name) {
                    return self
                        .throw_error("ReferenceError", &format!("Can't find variable: {name}"));
                }
            }
            Target::Member((base, key)) => {
                // Only the key expression is evaluated when the reference
                // is formed. ToPropertyKey can run script at store time.
                let key = self.primitive(key, (0, 0), conversion::Hint::Specifier)?;
                target = Target::Member((base, key));
            }
            _ => {}
        }
        self.write_target(target, value)
    }

    pub(super) fn assign_pattern(
        &mut self,
        p: &Program,
        id: ExprId,
        source: i32,
        depth: u16,
    ) -> Result<()> {
        if depth > 96 {
            return Err(Error::Limit);
        }
        let depth = depth + 1;
        match &p.expr(id).kind {
            ExprKind::Array(items) => self.assign_array(p, items, source, depth),
            ExprKind::Object(properties) => {
                self.require_destructurable(
                    source,
                    properties
                        .first()
                        .and_then(|(name, _)| String::from_utf16(name).ok()),
                )?;
                for (name, element) in properties {
                    let key = self.constant(RuntimeValue::String(name.as_slice().into()))?;
                    self.assign_property(p, source, key, *element, depth)?;
                }
                Ok(())
            }
            ExprKind::ObjectLiteral(properties) => self.assign_object(p, properties, source, depth),
            _ => unreachable!("validated assignment pattern"),
        }
    }

    // Pinned ArrayPatternNode omits its exception handler when every
    // destination is a writable, initialized local and every default is
    // nonthrowing. This is observable if the result's value getter throws.
    fn assignment_can_throw(&self, p: &Program, id: ExprId) -> bool {
        let (target, init) = match p.expr(id).kind {
            ExprKind::Spread(target) => (target, None),
            _ => p.assignment_element(id),
        };
        let local = |name: &str, write: bool| {
            self.scope_index(name).is_some_and(|index| {
                let entry = self.scopes[index][name];
                index != 0
                    && entry.ready.is_none()
                    && matches!(entry.binding, Binding::Local { mutable, .. } if !write || mutable)
            })
        };
        if !matches!(&p.expr(target).kind, ExprKind::Identifier(name) if local(name, true)) {
            return true;
        }
        init.is_some_and(|id| match &p.expr(id).kind {
            ExprKind::Null
            | ExprKind::Bool(_)
            | ExprKind::Number(_)
            | ExprKind::String(_)
            | ExprKind::BigInt { .. } => false,
            ExprKind::Identifier(name) => !local(name, false),
            _ => true,
        })
    }

    fn assign_array(
        &mut self,
        p: &Program,
        items: &[Option<ExprId>],
        source: i32,
        depth: u16,
    ) -> Result<()> {
        let iter = self.open_iterator(source, false)?;
        let no = self.constant(Word::FALSE)?;
        self.mov(iter.done, no)?;
        let guarded = items
            .iter()
            .flatten()
            .any(|&id| self.assignment_can_throw(p, id));
        let guard = guarded.then(|| self.protect_iterator(None)).transpose()?;
        for &element in items {
            let prepared = if let Some(id) = element {
                if let ExprKind::Spread(target) = p.expr(id).kind {
                    let destination = self.destination(p, target, depth)?;
                    let array = self.pattern_rest(&iter, guarded)?;
                    // Rest exhausted the iterator, even if its store fails.
                    self.put_element(p, destination, None, array, depth)?;
                    break;
                }
                let (target, init) = p.assignment_element(id);
                Some((self.destination(p, target, depth)?, init))
            } else {
                None
            };
            self.pattern_step(&iter, guarded)?;
            if let Some((destination, init)) = prepared {
                self.put_element(p, destination, init, iter.item, depth)?;
            }
        }
        if let Some(guard) = guard {
            let normal = self.out.new_label();
            self.finish_iterator(guard, &iter, normal)?;
            self.out.bind(normal)?;
        }
        self.pattern_close(&iter)
    }

    fn assign_property(
        &mut self,
        p: &Program,
        source: i32,
        key: i32,
        element: ExprId,
        depth: u16,
    ) -> Result<()> {
        let (target, init) = p.assignment_element(element);
        let destination = self.destination(p, target, depth)?;
        let value = self.get_member((source, key))?;
        self.put_element(p, destination, init, value, depth)
    }

    fn assign_object(
        &mut self,
        p: &Program,
        properties: &[ObjectProperty],
        source: i32,
        depth: u16,
    ) -> Result<()> {
        use ObjectProperty::*;
        let first = properties.first().and_then(|prop| match prop {
            Data {
                key: ObjectKey::Named(name),
                ..
            } => String::from_utf16(name).ok(),
            Data {
                key: ObjectKey::Numeric(id),
                ..
            } => match p.expr(*id).kind {
                ExprKind::Number(n) => {
                    Some(RuntimeValue::from(Word::from_number_purified(n)).to_string())
                }
                _ => None,
            },
            Shorthand(id) => match &p.expr(*id).kind {
                ExprKind::Identifier(name) => Some(name.clone()),
                _ => None,
            },
            Prototype(_) => Some("__proto__".into()),
            _ => None,
        });
        self.require_destructurable(source, first)?;
        let mut excluded = Vec::new();
        for property in properties {
            let (key, element) = match *property {
                Data { ref key, value } => {
                    let key = match key {
                        ObjectKey::Named(name) => {
                            self.constant(RuntimeValue::String(name.as_slice().into()))?
                        }
                        ObjectKey::Computed(id) | ObjectKey::Numeric(id) => {
                            let raw = self.expr(p, *id, depth)?;
                            let key = self.primitive(raw, (0, 0), conversion::Hint::Specifier)?;
                            self.property_key(key)?
                        }
                    };
                    (key, value)
                }
                Prototype(value) => (self.constant(RuntimeValue::text("__proto__"))?, value),
                Shorthand(id) => {
                    let ExprKind::Identifier(name) = &p.expr(id).kind else {
                        unreachable!()
                    };
                    (self.constant(RuntimeValue::text(name))?, id)
                }
                Spread(target) => {
                    let destination = self.destination(p, target, depth)?;
                    let rest = self.local()?;
                    self.emit("op_new_object", &[Register(rest), Unsigned(0)])?;
                    self.copy_data_properties(rest, source, &excluded, (0, 0))?;
                    return self.put_element(p, destination, None, rest, depth);
                }
                Method { .. } => unreachable!("method in validated pattern"),
            };
            self.assign_property(p, source, key, element, depth)?;
            excluded.push(key);
        }
        Ok(())
    }
}
