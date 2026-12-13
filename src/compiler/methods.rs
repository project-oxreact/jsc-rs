// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Call evaluation order follows WebKit
// Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp (FunctionCallDotNode,
// FunctionCallBracketNode and MethodDefinitionNode). See WEBKIT-LICENSES
// and ../interpreter/COPYING.LIB.

use super::builtins::RegExpMethod;
use super::*;
use parser::Property;

impl Compiler<'_> {
    pub(super) fn member_call(
        &mut self,
        p: &Program,
        id: ExprId,
        member: ExprId,
        host: Option<Host>,
        depth: u16,
    ) -> Result<i32> {
        let expr = p.expr(id);
        let call = (expr.span.start.offset, expr.span.end.offset);
        let ExprKind::Call {
            callee,
            arguments,
            optional,
        } = &expr.kind
        else {
            unreachable!()
        };
        let ExprKind::Member {
            object,
            property,
            optional: optional_base,
        } = &p.expr(member).kind
        else {
            unreachable!()
        };
        if matches!(p.expr(*object).kind, ExprKind::Super) {
            let (receiver, method, key) = self.super_member(p, property, call.0, depth)?;
            if *optional {
                self.guard_nullish(method)?;
            }
            if spread::contains(p, arguments) {
                let list = self.spread_list(
                    p,
                    arguments.iter().copied().map(Some),
                    depth,
                    spread::List::Arguments,
                )?;
                return self.emit_varargs(
                    Callee::Register(method),
                    receiver,
                    list,
                    call,
                    CallKind::Call,
                );
            }
            let mut inputs = vec![receiver];
            for &arg in arguments {
                inputs.push(self.expr(p, arg, depth)?);
            }
            return self.script_method(method, &inputs, host.map(|_| key), call);
        }
        let grouped = *callee != member;
        let spread = spread::contains(p, arguments);
        if !spread
            && host.is_none()
            && !optional_base
            && !optional
            && !grouped
            && !matches!(property, Property::Private(_))
            && self.unsupported_member_call(p, *object)
        {
            return Err(Error::Unsupported {
                offset: call.0,
                feature: "call target",
            });
        }
        // (obj?.m)(arg) ends the chain before evaluating arg. For
        // (obj?.m)?.(arg) both nullish checks can use the outer exit.
        let boundary = (grouped && !optional).then(|| {
            let short = self.out.new_label();
            (short, self.optional_target.replace(short))
        });
        // A virtual Array.prototype.slice has no function object on which
        // to look up .call. A concrete replacement uses normal dispatch.
        let slice = if !spread && matches!(host, Some(Host::Forward(false))) {
            self.slice_shadow(p, *object, depth, call)?
        } else {
            None
        };
        let (receiver, mut key) = self.member(p, member, depth)?;
        if host.is_none() && matches!(property, Property::Computed(_)) {
            key = self.property_key(key)?;
        }

        // Resolve the function before arguments can change the base, key,
        // property or prototype. An intrinsic has no function register to
        // test, but a script shadow (including undefined) takes precedence.
        let dispatch = if let Some(host) = host.filter(|_| !spread) {
            let found = self.emit_call(
                Callee::Host(Host::HasMethod {
                    home: host.method_home(),
                    optional: *optional || grouped,
                }),
                &[key, receiver],
                call,
                false,
            )?;
            let absent = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(found)], absent)?;
            Some((host, found, absent))
        } else {
            // Spread needs a callable value, even when the name suggests a
            // built-in. A virtual method must not look like a missing optional
            // callee, but an explicit undefined shadow can short-circuit.
            let dynamic_key = matches!(property, Property::Computed(id)
                if !matches!(p.expr(*id).kind, ExprKind::String(_) | ExprKind::Number(_)));
            if (spread || *optional) && (host.is_some() || dynamic_key) {
                self.emit_call(
                    Callee::Host(Host::CheckVirtualMethod),
                    &[receiver, key],
                    call,
                    false,
                )?;
            }
            None
        };
        let function = self.read_member(p, member, (receiver, key))?;
        if *optional {
            self.guard_nullish(function)?;
        }
        if let Some((_, _, absent)) = dispatch {
            self.out.bind(absent)?;
        }
        if let Some((short, outer)) = boundary {
            self.optional_target = outer;
            let ready = self.out.new_label();
            self.out.branch(opcode("op_jmp"), &[], ready)?;
            self.out.bind(short)?;
            let undefined = self.constant(Word::UNDEFINED)?;
            self.mov(function, undefined)?;
            if let Some((_, found, _)) = dispatch {
                let yes = self.constant(Word::TRUE)?;
                self.mov(found, yes)?;
            }
            self.out.bind(ready)?;
        }

        if spread {
            let list = self.spread_arguments(p, arguments, depth)?;
            // Like a fixed-arity call, diagnose a non-callable value only
            // after every argument and iterator step has completed.
            self.emit_call(
                Callee::Host(Host::CheckMethod),
                &[function, receiver],
                call,
                false,
            )?;
            return self.emit_varargs(
                Callee::Register(function),
                receiver,
                list,
                call,
                CallKind::Call,
            );
        }
        let mut inputs = vec![receiver];
        let skip = if host.is_some() && !grouped && !optional && !arguments.is_empty() {
            // Nullish intrinsic receivers use the existing host diagnostic.
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(receiver)], skip)?;
            Some(skip)
        } else {
            None
        };
        if let Some((_, args)) = slice {
            self.out.bind(args)?;
        }
        for &argument in arguments {
            inputs.push(self.expr(p, argument, depth)?);
        }
        let Some((host, found, _)) = dispatch else {
            let public_key = !grouped && !matches!(property, Property::Private(_));
            return self.script_method(function, &inputs, public_key.then_some(key), call);
        };
        if let Some(skip) = skip {
            self.out.bind(skip)?;
        }
        let script = self.out.new_label();
        let done = self.out.new_label();
        let intrinsic = if let Some((shadow, _)) = slice {
            let intrinsic = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(shadow)], intrinsic)?;
            Some(intrinsic)
        } else {
            None
        };
        self.out
            .branch(opcode("op_jtrue"), &[Register(found)], script)?;
        let result = match host {
            Host::Forward(apply) => self.forward_call(receiver, &inputs[1..], call, apply)?,
            Host::ArrayIteration(method) => self.array_iteration(method, &inputs, call)?,
            Host::MapGetOrInsertComputed => self.map_get_or_insert_computed(&inputs, call)?,
            Host::RegExpMethod(RegExpMethod::Test) => self.regexp_test(&inputs, call)?,
            _ => self.emit_call(Callee::Host(host), &inputs, call, false)?,
        };
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(script)?;
        let value = self.script_method(function, &inputs, None, call)?;
        self.mov(result, value)?;
        if let Some(intrinsic) = intrinsic {
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(intrinsic)?;
            let copy = self.borrowed_slice(&inputs[1..], call)?;
            self.mov(result, copy)?;
        }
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
            // An unshadowed `RegExp` is a real constructor object with real
            // static properties, so a call such as `RegExp.escape(...)` can
            // resolve and run through that property instead of a compiler
            // intrinsic.
            ExprKind::Identifier(name) if self.dynamic_name(name) => false,
            ExprKind::Identifier(name) if self.binding(name).is_none() => !matches!(
                name.as_str(),
                "undefined" | "globalThis" | "NaN" | "Infinity" | "RegExp" | "Promise"
            ),
            ExprKind::Identifier(name) => matches!(self.binding(name), Some(Binding::Function(_))),
            ExprKind::Function(_) | ExprKind::Arrow { .. } => true,
            _ => false,
        }
    }
}
