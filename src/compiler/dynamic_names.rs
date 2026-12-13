// SPDX-License-Identifier: BSD-3-Clause
//! Global scope planning for indirect compilation. Statically visible
//! constructors and escaping property references can inspect or replace
//! script globals. A lexical plan alone covers less direct lookups.

use super::*;

pub(super) fn observes_bindings(p: &Program) -> bool {
    p.statements.iter().any(|s| match &s.kind {
        StmtKind::With { .. } => true,
        StmtKind::Return(Some(id)) => escaping_reference(p, *id),
        StmtKind::Declaration(d) => d
            .bindings
            .iter()
            .any(|b| b.init.is_some_and(|id| escaping_reference(p, id))),
        StmtKind::PatternDeclaration(d)
        | StmtKind::For {
            init: Some(ForInit::PatternDeclaration(d)),
            ..
        }
        | StmtKind::ForIn {
            left: ForInit::PatternDeclaration(d),
            ..
        }
        | StmtKind::ForOf {
            left: ForInit::PatternDeclaration(d),
            ..
        }
        | StmtKind::ForAwaitOf {
            left: ForInit::PatternDeclaration(d),
            ..
        } => dynamic_pattern(&d.bindings),
        _ => false,
    }) || p
        .parameter_patterns
        .values()
        .any(|list| dynamic_pattern(list))
        || p.expressions
            .iter()
            .any(|expr| dynamic_reference(p, &expr.kind))
}

// Keep a global lexical plan for computed accesses even when no
// function literal occurs in the program. A native method is callable too.
pub(super) fn may_use_dynamic_constructor(p: &Program) -> bool {
    p.functions.iter().any(|f| f.is_generator || f.is_async)
        || p.expressions.iter().any(|expr| match expr.kind {
            ExprKind::Member {
                property: parser::Property::Computed(key),
                ..
            } => unknown_key(p, key),
            _ => false,
        })
}

fn unknown_key(p: &Program, key: ExprId) -> bool {
    !matches!(
        p.expr(key).kind,
        ExprKind::String(_) | ExprKind::Number(_) | ExprKind::BigInt { .. }
    )
}

// A computed callee or an extracted alias can create global bindings
// through generated code. Literal keys are handled by dynamic_reference.
fn escaping_reference(p: &Program, id: ExprId) -> bool {
    if let ExprKind::Member {
        object, property, ..
    } = &p.expr(id).kind
        && matches!(&p.expr(*object).kind, ExprKind::Identifier(owner)
            if matches!(owner.as_str(), "Object" | "Reflect"))
        && Compiler::spelled_key(p, property).as_deref() == Some("getOwnPropertyDescriptor")
    {
        // Once the method escapes we cannot inspect its eventual key.
        return true;
    }
    computed_reference(p, id)
}

fn computed_reference(p: &Program, id: ExprId) -> bool {
    matches!(p.expr(id).kind, ExprKind::Member {property: parser::Property::Computed(key),..} if unknown_key(p,key))
}

fn dynamic_key(key: &[u16]) -> bool {
    [
        "eval",
        "Function",
        "createGlobalObject",
        "runString",
        "constructor",
    ]
    .iter()
    .any(|name| key.iter().copied().eq(name.encode_utf16()))
}

// Binding patterns store their property keys outside the expression arena.
fn dynamic_pattern(list: &[parser::BindingElement]) -> bool {
    use parser::{BindingPattern, ObjectKey};
    let mut pending: Vec<_> = list.iter().collect();
    while let Some(binding) = pending.pop() {
        match &binding.pattern {
            BindingPattern::Identifier(_) => {}
            BindingPattern::Array(items) => pending.extend(items.iter().flatten()),
            BindingPattern::Object(items) => {
                for item in items {
                    let exposes_constructor = match &item.key {
                        Some(ObjectKey::Computed(_)) => true,
                        Some(ObjectKey::Named(key)) => {
                            dynamic_key(key)
                                || key
                                    .iter()
                                    .copied()
                                    .eq("getOwnPropertyDescriptor".encode_utf16())
                        }
                        None => matches!(&item.value.pattern, BindingPattern::Identifier(name)
                            if matches!(name.as_str(), "eval" | "Function" | "createGlobalObject" | "runString" | "constructor" | "getOwnPropertyDescriptor")),
                        Some(ObjectKey::Numeric(_)) => false,
                    };
                    if exposes_constructor {
                        return true;
                    }
                    pending.push(&item.value);
                }
            }
        }
    }
    false
}

fn dynamic_reference(p: &Program, expr: &ExprKind) -> bool {
    match expr {
        ExprKind::Call {
            callee, arguments, ..
        }
        | ExprKind::Construct { callee, arguments } => {
            if computed_reference(p, *callee) {
                return true;
            }
            let ExprKind::Member {
                object, property, ..
            } = &p.expr(*callee).kind
            else {
                return false;
            };
            if escaping_reference(p, *object) {
                // e.g. f[key].bind or f[key].call
                return true;
            }
            let ExprKind::Identifier(owner) = &p.expr(*object).kind else {
                return false;
            };
            if owner == "Reflect"
                && arguments
                    .first()
                    .is_some_and(|id| escaping_reference(p, *id))
            {
                return true;
            }
            // Reflective reads expose the same constructor as a direct
            // member access. Only a dynamic or relevant key needs a plan.
            matches!(owner.as_str(), "Object" | "Reflect")
                && Compiler::spelled_key(p, property).as_deref() == Some("getOwnPropertyDescriptor")
                && arguments.get(1).is_some_and(|id| match &p.expr(*id).kind {
                    ExprKind::String(name) => dynamic_key(name),
                    _ => unknown_key(p, *id),
                })
        }
        ExprKind::Assignment { op, target, value } => {
            // Only plain and logical assignments can retain a callable
            // property value. Arithmetic consumes it as a primitive.
            (matches!(
                op,
                AssignOp::Assign | AssignOp::And | AssignOp::Or | AssignOp::Nullish
            ) && escaping_reference(p, *value))
                || match &p.expr(*target).kind {
                    ExprKind::Object(items) => items.iter().any(|(key, _)| dynamic_key(key)),
                    ExprKind::ObjectLiteral(_) => true,
                    _ => false,
                }
        }
        ExprKind::Identifier(name) => {
            matches!(
                name.as_str(),
                "eval" | "Function" | "createGlobalObject" | "runString"
            )
        }
        // Reading a constructor can expose Function through an alias
        // even when the script never names Function or eval.
        // Reflect.get can itself escape through an alias.
        ExprKind::Member {
            object, property, ..
        } if matches!(&p.expr(*object).kind, ExprKind::Identifier(name) if name=="Reflect")
            && Compiler::spelled_key(p, property).as_deref() == Some("get") =>
        {
            true
        }
        ExprKind::Member {
            property: parser::Property::Named(name),
            ..
        } => matches!(
            name.as_str(),
            "eval" | "Function" | "createGlobalObject" | "runString" | "constructor"
        ),
        ExprKind::Member {
            object,
            property: parser::Property::Computed(key),
            ..
        } => match &p.expr(*key).kind {
            ExprKind::String(name) => dynamic_key(name),
            _ if unknown_key(p, *key) => {
                matches!(
                    &p.expr(*object).kind,
                    ExprKind::Function(_) | ExprKind::Arrow { .. } | ExprKind::Class(_)
                ) || matches!(&p.expr(*object).kind, ExprKind::Identifier(name) if name == "globalThis")
            }
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_reference_preserving_assignments_expose_computed_constructors() {
        for op in ["=", "&&=", "||=", "??=", "+=", "-=", "**=", ">>>=", "&="] {
            let source = format!("var total; total {op} obj[key];");
            let program = parser::parse(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
            assert_eq!(
                observes_bindings(&program),
                matches!(op, "=" | "&&=" | "||=" | "??="),
                "{op}"
            );
        }
    }
}
