// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Call evaluation order follows WebKit
// Source/JavaScriptCore/bytecompiler/NodesCodegen.cpp (FunctionCallDotNode,
// FunctionCallBracketNode and MethodDefinitionNode). See WEBKIT-LICENSES
// and ../interpreter/COPYING.LIB.

use super::builtins::{ArrayMethod, DYNAMIC_STRING_METHOD_COUNT, RegExpMethod, StringMethod};
use super::conversion::Hint;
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
    Slice,
    Splice,
    Concat,
    CopyWithin,
    Fill,
    Transform(array_iteration::Iteration),
    At,
    Includes,
    IndexOf,
    LastIndexOf,
    Some,
    Every,
    RegExpToString,
    ObjectToString,
    HasOwnProperty,
    IsPrototypeOf,
    PropertyIsEnumerable,
    ForEach,
    Find,
    FindIndex,
    FindLast,
    FindLastIndex,
    Reduce,
    ReduceRight,
    StringAt,
    StringCharAt,
    StringCharCodeAt,
    StringCodePointAt,
    StringIndexOf,
    StringLastIndexOf,
    StringStartsWith,
    StringEndsWith,
    StringIncludes,
    StringRepeat,
    StringTrim,
    StringTrimStart,
    StringTrimEnd,
    StringIsWellFormed,
    StringToWellFormed,
    StringSlice,
    StringSubstring,
    StringSubstr,
    StringPadStart,
    StringPadEnd,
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
            && matches!(host, Some(Host::ArrayMethod(ArrayMethod::Push)))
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
        // A virtual Array.prototype.slice or Array.prototype.at has no
        // function object on which to look up .call/.apply. A concrete
        // replacement uses normal dispatch.
        let borrowed = if spread {
            None
        } else if matches!(host, Some(Host::Forward(_)))
            && let Some((shadow, args)) =
                self.array_method_shadow(p, *object, depth, call, "join")?
        {
            Some((Borrowed::Join, shadow, args))
        } else if matches!(host, Some(Host::Forward(_)))
            && let Some((shadow, args)) =
                self.array_method_shadow(p, *object, depth, call, "map")?
        {
            Some((
                Borrowed::Transform(array_iteration::Iteration::Map),
                shadow,
                args,
            ))
        } else if matches!(host, Some(Host::Forward(_)))
            && let Some((shadow, args)) =
                self.array_method_shadow(p, *object, depth, call, "filter")?
        {
            Some((
                Borrowed::Transform(array_iteration::Iteration::Filter),
                shadow,
                args,
            ))
        } else if matches!(host, Some(Host::Forward(false))) {
            if let Some((shadow, args)) =
                self.object_prototype_keyed_shadow(p, *object, depth, call, "toString")?
            {
                Some((Borrowed::ObjectToString, shadow, args))
            } else if let Some((shadow, args)) =
                self.object_prototype_keyed_shadow(p, *object, depth, call, "hasOwnProperty")?
            {
                Some((Borrowed::HasOwnProperty, shadow, args))
            } else if let Some((shadow, args)) =
                self.object_prototype_keyed_shadow(p, *object, depth, call, "isPrototypeOf")?
            {
                Some((Borrowed::IsPrototypeOf, shadow, args))
            } else if let Some((shadow, args)) =
                self.object_prototype_keyed_shadow(p, *object, depth, call, "propertyIsEnumerable")?
            {
                Some((Borrowed::PropertyIsEnumerable, shadow, args))
            } else if let Some((shadow, args)) =
                self.array_method_shadow(p, *object, depth, call, "fill")?
            {
                Some((Borrowed::Fill, shadow, args))
            } else if let Some((shadow, args)) =
                self.array_method_shadow(p, *object, depth, call, "copyWithin")?
            {
                Some((Borrowed::CopyWithin, shadow, args))
            } else if let Some((shadow, args)) =
                self.array_method_shadow(p, *object, depth, call, "slice")?
            {
                Some((Borrowed::Slice, shadow, args))
            } else if let Some((shadow, args)) =
                self.array_method_shadow(p, *object, depth, call, "splice")?
            {
                Some((Borrowed::Splice, shadow, args))
            } else if let Some((shadow, args)) =
                self.array_method_shadow(p, *object, depth, call, "concat")?
            {
                Some((Borrowed::Concat, shadow, args))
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
            } else if let Some((shadow, args)) = self.some_shadow(p, *object, depth, call)? {
                Some((Borrowed::Some, shadow, args))
            } else if let Some((shadow, args)) = self.every_shadow(p, *object, depth, call)? {
                Some((Borrowed::Every, shadow, args))
            } else if let Some((shadow, args)) =
                self.regexp_to_string_shadow(p, *object, depth, call)?
            {
                Some((Borrowed::RegExpToString, shadow, args))
            } else if let Some((shadow, args)) = self.for_each_shadow(p, *object, depth, call)? {
                Some((Borrowed::ForEach, shadow, args))
            } else if let Some((shadow, args)) = self.find_shadow(p, *object, depth, call)? {
                Some((Borrowed::Find, shadow, args))
            } else if let Some((shadow, args)) = self.find_index_shadow(p, *object, depth, call)? {
                Some((Borrowed::FindIndex, shadow, args))
            } else if let Some((shadow, args)) = self.find_last_shadow(p, *object, depth, call)? {
                Some((Borrowed::FindLast, shadow, args))
            } else if let Some((shadow, args)) =
                self.find_last_index_shadow(p, *object, depth, call)?
            {
                Some((Borrowed::FindLastIndex, shadow, args))
            } else if let Some((shadow, args)) = self.reduce_shadow(p, *object, depth, call)? {
                Some((Borrowed::Reduce, shadow, args))
            } else if let Some((shadow, args)) =
                self.reduce_right_shadow(p, *object, depth, call)?
            {
                Some((Borrowed::ReduceRight, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "at")?
            {
                Some((Borrowed::StringAt, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "charAt")?
            {
                Some((Borrowed::StringCharAt, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "charCodeAt")?
            {
                Some((Borrowed::StringCharCodeAt, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "codePointAt")?
            {
                Some((Borrowed::StringCodePointAt, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "indexOf")?
            {
                Some((Borrowed::StringIndexOf, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "lastIndexOf")?
            {
                Some((Borrowed::StringLastIndexOf, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "startsWith")?
            {
                Some((Borrowed::StringStartsWith, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "endsWith")?
            {
                Some((Borrowed::StringEndsWith, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "includes")?
            {
                Some((Borrowed::StringIncludes, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "slice")?
            {
                Some((Borrowed::StringSlice, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "substring")?
            {
                Some((Borrowed::StringSubstring, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "substr")?
            {
                Some((Borrowed::StringSubstr, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "padStart")?
            {
                Some((Borrowed::StringPadStart, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "padEnd")?
            {
                Some((Borrowed::StringPadEnd, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "isWellFormed")?
            {
                Some((Borrowed::StringIsWellFormed, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "toWellFormed")?
            {
                Some((Borrowed::StringToWellFormed, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "repeat")?
            {
                Some((Borrowed::StringRepeat, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "trim")?
            {
                Some((Borrowed::StringTrim, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "trimStart")?
            {
                Some((Borrowed::StringTrimStart, shadow, args))
            } else {
                self.string_at_shadow(p, *object, depth, call, "trimEnd")?
                    .map(|(shadow, args)| (Borrowed::StringTrimEnd, shadow, args))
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
            } else if let Some((shadow, args)) = self.some_shadow(p, *object, depth, call)? {
                Some((Borrowed::Some, shadow, args))
            } else if let Some((shadow, args)) = self.every_shadow(p, *object, depth, call)? {
                Some((Borrowed::Every, shadow, args))
            } else if let Some((shadow, args)) = self.for_each_shadow(p, *object, depth, call)? {
                Some((Borrowed::ForEach, shadow, args))
            } else if let Some((shadow, args)) = self.find_shadow(p, *object, depth, call)? {
                Some((Borrowed::Find, shadow, args))
            } else if let Some((shadow, args)) = self.find_index_shadow(p, *object, depth, call)? {
                Some((Borrowed::FindIndex, shadow, args))
            } else if let Some((shadow, args)) = self.find_last_shadow(p, *object, depth, call)? {
                Some((Borrowed::FindLast, shadow, args))
            } else if let Some((shadow, args)) =
                self.find_last_index_shadow(p, *object, depth, call)?
            {
                Some((Borrowed::FindLastIndex, shadow, args))
            } else if let Some((shadow, args)) = self.reduce_shadow(p, *object, depth, call)? {
                Some((Borrowed::Reduce, shadow, args))
            } else if let Some((shadow, args)) =
                self.reduce_right_shadow(p, *object, depth, call)?
            {
                Some((Borrowed::ReduceRight, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "slice")?
            {
                Some((Borrowed::StringSlice, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "substring")?
            {
                Some((Borrowed::StringSubstring, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "substr")?
            {
                Some((Borrowed::StringSubstr, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "padStart")?
            {
                Some((Borrowed::StringPadStart, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "padEnd")?
            {
                Some((Borrowed::StringPadEnd, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "at")?
            {
                Some((Borrowed::StringAt, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "charAt")?
            {
                Some((Borrowed::StringCharAt, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "charCodeAt")?
            {
                Some((Borrowed::StringCharCodeAt, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "codePointAt")?
            {
                Some((Borrowed::StringCodePointAt, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "indexOf")?
            {
                Some((Borrowed::StringIndexOf, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "lastIndexOf")?
            {
                Some((Borrowed::StringLastIndexOf, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "startsWith")?
            {
                Some((Borrowed::StringStartsWith, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "endsWith")?
            {
                Some((Borrowed::StringEndsWith, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "includes")?
            {
                Some((Borrowed::StringIncludes, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "repeat")?
            {
                Some((Borrowed::StringRepeat, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "trim")?
            {
                Some((Borrowed::StringTrim, shadow, args))
            } else if let Some((shadow, args)) =
                self.string_at_shadow(p, *object, depth, call, "trimStart")?
            {
                Some((Borrowed::StringTrimStart, shadow, args))
            } else {
                self.string_at_shadow(p, *object, depth, call, "trimEnd")?
                    .map(|(shadow, args)| (Borrowed::StringTrimEnd, shadow, args))
            }
        } else {
            None
        };
        let (receiver, mut key) = if let Some((_, lookup, _)) = borrowed {
            let key = Self::spelled_key(p, property).expect("borrowed call or apply");
            (lookup.method, self.constant(RuntimeValue::text(&key))?)
        } else {
            self.member(p, member, depth)?
        };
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
        // A dynamic key can name the virtual string `slice`. Resolve the
        // shadow now, before arguments, so the ordinary call path still sees
        // a concrete replacement or an explicit undefined.
        let dynamic_string = if host.is_none()
            && !spread
            && !*optional
            && !grouped
            && matches!(property, Property::Computed(id)
                if !matches!(p.expr(*id).kind, ExprKind::String(_) | ExprKind::Number(_)))
        {
            Some(self.emit_call(
                Callee::Host(Host::DynamicStringMethodCheck),
                &[receiver, key, function],
                call,
                false,
            )?)
        } else {
            None
        };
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
                // `Array.prototype.push` is variadic but has no function value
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
                let value = self.emit_call(
                    Callee::Host(Host::ArrayPushList),
                    &[receiver, list],
                    call,
                    false,
                )?;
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
        for &argument in arguments {
            inputs.push(self.expr(p, argument, depth)?);
        }
        let Some((host, found, _)) = dispatch else {
            let public_key = !grouped && !matches!(property, Property::Private(_));
            if let Some(mode) = dynamic_string {
                return self.dynamic_string_method_call(
                    mode,
                    function,
                    &inputs,
                    public_key.then_some(key),
                    call,
                );
            }
            return self.script_method(function, &inputs, public_key.then_some(key), call);
        };
        if let Some(skip) = skip {
            self.out.bind(skip)?;
        }
        if let Host::StringMethod(method @ (StringMethod::Replace | StringMethod::ReplaceAll)) =
            host
        {
            return self.replace_protocol_call(
                matches!(method, StringMethod::ReplaceAll),
                function,
                &inputs,
                found,
                call,
            );
        }
        if let Host::StringMethod(StringMethod::MatchAll) = host {
            return self.match_all_protocol_call(function, &inputs, found, call);
        }
        if let Host::StringMethod(
            method @ (StringMethod::Search | StringMethod::Match | StringMethod::Split),
        ) = host
        {
            let (protocol, internal) = match method {
                StringMethod::Search => {
                    (WellKnown::Search, Host::StringMethod(StringMethod::Search))
                }
                StringMethod::Match => (WellKnown::Match, Host::StringMethod(StringMethod::Match)),
                _ => (WellKnown::Split, Host::StringMethod(StringMethod::Split)),
            };
            return self.symbol_protocol_call(protocol, internal, function, &inputs, found, call);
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
            Host::ArrayIteration(method) => self.array_iteration(method, &inputs, call)?,
            Host::RegExpMethod(RegExpMethod::Test) => self.regexp_test(&inputs, call)?,
            Host::RegExpMethod(RegExpMethod::Exec) => self.regexp_exec(&inputs, call)?,
            Host::RegExpMethod(RegExpMethod::Compile) => self.regexp_compile(&inputs, call)?,
            Host::StringMethod(StringMethod::ToString) => {
                self.regexp_to_string_call(&inputs, call)?
            }
            Host::StringMethod(StringMethod::Slice | StringMethod::Concat)
            | Host::ArrayMethod(ArrayMethod::Splice) => {
                self.direct_array_copy(host, &inputs, call)?
            }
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
            Host::ArrayMethod(ArrayMethod::Fill) => {
                // Indexed accessors and inherited indices need script calls,
                // which the host fast path cannot make. Keep its bounded,
                // mutation-counted loop for plain data arrays.
                let needs_script = self.emit_call(
                    Callee::Host(Host::NeedsGenericFill),
                    &inputs[..1],
                    call,
                    false,
                )?;
                let generic = self.out.new_label();
                let done = self.out.new_label();
                let value = self.local()?;
                self.out
                    .branch(opcode("op_jtrue"), &[Register(needs_script)], generic)?;
                let intrinsic = self.emit_call(Callee::Host(host), &inputs, call, false)?;
                self.mov(value, intrinsic)?;
                self.out.branch(opcode("op_jmp"), &[], done)?;
                self.out.bind(generic)?;
                let result = self.borrowed_fill(&inputs, call)?;
                self.mov(value, result)?;
                self.out.bind(done)?;
                value
            }
            Host::ArrayMethod(ArrayMethod::Join) => self.array_join(&inputs, call)?,
            Host::ArrayMethod(ArrayMethod::ToLocaleString) => self.locale_string(&inputs, call)?,
            _ => self.emit_call(Callee::Host(host), &inputs, call, false)?,
        };
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(script)?;
        let value = if let Host::StringMethod(
            method @ (StringMethod::At
            | StringMethod::Includes
            | StringMethod::IndexOf
            | StringMethod::LastIndexOf),
        ) = host
        {
            self.typed_offset_script_fallback(method, function, &inputs, call)?
        } else if matches!(host, Host::StringMethod(StringMethod::ToString)) {
            self.bigint_to_string_script(function, &inputs, call)?
        } else {
            self.script_method(function, &inputs, None, call)?
        };
        self.mov(result, value)?;
        if let Some(intrinsic) = intrinsic {
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(intrinsic)?;
            let copy = match borrowed {
                Some((Borrowed::Transform(method), _, _)) => self.borrowed_iteration(
                    method,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::Concat, _, _)) => self.borrowed_concat(&inputs[1..], call)?,
                Some((Borrowed::Splice, _, _)) => self.borrowed_splice(&inputs[1..], call)?,
                Some((Borrowed::CopyWithin, _, _)) => {
                    self.borrowed_copy_within(&inputs[1..], call)?
                }
                Some((Borrowed::Fill, _, _)) => self.borrowed_fill(&inputs[1..], call)?,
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
                Some((Borrowed::Slice, _, _)) => self.borrowed_slice(&inputs[1..], call)?,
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
                Some((Borrowed::Some, _, _)) => {
                    self.borrowed_some(&inputs[1..], matches!(host, Host::Forward(true)), call)?
                }
                Some((Borrowed::Every, _, _)) => {
                    self.borrowed_every(&inputs[1..], matches!(host, Host::Forward(true)), call)?
                }
                Some((Borrowed::RegExpToString, _, _)) => {
                    self.regexp_to_string_generic(&inputs[1..], call)?
                }
                Some((Borrowed::ObjectToString, _, _)) => {
                    self.borrowed_object_to_string(&inputs[1..], call)?
                }
                Some((Borrowed::HasOwnProperty, _, _)) => self.borrowed_object_prototype_keyed(
                    ObjectPrototypeMethod::HasOwnProperty,
                    &inputs[1..],
                    call,
                )?,
                Some((Borrowed::IsPrototypeOf, _, _)) => {
                    self.borrowed_is_prototype_of(&inputs[1..], call)?
                }
                Some((Borrowed::PropertyIsEnumerable, _, _)) => self
                    .borrowed_object_prototype_keyed(
                        ObjectPrototypeMethod::PropertyIsEnumerable,
                        &inputs[1..],
                        call,
                    )?,
                Some((Borrowed::ForEach, _, _)) => {
                    self.borrowed_for_each(&inputs[1..], matches!(host, Host::Forward(true)), call)?
                }
                Some((Borrowed::Find, _, _)) => {
                    self.borrowed_find(&inputs[1..], matches!(host, Host::Forward(true)), call)?
                }
                Some((Borrowed::FindIndex, _, _)) => self.borrowed_find_index(
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::FindLast, _, _)) => self.borrowed_find_last(
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::FindLastIndex, _, _)) => self.borrowed_find_last_index(
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::Reduce, _, _)) => {
                    self.borrowed_reduce(&inputs[1..], matches!(host, Host::Forward(true)), call)?
                }
                Some((Borrowed::ReduceRight, _, _)) => self.borrowed_reduce_right(
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringAt, _, _)) => self.borrowed_string_at(
                    StringMethod::At,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringCharAt, _, _)) => self.borrowed_string_at(
                    StringMethod::CharAt,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringCharCodeAt, _, _)) => self.borrowed_string_at(
                    StringMethod::CharCodeAt,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringCodePointAt, _, _)) => self.borrowed_string_at(
                    StringMethod::CodePointAt,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringIndexOf, _, _)) => self.borrowed_string_search(
                    StringMethod::IndexOf,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringLastIndexOf, _, _)) => self.borrowed_string_search(
                    StringMethod::LastIndexOf,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringStartsWith, _, _)) => self.borrowed_string_pattern(
                    StringMethod::StartsWith,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringEndsWith, _, _)) => self.borrowed_string_pattern(
                    StringMethod::EndsWith,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringIncludes, _, _)) => self.borrowed_string_pattern(
                    StringMethod::Includes,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringRepeat, _, _)) => self.borrowed_string_repeat(
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringTrim, _, _)) => {
                    self.borrowed_string_no_args(StringMethod::Trim, &inputs[1..], call)?
                }
                Some((Borrowed::StringTrimStart, _, _)) => {
                    self.borrowed_string_no_args(StringMethod::TrimStart, &inputs[1..], call)?
                }
                Some((Borrowed::StringTrimEnd, _, _)) => {
                    self.borrowed_string_no_args(StringMethod::TrimEnd, &inputs[1..], call)?
                }
                Some((Borrowed::StringSlice, _, _)) => self.borrowed_string_slice(
                    StringMethod::Slice,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringSubstring, _, _)) => self.borrowed_string_slice(
                    StringMethod::Substring,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringSubstr, _, _)) => self.borrowed_string_substr(
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringPadStart, _, _)) => self.borrowed_string_pad(
                    StringMethod::PadStart,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringPadEnd, _, _)) => self.borrowed_string_pad(
                    StringMethod::PadEnd,
                    &inputs[1..],
                    matches!(host, Host::Forward(true)),
                    call,
                )?,
                Some((Borrowed::StringIsWellFormed, _, _)) => {
                    self.borrowed_string_no_args(StringMethod::IsWellFormed, &inputs[1..], call)?
                }
                Some((Borrowed::StringToWellFormed, _, _)) => {
                    self.borrowed_string_no_args(StringMethod::ToWellFormed, &inputs[1..], call)?
                }
                None => unreachable!("intrinsic path has a borrowed method"),
            };
            self.mov(result, copy)?;
        }
        self.out.bind(done)?;
        Ok(result)
    }

    fn replace_protocol_call(
        &mut self,
        replace_all: bool,
        function: i32,
        inputs: &[i32],
        found: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let pattern = match inputs.get(1).copied() {
            Some(pattern) => pattern,
            None => self.constant(Word::UNDEFINED)?,
        };
        let replacement = match inputs.get(2).copied() {
            Some(replacement) => replacement,
            None => self.constant(Word::UNDEFINED)?,
        };
        let result = self.local()?;
        let script = self.out.new_label();
        let default = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(found)], script)?;
        if replace_all {
            self.replace_all_global_check(pattern, call)?;
        }
        let object = self.symbol_test("op_is_object", pattern)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], default)?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(WellKnown::Replace)),
            &[],
            call,
            false,
        )?;
        let method = self.get_member((pattern, key))?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(method)],
            default,
        )?;
        self.emit_call(
            Callee::Host(Host::CheckReplaceMethod),
            &[method],
            call,
            false,
        )?;
        let value = self.emit_call_with_receiver(
            Callee::Register(method),
            &[inputs[0], replacement],
            call,
            false,
            Some(pattern),
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(default)?;
        let needs = self.emit_call(
            Callee::Host(Host::SymbolNeedsStringConversion),
            &[pattern],
            call,
            false,
        )?;
        let converted = self.local()?;
        self.mov(converted, pattern)?;
        let convert = self.out.new_label();
        let after_conversion = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(needs)], convert)?;
        let has_replace = self.emit_call(
            Callee::Host(Host::SymbolHasMethod(WellKnown::Replace)),
            &[pattern],
            call,
            false,
        )?;
        self.out.branch(
            opcode("op_jfalse"),
            &[Register(has_replace)],
            after_conversion,
        )?;
        let builtin =
            self.emit_call(Callee::Host(Host::IsBuiltInRegExp), &[pattern], call, false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(builtin)], after_conversion)?;
        self.out.bind(convert)?;
        let text = self.symbol_to_string(pattern, call)?;
        self.mov(converted, text)?;
        self.out.bind(after_conversion)?;
        let internal = if replace_all {
            Host::StringMethod(StringMethod::ReplaceAll)
        } else {
            Host::StringMethod(StringMethod::Replace)
        };
        let value = self.emit_call(
            Callee::Host(internal),
            &[inputs[0], converted, replacement],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(script)?;
        let value = self.script_method(function, inputs, None, call)?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    fn replace_all_global_check(&mut self, pattern: i32, call: (usize, usize)) -> Result<()> {
        let done = self.out.new_label();
        let object = self.symbol_test("op_is_object", pattern)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], done)?;
        let has_match = self.emit_call(
            Callee::Host(Host::SymbolHasMethod(WellKnown::Match)),
            &[pattern],
            call,
            false,
        )?;
        let absent = self.out.new_label();
        let validate = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(has_match)], absent)?;
        let match_key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(WellKnown::Match)),
            &[],
            call,
            false,
        )?;
        let match_value = self.get_member((pattern, match_key))?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(match_value)], done)?;
        self.out.branch(opcode("op_jmp"), &[], validate)?;
        self.out.bind(absent)?;
        let builtin =
            self.emit_call(Callee::Host(Host::IsBuiltInRegExp), &[pattern], call, false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(builtin)], done)?;
        self.out.bind(validate)?;
        let flags_key = self.constant(RuntimeValue::text("flags"))?;
        let flags = self.get_member((pattern, flags_key))?;
        let converted = self.local()?;
        self.mov(converted, flags)?;
        let flags_object = self.symbol_test("op_is_object", flags)?;
        let after_conversion = self.out.new_label();
        self.out.branch(
            opcode("op_jfalse"),
            &[Register(flags_object)],
            after_conversion,
        )?;
        let text = self.symbol_to_string(flags, call)?;
        self.mov(converted, text)?;
        self.out.bind(after_conversion)?;
        let has_global =
            self.emit_call(Callee::Host(Host::HasGlobalFlag), &[converted], call, false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(has_global)], done)?;
        self.throw_error(
            "TypeError",
            "String.prototype.replaceAll argument must not be a non-global regular expression",
        )?;
        self.out.bind(done)?;
        Ok(())
    }

    fn match_all_protocol_call(
        &mut self,
        function: i32,
        inputs: &[i32],
        found: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let pattern = match inputs.get(1).copied() {
            Some(pattern) => pattern,
            None => self.constant(Word::UNDEFINED)?,
        };
        let result = self.local()?;
        let script = self.out.new_label();
        let default = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(found)], script)?;
        let object = self.symbol_test("op_is_object", pattern)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], default)?;
        // IsRegExp and its global validation precede the @@matchAll lookup.
        self.match_all_global_check(pattern, call)?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(WellKnown::MatchAll)),
            &[],
            call,
            false,
        )?;
        let method = self.get_member((pattern, key))?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(method)],
            default,
        )?;
        // WebKit's non-callable matchAll diagnostic names the value.
        self.emit_call(
            Callee::Host(Host::CheckSymbolMethod),
            &[method],
            call,
            false,
        )?;
        let value = self.emit_call_with_receiver(
            Callee::Register(method),
            &[inputs[0]],
            call,
            false,
            Some(pattern),
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(default)?;
        let needs = self.emit_call(
            Callee::Host(Host::SymbolNeedsStringConversion),
            &[pattern],
            call,
            false,
        )?;
        let converted = self.local()?;
        self.mov(converted, pattern)?;
        let convert = self.out.new_label();
        let after_conversion = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(needs)], convert)?;
        // A pristine RegExp reaches this fallback because this engine has no
        // intrinsic RegExp.prototype[@@matchAll]; pass it through so the host
        // path can reuse its compiled pattern. An explicit nullish
        // @@matchAll disables that path, and the default converts the RegExp
        // to a source string like any other object.
        let builtin =
            self.emit_call(Callee::Host(Host::IsBuiltInRegExp), &[pattern], call, false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(builtin)], after_conversion)?;
        let has_method = self.emit_call(
            Callee::Host(Host::SymbolHasMethod(WellKnown::MatchAll)),
            &[pattern],
            call,
            false,
        )?;
        self.out.branch(
            opcode("op_jfalse"),
            &[Register(has_method)],
            after_conversion,
        )?;
        self.out.bind(convert)?;
        let text = self.symbol_to_string(pattern, call)?;
        self.mov(converted, text)?;
        self.out.bind(after_conversion)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::MatchAll)),
            &[inputs[0], converted],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(script)?;
        let value = self.script_method(function, inputs, None, call)?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    fn match_all_global_check(&mut self, pattern: i32, call: (usize, usize)) -> Result<()> {
        let done = self.out.new_label();
        let builtin = self.out.new_label();
        let validate = self.out.new_label();
        // IsRegExp: Get(@@match). Only an absent value falls back to the
        // built-in RegExp check; any other value is used as a boolean.
        let match_key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(WellKnown::Match)),
            &[],
            call,
            false,
        )?;
        let match_value = self.get_member((pattern, match_key))?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let is_undefined = self.binary(BinaryOp::StrictEq, match_value, undefined, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_undefined)], builtin)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(match_value)], validate)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(builtin)?;
        let is_builtin =
            self.emit_call(Callee::Host(Host::IsBuiltInRegExp), &[pattern], call, false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_builtin)], done)?;
        self.out.bind(validate)?;
        let flags_key = self.constant(RuntimeValue::text("flags"))?;
        let flags = self.get_member((pattern, flags_key))?;
        let converted = self.local()?;
        self.mov(converted, flags)?;
        let flags_object = self.symbol_test("op_is_object", flags)?;
        let after_conversion = self.out.new_label();
        self.out.branch(
            opcode("op_jfalse"),
            &[Register(flags_object)],
            after_conversion,
        )?;
        let text = self.symbol_to_string(flags, call)?;
        self.mov(converted, text)?;
        self.out.bind(after_conversion)?;
        let has_global =
            self.emit_call(Callee::Host(Host::HasGlobalFlag), &[converted], call, false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(has_global)], done)?;
        self.throw_error(
            "TypeError",
            "String.prototype.matchAll argument must not be a non-global regular expression",
        )?;
        self.out.bind(done)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn symbol_protocol_call(
        &mut self,
        protocol: WellKnown,
        internal: Host,
        function: i32,
        inputs: &[i32],
        found: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let pattern = match inputs.get(1).copied() {
            Some(pattern) => pattern,
            None => self.constant(Word::UNDEFINED)?,
        };
        let is_split = protocol == WellKnown::Split;
        let limit = match inputs.get(2).copied() {
            Some(limit) => limit,
            None => self.constant(Word::UNDEFINED)?,
        };
        let result = self.local()?;
        let script = self.out.new_label();
        let default = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(found)], script)?;
        let object = self.symbol_test("op_is_object", pattern)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], default)?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(protocol)),
            &[],
            call,
            false,
        )?;
        let method = self.get_member((pattern, key))?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(method)],
            default,
        )?;
        let check = if is_split {
            Host::CheckSplitMethod
        } else {
            Host::CheckSymbolMethod
        };
        self.emit_call(Callee::Host(check), &[method], call, false)?;
        let mut custom_inputs = Vec::with_capacity(if is_split { 2 } else { 1 });
        custom_inputs.push(inputs[0]);
        if is_split {
            custom_inputs.push(limit);
        }
        let value = self.emit_call_with_receiver(
            Callee::Register(method),
            &custom_inputs,
            call,
            false,
            Some(pattern),
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(default)?;
        let needs = self.emit_call(
            Callee::Host(Host::SymbolNeedsStringConversion),
            &[pattern],
            call,
            false,
        )?;
        let converted = self.local()?;
        self.mov(converted, pattern)?;
        let after_conversion = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(needs)], after_conversion)?;
        let text = self.symbol_to_string(pattern, call)?;
        self.mov(converted, text)?;
        self.out.bind(after_conversion)?;
        if is_split {
            let value = self.emit_call(
                Callee::Host(internal),
                &[inputs[0], converted, limit],
                call,
                false,
            )?;
            self.mov(result, value)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
        } else {
            let regex = self.emit_call(
                Callee::Host(Host::SymbolCreateRegExp),
                &[converted],
                call,
                false,
            )?;
            let has_method = self.emit_call(
                Callee::Host(Host::SymbolHasMethod(protocol)),
                &[regex],
                call,
                false,
            )?;
            let intrinsic = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(has_method)], intrinsic)?;
            let key = self.emit_call(
                Callee::Host(Host::WellKnownSymbol(protocol)),
                &[],
                call,
                false,
            )?;
            let method = self.get_member((regex, key))?;
            self.emit_call(
                Callee::Host(Host::CheckSymbolMethod),
                &[method],
                call,
                false,
            )?;
            let value = self.emit_call_with_receiver(
                Callee::Register(method),
                &[inputs[0]],
                call,
                false,
                Some(regex),
            )?;
            self.mov(result, value)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(intrinsic)?;
            let value = self.emit_call(Callee::Host(internal), &[inputs[0], regex], call, false)?;
            self.mov(result, value)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
        }
        self.out.bind(script)?;
        let value = self.script_method(function, inputs, None, call)?;
        self.mov(result, value)?;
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
            let method = self.get_member((input, key))?;
            let next = self.out.new_label();
            let callable = self.symbol_test("op_is_callable", method)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(callable)], next)?;
            self.mov(tried, true_value)?;
            let value = self.emit_call_with_receiver(
                Callee::Register(method),
                &[],
                call,
                false,
                Some(input),
            )?;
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
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(WellKnown::ToStringTag)),
            &[],
            call,
            false,
        )?;
        let tag = self.get_member((receiver, key))?;
        let value = self.emit_call(
            Callee::Host(Host::ObjectPrototypeToString),
            &[receiver, tag],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(nullish)?;
        let value = self.emit_call(
            Callee::Host(Host::ObjectPrototypeToString),
            &[receiver, undefined],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    fn borrowed_object_prototype_keyed(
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

    fn borrowed_is_prototype_of(&mut self, args: &[i32], call: (usize, usize)) -> Result<i32> {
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

    /// `at` and `charAt` read one index argument. Convert it with the ordinary
    /// number hint so object `valueOf`/`toString` calls and their exceptions
    /// happen after argument evaluation, then reuse the existing string method.
    fn string_at_inputs(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<Vec<i32>> {
        let mut at_inputs = vec![inputs[0]];
        if let Some(&index) = inputs.get(1) {
            at_inputs.push(self.primitive(index, call, Hint::Number)?);
        }
        Ok(at_inputs)
    }

    /// `indexOf`/`lastIndexOf` read a search value and position. Convert the
    /// search with the string hint before the position with the number hint,
    /// then reuse the existing string search implementation.
    fn string_search_inputs(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<Vec<i32>> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let search = inputs.get(1).copied().unwrap_or(undefined);
        let search = self.string_search_value(search, call)?;
        let position = inputs.get(2).copied().unwrap_or(undefined);
        let position = self.primitive(position, call, Hint::Number)?;
        Ok(vec![inputs[0], search, position])
    }

    /// `startsWith`/`endsWith` run IsRegExp and ToString on the search value
    /// before converting the position. The receiver is already a string-like
    /// value on the dynamic path.
    fn string_pattern_inputs(
        &mut self,
        method: StringMethod,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<Vec<i32>> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let search = inputs.get(1).copied().unwrap_or(undefined);
        let search = self.string_pattern_value(method, search, call)?;
        let position = inputs.get(2).copied().unwrap_or(undefined);
        let position = self.string_position_value(position, call)?;
        Ok(vec![inputs[0], search, position])
    }

    /// A dynamic key can name one of the virtual string methods lowered
    /// here. The host returns `-1` for an ordinary/script call, `0..=2` for a
    /// native slice/substring/substr, and `3..=5` for an explicit `undefined`
    /// shadow of that method. The native branches share the same argument
    /// list, so receiver and argument evaluation stay in source order.
    fn dynamic_string_method_call(
        &mut self,
        mode: i32,
        function: i32,
        inputs: &[i32],
        key: Option<i32>,
        call: (usize, usize),
    ) -> Result<i32> {
        let script = self.out.new_label();
        let shadow_undefined = self.out.new_label();
        let native_slice = self.out.new_label();
        let native_substring = self.out.new_label();
        let native_substr = self.out.new_label();
        let native_at = self.out.new_label();
        let native_char_at = self.out.new_label();
        let native_char_code_at = self.out.new_label();
        let native_code_point_at = self.out.new_label();
        let native_index_of = self.out.new_label();
        let native_last_index_of = self.out.new_label();
        let native_starts_with = self.out.new_label();
        let native_ends_with = self.out.new_label();
        let native_includes = self.out.new_label();
        let native_repeat = self.out.new_label();
        let native_trim = self.out.new_label();
        let native_trim_start = self.out.new_label();
        let native_trim_end = self.out.new_label();
        let done = self.out.new_label();
        let result = self.local()?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let two = self.constant(Word::from_i32(2))?;
        let three = self.constant(Word::from_i32(3))?;
        let four = self.constant(Word::from_i32(4))?;
        let five = self.constant(Word::from_i32(5))?;
        let six = self.constant(Word::from_i32(6))?;
        let seven = self.constant(Word::from_i32(7))?;
        let eight = self.constant(Word::from_i32(8))?;
        let nine = self.constant(Word::from_i32(9))?;
        let ten = self.constant(Word::from_i32(10))?;
        let eleven = self.constant(Word::from_i32(11))?;
        let twelve = self.constant(Word::from_i32(12))?;
        let thirteen = self.constant(Word::from_i32(13))?;
        let fourteen = self.constant(Word::from_i32(14))?;
        let fifteen = self.constant(Word::from_i32(15))?;
        let count = self.constant(Word::from_i32(DYNAMIC_STRING_METHOD_COUNT))?;
        let not_applicable = self.binary(BinaryOp::Lt, mode, zero, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(not_applicable)], script)?;
        let undefined = self.binary(BinaryOp::Ge, mode, count, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(undefined)], shadow_undefined)?;
        let slice = self.binary(BinaryOp::StrictEq, mode, zero, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(slice)], native_slice)?;
        let substring = self.binary(BinaryOp::StrictEq, mode, one, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(substring)], native_substring)?;
        let substr = self.binary(BinaryOp::StrictEq, mode, two, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(substr)], native_substr)?;
        let at = self.binary(BinaryOp::StrictEq, mode, three, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(at)], native_at)?;
        let char_at = self.binary(BinaryOp::StrictEq, mode, four, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(char_at)], native_char_at)?;
        let char_code_at = self.binary(BinaryOp::StrictEq, mode, five, call.0)?;
        self.out.branch(
            opcode("op_jtrue"),
            &[Register(char_code_at)],
            native_char_code_at,
        )?;
        let code_point_at = self.binary(BinaryOp::StrictEq, mode, six, call.0)?;
        self.out.branch(
            opcode("op_jtrue"),
            &[Register(code_point_at)],
            native_code_point_at,
        )?;
        let index_of = self.binary(BinaryOp::StrictEq, mode, seven, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(index_of)], native_index_of)?;
        let last_index_of = self.binary(BinaryOp::StrictEq, mode, eight, call.0)?;
        self.out.branch(
            opcode("op_jtrue"),
            &[Register(last_index_of)],
            native_last_index_of,
        )?;
        let starts_with = self.binary(BinaryOp::StrictEq, mode, nine, call.0)?;
        self.out.branch(
            opcode("op_jtrue"),
            &[Register(starts_with)],
            native_starts_with,
        )?;
        let ends_with = self.binary(BinaryOp::StrictEq, mode, ten, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(ends_with)], native_ends_with)?;
        let includes = self.binary(BinaryOp::StrictEq, mode, eleven, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(includes)], native_includes)?;
        let repeat = self.binary(BinaryOp::StrictEq, mode, twelve, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(repeat)], native_repeat)?;
        let trim = self.binary(BinaryOp::StrictEq, mode, thirteen, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(trim)], native_trim)?;
        let trim_start = self.binary(BinaryOp::StrictEq, mode, fourteen, call.0)?;
        self.out.branch(
            opcode("op_jtrue"),
            &[Register(trim_start)],
            native_trim_start,
        )?;
        let trim_end = self.binary(BinaryOp::StrictEq, mode, fifteen, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(trim_end)], native_trim_end)?;
        self.out.branch(opcode("op_jmp"), &[], native_substr)?;

        self.out.bind(native_slice)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::Slice)),
            inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_substring)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::Substring)),
            inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_substr)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::Substr)),
            inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_at)?;
        let at_inputs = self.string_at_inputs(inputs, call)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::At)),
            &at_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_char_at)?;
        let char_at_inputs = self.string_at_inputs(inputs, call)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::CharAt)),
            &char_at_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_char_code_at)?;
        let char_code_at_inputs = self.string_at_inputs(inputs, call)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::CharCodeAt)),
            &char_code_at_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_code_point_at)?;
        let code_point_at_inputs = self.string_at_inputs(inputs, call)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::CodePointAt)),
            &code_point_at_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_index_of)?;
        let index_of_inputs = self.string_search_inputs(inputs, call)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::IndexOf)),
            &index_of_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_last_index_of)?;
        let last_index_of_inputs = self.string_search_inputs(inputs, call)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::LastIndexOf)),
            &last_index_of_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_starts_with)?;
        let starts_with_inputs =
            self.string_pattern_inputs(StringMethod::StartsWith, inputs, call)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::StartsWith)),
            &starts_with_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_ends_with)?;
        let ends_with_inputs = self.string_pattern_inputs(StringMethod::EndsWith, inputs, call)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::EndsWith)),
            &ends_with_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_includes)?;
        let includes_inputs = self.string_pattern_inputs(StringMethod::Includes, inputs, call)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::Includes)),
            &includes_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_repeat)?;
        let repeat_inputs = self.string_at_inputs(inputs, call)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::Repeat)),
            &repeat_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_trim)?;
        let trim_inputs = [inputs[0]];
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::Trim)),
            &trim_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_trim_start)?;
        let trim_start_inputs = [inputs[0]];
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::TrimStart)),
            &trim_start_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(native_trim_end)?;
        let trim_end_inputs = [inputs[0]];
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::TrimEnd)),
            &trim_end_inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(shadow_undefined)?;
        let value = self.emit_call(Callee::Host(Host::CheckMethod), &[function], call, false)?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(script)?;
        let value = self.script_method(function, inputs, key, call)?;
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

    fn unsupported_member_call(&self, p: &Program, object: ExprId, property: &Property) -> bool {
        match &p.expr(object).kind {
            ExprKind::Identifier(name)
                if self.shell && builtins::typed_array_element(name).is_some() =>
            {
                false
            }
            // A computed key can name the real Symbol.iterator method
            // even on a string literal. Named virtual methods still need
            // their dedicated compiler lowering.
            ExprKind::String(_) => match property {
                Property::Computed(key) => matches!(p.expr(*key).kind, ExprKind::String(_)),
                _ => true,
            },
            // An unshadowed `RegExp` is a real constructor object with real
            // static properties, so a call such as `RegExp.escape(...)` can
            // resolve and run through that property instead of a compiler
            // intrinsic.
            _ if Self::spelled_key(p, property).as_deref() == Some("constructor") => false,
            ExprKind::Identifier(name) if self.dynamic_name(name) => false,
            // The namespace is a real object of the shell's globals, so a
            // call of a member that no direct path names reads and calls it.
            ExprKind::Identifier(name) if self.shell && name == "WebAssembly" => false,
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
