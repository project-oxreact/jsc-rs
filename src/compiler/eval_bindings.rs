// SPDX-License-Identifier: BSD-3-Clause
//! Sloppy eval may introduce a name after a function and all its children
//! have been compiled. A private, null-prototype object in a captured local
//! holds those names. At script level the object is the realm's global.
//! Ordinary lexical slots always take precedence in their own environment.

use super::*;
use bindings::Slot;
use std::collections::HashSet;

// Not a possible identifier in source text.
pub(super) const VAR_OBJECT: &str = "eval.vars";
const WITH_OBJECT: &str = "with.object";

pub(super) fn var_scope(scopes: &[Scope]) -> Option<usize> {
    scopes.iter().rposition(|s| s.contains_key(VAR_OBJECT))
}

/// JavaScriptCore lets a script consisting only of simple literal
/// `var name = value` statements create its global properties even when an
/// earlier script left script-lexical bindings with those names. Any other
/// statement or initializer keeps the duplicate error.
pub(super) fn simple_constant_var_script(p: &Program, body: &[StmtId]) -> bool {
    !body.is_empty()
        && body.iter().all(|&id| {
            let StmtKind::Declaration(declaration) = &p.stmt(id).kind else {
                return false;
            };
            declaration.kind == DeclKind::Var
                && declaration.bindings.len() == 1
                && declaration.bindings[0].init.is_some_and(|init| {
                    matches!(
                        p.expr(init).kind,
                        ExprKind::Number(_)
                            | ExprKind::String(_)
                            | ExprKind::Bool(_)
                            | ExprKind::Null
                            | ExprKind::Object(_)
                            | ExprKind::ObjectLiteral(_)
                            | ExprKind::Array(_)
                    ) || matches!(
                        p.expr(init).kind,
                        ExprKind::Unary {
                            op: UnaryOp::Minus,
                            argument,
                        } if matches!(p.expr(argument).kind, ExprKind::Number(_))
                    )
                })
        })
}

pub(super) fn declarations<'p>(p: &'p Program, body: &[StmtId]) -> Vec<&'p str> {
    let mut names: Vec<_> = Compiler::var_bindings(p, body)
        .into_iter()
        .map(|(name, _, _)| name)
        .collect();
    names.extend(body.iter().filter_map(|&id| match p.stmt(id).kind {
        StmtKind::Function(id) => p.function(id).name.as_deref(),
        _ => None,
    }));
    names.sort_unstable();
    names.dedup();
    names
}

impl Compiler<'_> {
    // Later scripts can introduce lexicals visible even to functions
    // compiled before the load. Resolve these via the realm, keeping block
    // and eval declarations local. Validate before publishing any names.
    pub(super) fn prepare_script_environment(
        &mut self,
        p: &Program,
        body: &[StmtId],
    ) -> Result<()> {
        self.reserve_lexicals(p, body)?;
        let mut names: Vec<_> = self.scopes.pop().unwrap().into_keys().collect();
        names.sort_unstable();
        self.scopes.push(Scope::new());
        let mut keys = Vec::new();
        for name in names {
            let conflict = self.scopes[0].get(&name).is_some_and(|e| e.lexical);
            let key = self.constant(RuntimeValue::text(&name))?;
            self.emit_call(
                Callee::Host(Host::ValidateLexical(conflict)),
                &[key],
                (0, 0),
                false,
            )?;
            keys.push(key);
        }
        self.prepare_vars(p, body, None)?;
        for key in keys {
            self.emit_call(
                Callee::Host(Host::DefineLexical(true)),
                &[key],
                (0, 0),
                false,
            )?;
        }
        Ok(())
    }

    // The pinned engine creates a function variable object after parameter
    // evaluation. Default expressions still see the enclosing variable object.
    pub(super) fn enter_var_object(&mut self) -> Result<()> {
        let object = if self.base == 0 {
            self.global_object()?
        } else {
            let dst = self.local()?;
            self.emit("op_new_object", &[Register(dst), Unsigned(0)])?;
            let null = self.constant(Word::NULL)?;
            self.emit_call(
                Callee::Host(Host::LiteralPrototype),
                &[dst, null],
                (0, 0),
                false,
            )?;
            dst
        };
        self.scopes
            .last_mut()
            .unwrap()
            .insert(VAR_OBJECT.into(), Entry::local(self.level, object, false));
        Ok(())
    }

    /// Whether a sloppy direct eval can add a variable to this function.
    /// Only one inside its own source can: an eval in another function
    /// declares into that function, and one in the script into the global
    /// object, which every lookup reaches anyway.
    fn may_declare_by_eval(&self, p: &Program, owner: Option<parser::FunctionId>) -> bool {
        match owner {
            Some(id) if self.base != 0 => {
                let span = p.function(id).span;
                let calls = &self.argument_references.eval_calls;
                let first = calls.partition_point(|&at| at < span.start.offset);
                calls.get(first).is_some_and(|&at| at < span.end.offset)
            }
            _ => self.argument_references.direct_eval,
        }
    }

    pub(super) fn prepare_vars(
        &mut self,
        p: &Program,
        body: &[StmtId],
        owner: Option<parser::FunctionId>,
    ) -> Result<()> {
        // The write scan also sees block locals and parameters. A candidate
        // alone doesn't require a global object in the entry block.
        if !self.eval
            && ((self.base == 0 && self.functions.dynamic_globals)
                || (!self.strict && self.may_declare_by_eval(p, owner)))
        {
            self.enter_var_object()?;
        }
        if !self.object_vars() {
            return self.hoist_vars(p, body);
        }
        let scope = var_scope(self.scopes).ok_or(Error::Unsupported {
            offset: 0,
            feature: "eval variable environment",
        })?;
        let Binding::Local { slot, .. } = self.scopes[scope][VAR_OBJECT].binding else {
            unreachable!()
        };
        let functions: HashSet<_> = body
            .iter()
            .filter_map(|&id| match p.stmt(id).kind {
                StmtKind::Function(id) => p.function(id).name.as_deref(),
                _ => None,
            })
            .collect();
        let mut names = declarations(p, body);
        let explicit: HashSet<_> = names.iter().copied().collect();
        for &id in p.sloppy_hoists.get(&None).into_iter().flatten() {
            let name = p.function(id).name.as_deref().unwrap();
            if !self.annex_blocked(scope, name) {
                names.push(name);
            }
        }
        names.sort_unstable();
        names.dedup();
        names.sort_by_key(|name| !functions.contains(name));
        if names.is_empty() {
            return Ok(());
        }
        let object = self.load(slot)?;
        let allow_lexical_shadow = self.loaded && self.eval && simple_constant_var_script(p, body);
        let mut bindings = Vec::new();
        for name in names {
            if self.scopes[scope].contains_key(name) {
                continue;
            }
            let key = self.constant(RuntimeValue::text(name))?;
            let (condition, skip) = if scope == 0 {
                let check = Host::GlobalDeclaration {
                    function: functions.contains(name),
                    annex: !explicit.contains(name),
                    allow_lexical_shadow,
                };
                (
                    self.emit_call(Callee::Host(check), &[key], (0, 0), false)?,
                    "op_jfalse",
                )
            } else {
                (
                    self.emit_call(
                        Callee::Host(Host::Object(interpreter::ObjectMethod::HasOwn)),
                        &[object, key],
                        (0, 0),
                        false,
                    )?,
                    "op_jtrue",
                )
            };
            // A true GlobalDeclaration result requires a fresh descriptor.
            // Once the prologue succeeds GLOBAL_VAR_ATTRIBUTES makes that
            // property non-configurable, so neither deletion nor a later
            // script lexical can displace it. Existing var properties may
            // be configurable and must still take the full lookup path.
            if scope == 0 && !self.eval && self.functions.loadable && explicit.contains(name) {
                self.global_guards.insert(name.into(), (object, condition));
            }
            bindings.push((key, condition, skip));
        }
        let value = self.constant(Word::UNDEFINED)?;
        let attrs = if self.eval && !self.loaded {
            interpreter::FIELD_ATTRIBUTES
        } else {
            interpreter::GLOBAL_VAR_ATTRIBUTES
        };
        for (key, condition, branch) in bindings {
            let skip = self.out.new_label();
            self.out
                .branch(opcode(branch), &[Register(condition)], skip)?;
            self.define_data(object, key, value, attrs)?;
            self.out.bind(skip)?;
        }
        Ok(())
    }

    // Function declaration instantiation targets the variable environment
    // itself. Catch parameters and object environments affect reads in the
    // function body, never the destination of the hoisted function.
    pub(super) fn initialize_function(
        &mut self,
        name: &str,
        offset: usize,
        value: i32,
    ) -> Result<()> {
        if !self.object_vars() {
            return self.initialize_name(DeclKind::Var, name, offset, value);
        }
        let index = var_scope(self.scopes).expect("prepared variable scope");
        let scope = &self.scopes[index];
        if let Some(entry) = scope.get(name) {
            return match entry.binding {
                Binding::Local {
                    slot,
                    mutable: true,
                } => self.store(slot, value),
                _ => Err(Error::Binding {
                    offset,
                    name: name.into(),
                }),
            };
        }
        let Binding::Local { slot, .. } = scope[VAR_OBJECT].binding else {
            unreachable!()
        };
        let object = self.load(slot)?;
        let key = self.constant(RuntimeValue::text(name))?;
        self.set_member((object, key), value, false)
    }

    pub(super) fn annex_blocked(&self, scope: usize, name: &str) -> bool {
        self.scopes[scope..]
            .iter()
            .any(|s| s.get(name).is_some_and(|entry| entry.lexical))
    }

    pub(super) fn object_vars(&self) -> bool {
        self.loaded
            || (self.eval && !self.strict)
            || (self.base == 0 && self.functions.dynamic_globals)
    }

    pub(super) fn mutable_functions<'p>(
        &mut self,
        p: &'p Program,
        body: &[StmtId],
        aliases: &mut HashSet<&'p str>,
    ) -> Result<()> {
        let all = self.functions.base.is_some() || self.functions.dynamic_globals;
        if !all && self.block_names.mutable_names.is_empty() {
            return Ok(());
        }
        for &id in body {
            if let StmtKind::Function(id) = p.stmt(id).kind {
                let name = p.function(id).name.as_deref().unwrap();
                if !all && !self.block_names.mutable_names.contains(name) {
                    continue;
                }
                if !self.object_vars() && !self.scopes.last().unwrap().contains_key(name) {
                    let entry = Entry::local(self.level, self.local()?, true);
                    self.scopes.last_mut().unwrap().insert(name.into(), entry);
                }
                aliases.insert(name);
            }
        }
        Ok(())
    }

    // Use a fresh captured register for each iteration. The scope exists
    // only in the compiler: branches and exception handlers outside this
    // statement have no references to it, so no runtime pop is required.
    pub(super) fn with_statement(
        &mut self,
        p: &Program,
        object: ExprId,
        body: StmtId,
        depth: u16,
    ) -> Result<()> {
        let span = p.expr(object).span;
        let call = (span.start.offset, span.end.offset);
        let input = self.expr(p, object, depth)?;
        self.scopes.push(Scope::new());
        if !self.controls.is_empty() {
            self.fresh_environment()?;
        }
        self.emit_call(
            Callee::Host(Host::ObjectHasOwnTarget),
            &[input],
            call,
            false,
        )?;
        let boxed = self.emit_call(Callee::Host(Host::ObjectValue), &[input], call, false)?;
        self.scopes
            .last_mut()
            .unwrap()
            .insert(WITH_OBJECT.into(), Entry::local(self.level, boxed, false));
        self.reset_completion()?;
        self.statement(p, body, depth)?;
        self.leave_scope();
        Ok(())
    }

    pub(super) fn environments_for<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = (usize, Slot, bool)> + 'a {
        self.scopes
            .iter()
            .enumerate()
            .rev()
            .take_while(move |(_, scope)| !scope.contains_key(name))
            .filter_map(|(index, scope)| {
                let with = scope.get(WITH_OBJECT);
                let entry = with.or_else(|| scope.get(VAR_OBJECT))?;
                let Binding::Local { slot, .. } = entry.binding else {
                    unreachable!()
                };
                Some((index, slot, with.is_some()))
            })
    }

    pub(super) fn has_with(&self, name: &str) -> bool {
        self.environments_for(name).any(|(_, _, with)| with)
    }

    // A declarative or global binding supplies undefined as the implicit
    // receiver. Only a successful with binding supplies its object.
    pub(super) fn identifier_call(
        &mut self,
        name: &str,
        offset: usize,
    ) -> Result<(i32, Option<i32>)> {
        if !self.has_with(name) {
            return Ok((self.identifier(name, offset)?, None));
        }
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = self.snapshot(undefined)?;
        let object = self.resolve_reference(name, Some(receiver), false)?;
        let function = self.read_object_name(name, offset, object, false)?;
        Ok((function, Some(receiver)))
    }

    fn check_unscopables(&mut self, object: i32, key: i32, next: Label) -> Result<()> {
        let symbol = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::Unscopables)),
            &[],
            (0, 0),
            false,
        )?;
        let exclusions = self.get_member((object, symbol))?;
        let check = self.conversion_test("op_is_object", exclusions)?;
        let allowed = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(check)], allowed)?;
        let blocked = self.get_member((exclusions, key))?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(blocked)], next)?;
        self.out.bind(allowed)?;
        Ok(())
    }

    // Keep the slot-only path for scripts which neither observe the global
    // object nor redeclare or assign host bindings.
    pub(super) fn observes_globals(&self, p: &Program, body: &[StmtId]) -> bool {
        p.expressions.iter().any(|expr| {
            let target = match &expr.kind {
                ExprKind::Identifier(name) => return name == "globalThis",
                ExprKind::Update { argument, .. }
                | ExprKind::Unary {
                    op: UnaryOp::Delete,
                    argument,
                } => *argument,
                ExprKind::Assignment { target, .. } => *target,
                _ => return false,
            };
            match &p.expr(target).kind {
                ExprKind::Identifier(name) => self.host_global(name),
                ExprKind::Member {
                    object, property, ..
                } if matches!(p.expr(*object).kind, ExprKind::This) => {
                    Self::spelled_key(p, property).is_none_or(|key| self.host_global(&key))
                }
                ExprKind::Member { object, .. } => matches!(&p.expr(*object).kind,
                    ExprKind::Identifier(name) if self.host_global(name)),
                _ => false,
            }
        }) || declarations(p, body)
            .into_iter()
            .any(|name| self.host_global(name))
            || p.sloppy_hoists
                .get(&None)
                .into_iter()
                .flatten()
                .any(|&id| self.host_global(p.function(id).name.as_deref().unwrap()))
    }

    pub(super) fn mutable_intrinsic(&self, name: &str) -> bool {
        matches!(
            name,
            "Array"
                | "Map"
                | "FinalizationRegistry"
                | "WeakRef"
                | "WeakMap"
                | "WeakSet"
                | "Set"
                | "Iterator"
                | "DisposableStack"
                | "AsyncDisposableStack"
                | "Object"
                | "Reflect"
                | "Date"
        ) || interpreter::is_error_global(name)
            || (self.shell
                && matches!(
                    name,
                    "load"
                        | "Math"
                        | "SharedArrayBuffer"
                        | "Atomics"
                        | "$"
                        | "$262"
                        | "waiterListSize"
                        | "finalizationRegistryLiveCount"
                        | "finalizationRegistryDeadCount"
                        | "releaseWeakRefs"
                ))
    }

    pub(super) fn dynamic_name(&self, name: &str) -> bool {
        // Configurable global bindings can be replaced or deleted
        // independently of the realm's intrinsics, even without eval.
        if self.mutable_intrinsic(name) && self.binding(name).is_none() {
            return true;
        }
        // JSC binds references in the function itself directly to its
        // parameter slots. With non-simple parameters a later eval can
        // introduce a distinct body var visible to nested code, including
        // closures and lookups through a with environment.
        if !self.is_script() && self.scopes[self.base].contains_key(name) && !self.has_with(name) {
            return false;
        }
        // For a possible implicit global, wait for lexical resolution at
        // the use site. resolve_reference can fetch the global object
        // directly when no variable environment was needed at entry.
        let mutable = self.block_names.mutable_names.contains(name);
        (self.functions.base.is_some()
            || self.functions.dynamic_globals
            || self.argument_references.dynamic
            || mutable)
            && name != "this"
            && !name.contains('.')
            && (self.environments_for(name).next().is_some()
                || (mutable && self.binding(name).is_none()))
            && (self.shell
                || name != "WebAssembly"
                    && (self.functions.loadable || !builtins::is_buffer_constructor(name)))
    }

    // Only the declaring compiler owns these registers. A nearer lexical,
    // eval variable object or with environment always wins.
    fn global_guard(&self, name: &str) -> Option<(i32, i32)> {
        let guard = *self.global_guards.get(name)?;
        match self.environments_for(name).next() {
            Some((0, _, false)) => Some(guard),
            _ => None,
        }
    }

    // Resolve before the RHS. A call on the RHS may itself add a closer
    // binding. An undefined register means continue with static resolution.
    pub(super) fn resolve_object(&mut self, name: &str) -> Result<i32> {
        self.resolve_reference(name, None, false)
    }

    /// The same for a reference that only `read_object_name` and
    /// `write_object_name` use, which reach a guarded global without it.
    pub(super) fn resolve_target_object(&mut self, name: &str) -> Result<i32> {
        self.resolve_reference(name, None, true)
    }

    /// Fused `ScriptLexicals` + `HasProperty` + `Get` for an ordinary global
    /// identifier read when no `with`, `eval` variable environment, or lexical
    /// binding can intercept the lookup.
    pub(super) fn read_single_global(&mut self, name: &str, typeof_: bool) -> Result<Option<i32>> {
        if self.binding(name).is_some() {
            return Ok(None);
        }
        let check_lexical = {
            let mut envs = self.environments_for(name);
            match (envs.next(), envs.next()) {
                (None, None) => false,
                (Some((0, _, false)), None) => self.functions.loadable,
                _ => return Ok(None),
            }
        };
        // Non-writable, non-configurable own data properties of globalThis
        // cannot be shadowed by global lexicals or intercepted by a prototype.
        match name {
            "undefined" => return self.constant(Word::UNDEFINED).map(Some),
            "NaN" => return self.constant(Word::nan()).map(Some),
            "Infinity" => {
                return self
                    .constant(Word::from_number_purified(f64::INFINITY))
                    .map(Some);
            }
            _ => {}
        }
        // The call names a constant, so no argument is copied into its frame.
        let key = self.constant(RuntimeValue::text(name))?;
        self.emit_call(
            Callee::Host(Host::ReadGlobal {
                key: (key - FIRST_CONSTANT_REGISTER) as u32,
                check_lexical,
                typeof_,
            }),
            &[],
            (0, 0),
            false,
        )
        .map(Some)
    }

    fn resolve_reference(
        &mut self,
        name: &str,
        receiver: Option<i32>,
        target_only: bool,
    ) -> Result<i32> {
        let result = self.local()?;
        let done = self.out.new_label();
        if let Some((global, guard)) = self.global_guard(name) {
            if !target_only {
                self.mov(result, global)?;
            }
            self.out
                .branch(opcode("op_jtrue"), &[Register(guard)], done)?;
        }
        let undefined = self.constant(Word::UNDEFINED)?;
        self.mov(result, undefined)?;
        let key = self.constant(RuntimeValue::text(name))?;
        let slots: Vec<_> = self.environments_for(name).collect();
        for (index, slot, with) in slots {
            if with && index < self.base {
                self.scopes[index].get_mut(WITH_OBJECT).unwrap().captured = true;
            }
            if index == 0 && !with && self.functions.loadable {
                let lexical =
                    self.emit_call(Callee::Host(Host::ScriptBinding), &[key], (0, 0), false)?;
                self.mov(result, lexical)?;
                self.out
                    .branch(opcode("op_jtrue"), &[Register(result)], done)?;
            }
            let object = self.load(slot)?;
            let has = self.local()?;
            self.emit(
                "op_in_by_val",
                &[Register(has), Register(object), Register(key)],
            )?;
            let next = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(has)], next)?;
            if with {
                self.check_unscopables(object, key, next)?;
                if let Some(receiver) = receiver {
                    self.mov(receiver, object)?;
                }
            }
            self.mov(result, object)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(next)?;
        }
        if self.binding(name).is_none() && !self.scopes[0].contains_key(VAR_OBJECT) {
            let global = self.global_object()?;
            let has = self.local()?;
            self.emit(
                "op_in_by_val",
                &[Register(has), Register(global), Register(key)],
            )?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(has)], done)?;
            self.mov(result, global)?;
        }
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn delete_object_name(&mut self, name: &str) -> Result<i32> {
        let object = self.resolve_object(name)?;
        let fallback = self.constant(Word::from_bool(self.binding(name).is_none()))?;
        let result = self.snapshot(fallback)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], done)?;
        let key = self.constant(RuntimeValue::text(name))?;
        self.emit(
            "op_del_by_val",
            &[
                Register(result),
                Register(object),
                Register(key),
                Unsigned(1),
            ],
        )?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn read_object_name(
        &mut self,
        name: &str,
        offset: usize,
        object: i32,
        typeof_: bool,
    ) -> Result<i32> {
        let fallback = self.out.new_label();
        let done = self.out.new_label();
        // As for a store, a guarded global is read from the global object,
        // on a path after the general one.
        let guarded = self.global_guard(name);
        let fast = self.out.new_label();
        if let Some((_, guard)) = guarded {
            self.out
                .branch(opcode("op_jtrue"), &[Register(guard)], fast)?;
        }
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], fallback)?;
        let key = self.constant(RuntimeValue::text(name))?;
        if !typeof_ && self.has_with(name) {
            // An unscopables getter can remove the property after HasBinding.
            // JSC reports the missing slot on Get. A proxy gets a single
            // [[Get]] trap even if that trap returns undefined.
            let found = self.out.new_label();
            let proxy =
                self.emit_call(Callee::Host(Host::IsProxy), &[object, key], (0, 0), false)?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(proxy)], found)?;
            let present = self.local()?;
            self.emit(
                "op_in_by_val",
                &[Register(present), Register(object), Register(key)],
            )?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(present)], found)?;
            self.missing_in_default(name)?;
            self.out.bind(found)?;
        }
        if self.functions.loadable {
            self.emit_call(
                Callee::Host(Host::CheckScriptBinding(false)),
                &[object, key],
                (0, 0),
                false,
            )?;
        }
        let result = self.get_member((object, key))?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(fallback)?;
        let value = match self.binding(name) {
            Some(Binding::Local { .. } | Binding::Function(_)) => {
                self.static_identifier(name, offset)?
            }
            _ if typeof_ => self.constant(Word::UNDEFINED)?,
            _ => self.missing_in_default(name)?,
        };
        self.mov(result, value)?;
        if let Some((global, _)) = guarded {
            let end = self.out.new_label();
            self.out.branch(opcode("op_jmp"), &[], end)?;
            self.out.bind(fast)?;
            let key = self.constant(RuntimeValue::text(name))?;
            self.emit(
                "op_get_by_val",
                &[
                    Register(result),
                    Register(global),
                    Register(key),
                    Unsigned(0),
                ],
            )?;
            self.out.bind(done)?;
            self.out.bind(end)?;
        } else {
            self.out.bind(done)?;
        }
        Ok(result)
    }

    pub(super) fn write_object_name(&mut self, name: &str, object: i32, value: i32) -> Result<()> {
        let fallback = self.out.new_label();
        let done = self.out.new_label();
        let key = self.constant(RuntimeValue::text(name))?;
        // A guarded global is the script's own var, so it goes to the global
        // object with no resolution. Its store sits after the general path so
        // that neither path jumps over the other.
        let guarded = self.global_guard(name);
        let fast = self.out.new_label();
        if let Some((_, guard)) = guarded {
            self.out
                .branch(opcode("op_jtrue"), &[Register(guard)], fast)?;
        }
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], fallback)?;
        if self.strict || self.has_with(name) {
            // SetMutableBinding rechecks the captured object after RHS
            // effects. A getter can delete a global just as it can delete
            // a with binding. Do not resolve again or reread unscopables.
            let present = self.local()?;
            self.emit(
                "op_in_by_val",
                &[Register(present), Register(object), Register(key)],
            )?;
            if self.strict {
                let found = self.out.new_label();
                self.out
                    .branch(opcode("op_jtrue"), &[Register(present)], found)?;
                self.missing_in_default(name)?;
                self.out.bind(found)?;
            }
        }
        if self.functions.loadable {
            self.emit_call(
                Callee::Host(Host::CheckScriptBinding(true)),
                &[object, key],
                (0, 0),
                false,
            )?;
        }
        self.set_member((object, key), value, false)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(fallback)?;
        match self.resolve(name)? {
            Some(Binding::Local {
                slot,
                mutable: true,
            }) => self.store(slot, value)?,
            _ if !self.strict && self.is_private_function(name) => {}
            Some(Binding::Local { .. } | Binding::Function(_)) => {
                self.throw_error("TypeError", "Attempted to assign to readonly property.")?
            }
            _ if self.strict => {
                self.missing_in_default(name)?;
            }
            _ => {
                let global = self.global_object()?;
                self.set_member((global, key), value, false)?;
            }
        }
        if let Some((global, _)) = guarded {
            let end = self.out.new_label();
            self.out.branch(opcode("op_jmp"), &[], end)?;
            self.out.bind(fast)?;
            self.set_member((global, key), value, false)?;
            self.out.bind(done)?;
            self.out.bind(end)?;
        } else {
            self.out.bind(done)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dynamic_embedding_has_standard_globals_only() {
        let source = "eval('var Math={n:3};var Symbol=4');with({Symbol:2}){Math.n+Symbol}
          Function('return Math.n + Symbol + parseInt(1)')()===8 &&
          eval('typeof gc+typeof print+typeof createGlobalObject')==='undefinedundefinedundefined'";
        let script = compile_with_shell(&source.encode_utf16().collect::<Vec<_>>(), false).unwrap();
        assert_eq!(script.execute(20_000).unwrap().as_bool(), Some(true));
    }
}
