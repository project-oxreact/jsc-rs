// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Call evaluation order follows WebKit
// Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp (FunctionCallDotNode,
// FunctionCallBracketNode and MethodDefinitionNode). See WEBKIT-LICENSES
// and ../interpreter/COPYING.LIB.

use super::builtins::{ArrayMethod, RegExpMethod, StringMethod};
use super::*;
use crate::interpreter::{
    ObjectPrototypeMethod, PrototypeKind, ReflectMethod, SymbolMethod, TypedMethod, WellKnown,
};
use parser::Property;

/// A safety bound for a malicious prototype chain that never reaches null.
const MAX_PROTOTYPE_CHAIN: i32 = 1 << 16;

// The branch to the intrinsic skips the concrete method load. Keep both
// registers so the ordinary path never evaluates the constructor twice.
#[derive(Clone, Copy)]
pub(super) struct MethodLookup {
    concrete: i32,
    method: i32,
}

/// A virtual array method whose explicit `.call`/`.apply` form is lowered.
#[derive(Clone, Copy)]
enum Borrowed {
    Join,
    At,
    Includes,
    IndexOf,
    LastIndexOf,
    RegExpToString,
    ObjectToString,
}

impl Compiler<'_> {
    pub(super) fn member_call(
        &mut self,
        p: &Program,
        id: ExprId,
        member: ExprId,
        host: Option<Host>,
        depth: u16,
    ) -> Result<i32> {
        // An ordinary chain such as builder.Type().End().Function() has
        // one live receiver at a time. Emit it from the inside out so only
        // nested argument expressions consume the compiler's depth budget.
        let mut chain = Vec::new();
        let mut cursor = id;
        if host.is_none() {
            while let ExprKind::Call {
                callee,
                optional: false,
                ..
            } = p.expr(cursor).kind
            {
                let ExprKind::Member {
                    object,
                    ref property,
                    optional: false,
                } = p.expr(callee).kind
                else {
                    break;
                };
                if !matches!(property, Property::Named(_))
                    || !matches!(p.expr(object).kind, ExprKind::Call { .. })
                    || self.method(p, object, property).is_some()
                {
                    break;
                }
                chain.push((cursor, callee));
                cursor = object;
            }
        }
        if chain.len() < 2 {
            return self.member_call_step(p, id, member, host, depth, None);
        }
        let start = self.out.position();
        let mut base = self.expr(p, cursor, depth)?;
        for (call, member) in chain.into_iter().rev() {
            let previous = self.mark_location(p.expr(call).divot);
            base = self.member_call_step(p, call, member, None, depth, Some(base))?;
            self.mark_location(previous);
            if call != id {
                self.expression_range(p, call, start)?;
            }
        }
        Ok(base)
    }

    fn member_call_step(
        &mut self,
        p: &Program,
        id: ExprId,
        member: ExprId,
        host: Option<Host>,
        depth: u16,
        base: Option<i32>,
    ) -> Result<i32> {
        let expr = p.expr(id);
        let call = p.operation_span(id);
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
        let virtual_push_spread = spread
            && matches!(
                host,
                Some(Host::ArrayMethod(ArrayMethod::Push | ArrayMethod::Unshift))
            )
            && !grouped
            && !*optional
            && !*optional_base;
        if !spread
            && host.is_none()
            && !optional_base
            && !optional
            && !grouped
            && !matches!(property, Property::Private(_))
            && !matches!(property,Property::Named(key) if key=="bind")
            && self.unsupported_member_call(p, *object, property)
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
        // A virtual Array.prototype.at has no
        // function object on which to look up .call/.apply. A concrete
        // replacement uses normal dispatch.
        let borrowed = if spread {
            None
        } else if matches!(host, Some(Host::Forward(_)))
            && let Some((shadow, args)) =
                self.array_method_shadow(p, *object, depth, call, "join")?
        {
            Some((Borrowed::Join, shadow, args))
        } else if matches!(host, Some(Host::Forward(false))) {
            if let Some((shadow, args)) =
                self.object_prototype_keyed_shadow(p, *object, depth, call, "toString")?
            {
                Some((Borrowed::ObjectToString, shadow, args))
            } else if let Some((shadow, args)) = self.at_shadow(p, *object, depth, call)? {
                Some((Borrowed::At, shadow, args))
            } else if let Some((shadow, args)) = self.includes_shadow(p, *object, depth, call)? {
                Some((Borrowed::Includes, shadow, args))
            } else if let Some((shadow, args)) = self.index_of_shadow(p, *object, depth, call)? {
                Some((Borrowed::IndexOf, shadow, args))
            } else if let Some((shadow, args)) =
                self.last_index_of_shadow(p, *object, depth, call)?
            {
                Some((Borrowed::LastIndexOf, shadow, args))
            } else if let Some((shadow, args)) =
                self.regexp_to_string_shadow(p, *object, depth, call)?
            {
                Some((Borrowed::RegExpToString, shadow, args))
            } else {
                None
            }
        } else if matches!(host, Some(Host::Forward(true))) {
            if let Some((shadow, args)) = self.at_shadow(p, *object, depth, call)? {
                Some((Borrowed::At, shadow, args))
            } else if let Some((shadow, args)) = self.includes_shadow(p, *object, depth, call)? {
                Some((Borrowed::Includes, shadow, args))
            } else if let Some((shadow, args)) = self.index_of_shadow(p, *object, depth, call)? {
                Some((Borrowed::IndexOf, shadow, args))
            } else if let Some((shadow, args)) =
                self.last_index_of_shadow(p, *object, depth, call)?
            {
                Some((Borrowed::LastIndexOf, shadow, args))
            } else {
                None
            }
        } else {
            None
        };
        let host = if borrowed.is_none() && matches!(host, Some(Host::Forward(false))) {
            None
        } else {
            host
        };
        let (receiver, mut key) = if let Some((_, lookup, _)) = borrowed {
            let key = Self::spelled_key(p, property).expect("borrowed call or apply");
            (lookup.method, self.constant(RuntimeValue::text(&key))?)
        } else if let (Some(base), Property::Named(name)) = (base, property) {
            (base, self.constant(RuntimeValue::text(name))?)
        } else {
            self.member(p, member, depth)?
        };
        if host.is_none() && matches!(property, Property::Computed(_)) {
            key = self.computed_member_key(receiver, key, call)?;
        }

        // Resolve the function before arguments can change the base, key,
        // property or prototype. An intrinsic has no function register to
        // test, but a script shadow (including undefined) takes precedence.
        let dispatch = if let Some(host) = host.filter(|_| !spread) {
            let searching = matches!(
                host,
                Host::StringMethod(
                    StringMethod::IndexOf | StringMethod::LastIndexOf | StringMethod::Includes
                ) | Host::ArrayMethod(
                    ArrayMethod::ToLocaleString
                        | ArrayMethod::With
                        | ArrayMethod::ToSpliced
                        | ArrayMethod::Flat
                ) | Host::ArrayIteration(array_iteration::Iteration::FlatMap)
            );
            let found = self.emit_call(
                Callee::Host(if searching {
                    Host::HasSearchMethod {
                        optional: *optional || grouped,
                    }
                } else {
                    Host::HasMethod {
                        home: host.method_home(),
                        optional: *optional || grouped,
                    }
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
            if (spread || *optional) && (host.is_some() || dynamic_key) && !virtual_push_spread {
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
            if virtual_push_spread {
                // `Array.prototype.push` and `unshift` are variadic but have no function value
                // in the virtual method path. A concrete shadow calls normally;
                // the virtual method consumes the spread list through array storage.
                let found = self.emit_call(
                    Callee::Host(Host::HasMethod {
                        home: Some(PrototypeKind::Array),
                        optional: false,
                    }),
                    &[key, receiver],
                    call,
                    false,
                )?;
                let list = self.spread_arguments(p, arguments, depth)?;
                let script = self.out.new_label();
                let done = self.out.new_label();
                let result = self.local()?;
                self.out
                    .branch(opcode("op_jtrue"), &[Register(found)], script)?;
                let list_host = if matches!(host, Some(Host::ArrayMethod(ArrayMethod::Unshift))) {
                    Host::ArrayUnshiftList
                } else {
                    Host::ArrayPushList
                };
                let value =
                    self.emit_call(Callee::Host(list_host), &[receiver, list], call, false)?;
                self.mov(result, value)?;
                self.out.branch(opcode("op_jmp"), &[], done)?;
                self.out.bind(script)?;
                self.emit_call(
                    Callee::Host(Host::CheckMethod),
                    &[function, receiver],
                    call,
                    false,
                )?;
                let value = self.emit_varargs(
                    Callee::Register(function),
                    receiver,
                    list,
                    call,
                    CallKind::Call,
                )?;
                self.mov(result, value)?;
                self.out.bind(done)?;
                return Ok(result);
            }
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
        if let Some((_, _, args)) = borrowed {
            self.out.bind(args)?;
        }
        self.eval_arguments(p, arguments, &mut inputs, depth)?;
        let Some((host, found, _)) = dispatch else {
            let public_key = !grouped && !matches!(property, Property::Private(_));
            return self.script_method(function, &inputs, public_key.then_some(key), call);
        };
        if let Some(skip) = skip {
            self.out.bind(skip)?;
        }
        let script = self.out.new_label();
        let done = self.out.new_label();
        let intrinsic = if let Some((_, shadow, _)) = borrowed {
            let intrinsic = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(shadow.concrete)], intrinsic)?;
            Some(intrinsic)
        } else {
            None
        };
        self.out
            .branch(opcode("op_jtrue"), &[Register(found)], script)?;
        let result = match host {
            Host::Forward(apply) => self.forward_call(receiver, &inputs[1..], call, apply)?,
            Host::ArrayIteration(array_iteration::Iteration::FlatMap) => {
                self.flat_map_inline(&inputs, call)?
            }
            Host::ArrayMethod(
                method @ (ArrayMethod::With | ArrayMethod::ToSpliced | ArrayMethod::Flat),
            ) => self.copy_fast_call(method, &inputs, call)?,
            Host::ArrayIteration(method) => self.array_iteration(method, &inputs, call)?,
            Host::RegExpMethod(RegExpMethod::Test) => self.regexp_test(&inputs, call)?,
            Host::RegExpMethod(RegExpMethod::Exec) => self.regexp_exec(&inputs, call)?,
            Host::StringMethod(StringMethod::ToString) => {
                self.regexp_to_string_call(&inputs, call)?
            }
            Host::StringMethod(StringMethod::Concat) => self.string_concat(&inputs, call)?,
            Host::StringMethod(StringMethod::At) => {
                // Arrays use the generic algorithm so a length getter or an
                // object index conversion stays observable. Other receivers
                // keep their string or host path.
                let array =
                    self.emit_call(Callee::Host(Host::IsArray), &[inputs[0]], call, false)?;
                let generic = self.out.new_label();
                let done = self.out.new_label();
                let value = self.local()?;
                self.out
                    .branch(opcode("op_jtrue"), &[Register(array)], generic)?;
                let intrinsic = self.emit_call(Callee::Host(host), &inputs, call, false)?;
                self.mov(value, intrinsic)?;
                self.out.branch(opcode("op_jmp"), &[], done)?;
                self.out.bind(generic)?;
                let at = self.borrowed_at(&inputs, false, call)?;
                self.mov(value, at)?;
                self.out.bind(done)?;
                value
            }
            Host::StringMethod(
                method @ (StringMethod::Includes
                | StringMethod::IndexOf
                | StringMethod::LastIndexOf),
            ) => {
                let needs_script = self.emit_call(
                    Callee::Host(Host::NeedsGenericSearch),
                    &inputs[..inputs.len().min(3)],
                    call,
                    false,
                )?;
                let generic = self.out.new_label();
                let done = self.out.new_label();
                let value = self.local()?;
                let typed_host = match method {
                    StringMethod::Includes => Some(Host::TypedIncludesNeedsScript),
                    StringMethod::IndexOf => Some(Host::TypedIndexOfNeedsScript),
                    _ => None,
                };
                if let Some(typed_host) = typed_host {
                    // A typed view's host method cannot convert an object
                    // fromIndex, which may resize or detach the buffer. Use
                    // the generic loop when the view is valid and the
                    // argument needs script conversion.
                    let typed = self.emit_call(
                        Callee::Host(typed_host),
                        &inputs[..inputs.len().min(3)],
                        call,
                        false,
                    )?;
                    self.out
                        .branch(opcode("op_jtrue"), &[Register(typed)], generic)?;
                }
                self.out
                    .branch(opcode("op_jtrue"), &[Register(needs_script)], generic)?;
                let intrinsic = self.emit_call(Callee::Host(host), &inputs, call, false)?;
                self.mov(value, intrinsic)?;
                self.out.branch(opcode("op_jmp"), &[], done)?;
                self.out.bind(generic)?;
                let result = match method {
                    StringMethod::Includes => self.borrowed_includes(&inputs, false, call)?,
                    StringMethod::IndexOf => self.borrowed_index_of(&inputs, false, call)?,
                    StringMethod::LastIndexOf => {
                        self.borrowed_last_index_of(&inputs, false, call)?
                    }
                    _ => unreachable!(),
                };
                self.mov(value, result)?;
                self.out.bind(done)?;
                value
            }
            Host::NumberMethod(_) => {
                // A number's own prototype holds these functions, so the
                // intrinsic path is a lookup that found nothing: the function
                // was deleted or the receiver is no number. Either way the
                // call is an ordinary one and reports the missing function,
                // after its arguments, without converting any of them.
                self.script_method(function, &inputs, None, call)?
            }
            Host::ArrayMethod(ArrayMethod::Join) => self.array_join(&inputs, call)?,
            Host::ArrayMethod(ArrayMethod::ToLocaleString) => self.locale_string(&inputs, call)?,
            _ => self.emit_call(Callee::Host(host), &inputs, call, false)?,
        };
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(script)?;
        if let Host::StringMethod(
            method @ (StringMethod::At
            | StringMethod::Includes
            | StringMethod::IndexOf
            | StringMethod::LastIndexOf),
        ) = host
        {
            let value = self.typed_offset_script_fallback(method, function, &inputs, call)?;
            self.mov(result, value)?;
        } else if matches!(host, Host::StringMethod(StringMethod::ToString)) {
            self.bigint_to_string_script(function, &inputs, call, result)?;
        } else {
            let value = self.script_method(function, &inputs, None, call)?;
            self.mov(result, value)?;
        }
        if let Some(intrinsic) = intrinsic {
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(intrinsic)?;
            let copy = match borrowed {
                Some((Borrowed::Join, _, _)) => {
                    if matches!(host, Host::Forward(true)) && inputs.len() > 2 {
                        let separator = self.emit_call(
                            Callee::Host(Host::ApplyFirstArgument),
                            &[inputs[2]],
                            call,
                            false,
                        )?;
                        self.array_join(&[inputs[1], separator], call)?
                    } else {
                        self.array_join(&inputs[1..], call)?
                    }
                }
                Some((Borrowed::At, _, _)) => {
                    self.borrowed_at(&inputs[1..], matches!(host, Host::Forward(true)), call)?
                }
                Some((Borrowed::Includes, _, _)) => {
                    self.borrowed_includes(&inputs[1..], matches!(host, Host::Forward(true)), call)?
                }
                Some((Borrowed::IndexOf, _, _)) => {
                    self.borrowed_index_of(&inputs[1..], matches!(host, Host::Forward(true)), call)?
                }
                Some((Borrowed::LastIndexOf, _, _)) => self.borrowed_last_index_of(
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::RegExpToString, _, _)) => {
                    self.regexp_to_string_generic(&inputs[1..], call)?
                }
                Some((Borrowed::ObjectToString, _, _)) => {
                    self.borrowed_object_to_string(&inputs[1..], call)?
                }
                None => unreachable!("intrinsic path has a borrowed method"),
            };
            self.mov(result, copy)?;
        }
        self.out.bind(done)?;
        Ok(result)
    }

    fn symbol_test(&mut self, op: &str, value: i32) -> Result<i32> {
        let dst = self.local()?;
        self.emit(op, &[Register(dst), Register(value)])?;
        Ok(dst)
    }

    // ToString of a Symbol.search/Symbol.match/Symbol.matchAll/Symbol.split/
    // Symbol.replace argument or a RegExp.prototype.test argument that needs a
    // script conversion: ToPrimitive with the string hint, then the intrinsic
    // string conversion. The ordinary path falls back to `String(value)` for
    // the virtual Object.prototype.toString.
    pub(super) fn symbol_to_string(&mut self, input: i32, call: (usize, usize)) -> Result<i32> {
        self.symbol_to_string_with(input, call, Host::String)
    }

    fn symbol_to_string_with(
        &mut self,
        input: i32,
        call: (usize, usize),
        default: Host,
    ) -> Result<i32> {
        let result = self.local()?;
        let done = self.out.new_label();
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(WellKnown::ToPrimitive)),
            &[],
            call,
            false,
        )?;
        let method = self.get_member((input, key))?;
        let ordinary = self.out.new_label();
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(method)],
            ordinary,
        )?;
        let callable = self.symbol_test("op_is_callable", method)?;
        let invoke = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], invoke)?;
        self.throw_error(
            "TypeError",
            "Symbol.toPrimitive is not a function, undefined, or null",
        )?;
        self.out.bind(invoke)?;
        let hint = self.constant(RuntimeValue::text("string"))?;
        let value = self.emit_call_with_receiver(
            Callee::Register(method),
            &[hint],
            call,
            false,
            Some(input),
        )?;
        let object = self.symbol_test("op_is_object", value)?;
        let convert = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], convert)?;
        self.throw_error("TypeError", "Cannot convert object to primitive value")?;
        self.out.bind(convert)?;
        let text = self.local()?;
        self.emit("op_to_string", &[Register(text), Register(value)])?;
        self.mov(result, text)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(ordinary)?;
        let tried = self.local()?;
        let false_value = self.constant(Word::FALSE)?;
        let true_value = self.constant(Word::TRUE)?;
        self.mov(tried, false_value)?;
        for name in ["toString", "valueOf"] {
            let key = self.constant(RuntimeValue::text(name))?;
            let next = self.out.new_label();
            let convert = self.out.new_label();
            let value = self.local()?;
            if name == "toString" {
                let lookup = self.out.new_label();
                let text = self.array_string_or_lookup(input, call, lookup)?;
                self.mov(tried, true_value)?;
                self.mov(value, text)?;
                self.out.branch(opcode("op_jmp"), &[], convert)?;
                self.out.bind(lookup)?;
            }
            let method = self.get_member((input, key))?;
            let callable = self.symbol_test("op_is_callable", method)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(callable)], next)?;
            self.mov(tried, true_value)?;
            let returned = self.emit_call_with_receiver(
                Callee::Register(method),
                &[],
                call,
                false,
                Some(input),
            )?;
            self.mov(value, returned)?;
            self.out.bind(convert)?;
            let object = self.symbol_test("op_is_object", value)?;
            let convert = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(object)], convert)?;
            self.out.branch(opcode("op_jmp"), &[], next)?;
            self.out.bind(convert)?;
            let text = self.local()?;
            self.emit("op_to_string", &[Register(text), Register(value)])?;
            self.mov(result, text)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(next)?;
        }
        let no_default = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(tried)], no_default)?;
        let value = self.emit_call(Callee::Host(default), &[input], call, false)?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(no_default)?;
        self.throw_error("TypeError", "No default value")?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn borrowed_lookup(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
        home: PrototypeKind,
    ) -> Result<Option<(MethodLookup, Label)>> {
        let pair @ (owner, key) = self.member(p, object, depth)?;
        let pair = if matches!(
            p.expr(object).kind,
            ExprKind::Member {
                property: Property::Computed(_),
                ..
            }
        ) {
            (owner, self.computed_member_key(owner, key, call)?)
        } else {
            pair
        };
        let (owner, key) = pair;
        let concrete = self.emit_call(
            Callee::Host(Host::HasMethod {
                home: Some(home),
                optional: false,
            }),
            &[key, owner],
            call,
            false,
        )?;
        let args = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(concrete)], args)?;
        let method = self.read_member(p, object, pair)?;
        Ok(Some((MethodLookup { concrete, method }, args)))
    }

    /// Recognize a keyed `Object.prototype` method's explicit `.call` form
    /// before its arguments run. A concrete replacement falls back to ordinary
    /// dispatch.
    fn object_prototype_keyed_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
        name: &str,
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        let ExprKind::Member {
            object: prototype,
            property: method,
            optional: false,
        } = &p.expr(object).kind
        else {
            return Ok(None);
        };
        let ExprKind::Member {
            object: base,
            property,
            optional: false,
        } = &p.expr(*prototype).kind
        else {
            return Ok(None);
        };
        if self.prototype_kind(p, *base, property) != Some(PrototypeKind::Object)
            || Self::spelled_key(p, method).as_deref() != Some(name)
        {
            return Ok(None);
        }
        self.borrowed_lookup(p, object, depth, call, PrototypeKind::Object)
    }

    // Only reached after establishing that toString resolves to the
    // virtual Object.prototype method. A deleted Function.prototype
    // method must observe @@toStringTag through an ordinary Get.
    pub(super) fn virtual_function_tag(
        &mut self,
        receiver: i32,
        result: i32,
        done: Label,
        call: (usize, usize),
    ) -> Result<()> {
        let other = self.out.new_label();
        let callable = self.conversion_test("op_is_callable", receiver)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(callable)], other)?;
        let value = self.borrowed_object_to_string(&[receiver], call)?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(other)?;
        Ok(())
    }

    pub(super) fn borrowed_object_to_string(
        &mut self,
        args: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = args.first().copied().unwrap_or(undefined);
        let result = self.local()?;
        let nullish = self.out.new_label();
        let done = self.out.new_label();
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(receiver)],
            nullish,
        )?;
        // Spec order: the builtin tag (which runs IsArray and the callable
        // check) comes before the @@toStringTag Get, whose traps and getters
        // may revoke the receiver, reenter the engine or throw.
        let builtin = self.emit_call(
            Callee::Host(Host::ObjectPrototypeBuiltinTag),
            &[receiver],
            call,
            false,
        )?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(WellKnown::ToStringTag)),
            &[],
            call,
            false,
        )?;
        let tag = self.get_member((receiver, key))?;
        let value = self.emit_call(
            Callee::Host(Host::ObjectPrototypeToString),
            &[receiver, tag, builtin],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(nullish)?;
        let value = self.emit_call(
            Callee::Host(Host::ObjectPrototypeToString),
            &[receiver, undefined, undefined],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn borrowed_object_prototype_keyed(
        &mut self,
        method: ObjectPrototypeMethod,
        args: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let target = args.first().copied().unwrap_or(undefined);
        let key_input = args.get(1).copied().unwrap_or(undefined);
        let key = self.property_key_with_hooks(key_input, call)?;
        self.emit_call(
            Callee::Host(Host::ObjectHasOwnTarget),
            &[target],
            call,
            false,
        )?;
        self.emit_call(
            Callee::Host(Host::ObjectPrototype(method)),
            &[target, key],
            call,
            false,
        )
    }

    pub(super) fn borrowed_is_prototype_of(
        &mut self,
        args: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = args.first().copied().unwrap_or(undefined);
        let value = args.get(1).copied().unwrap_or(undefined);
        let result = self.local()?;
        let no = self.constant(Word::FALSE)?;
        self.mov(result, no)?;
        let done = self.out.new_label();
        let object = self.conversion_test("op_is_object", value)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], done)?;
        // JSC checks the argument before converting thisValue, so a primitive
        // argument returns false even for a null or undefined receiver.
        self.emit_call(
            Callee::Host(Host::ObjectHasOwnTarget),
            &[receiver],
            call,
            false,
        )?;
        let current = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::GetPrototypeOf)),
            &[value],
            call,
            false,
        )?;
        let zero = self.constant(Word::from_i32(0))?;
        let limit = self.constant(Word::from_i32(MAX_PROTOTYPE_CHAIN))?;
        let depth = self.snapshot(zero)?;
        let step = self.out.new_label();
        let next = self.out.new_label();
        self.out.bind(step)?;
        let current_object = self.conversion_test("op_is_object", current)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(current_object)], done)?;
        let equal = self.binary(BinaryOp::StrictEq, current, receiver, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(equal)], next)?;
        let yes = self.constant(Word::TRUE)?;
        self.mov(result, yes)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(next)?;
        self.emit("op_inc", &[Register(depth), Unsigned(0)])?;
        let too_deep = self.binary(BinaryOp::Gt, depth, limit, call.0)?;
        let limit_hit = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(too_deep)], limit_hit)?;
        let prototype = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::GetPrototypeOf)),
            &[current],
            call,
            false,
        )?;
        self.mov(current, prototype)?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(limit_hit)?;
        self.emit_call(Callee::Host(Host::PrototypeChainLimit), &[], call, false)?;
        self.out.bind(done)?;
        Ok(result)
    }

    // The observable ToString of a Symbol key or description. Primitives use
    // the intrinsic conversion; objects run ToPrimitive with the string hint,
    // so custom hooks can suspend and throw. A symbol primitive throws.
    fn symbol_string_argument(&mut self, input: i32, call: (usize, usize)) -> Result<i32> {
        let key = self.local()?;
        let primitive = self.out.new_label();
        let done = self.out.new_label();
        let object = self.conversion_test("op_is_object", input)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], primitive)?;
        let converted = self.symbol_to_string_with(input, call, Host::SymbolForDefault)?;
        self.mov(key, converted)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(primitive)?;
        self.emit("op_to_string", &[Register(key), Register(input)])?;
        self.out.bind(done)?;
        Ok(key)
    }

    // Symbol.for performs ToString on its key before consulting the
    // registry, so a throwing hook leaves the registry untouched.
    pub(super) fn symbol_for(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let input = inputs.first().copied().unwrap_or(undefined);
        let key = self.symbol_string_argument(input, call)?;
        self.emit_call(
            Callee::Host(Host::Symbol(SymbolMethod::For)),
            &[key],
            call,
            false,
        )
    }

    // Symbol(description) keeps an undefined description absent and converts
    // every other description with the same observable ToString path. The
    // conversion runs before the host makes the new symbol.
    pub(super) fn symbol_create(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let Some(&input) = inputs.first() else {
            return self.emit_call(
                Callee::Host(Host::Symbol(SymbolMethod::Create)),
                &[],
                call,
                false,
            );
        };
        let result = self.local()?;
        let absent = self.out.new_label();
        let done = self.out.new_label();
        let is_undefined = self.binary(BinaryOp::StrictEq, input, undefined, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_undefined)], absent)?;
        let key = self.symbol_string_argument(input, call)?;
        let value = self.emit_call(
            Callee::Host(Host::Symbol(SymbolMethod::Create)),
            &[key],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(absent)?;
        let value = self.emit_call(
            Callee::Host(Host::Symbol(SymbolMethod::Create)),
            &[input],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// A direct typed-array method call normally reaches the shared method
    /// function. When that function is the realm default and the view is
    /// still valid, an object offset goes through the generic loop so its
    /// `valueOf`, `toString` or `Symbol.toPrimitive` can run and resize or
    /// detach the buffer. Any other call keeps the function path.
    fn typed_offset_script_fallback(
        &mut self,
        method: StringMethod,
        function: i32,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let typed = match method {
            StringMethod::At => TypedMethod::At,
            StringMethod::Includes => TypedMethod::Includes,
            StringMethod::IndexOf => TypedMethod::IndexOf,
            StringMethod::LastIndexOf => TypedMethod::LastIndexOf,
            _ => unreachable!(),
        };
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        let offset_slot = if matches!(method, StringMethod::At) {
            1
        } else {
            2
        };
        let offset = inputs.get(offset_slot).copied().unwrap_or(undefined);
        let needs = self.emit_call(
            Callee::Host(Host::TypedMethodNeedsScript(typed)),
            &[receiver, function, offset],
            call,
            false,
        )?;
        let script = self.out.new_label();
        let done = self.out.new_label();
        let value = self.local()?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(needs)], script)?;
        let lowered = match method {
            StringMethod::At => self.borrowed_at(inputs, false, call)?,
            StringMethod::Includes => self.borrowed_includes(inputs, false, call)?,
            StringMethod::IndexOf => self.borrowed_index_of(inputs, false, call)?,
            StringMethod::LastIndexOf => self.borrowed_last_index_of(inputs, false, call)?,
            _ => unreachable!(),
        };
        self.mov(value, lowered)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(script)?;
        let scripted = self.script_method(function, inputs, None, call)?;
        self.mov(value, scripted)?;
        self.out.bind(done)?;
        Ok(value)
    }

    pub(super) fn script_method(
        &mut self,
        function: i32,
        inputs: &[i32],
        key: Option<i32>,
        call: (usize, usize),
    ) -> Result<i32> {
        // Non-callability is checked by `op_call` after argument evaluation,
        // using the recorded expression span and (on `undefined`) `method_keys`
        // for unmaterialized intrinsic diagnostics.
        let (dst, site) = self.emit_call_at(
            Callee::Register(function),
            &inputs[1..],
            call,
            CallKind::Call,
            Some(inputs[0]),
        )?;
        if let Some(key) = key {
            self.method_keys.insert(site, key);
        }
        Ok(dst)
    }

    fn unsupported_member_call(&self, p: &Program, object: ExprId, property: &Property) -> bool {
        // The base64 and hex methods are real functions in every realm, so any
        // receiver reads the property.
        if matches!(
            Self::spelled_key(p, property).as_deref(),
            Some("fromHex" | "fromBase64" | "toHex" | "toBase64" | "setFromHex" | "setFromBase64")
        ) {
            return false;
        }
        match &p.expr(object).kind {
            ExprKind::Identifier(name)
                if self.shell && builtins::typed_array_element(name).is_some() =>
            {
                false
            }
            // A computed key can name the real Symbol.iterator method
            // even on a string literal. Named virtual methods still need
            // their dedicated compiler lowering.
            ExprKind::String(_)
                if matches!(
                    Self::spelled_key(p, property).as_deref(),
                    Some("replace" | "replaceAll" | "search" | "match" | "split" | "matchAll")
                ) =>
            {
                false
            }
            // `String.prototype` has none of these, so the call of the missing
            // property throws like any other.
            ExprKind::String(_)
                if matches!(
                    Self::spelled_key(p, property).as_deref(),
                    Some("keys" | "values" | "entries")
                ) =>
            {
                false
            }
            // The HTML methods are real functions of the prototype.
            ExprKind::String(_)
                if Self::spelled_key(p, property).is_some_and(|key| {
                    crate::strings::HtmlMethod::ALL
                        .iter()
                        .any(|method| method.name() == key)
                }) =>
            {
                false
            }
            ExprKind::String(_) => match property {
                Property::Computed(key) => {
                    matches!(p.expr(*key).kind, ExprKind::String(_))
                        && !matches!(
                            Self::spelled_key(p, property).as_deref(),
                            Some(
                                "charAt"
                                    | "charCodeAt"
                                    | "codePointAt"
                                    | "padStart"
                                    | "padEnd"
                                    | "repeat"
                                    | "substring"
                                    | "substr"
                                    | "startsWith"
                                    | "endsWith"
                                    | "trim"
                                    | "trimStart"
                                    | "trimEnd"
                                    | "trimLeft"
                                    | "trimRight"
                                    | "isWellFormed"
                                    | "toWellFormed"
                                    | "toLowerCase"
                                    | "toUpperCase"
                                    | "toLocaleLowerCase"
                                    | "toLocaleUpperCase"
                                    | "localeCompare"
                                    | "normalize"
                            )
                        )
                }
                _ => !matches!(
                    Self::spelled_key(p, property).as_deref(),
                    Some(
                        "charAt"
                            | "charCodeAt"
                            | "codePointAt"
                            | "padStart"
                            | "padEnd"
                            | "repeat"
                            | "substring"
                            | "substr"
                            | "startsWith"
                            | "endsWith"
                            | "trim"
                            | "trimStart"
                            | "trimEnd"
                            | "trimLeft"
                            | "trimRight"
                            | "isWellFormed"
                            | "toWellFormed"
                            | "toLowerCase"
                            | "toUpperCase"
                            | "toLocaleLowerCase"
                            | "toLocaleUpperCase"
                            | "localeCompare"
                            | "normalize"
                    )
                ),
            },
            // An unshadowed `RegExp` is a real constructor object with real
            // static properties, so a call such as `RegExp.escape(...)` can
            // resolve and run through that property instead of a compiler
            // intrinsic.
            _ if Self::spelled_key(p, property).as_deref() == Some("constructor") => false,
            ExprKind::Identifier(name) if self.dynamic_name(name) => false,
            // The namespace is a real object of the shell's globals, so a
            // call of a member that no direct path names reads and calls it.
            ExprKind::Identifier(name)
                if self.shell && matches!(name.as_str(), "WebAssembly" | "$vm") =>
            {
                false
            }
            ExprKind::Identifier(name) if self.binding(name).is_none() => !matches!(
                name.as_str(),
                "undefined"
                    | "globalThis"
                    | "NaN"
                    | "Infinity"
                    | "RegExp"
                    | "Array"
                    | "Promise"
                    | "Proxy"
                    | "JSON"
                    | "Intl"
                    | "Temporal"
                    | "Number"
                    | "Boolean"
                    | "String"
                    | "BigInt"
            ),
            // Computed calls on function values can resolve a real
            // toString or constructor. Preserve the receiver and use the
            // ordinary VM lookup, including any shadowing accessor.
            ExprKind::Identifier(name)
                if matches!(self.binding(name), Some(Binding::Function(_))) =>
            {
                matches!(property, Property::Named(name) if name != "constructor")
            }
            ExprKind::Function(_) | ExprKind::Arrow { .. } => {
                matches!(property, Property::Named(name) if name != "constructor")
            }
            _ => false,
        }
    }
}
