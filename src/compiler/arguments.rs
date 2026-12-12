// SPDX-License-Identifier: BSD-3-Clause
// Adapted from WebKit Source/JavaScriptCore/bytecompiler/BytecodeGenerator.cpp
// (direct and cloned arguments, parameter loads/stores). See WEBKIT-LICENSES.

use super::*;

// Associate each use with the innermost ordinary function. Arrows do
// not introduce arguments. A block shadow can still cause an extra copy,
// but nested ordinary functions never force one on their callers.
pub(super) fn references(p: &Program) -> Vec<bool> {
    let mut needed = vec![false; p.functions.len()];
    let mut events = Vec::new();
    for expr in &p.expressions {
        match &expr.kind {
            ExprKind::Identifier(name) if name == "arguments" => {
                events.push((expr.span.start.offset, None))
            }
            ExprKind::Function(id) => events.push((p.function(*id).span.start.offset, Some(*id))),
            _ => {}
        }
    }
    for stmt in &p.statements {
        if let StmtKind::Function(id) = stmt.kind {
            events.push((p.function(id).span.start.offset, Some(id)));
        }
    }
    events.sort_unstable_by_key(|&(pos, _)| pos);
    let mut enclosing = Vec::new();
    for (pos, function) in events {
        while enclosing
            .last()
            .is_some_and(|&id| p.function(id).span.end.offset <= pos)
        {
            enclosing.pop();
        }
        if let Some(id) = function {
            enclosing.push(id);
        } else if let Some(id) = enclosing.last() {
            needed[id.0] = true;
        }
    }
    needed
}

impl Compiler<'_> {
    pub(super) fn parameters(&mut self, params: &[String], needs_arguments: bool) -> Result<()> {
        // Keep a private reference separate from the reassignable binding.
        let mapped = if needs_arguments && !params.iter().any(|name| name == "arguments") {
            let object = self.local()?;
            let op = if self.strict {
                "op_create_cloned_arguments"
            } else {
                "op_create_direct_arguments"
            };
            self.emit(op, &[Register(object)])?;
            let visible = self.snapshot(object)?;
            self.scopes[self.base]
                .insert("arguments".into(), Entry::local(self.level, visible, true));
            (!self.strict).then_some(object)
        } else {
            None
        };
        // Only the final occurrence of a duplicate name is addressable,
        // even if that actual is absent. Other indices remain ordinary data.
        for (index, name) in params.iter().enumerate() {
            let entry = if let Some(object) = mapped {
                Entry::mapped(
                    self.level,
                    object,
                    index.try_into().map_err(|_| Error::Limit)?,
                )
            } else {
                let argument = i32::try_from(FIRST_ARGUMENT + index).map_err(|_| Error::Limit)?;
                if argument >= FIRST_CONSTANT_REGISTER {
                    return Err(Error::Limit);
                }
                Entry::parameter(self.level, self.snapshot(argument)?)
            };
            self.scopes[self.base].insert(name.clone(), entry);
        }
        Ok(())
    }
}

#[test]
fn arguments_bytecodes_follow_function_kind_and_binding() {
    let source = "
        function mapped(x){x++;return arguments[0]}
        function cloned(x){'use strict';x++;return arguments[0]}
        function shadow(arguments){return arguments[0]}
        function unused(x){return x+1}
        function outer(x){function inner(){return arguments[0]} return inner(x)}
        function arrow(x){return (()=>arguments[0])()}
    ";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let ops = |i: usize| {
        crate::bytecode::instructions(&script.functions[i].code.bytes)
            .map(|inst| inst.unwrap().opcode().name)
            .filter(|name| name.contains("arguments"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ops(0),
        [
            "op_create_direct_arguments",
            "op_get_from_arguments",
            "op_put_to_arguments"
        ]
    );
    assert_eq!(ops(1), ["op_create_cloned_arguments"]);
    assert!(ops(2).is_empty());
    assert!(ops(3).is_empty());
    assert!(ops(4).is_empty());
    assert_eq!(ops(5), ["op_create_direct_arguments"]);
    assert_eq!(ops(6), ["op_create_direct_arguments"]);
    assert!(ops(7).is_empty());
}
