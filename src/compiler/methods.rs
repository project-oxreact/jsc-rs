// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Call evaluation order follows WebKit
// Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp (FunctionCallDotNode,
// FunctionCallBracketNode and MethodDefinitionNode). See WEBKIT-LICENSES
// and ../interpreter/COPYING.LIB.

use super::*;
use parser::Property;

impl Compiler<'_> {
    pub(super) fn member_call(
        &mut self,
        p: &Program,
        (object, property): (ExprId, &Property),
        host: Option<Host>,
        arguments: &[ExprId],
        call: (usize, usize),
        depth: u16,
    ) -> Result<i32> {
        // Globals and intrinsic prototypes do not expose first-class native
        // functions in this VM. Keep unresolved paths explicit.
        if host.is_none() && self.unsupported_member_call(p, object) {
            return Err(Error::Unsupported {
                offset: call.0,
                feature: "call target",
            });
        }
        let (receiver, key) = self.member(p, object, property, depth)?;
        // A known intrinsic is a fallback only. Distinguish an absent
        // property from a shadow whose value is explicitly undefined.
        // Resolve and snapshot the function before any argument can change
        // the base, key, property or prototype.
        let mut inputs = vec![receiver];
        let Some(host) = host else {
            let key = if matches!(property, Property::Computed(_)) {
                self.property_key(key)?
            } else {
                key
            };
            let function = self.get_member((receiver, key))?;
            for &argument in arguments {
                inputs.push(self.expr(p, argument, depth)?);
            }
            return self.script_method(function, &inputs, Some(key), call);
        };

        let found = self.emit_call(
            Callee::Host(Host::HasMethod(host.method_home())),
            &[key, receiver],
            call,
            false,
        )?;
        let absent = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(found)], absent)?;
        let function = self.get_member((receiver, key))?;
        self.out.bind(absent)?;
        if !arguments.is_empty() {
            // Nullish intrinsic receivers use the existing host diagnostic.
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(receiver)], skip)?;
            for &argument in arguments {
                inputs.push(self.expr(p, argument, depth)?);
            }
            self.out.bind(skip)?;
        }
        let script = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(found)], script)?;
        let result = match host {
            Host::Forward(apply) => self.forward_call(receiver, &inputs[1..], call, apply)?,
            Host::ArrayIteration(method) => self.array_iteration(method, &inputs, call)?,
            Host::MapGetOrInsertComputed => self.map_get_or_insert_computed(&inputs, call)?,
            _ => self.emit_call(Callee::Host(host), &inputs, call, false)?,
        };
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(script)?;
        let value = self.script_method(function, &inputs, None, call)?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    fn script_method(
        &mut self,
        function: i32,
        inputs: &[i32],
        key: Option<i32>,
        call: (usize, usize),
    ) -> Result<i32> {
        // Non-callability is observed after argument effects, unlike a
        // failed lookup. The check retains the call's source for TypeError.
        let check: &[i32] = match key {
            Some(key) => &[function, inputs[0], key],
            None => &[function, inputs[0]],
        };
        self.emit_call(Callee::Host(Host::CheckMethod), check, call, false)?;
        self.emit_call_with_receiver(
            Callee::Register(function),
            &inputs[1..],
            call,
            false,
            Some(inputs[0]),
        )
    }

    fn unsupported_member_call(&self, p: &Program, object: ExprId) -> bool {
        match &p.expr(object).kind {
            ExprKind::String(_) | ExprKind::Number(_) | ExprKind::Bool(_) => true,
            ExprKind::Construct { callee, .. } => matches!(
                &p.expr(*callee).kind,
                ExprKind::Identifier(name) if name == "Date" && self.binding(name).is_none()
            ),
            ExprKind::Identifier(name) if self.binding(name).is_none() => !matches!(
                name.as_str(),
                "undefined" | "globalThis" | "NaN" | "Infinity"
            ),
            ExprKind::Identifier(name) => matches!(self.binding(name), Some(Binding::Function(_))),
            ExprKind::Function(_) | ExprKind::Arrow { .. } => true,
            _ => false,
        }
    }
}
