// SPDX-License-Identifier: BSD-3-Clause
// Function name scope ordering follows WebKit Source/JavaScriptCore/
// bytecompiler/BytecodeGenerator.cpp. See WEBKIT-LICENSES.

//! Reserve a code block before compiling its body so recursion needs no
//! runtime function object. An expression body sees the lexical environment
//! at its definition, even when invoked by a sibling or recursive caller.

use super::*;
use crate::interpreter::SymbolMethod;
use crate::parser::FunctionId;

impl Compiler<'_> {
    pub(super) fn reserve_function(&mut self) -> usize {
        let slot = self.functions.base.unwrap_or_default() + self.functions.blocks.len();
        self.functions.blocks.push(None);
        slot
    }

    // A declaration may run before any script statement, even when its
    // source follows a const initializer. Reserve all declaration names
    // for mutual recursion and compile with all script lexicals pending.
    pub(super) fn compile_declarations(
        &mut self,
        p: &Program,
        body: &[StmtId],
        aliases: &std::collections::HashSet<&str>,
        depth: u16,
    ) -> Result<()> {
        let mut declarations = Vec::new();
        for &stmt in body {
            if let StmtKind::Function(id) = p.stmt(stmt).kind {
                let function = p.function(id);
                let name = function.name.as_ref().expect("declaration has a name");
                let slot = self.reserve_function();
                // Body functions replaced by Annex B code must resolve via
                // the same mutable var before and after the block executes.
                if aliases.contains(name.as_str()) {
                    declarations.push((slot, id));
                    continue;
                }
                if matches!(
                    name.as_str(),
                    "undefined" | "NaN" | "Infinity" | "arguments"
                ) || self
                    .scopes
                    .last_mut()
                    .unwrap()
                    .insert(name.clone(), Entry::function(slot))
                    .is_some()
                {
                    return Err(Error::Binding {
                        offset: function.span.start.offset,
                        name: name.clone(),
                    });
                }
                declarations.push((slot, id));
            }
        }
        for (slot, id) in declarations {
            self.compile_function(p, id, slot, None, depth + 1)?;
            let function = p.function(id);
            let name = function.name.as_deref().unwrap();
            if aliases.contains(name) {
                let value = self.function_value(slot, true)?;
                self.initialize_function(name, function.span.start.offset, value)?;
            }
        }
        Ok(())
    }

    pub(super) fn direct_function(
        &mut self,
        p: &Program,
        id: FunctionId,
        reserved: Option<usize>,
        depth: u16,
    ) -> Result<usize> {
        let function = p.function(id);
        let slot = reserved.unwrap_or_else(|| self.reserve_function());
        // A named expression has a private name outside its parameter and
        // var scopes. It is invisible even to its own call's arguments.
        if function.name.is_some() {
            self.scopes.push(Scope::new());
        }
        self.compile_function(p, id, slot, function.name.as_deref(), depth)?;
        if function.name.is_some() {
            self.scopes.pop();
        }
        Ok(slot)
    }

    pub(super) fn compile_function(
        &mut self,
        p: &Program,
        id: FunctionId,
        slot: usize,
        private_name: Option<&str>,
        depth: u16,
    ) -> Result<()> {
        if depth > 96 {
            return Err(Error::Limit);
        }
        let function = p.function(id);
        let params = p.parameter_patterns.get(&id);
        let hidden =
            params.map(|_| arguments::body_names(p, &function.body, self.hidden_body_names));
        let refs = &self.argument_references.functions[id.0];
        let kind = refs.kind.clone();
        let mut child = Compiler::new(
            self.scopes,
            self.functions,
            self.shell,
            self.argument_references,
            self.block_names,
        );
        child.level = self.level + 1;
        #[cfg(feature = "baseline-jit")]
        {
            child.chain_owner = Some(slot);
        }
        child.strict = function.strict;
        child.optimizing_shape = !refs.accesses_properties;
        child.unshared_locals = !refs.shares_locals;
        child.eval_context = refs.eval_context(self.eval_context);
        child.async_generator = function.is_async && function.is_generator;
        // Local functions inherit strict name resolution. A nested class
        // supplies its own context for super and initialization.
        child.in_static_block =
            self.in_static_block && matches!(kind, FunctionKind::Callable | FunctionKind::Ordinary);
        child.instance_fields = self.instance_fields;
        child.emit("op_enter", &[])?;
        if let Some(name) = private_name {
            let callee = child.snapshot(interpreter::CALLEE as i32)?;
            child.scopes[child.base - 1]
                .insert(name.into(), Entry::private_function(child.level, callee));
        }
        child.hidden_body_names = hidden.as_ref().or(self.hidden_body_names);
        let parameters = child.parameters(p, id, depth)?;
        child.hidden_body_names = self.hidden_body_names;
        // Computed keys, nested defaults and callbacks created during
        // binding must all resolve names outside the body scope.
        if params.is_some() {
            child.scopes.push(Scope::new());
        }
        if function.is_generator {
            // Evaluate and bind parameters at call time, before parking the
            // activation. The first next never supplies an expression value.
            child.emit("op_yield", &[Unsigned(0), Register(child.completion)])?;
        }
        child.body(p, &function.body, Some(id), depth)?;
        if params.is_some() {
            child.leave_scope();
        }
        let length = params.map_or_else(
            || function.params.len(),
            |params| {
                params
                    .iter()
                    .take_while(|p| !p.rest && p.init.is_none())
                    .count()
            },
        );
        let length = length.try_into().map_err(|_| Error::Limit)?;
        let kind = if function.is_async || function.is_generator {
            let name = function.name.clone();
            let class_member = kind.is_class_member();
            if function.is_generator {
                FunctionKind::Generator {
                    is_async: function.is_async,
                    name,
                    length,
                    class_member,
                }
            } else {
                FunctionKind::Async {
                    name,
                    length,
                    class_member,
                }
            }
        } else {
            kind
        };
        let mut block = child.finish(parameters, kind)?;
        block.function_info = Some(interpreter::FunctionInfo {
            needs_callee: !function.strict
                && params.is_none()
                && self.argument_references.functions[id.0].arguments,
            length,
            name: function.name.clone(),
            span: function.span.start.offset..function.span.end.offset,
        });
        #[cfg(feature = "baseline-jit")]
        self.note_chain_input(slot, &block);
        self.functions[slot] = Some(block);
        Ok(())
    }

    // Computed references can require user code for key coercion. A
    // missing 'constructor' can also denote a native function for which
    // this VM has no first-class value. Check both before evaluating args.
    pub(super) fn constructor_operand(
        &mut self,
        p: &Program,
        id: ExprId,
        depth: u16,
    ) -> Result<i32> {
        let expr = p.expr(id);
        if let ExprKind::Member {
            object, property, ..
        } = &expr.kind
            && (matches!(property, parser::Property::Computed(_))
                || matches!(property, parser::Property::Named(name) if name == "constructor"))
            && self.prototype_kind(p, *object, property).is_none()
        {
            let (base, key) = self.member(p, id, depth + 1)?;
            let key = self.computed_member_key(
                base,
                key,
                (expr.span.start.offset, expr.span.end.offset),
            )?;
            // Only check for an unrepresented native constructor here.
            // Let the VM invoke a getter in a normal frame before arguments.
            self.emit_call(
                Callee::Host(Host::CheckConstructorMember),
                &[base, key],
                (expr.span.start.offset, expr.span.end.offset),
                false,
            )?;
            return self.get_member((base, key));
        }
        self.expr(p, id, depth)
    }

    pub(super) fn call(&mut self, p: &Program, id: ExprId, next: u16) -> Result<i32> {
        let expr = p.expr(id);
        let (callee, arguments, optional, construct) = match &expr.kind {
            ExprKind::Call {
                callee,
                arguments,
                optional,
            } => (*callee, arguments, *optional, false),
            ExprKind::Construct { callee, arguments } => (*callee, arguments, false, true),
            _ => unreachable!(),
        };
        let call = p.operation_span(id);
        let offset = call.0;
        if let Some(value) = self.array_join_call(p, id, next)? {
            return Ok(value);
        }
        let unsupported = || Error::Unsupported {
            offset,
            feature: "call target",
        };
        if matches!(p.expr(callee).kind, ExprKind::Super) {
            return self.super_call(p, arguments, call, next);
        }
        let spread = spread::contains(p, arguments);
        if !construct
            && !optional
            && matches!(&p.expr(callee).kind, ExprKind::Identifier(name) if name == "eval")
        {
            return self.direct_eval(p, arguments, call, next);
        }
        // Parentheses preserve a member reference, but a chain ending in
        // a call produces a plain value with no receiver.
        let member = match p.expr(callee).kind {
            ExprKind::OptionalChain(inner)
                if matches!(p.expr(inner).kind, ExprKind::Member { .. }) =>
            {
                inner
            }
            _ => callee,
        };
        let is_sum_precise = matches!(&p.expr(member).kind, ExprKind::Member { object, property, .. }
            if matches!(self.method(p, *object, property), Some(Host::SumPrecise)));
        if spread && construct {
            return Err(Error::Unsupported {
                offset,
                feature: "spread in host constructor",
            });
        }
        if spread && is_sum_precise {
            // Spread into a host call cannot feed the lowered sumPrecise loop.
            return Err(Error::Unsupported {
                offset,
                feature: "spread in host call",
            });
        }
        if construct && is_sum_precise {
            // The marker only lowers a plain call.
            return Err(unsupported());
        }
        let mut inputs = Vec::new();
        let mut receiver = None;
        let callee = match &p.expr(member).kind {
            ExprKind::Member {
                object, property, ..
            } => {
                let host = self.method(p, *object, property);
                match host {
                    // A spread cannot feed a direct host call. These namespaces
                    // are real objects, so their functions are read and called.
                    Some(
                        Host::WebAssembly(_)
                        | Host::BigIntAsIntN
                        | Host::BigIntAsUintN
                        | Host::NumberIsNaN
                        | Host::NumberIsFinite
                        | Host::NumberIsInteger
                        | Host::NumberIsSafeInteger
                        | Host::ParseInt
                        | Host::ParseFloat
                        | Host::Math(_),
                    ) if spread => {
                        return self.member_call(p, id, member, None, next);
                    }
                    Some(host) if !host.takes_receiver() => Callee::Host(host),
                    _ => return self.member_call(p, id, member, host, next),
                }
            }
            ExprKind::Function(id)
                if p.function(*id).name.is_some() || p.function(*id).is_generator =>
            {
                Callee::Register(self.expr(p, callee, next)?)
            }
            ExprKind::Function(id) | ExprKind::Arrow { function: id, .. } => {
                Callee::Function(self.direct_function(p, *id, None, next)?)
            }
            ExprKind::Identifier(name) if self.dynamic_name(name) => {
                let (function, base) = self.identifier_call(name, offset)?;
                receiver = base;
                Callee::Register(function)
            }
            ExprKind::Identifier(name) => match self.resolve(name)? {
                Some(Binding::Function(index)) => Callee::Function(index),
                Some(Binding::Local { slot, .. }) => {
                    // Evaluate the callee before any argument can reassign it.
                    Callee::Register(self.load(slot)?)
                }
                None if name == "Promise"
                    || (self.shell
                        && (matches!(
                            name.as_str(),
                            "WebAssemblyMemoryMode"
                                | "drainMicrotasks"
                                | "createGlobalObject"
                                | "runString"
                                | "checkModuleSyntax"
                                | "checkScriptSyntax"
                                | "setTimeout"
                                | "quit"
                        ) || (self.argument_references.dynamic
                            && matches!(
                                name.as_str(),
                                "parseInt" | "parseFloat" | "isNaN" | "isFinite"
                            )))) =>
                {
                    Callee::Register(self.identifier(name, offset)?)
                }
                // Shell hints have no effect on interpreted frames. Preserve
                // TDZ checks and the observable lookup of a class method.
                None if self.shell
                    && matches!(
                        name.as_str(),
                        "noInline" | "neverInlineFunction" | "noDFG" | "noFTL"
                    )
                    && let [arg] = arguments.as_slice()
                    && match &p.expr(*arg).kind {
                        ExprKind::Identifier(id) if self.dynamic_name(id) => {
                            // Eval-visible functions can live on the global object.
                            // Preserve lookup effects even for a no-op hint.
                            self.identifier(id, p.expr(*arg).span.start.offset)?;
                            true
                        }
                        ExprKind::Identifier(id) => matches!(
                            self.resolve(id)?,
                            Some(Binding::Function(_) | Binding::Local { .. })
                        ),
                        ExprKind::Member { .. } => {
                            self.expr(p, *arg, next)?;
                            true
                        }
                        _ => false,
                    } =>
                {
                    return self.constant(Word::UNDEFINED);
                }
                None => match self.builtin(name) {
                    // The RegExp builtin frame chooses pattern and flags
                    // conversion at run time, in native order. Call the
                    // constructor value so direct construction uses it too.
                    Some(Host::RegExpConstructor) => {
                        Callee::Register(self.identifier(name, offset)?)
                    }
                    // A spread has no fixed argument list for a host call, so
                    // the function value takes it and converts in its frame.
                    Some(
                        Host::ParseInt
                        | Host::ParseFloat
                        | Host::IsNaN
                        | Host::IsFinite
                        | Host::Number
                        | Host::BigInt,
                    ) if spread => Callee::Register(self.identifier(name, offset)?),
                    // The function value converts its argument in its own frame, which
                    // is what a stack trace shows, and takes a spread or a replacement.
                    Some(Host::Uri(_)) => Callee::Register(self.identifier(name, offset)?),
                    Some(host) => Callee::Host(host),
                    None if optional || name == "Proxy" => {
                        Callee::Register(self.identifier(name, offset)?)
                    }
                    None if self.is_hidden_name(name) => return self.missing_in_default(name),
                    None if self.plain_free_name(name) => {
                        Callee::Register(self.identifier(name, offset)?)
                    }
                    None => return Err(unsupported()),
                },
                _ => return Err(unsupported()),
            },
            ExprKind::Class(_)
            | ExprKind::Assignment { .. }
            | ExprKind::This
            | ExprKind::TaggedTemplate { .. }
            | ExprKind::Construct { .. }
            | ExprKind::Call { .. }
            | ExprKind::Conditional { .. }
            | ExprKind::DynamicImport(_)
            | ExprKind::OptionalChain(_) => Callee::Register(self.expr(p, callee, next)?),
            ExprKind::Binary { .. } => Callee::Register(self.expr(p, callee, next)?),
            // These literals are never callable; the call throws the TypeError.
            ExprKind::RegExp { .. }
            | ExprKind::Array(_)
            | ExprKind::Object(_)
            | ExprKind::ObjectLiteral(_) => Callee::Register(self.expr(p, callee, next)?),
            _ if optional => Callee::Register(self.expr(p, callee, next)?),
            _ => return Err(unsupported()),
        };
        if optional && let Callee::Register(function) = callee {
            self.guard_nullish(function)?;
        }
        if spread {
            let target = match callee {
                Callee::Function(index) => Callee::Function(index),
                Callee::Register(reg) => Callee::Register(reg),
                Callee::Array(_)
                | Callee::ModuleJson
                | Callee::CheckSourceSyntax(_)
                | Callee::RunStringGlobal
                | Callee::CaptureStack { .. }
                | Callee::Template(_)
                | Callee::Import { .. }
                | Callee::Host(_) => {
                    return Err(Error::Unsupported {
                        offset,
                        feature: "spread in host call",
                    });
                }
            };
            let args = self.spread_arguments(p, arguments, next)?;
            let receiver = match receiver {
                Some(r) => r,
                None => self.constant(Word::UNDEFINED)?,
            };
            return self.emit_varargs(target, receiver, args, call, CallKind::Call);
        }
        self.eval_arguments(p, arguments, &mut inputs, next)?;
        if let Callee::Host(Host::Number) = callee
            && let Some(first) = inputs.first_mut()
        {
            // ToNumeric runs the argument's conversion hooks in order before
            // the number, or the BigInt's number, is taken.
            *first = self.primitive(*first, call, conversion::Hint::Number)?;
        }
        if let Callee::Host(Host::BigInt) = callee
            && !construct
            && let Some(first) = inputs.first_mut()
        {
            // BigInt(value) runs ToPrimitive(value, number) before checking
            // NumberToBigInt or ToBigInt; `new BigInt` rejects before coercion.
            *first = self.primitive(*first, call, conversion::Hint::BigInt)?;
        }
        if let Callee::Host(host @ (Host::ParseInt | Host::ParseFloat)) = callee
            && !construct
            && let Some(first) = inputs.first_mut()
        {
            // ToString of the argument runs its conversion hooks first, then
            // the radix converts. A constant has no hooks and the host takes
            // its text and number itself, so a plain call adds nothing.
            *first = self.string_argument(*first, call)?;
            if matches!(host, Host::ParseInt)
                && let Some(radix) = inputs.get_mut(1)
            {
                *radix = self.primitive(*radix, call, conversion::Hint::Number)?;
            }
        }
        if let Callee::Host(Host::IsNaN | Host::IsFinite) = callee
            && !construct
            && let Some(first) = inputs.first_mut()
        {
            // ToNumber of the argument runs its conversion hooks in order.
            *first = self.primitive(*first, call, conversion::Hint::Number)?;
        }
        if let Callee::Host(Host::String) = callee
            && let Some(first) = inputs.first_mut()
        {
            // ToString runs the argument's conversion hooks in order before
            // the string, or the wrapper around it, is made.
            *first = self.string_argument(*first, call)?;
        }
        if let Callee::Host(host @ (Host::BigIntAsIntN | Host::BigIntAsUintN)) = callee
            && !construct
        {
            return self.bigint_as_n(host, &inputs, call);
        }
        if let Callee::Host(Host::Symbol(SymbolMethod::For)) = callee
            && !construct
        {
            return self.symbol_for(&inputs, call);
        }
        if let Callee::Host(Host::Symbol(SymbolMethod::Create)) = callee
            && !construct
        {
            return self.symbol_create(&inputs, call);
        }
        if let Callee::Host(Host::SumPrecise) = callee {
            if construct {
                return Err(unsupported());
            }
            return self.sum_precise(&inputs, call);
        }
        self.emit_call_with_receiver(callee, &inputs, call, construct, receiver)
    }

    // Ordinary Get bytecodes let length and index getters suspend the
    // caller, mutate later entries or unwind through the enclosing handler.
    // Snapshot every index, including holes, without consulting @@iterator.
    pub(super) fn snapshot_arguments(&mut self, list: i32, call: (usize, usize)) -> Result<i32> {
        // The immediately following varargs instruction snapshots the list
        // and charges for each argument. Only materialize a second array if
        // a lookup may have to suspend for script.
        let args = self.snapshot(list)?;
        let plain = self.emit_call(Callee::Host(Host::PlainArguments), &[list], call, false)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(plain)], done)?;
        let key = self.constant(RuntimeValue::text("length"))?;
        let length = self.get_member((list, key))?;
        let length = self.primitive(length, call, conversion::Hint::Number)?;
        let count = self.emit_call(Callee::Host(Host::ArgumentCount), &[length], call, false)?;
        let zero = self.constant(Word::from_i32(0))?;
        self.emit("op_new_array_with_size", &[Register(args), Register(zero)])?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        self.out.bind(step)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(index), Register(count)],
            done,
        )?;
        let value = self.get_member((list, index))?;
        self.set_member((args, index), value, true)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        Ok(args)
    }

    /// Capture the adder once, before opening the iterator. A script method
    /// runs in a real frame so it can throw, mutate the source or retain this.
    pub(super) fn collection_from(
        &mut self,
        constructor: interpreter::CollectionConstructor,
        new_target: i32,
        source: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        use crate::objects::CollectionKind;
        let kind = constructor.kind();
        let source = self.snapshot(source)?;
        // GetPrototypeFromConstructor may run a trap before the adder lookup.
        let prototype = self.iterator_member(new_target, "prototype")?;
        let result = self.emit_call(
            Callee::Host(Host::AllocateCollection(constructor)),
            &[new_target, prototype],
            call,
            false,
        )?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(source)], done)?;
        let method = self.iterator_member(
            result,
            if kind == CollectionKind::Map {
                "set"
            } else {
                "add"
            },
        )?;
        let adder = self.emit_call(
            Callee::Host(Host::CollectionAdder(constructor)),
            &[method],
            call,
            false,
        )?;
        let iterator = self.open_sync_iterator(source, true, enumeration::Consumer::Collection)?;
        self.emit_call(
            Callee::Host(Host::CollectionSourceLimit),
            &[iterator.state, iterator.cursor_mode],
            call,
            false,
        )?;
        self.out.bind(step)?;
        self.iterator_next(&iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iterator.done)], done)?;
        let guard = self.protect_iterator(None)?;
        let target = Callee::Register(adder);
        if kind == CollectionKind::Map {
            let pair = self.emit_call(
                Callee::Host(Host::RequireMapEntry(constructor)),
                &[iterator.item],
                call,
                false,
            )?;
            let zero = self.constant(Word::from_i32(0))?;
            let one = self.constant(Word::from_i32(1))?;
            let key = self.get_member((pair, zero))?;
            let value = self.get_member((pair, one))?;
            self.emit_call_with_receiver(target, &[key, value], call, false, Some(result))?;
        } else {
            self.emit_call_with_receiver(target, &[iterator.item], call, false, Some(result))?;
        }
        self.finish_iterator(guard, &iterator, step)?;
        self.out.bind(done)?;
        Ok(result)
    }

    // Member lookup has already ruled out an own or inherited override.
    pub(super) fn forward_call(
        &mut self,
        target: i32,
        inputs: &[i32],
        call: (usize, usize),
        apply: bool,
    ) -> Result<i32> {
        self.emit_call(
            Callee::Host(Host::CheckFunctionMethod),
            &[target],
            call,
            false,
        )?;
        let receiver = inputs.first().copied();
        if !apply {
            // Stored primordial getters and methods still need their argument
            // conversion to run in a VM frame.
            let undefined = self.constant(Word::UNDEFINED)?;
            let this_arg = receiver.unwrap_or(undefined);
            let result = self.local()?;
            let check_bigint = self.out.new_label();
            let normal = self.out.new_label();
            let done = self.out.new_label();
            let flags = self.emit_call(
                Callee::Host(Host::IsPrimordialFlagsGetter),
                &[target],
                call,
                false,
            )?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(flags)], check_bigint)?;
            let value = self.regexp_flags_getter(&[this_arg], call)?;
            self.mov(result, value)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(check_bigint)?;
            let bigint = self.emit_call(
                Callee::Host(Host::IsPrimordialBigIntToString),
                &[target],
                call,
                false,
            )?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(bigint)], normal)?;
            let value = self.bigint_to_string_call(inputs, call)?;
            self.mov(result, value)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(normal)?;
            let value = self.emit_call_with_receiver(
                Callee::Register(target),
                inputs.get(1..).unwrap_or_default(),
                call,
                false,
                receiver,
            )?;
            self.mov(result, value)?;
            self.out.bind(done)?;
            return Ok(result);
        }
        let undefined = self.constant(Word::UNDEFINED)?;
        // Function.prototype.apply accepts nullish lists. Snapshot other
        // objects in bytecode so getters, including length coercion, can
        // suspend. Scalar validation stays with the varargs instruction.
        let list = if let Some(&input) = inputs.get(1) {
            let list = self.snapshot(input)?;
            let object = self.conversion_test("op_is_object", input)?;
            let ready = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(object)], ready)?;
            let values = self.snapshot_arguments(input, call)?;
            self.mov(list, values)?;
            self.out.bind(ready)?;
            list
        } else {
            undefined
        };
        self.emit_varargs(
            Callee::Register(target),
            receiver.unwrap_or(undefined),
            list,
            call,
            CallKind::Call,
        )
    }

    pub(super) fn emit_varargs(
        &mut self,
        callee: Callee<Builtin>,
        receiver: i32,
        list: i32,
        call: (usize, usize),
        kind: CallKind,
    ) -> Result<i32> {
        Ok(self.varargs_site(callee, receiver, list, call, kind)?.1)
    }

    pub(super) fn varargs_site(
        &mut self,
        callee: Callee<Builtin>,
        receiver: i32,
        list: i32,
        call: (usize, usize),
        kind: CallKind,
    ) -> Result<(usize, i32)> {
        // Like op_call, static calls use a symbolic callee register.
        let target = match callee {
            Callee::Register(reg) => reg,
            _ => self.local()?,
        };
        let dst = self.local()?;
        let free = self.local()?;
        let site = self.out.emit(
            opcode(match kind {
                CallKind::Call => "op_call_varargs",
                CallKind::Construct => "op_construct_varargs",
                CallKind::SuperConstruct => "op_super_construct_varargs",
            }),
            &[
                Register(dst),
                Register(target),
                Register(receiver),
                Register(list),
                Register(free),
                Int(0),
                Unsigned(0),
            ],
        )?;
        self.expression_spans.insert(site.offset(), call);
        self.calls.insert(site.offset(), (target, callee));
        Ok((site.offset(), dst))
    }

    pub(super) fn function_value(&mut self, index: usize, declaration: bool) -> Result<i32> {
        let dst = self.local()?;
        // Declarations materialize once in the lexical parent's frame.
        // Each evaluation of a literal instead produces a fresh object.
        self.emit(
            match (
                declaration,
                self.functions[index].as_ref().map(|block| &block.kind),
            ) {
                (true, Some(FunctionKind::Generator { is_async: true, .. })) => {
                    "op_new_async_generator_func"
                }
                (false, Some(FunctionKind::Generator { is_async: true, .. })) => {
                    "op_new_async_generator_func_exp"
                }
                (true, Some(FunctionKind::Generator { .. })) => "op_new_generator_func",
                (false, Some(FunctionKind::Generator { .. })) => "op_new_generator_func_exp",
                (true, Some(FunctionKind::Async { .. })) => "op_new_async_func",
                (false, Some(FunctionKind::Async { .. })) => "op_new_async_func_exp",
                (true, _) => "op_new_func",
                (false, _) => "op_new_func_exp",
            },
            &[
                Register(dst),
                Register(self.completion),
                Unsigned(u32::try_from(index).map_err(|_| Error::Limit)?),
            ],
        )?;
        Ok(dst)
    }

    // Keep call emission off the recursive path while compiling nested
    // bodies and arguments. All input expressions have been evaluated.
    pub(super) fn emit_call(
        &mut self,
        callee: Callee<Host>,
        inputs: &[i32],
        call: (usize, usize),
        construct: bool,
    ) -> Result<i32> {
        self.emit_call_with_receiver(callee, inputs, call, construct, None)
    }

    pub(super) fn emit_call_with_receiver(
        &mut self,
        callee: Callee<Host>,
        inputs: &[i32],
        call: (usize, usize),
        construct: bool,
        receiver: Option<i32>,
    ) -> Result<i32> {
        let kind = if construct {
            CallKind::Construct
        } else {
            CallKind::Call
        };
        self.emit_call_kind(callee, inputs, call, kind, receiver)
    }

    pub(super) fn argument_window(&mut self, inputs: &[i32], receiver: Option<i32>) -> Result<i32> {
        // The interpreter copies arguments out of the caller before the
        // call. A last argument already at the end of the register file can
        // serve as the start of the reversed argument window directly.
        let mut sources = inputs.iter().rev();
        if inputs.last() == Some(&-self.locals) {
            sources.next();
        }
        for &src in sources {
            let arg = self.local()?;
            self.mov(arg, src)?;
        }
        let this = self.local()?;
        if let Some(source) = receiver {
            self.mov(this, source)?;
        }
        Ok(this)
    }

    pub(super) fn emit_call_kind(
        &mut self,
        callee: Callee<Host>,
        inputs: &[i32],
        call: (usize, usize),
        kind: CallKind,
        receiver: Option<i32>,
    ) -> Result<i32> {
        let (dst, _) = self.emit_call_at(callee, inputs, call, kind, receiver)?;
        Ok(dst)
    }

    pub(super) fn emit_call_at(
        &mut self,
        callee: Callee<Host>,
        inputs: &[i32],
        call: (usize, usize),
        kind: CallKind,
        receiver: Option<i32>,
    ) -> Result<(i32, usize)> {
        let this = self.argument_window(inputs, receiver)?;
        let dst = self.local()?;
        // Reserve a symbolic callee in the side table. No VM pointer is embedded.
        let target = match callee {
            Callee::Register(reg) => reg,
            _ => self.local()?,
        };
        let argc = inputs.len() as u32 + 1;
        let op = if matches!(callee, Callee::Register(_)) {
            kind.opcode()
        } else {
            "op_call"
        };
        let site = self.out.emit(
            opcode(op),
            &[
                Register(dst),
                Register(target),
                Unsigned(argc),
                Unsigned(this.unsigned_abs() + FIRST_ARGUMENT as u32 - 1),
                Unsigned(0),
            ],
        )?;
        // The superclass check is a host operation on a user expression.
        // Keep its source range visible to linked sites as well as the host.
        if matches!(callee, Callee::Host(Host::ClassHeritage)) {
            self.expression_spans.insert(site.offset(), call);
        }
        let callee = match callee {
            Callee::Array(method) => Callee::Array(method),
            Callee::CaptureStack { explicit } => Callee::CaptureStack { explicit },
            Callee::CheckSourceSyntax(goal) => Callee::CheckSourceSyntax(goal),
            Callee::ModuleJson => Callee::ModuleJson,
            Callee::RunStringGlobal => Callee::RunStringGlobal,
            Callee::Template(index) => Callee::Template(index),
            Callee::Import { rejected, deferred } => Callee::Import { rejected, deferred },
            Callee::Host(host) => Callee::Host(Builtin {
                host,
                offset: site.offset(),
                call,
                construct: kind != CallKind::Call,
            }),
            Callee::Function(index) => {
                self.expression_spans.insert(site.offset(), call);
                Callee::Function(index)
            }
            Callee::Register(reg) => {
                self.expression_spans.insert(site.offset(), call);
                Callee::Register(reg)
            }
        };
        self.calls.insert(site.offset(), (target, callee));
        Ok((dst, site.offset()))
    }
}
