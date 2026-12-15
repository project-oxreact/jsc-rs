// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Scope operand layout follows WebKit
// Source/JavaScriptCore/bytecompiler/BytecodeGenerator.cpp and runtime/
// GetPutInfo.h. Assignment check ordering follows bytecompiler/NodesCodegen.cpp
// (AssignResolveNode, ForInNode and ForOfNode). See WEBKIT-LICENSES,
// ../bytecode/WEBKIT-LICENSES
// and the repository's COPYING.LIB.

use super::*;

mod assignment_patterns;
pub(super) use assignment_patterns::pattern_writes;

/// Absolute function nesting level, independent of block nesting or recursion.
#[derive(Clone, Copy)]
pub(super) struct Slot {
    level: u32,
    reg: i32,
    // For a mapped formal, reg holds the private arguments object. The
    // visible arguments binding may be reassigned independently.
    argument: Option<u32>,
    module_cell: bool,
}

impl Slot {
    pub(super) fn local(level: u32, reg: i32) -> Self {
        Self {
            level,
            reg,
            argument: None,
            module_cell: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Binding {
    Local { slot: Slot, mutable: bool },
    Function(usize),
    Arguments,
}

#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub(super) binding: Binding,
    ready: Option<Slot>,
    pub(super) captured: bool,
    captured_ready: Option<i32>,
    pub(super) lexical: bool,
    private_function: bool,
    pub(super) private_member: Option<private::PrivateMember>,
    parameter: bool,
    // Deferred constant for a local store compiled before its initializer.
    skip_rhs: Option<i32>,
}

pub(super) type Scope = HashMap<String, Entry>;

impl Entry {
    /// The initialization flag of a binding that is checked.
    pub(super) fn ready_slot(&self) -> Option<Slot> {
        self.ready
    }

    // Namespace descriptors and compiled reads share one private heap cell.
    pub(super) fn module_cell(&mut self) -> (i32, bool) {
        let Binding::Local { slot, .. } = &mut self.binding else {
            unreachable!()
        };
        slot.module_cell = true;
        (slot.reg, self.ready.is_none())
    }

    pub(super) fn parameter(level: u32, reg: i32) -> Self {
        Self {
            parameter: true,
            ..Self::local(level, reg, true)
        }
    }

    pub(super) fn local(level: u32, reg: i32, mutable: bool) -> Self {
        Self {
            binding: Binding::Local {
                slot: Slot::local(level, reg),
                mutable,
            },
            ready: None,
            captured: false,
            captured_ready: None,
            lexical: false,
            private_function: false,
            private_member: None,
            parameter: false,
            skip_rhs: None,
        }
    }

    // A derived receiver is either uninitialized (undefined) or an object.
    // Its value doubles as its own initialization flag, shared by arrows.
    pub(super) fn derived_this(level: u32, reg: i32) -> Self {
        let mut entry = Self::local(level, reg, false);
        if let Binding::Local { slot, .. } = entry.binding {
            entry.ready = Some(slot);
        }
        entry
    }

    pub(super) fn mapped(level: u32, object: i32, index: u32) -> Self {
        Self {
            binding: Binding::Local {
                slot: Slot {
                    level,
                    reg: object,
                    argument: Some(index),
                    module_cell: false,
                },
                mutable: true,
            },
            ready: None,
            captured: false,
            captured_ready: None,
            lexical: false,
            private_function: false,
            private_member: None,
            parameter: false,
            skip_rhs: None,
        }
    }

    pub(super) fn private_function(level: u32, reg: i32) -> Self {
        Self {
            private_function: true,
            ..Self::local(level, reg, false)
        }
    }

    pub(super) fn function(index: usize) -> Self {
        Self {
            binding: Binding::Function(index),
            ready: None,
            captured: false,
            captured_ready: None,
            lexical: false,
            private_function: false,
            private_member: None,
            parameter: false,
            skip_rhs: None,
        }
    }
}

impl Compiler<'_> {
    // Record binding provenance while the lexical scope is still available.
    // No new bytecode, and no speculation on a mutable binding that happens
    // to have returned equal values. Runtime admission checks every read.
    #[cfg(feature = "baseline-jit")]
    pub(super) fn note_chain_input(&mut self, index: usize, child: &Block<Builtin>) {
        if self.loaded
            || self.eval
            || self.functions.base.is_some()
            || self.functions.chain_inputs.len() >= 1024
            || self.scopes[self.base].len() > 64
            || self.chain_owner.is_none() && self.level != 0
            || child.code.bytes.len() > 2048
        {
            return;
        }
        let mut candidate = None;
        for entry in self.scopes[self.base].values() {
            if let Binding::Local {
                slot,
                mutable: false,
            } = entry.binding
                && entry.captured
                && entry.lexical
                && !slot.module_cell
                && slot.argument.is_none()
                && slot.level == self.level
                && slot.reg < 0
            {
                if candidate.is_some() {
                    return;
                }
                candidate = Some(ChainInput {
                    owner: self.chain_owner,
                    slot: (!slot.reg) as usize,
                    ready: entry.ready.map(|flag| (!flag.reg) as usize),
                });
            }
        }
        if let Some(input) = candidate {
            // Refuse identity reads and any non-scalar pool use except
            // interpreter-only static error messages (e.g. the TDZ path).
            for item in crate::bytecode::instructions(&child.code.bytes) {
                let Ok(op) = item else { return };
                for operand in op.operands() {
                    if let crate::bytecode::Value::Register(reg) = operand.value {
                        if reg == interpreter::CALLEE as i32 {
                            return;
                        }
                        if reg >= FIRST_CONSTANT_REGISTER
                            && op.opcode().name != "op_throw_static_error"
                            && !matches!(
                                child
                                    .constants
                                    .get((reg - FIRST_CONSTANT_REGISTER) as usize),
                                Some(RuntimeValue::Scalar(_))
                            )
                        {
                            return;
                        }
                    }
                }
            }
            self.functions.chain_inputs.insert(index, input);
        }
    }

    pub(super) fn reserve_lexicals(&mut self, p: &Program, body: &[StmtId]) -> Result<()> {
        for &id in body {
            match &p.stmt(id).kind {
                StmtKind::Class(class) => {
                    self.reserve_local_lexical(class.name.as_deref().unwrap(), true)?
                }
                StmtKind::Declaration(decl) => self.reserve(p, decl)?,
                StmtKind::PatternDeclaration(pattern) => {
                    self.reserve(p, &destructuring::declarations(pattern))?
                }
                _ => {}
            }
        }
        Ok(())
    }

    // Hoisted bodies may run either side of a lexical initializer. A separate
    // flag distinguishes TDZ from an initialized binding containing undefined.
    pub(super) fn reserve(&mut self, p: &Program, decl: &Declaration) -> Result<()> {
        if decl.kind == DeclKind::Var {
            return Ok(());
        }
        for b in &decl.bindings {
            // Keep function literals in slots when initialization can be
            // repeated by a loop or bypassed by a case jump.
            let entry = if !self.argument_references.dynamic
                && self.functions.base.is_none()
                && self.controls.is_empty()
                && decl.kind == DeclKind::Const
                && b.init.is_some_and(|id| {
                    match p.expr(id).kind {
                        // A named expression needs the actual callee as its
                        // private binding, including on ordinary calls.
                        ExprKind::Function(id) => {
                            !p.function(id).is_async
                                && !p.function(id).is_generator
                                && p.function(id).name.is_none()
                        }
                        ExprKind::Arrow { function, .. } => !p.function(function).is_async,
                        _ => false,
                    }
                }) {
                Entry::function(self.reserve_function())
            } else {
                Entry::local(self.level, self.local()?, decl.kind == DeclKind::Let)
            };
            self.reserve_lexical(&b.name, entry)?;
        }
        Ok(())
    }

    pub(super) fn reserve_local_lexical(&mut self, name: &str, mutable: bool) -> Result<()> {
        let entry = Entry::local(self.level, self.local()?, mutable);
        self.reserve_lexical(name, entry)
    }

    fn reserve_lexical(&mut self, name: &str, mut entry: Entry) -> Result<()> {
        entry.lexical = true;
        let ready = self.local()?;
        // op_enter clears body slots. Blocks in loops may be re-entered.
        if name == "arguments"
            && self.scopes.len() == self.base + 1
            && let Some(Entry {
                binding: Binding::Local { slot, .. },
                ..
            }) = self.scopes[self.base].get(name).copied()
            && let Binding::Local { slot: local, .. } = entry.binding
        {
            // In the pinned engine a body-level lexical named arguments
            // exposes the implicit object until its initializer executes.
            self.mov(local.reg, slot.reg)?;
            let initialized = self.constant(Word::TRUE)?;
            self.mov(ready, initialized)?;
        } else if self.scopes.len() > self.base + 1 {
            let clear = self.constant(Word::FALSE)?;
            self.mov(ready, clear)?;
        }
        entry.ready = Some(Slot {
            level: self.level,
            reg: ready,
            argument: None,
            module_cell: false,
        });
        self.scopes
            .last_mut()
            .unwrap()
            .insert(name.to_owned(), entry);
        Ok(())
    }

    pub(super) fn declaration(
        &mut self,
        p: &Program,
        decl: &Declaration,
        depth: u16,
    ) -> Result<()> {
        for b in &decl.bindings {
            self.declarator(p, decl.kind, &b.name, b.span.start.offset, b.init, depth)?;
        }
        Ok(())
    }

    pub(super) fn declarator(
        &mut self,
        p: &Program,
        kind: DeclKind,
        name: &str,
        offset: usize,
        init: Option<ExprId>,
        depth: u16,
    ) -> Result<()> {
        if kind == DeclKind::Var && init.is_none() {
            return Ok(());
        }
        if kind == DeclKind::Const
            && !(self.loaded && self.scopes.len() == self.base + 1)
            && let Binding::Function(index) = self.scopes.last().unwrap()[name].binding
        {
            let invalid = || Error::Binding {
                offset,
                name: name.to_owned(),
            };
            let (ExprKind::Function(id) | ExprKind::Arrow { function: id, .. }) =
                p.expr(init.ok_or_else(invalid)?).kind
            else {
                return Err(invalid());
            };
            self.direct_function(p, id, Some(index), depth)?;
            return self.mark_initialized(name, offset);
        }
        let inferred = if name == "*default*" { "default" } else { name };
        let target = if kind == DeclKind::Var && self.has_with(name) {
            Some(self.resolve_target_object(name)?)
        } else {
            None
        };
        let value = match init {
            Some(id) => self.expr_with_name(p, id, depth, InferredName::Binding(inferred))?,
            None => self.constant(Word::UNDEFINED)?,
        };
        if let Some(object) = target {
            return self.write_object_name(name, object, value);
        }
        self.initialize_name(kind, name, offset, value)
    }

    // Initialization may write a const exactly once. A var initializer
    // instead assigns an existing slot, including a shadowing catch parameter.
    pub(super) fn initialize_name(
        &mut self,
        kind: DeclKind,
        name: &str,
        offset: usize,
        value: i32,
    ) -> Result<()> {
        let invalid = || Error::Binding {
            offset,
            name: name.to_owned(),
        };
        if kind == DeclKind::Var {
            if self.dynamic_name(name) {
                let object = self.resolve_target_object(name)?;
                return self.write_object_name(name, object, value);
            }
            let Some(Binding::Local {
                slot,
                mutable: true,
            }) = self.binding(name)
            else {
                return Err(invalid());
            };
            return self.store(slot, value);
        }
        if self.loaded && self.scopes.len() == self.base + 1 {
            let key = self.constant(RuntimeValue::text(name))?;
            self.emit_call(
                Callee::Host(Host::DefineLexical(kind == DeclKind::Let)),
                &[key, value],
                (offset, offset),
                false,
            )?;
            if kind.is_resource() {
                self.register_resource(value, offset, kind == DeclKind::AwaitUsing)?;
            }
            return Ok(());
        }
        let Binding::Local { slot, .. } = self.scopes.last().unwrap()[name].binding else {
            return Err(invalid());
        };
        self.store(slot, value)?;
        self.mark_initialized(name, offset)?;
        if kind.is_resource() {
            self.register_resource(value, offset, kind == DeclKind::AwaitUsing)?;
        }
        Ok(())
    }

    pub(super) fn reserve_parameter(&mut self, name: &str) -> Result<()> {
        let reg = self.local()?;
        let mut entry = Entry::parameter(self.level, reg);
        // Eval in the parameter list cannot redeclare a formal. A body
        // var with the same name gets a copy in its own scope below it.
        entry.lexical = true;
        entry.ready = Some(Slot {
            level: self.level,
            reg: self.local()?,
            argument: None,
            module_cell: false,
        });
        self.scopes[self.base].insert(name.into(), entry);
        Ok(())
    }

    // The body gets a copy of each redeclared parameter. A default callback
    // continues to see the parameter slot even after the var is reassigned.
    pub(super) fn body_var(&mut self, entry: Entry) -> Result<Entry> {
        if entry.parameter
            && let Binding::Local { slot, .. } = entry.binding
        {
            return Ok(Entry::parameter(self.level, self.load(slot)?));
        }
        // A var named arguments retains the implicit arguments binding.
        Ok(entry)
    }

    fn mark_initialized(&mut self, name: &str, offset: usize) -> Result<()> {
        if self.is_script()
            && self.scopes.len() == 1
            && matches!(name, "undefined" | "NaN" | "Infinity")
        {
            return Err(Error::Binding {
                offset,
                name: name.to_owned(),
            });
        }
        // A later case may be reached directly, bypassing this declaration.
        // Only straight-line scopes can elide subsequent checks.
        let index = self.scopes.len() - 1;
        let switch = self.is_switch_scope(index);
        let ready = self.scopes[index]
            .get_mut(name)
            .and_then(|entry| {
                if switch {
                    entry.ready
                } else {
                    entry.ready.take()
                }
            })
            .ok_or_else(|| Error::Binding {
                offset,
                name: name.to_owned(),
            })?;
        let initialized = self.constant(Word::TRUE)?;
        self.store(ready, initialized)
    }

    pub(super) fn lexical_header(left: &ForInit) -> Option<DeclKind> {
        let kind = match left {
            ForInit::Declaration(d) => d.kind,
            ForInit::PatternDeclaration(d) => d.kind,
            ForInit::Expression(_) => return None,
        };
        (kind != DeclKind::Var).then_some(kind)
    }

    // BytecodeGenerator::prepareLexicalScopeForNextForLoopIteration.
    // The VM keeps current values in locals. A symbolic table identifies
    // the bindings to preserve before those registers are reused. Capture
    // information is complete only after compiling the entire scope.
    pub(super) fn fresh_environment(&mut self) -> Result<()> {
        // A class with just fields still creates closures, even when the
        // parser's function arena is empty and the class is anonymous.
        let program_shares =
            !self.argument_references.functions.is_empty() || self.argument_references.direct_eval;
        if !self.block_names.has_classes && (self.unshared_locals || !program_shares) {
            return Ok(());
        }
        let index = self.environments.len();
        let table = self.constant(Word::from_u32(index.try_into().map_err(|_| Error::Limit)?))?;
        let dst = self.local()?;
        let init = self.constant(Word::UNDEFINED)?;
        self.emit(
            "op_create_lexical_environment",
            &[
                Register(dst),
                Register(self.completion),
                Register(table),
                Register(init),
            ],
        )?;
        self.pending_environments.push((self.scopes.len(), index));
        self.environments.push(Vec::new());
        Ok(())
    }

    pub(super) fn leave_scope(&mut self) {
        let depth = self.scopes.len();
        let scope = self.scopes.pop().unwrap();
        while let Some(&(owner, index)) = self.pending_environments.last()
            && owner == depth
        {
            self.pending_environments.pop();
            let slots = &mut self.environments[index];
            for entry in scope.values() {
                if entry.captured
                    && let Binding::Local { slot, .. } = entry.binding
                {
                    slots.push(slot.reg);
                    slots.extend(entry.captured_ready);
                }
            }
            slots.sort_unstable();
            // Several private names can reference the same class brand.
            slots.dedup();
        }
        for entry in scope.into_values() {
            if entry.captured
                && let Binding::Local { slot, .. } = entry.binding
            {
                let captured = self.functions.captures.entry(slot.level).or_default();
                captured.insert((!slot.reg) as usize);
                captured.extend(entry.captured_ready.map(|reg| (!reg) as usize));
            }
            if let Some(reg) = entry.skip_rhs {
                self.constants[(reg - FIRST_CONSTANT_REGISTER) as usize] =
                    Word::from_bool(entry.captured).into();
            }
        }
    }

    pub(super) fn scope_index(&self, name: &str) -> Option<usize> {
        // Ordinary functions install their own arguments binding. Arrows
        // use the nearest surrounding binding, including explicit shadows.
        self.scopes.iter().rposition(|s| s.contains_key(name))
    }

    fn implicit(&self, name: &str) -> Option<Binding> {
        (!self.is_script() && name == "arguments").then_some(Binding::Arguments)
    }

    /// Name checks for shadowing must not evaluate the binding.
    pub(super) fn binding(&self, name: &str) -> Option<Binding> {
        self.scope_index(name)
            .map(|index| self.scopes[index][name].binding)
            .or_else(|| self.implicit(name))
    }

    pub(super) fn is_private_function(&self, name: &str) -> bool {
        self.scope_index(name)
            .is_some_and(|scope| self.scopes[scope][name].private_function)
    }

    // Dynamic source may refer to any enclosing slot. Preserve its version
    // on loop re-entry just as for a statically captured identifier.
    pub(super) fn eval_scopes(&mut self) -> Vec<Scope> {
        for scope in self.scopes.iter_mut() {
            for entry in scope.values_mut() {
                entry.captured = true;
                if let Some(flag) = entry.ready {
                    entry.captured_ready = Some(flag.reg);
                }
            }
        }
        self.scopes.clone()
    }

    fn reference(&mut self, name: &str) -> Option<(usize, Entry)> {
        let scope = self.scope_index(name)?;
        let entry = self.scopes[scope].get_mut(name)?;
        if scope < self.base {
            entry.captured = true;
            if let Some(flag) = entry.ready {
                entry.captured_ready = Some(flag.reg);
            }
        }
        Some((scope, *entry))
    }

    pub(super) fn resolve(&mut self, name: &str) -> Result<Option<Binding>> {
        let Some((_, entry)) = self.reference(name) else {
            return Ok(self.implicit(name));
        };
        self.check_tdz(name, entry)?;
        Ok(Some(entry.binding))
    }

    fn check_tdz(&mut self, name: &str, entry: Entry) -> Result<()> {
        if let Some(ready) = entry.ready {
            let flag =
                if self.level == ready.level && !ready.module_cell && ready.argument.is_none() {
                    ready.reg
                } else {
                    self.load(ready)?
                };
            let initialized = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(flag)], initialized)?;
            if name == "this" {
                self.throw_error("ReferenceError", interpreter::UNINITIALIZED_THIS)?;
            } else {
                // Pinned JSC reports an empty identifier for a direct TDZ
                // read from a synthesized field initializer.
                let name = if self.field_initializer && ready.level < self.level {
                    ""
                } else {
                    name
                };
                self.throw_error(
                    "ReferenceError",
                    &format!("Cannot access '{name}' before initialization."),
                )?;
            }
            self.out.bind(initialized)?;
        }
        Ok(())
    }

    pub(super) fn throw_error(&mut self, kind: &str, message: &str) -> Result<()> {
        let kind = interpreter::ERROR_NAMES
            .iter()
            .position(|n| *n == kind)
            .unwrap();
        let msg = self.constant(RuntimeValue::text(message))?;
        self.emit(
            "op_throw_static_error",
            &[Register(msg), Unsigned(kind as u32)],
        )
    }

    // Scope is implicit in the activation. The depth operand counts static
    // links and offset is the zero-based slot in the owner's locals.
    fn access(&mut self, slot: Slot, local: i32, store: bool) -> Result<()> {
        let info = Value::GetPutInfo {
            resolve_type: 4,        // ResolvedClosureVar
            initialization_mode: 2, // NotInitialization
            resolve_mode: 0,        // ThrowIfNotFound
            strict: self.strict,
        };
        self.functions
            .captures
            .entry(slot.level)
            .or_default()
            .insert((!slot.reg) as usize);
        let hops = Unsigned(self.level - slot.level);
        let offset = Unsigned(!slot.reg as u32);
        if store {
            self.emit(
                "op_put_to_scope",
                &[
                    Register(0),
                    Unsigned(0),
                    Register(local),
                    info,
                    hops,
                    offset,
                ],
            )
        } else {
            self.emit(
                "op_get_from_scope",
                &[
                    Register(local),
                    Register(0),
                    Unsigned(0),
                    info,
                    hops,
                    offset,
                    Unsigned(0),
                ],
            )
        }
    }

    // A nested call first follows lexical links to the private object.
    // Its own arguments (if any) belong to a different activation.
    pub(super) fn object_register(&mut self, slot: Slot) -> Result<i32> {
        if self.level == slot.level {
            return Ok(slot.reg);
        }
        let dst = self.local()?;
        self.access(slot, dst, false)?;
        Ok(dst)
    }

    /// Whether the slot names a cell that modules share.
    pub(super) fn is_module_cell(slot: Slot) -> bool {
        slot.module_cell
    }

    pub(super) fn direct_local_reg(&self, slot: Slot) -> Option<i32> {
        (self.level == slot.level && !slot.module_cell && slot.argument.is_none())
            .then_some(slot.reg)
    }

    pub(super) fn load(&mut self, slot: Slot) -> Result<i32> {
        if slot.module_cell {
            let object = self.object_register(slot)?;
            let key = self.constant(RuntimeValue::text("value"))?;
            return self.get_member((object, key));
        }
        if let Some(index) = slot.argument {
            let object = self.object_register(slot)?;
            let dst = self.local()?;
            self.emit(
                "op_get_from_arguments",
                &[
                    Register(dst),
                    Register(object),
                    Unsigned(index),
                    Unsigned(0),
                ],
            )?;
            return Ok(dst);
        }
        if self.level == slot.level {
            return self.snapshot(slot.reg);
        }
        let dst = self.local()?;
        self.access(slot, dst, false)?;
        Ok(dst)
    }

    pub(super) fn store(&mut self, slot: Slot, value: i32) -> Result<()> {
        if slot.module_cell {
            let object = self.object_register(slot)?;
            let key = self.constant(RuntimeValue::text("value"))?;
            return self.set_member((object, key), value, true);
        }
        if let Some(index) = slot.argument {
            let object = self.object_register(slot)?;
            self.emit(
                "op_put_to_arguments",
                &[Register(object), Unsigned(index), Register(value)],
            )
        } else if self.level == slot.level {
            self.mov(slot.reg, value)
        } else {
            self.access(slot, value, true)
        }
    }
}

#[derive(Clone, Copy)]
enum Target<'a> {
    Name(&'a str, usize),
    Dynamic(&'a str, usize, i32),
    Member((i32, i32), (usize, usize)),
    Private(&'a str, (i32, i32), (usize, usize)),
    Super(classes::SuperReference),
}

impl Compiler<'_> {
    fn target<'p>(&mut self, p: &'p Program, id: ExprId, depth: u16) -> Result<Target<'p>> {
        let e = p.expr(id);
        let offset = e.span.start.offset;
        match &e.kind {
            ExprKind::Identifier(name) if self.dynamic_name(name) => {
                let object = self.resolve_target_object(name)?;
                Ok(Target::Dynamic(name, offset, object))
            }
            ExprKind::Identifier(name) => Ok(Target::Name(name, offset)),
            ExprKind::Member {
                object, property, ..
            } if matches!(p.expr(*object).kind, ExprKind::Super) => Ok(Target::Super(
                self.super_reference(p, property, offset, depth)?,
            )),
            ExprKind::Member {
                property: parser::Property::Private(name),
                ..
            } => Ok(Target::Private(
                name,
                self.member(p, id, depth)?,
                (offset, e.span.end.offset),
            )),
            ExprKind::Member { .. } => Ok(Target::Member(
                self.member(p, id, depth)?,
                (offset, e.span.end.offset),
            )),
            _ => Err(Error::Unsupported {
                offset,
                feature: "assignment target",
            }),
        }
    }

    // Evaluate a loop target once per successful step.
    pub(super) fn bind_item(
        &mut self,
        p: &Program,
        left: &ForInit,
        item: i32,
        depth: u16,
    ) -> Result<()> {
        let target = match left {
            ForInit::PatternDeclaration(decl) => {
                // BytecodeGenerator::prepareLexicalScopeForNextForLoopIteration
                // preserves header values across steps. Only the initial RHS
                // and first step start with all lexical names in the TDZ.
                return self.bind_pattern(p, decl.kind, &decl.bindings[0], item, depth);
            }
            ForInit::Declaration(decl) => {
                let b = &decl.bindings[0];
                if decl.kind != DeclKind::Var {
                    return self.initialize_name(decl.kind, &b.name, b.span.start.offset, item);
                }
                if self.dynamic_name(&b.name) {
                    Target::Dynamic(
                        &b.name,
                        b.span.start.offset,
                        self.resolve_target_object(&b.name)?,
                    )
                } else {
                    Target::Name(&b.name, b.span.start.offset)
                }
            }
            ForInit::Expression(id) if p.expr(*id).kind.is_pattern() => {
                // The enclosing iterator guard already covers the whole
                // head. Nested pattern guards close inside it on failure.
                return self.assign_pattern(p, *id, item, depth);
            }
            ForInit::Expression(id) => self.target(p, *id, depth)?,
        };
        if let Target::Name(name, _) = target
            && let Some((scope, entry)) = self.reference(name)
        {
            // JSC's loop header writes a local directly, without a preceding
            // read or TDZ check. Global lexical stores check the TDZ. Keep
            // the check on later reads since the loop may be empty.
            if scope == 0 {
                self.check_tdz(name, entry)?;
            } else if let Some(ready) = entry.ready
                && matches!(entry.binding, Binding::Local { mutable: true, .. })
            {
                let initialized = self.constant(Word::TRUE)?;
                self.store(ready, initialized)?;
            }
        }
        self.write_target(target, item)
    }

    // Read-modify-write captures the converted key before GetValue. Preserve
    // that reference even if a getter or the RHS mutates the key object.
    fn read_target<'p>(&mut self, mut target: Target<'p>) -> Result<(Target<'p>, i32)> {
        let value = match target {
            Target::Dynamic(name, offset, object) => {
                self.read_object_name(name, offset, object, false)
            }
            Target::Name(name, offset) => self.identifier(name, offset),
            Target::Member((base, key), span) => {
                let pair = (base, self.computed_member_key(base, key, span)?);
                target = Target::Member(pair, span);
                self.expression_spans.insert(self.out.position(), span);
                self.get_member(pair)
            }
            Target::Private(name, pair, span) => self.get_private(name, pair, span),
            Target::Super(reference) => self.read_super(reference),
        }?;
        Ok((target, value))
    }

    pub(super) fn assignment_key(&mut self, base: i32, key: i32) -> Result<i32> {
        // Form the reference before reading its value, but defer
        // ToPropertyKey until PutValue. A nullish base rejects the
        // write without ever running conversion hooks on the key.
        if key >= FIRST_CONSTANT_REGISTER {
            Ok(key)
        } else {
            // Leave a nullish receiver for the property instruction, which
            // has the assignment's complete source range. It rejects the
            // base before accessing the converted key.
            let done = self.out.new_label();
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(base)], done)?;
            let converted = self.primitive(key, (0, 0), conversion::Hint::Specifier)?;
            self.out.bind(done)?;
            Ok(converted)
        }
    }

    fn write_target(&mut self, target: Target<'_>, value: i32) -> Result<()> {
        let target = match target {
            Target::Member((base, key), span) => {
                Target::Member((base, self.assignment_key(base, key)?), span)
            }
            other => other,
        };
        self.write_captured_target(target, value)
    }

    fn write_captured_target(&mut self, target: Target<'_>, value: i32) -> Result<()> {
        match target {
            Target::Member((base, key), span) => {
                self.expression_spans.insert(self.out.position(), span);
                self.set_member((base, key), value, false)
            }
            Target::Private(name, pair, span) => self.set_private(name, pair, span, value),
            Target::Super(reference) => self.write_super(reference, value),
            Target::Dynamic(name, _, object) => self.write_object_name(name, object, value),
            Target::Name(name, offset) => match self.binding(name) {
                Some(Binding::Local {
                    slot,
                    mutable: true,
                }) => self.store(slot, value),
                // CreateImmutableBinding(name, false) for a named function
                // expression ignores sloppy writes, unlike a const binding.
                Some(Binding::Local { mutable: false, .. })
                    if !self.strict && self.is_private_function(name) =>
                {
                    Ok(())
                }
                Some(Binding::Local { mutable: false, .. }) => {
                    self.throw_error("TypeError", "Attempted to assign to readonly property.")
                }
                Some(Binding::Arguments) => Err(Error::Unsupported {
                    offset,
                    feature: "arguments object",
                }),
                // Strict assignment to an out-of-scope block name must
                // throw after the RHS. Sloppy implicit globals are unsupported.
                None if self.strict && self.is_hidden_name(name) => {
                    self.throw_error("ReferenceError", &format!("Can't find variable: {name}"))
                }
                _ => Err(Error::Binding {
                    offset,
                    name: name.into(),
                }),
            },
        }
    }

    fn assignment_name(p: &Program, id: ExprId) -> InferredName<'_> {
        match &p.expr(id).kind {
            ExprKind::Identifier(name) if !p.parenthesized_identifiers.contains(&id) => {
                InferredName::Binding(name)
            }
            _ => InferredName::None,
        }
    }

    // JSC checks a captured lexical before evaluating a simple assignment's
    // RHS. An uncaptured local or script global checks after the RHS. A later
    // function literal can still capture a local, so patch that choice on
    // scope exit. Only stores that can precede initialization need this distinction.
    fn assignment_rhs(
        &mut self,
        p: &Program,
        target: Target<'_>,
        inferred: InferredName<'_>,
        value: ExprId,
        depth: u16,
    ) -> Result<i32> {
        let Target::Name(name, _) = target else {
            return self.expr_with_name(p, value, depth, inferred);
        };
        let Some((index, entry)) = self.reference(name) else {
            return self.expr_with_name(p, value, depth, inferred);
        };
        let Some(ready) = entry.ready else {
            return self.expr_with_name(p, value, depth, inferred);
        };
        // A module binding is shared even at the top level. Its readiness
        // depends on evaluation order across the graph, not on where this
        // statement appears relative to a local declaration.
        let shared = matches!(entry.binding, Binding::Local { slot, .. } if slot.module_cell);
        if shared || (index != 0 && index < self.base) {
            self.check_tdz(name, entry)?;
            return self.expr_with_name(p, value, depth, inferred);
        }
        let check = self.out.new_label();
        if index != 0 {
            let marker = if let Some(reg) = entry.skip_rhs {
                reg
            } else {
                let reg = self.constant(Word::FALSE)?;
                self.scopes[index].get_mut(name).unwrap().skip_rhs = Some(reg);
                reg
            };
            // On fallthrough an earlier clause may already have initialized
            // the captured binding. In that case the RHS must still run.
            let evaluate = self.out.new_label();
            if self.is_switch_scope(index) {
                self.out
                    .branch(opcode("op_jtrue"), &[Register(ready.reg)], evaluate)?;
            }
            self.out
                .branch(opcode("op_jtrue"), &[Register(marker)], check)?;
            self.out.bind(evaluate)?;
        }
        let rhs = self.expr_with_name(p, value, depth, inferred)?;
        self.out.bind(check)?;
        self.check_tdz(name, entry)?;
        Ok(rhs)
    }

    // As in JSC's AssignErrorNode, evaluate the call for its effects and
    // propagate any throw, then reject the reference before conversion or RHS.
    pub(super) fn call_target_error(
        &mut self,
        p: &Program,
        id: ExprId,
        depth: u16,
        message: &str,
    ) -> Result<i32> {
        self.expr(p, id, depth)?;
        self.expression_spans
            .insert(self.out.position(), p.operation_span(id));
        self.throw_error("ReferenceError", message)?;
        self.constant(Word::UNDEFINED)
    }

    // Whether evaluating `id` leaves the local `name` of a function with
    // unshared locals as it is.
    fn leaves_local(p: &Program, id: ExprId, name: &str) -> bool {
        match &p.expr(id).kind {
            ExprKind::Number(_)
            | ExprKind::String(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::Identifier(_) => true,
            ExprKind::Update { argument, .. } => {
                matches!(&p.expr(*argument).kind, ExprKind::Identifier(other) if other != name)
            }
            _ => false,
        }
    }

    // `local[key] = value` as a statement, where neither the key nor the value
    // can rebind the local, which then needs no copy. A key that is already a
    // primitive needs no conversion before the write.
    fn assign_to_local_base(
        &mut self,
        p: &Program,
        id: ExprId,
        value: ExprId,
        depth: u16,
    ) -> Result<Option<i32>> {
        let ExprKind::Member {
            object,
            property: parser::Property::Computed(key),
            optional: false,
        } = p.expr(id).kind
        else {
            return Ok(None);
        };
        let ExprKind::Identifier(name) = &p.expr(object).kind else {
            return Ok(None);
        };
        if !self.unshared_locals
            || !Self::leaves_local(p, key, name)
            || !Self::leaves_local(p, value, name)
        {
            return Ok(None);
        }
        let Some(base) = self.try_direct_local(p, object)? else {
            return Ok(None);
        };
        let primitive = matches!(
            p.expr(key).kind,
            ExprKind::Number(_) | ExprKind::String(_) | ExprKind::Update { .. }
        );
        let key = self.expr(p, key, depth)?;
        // Nothing runs between the value and the write, so a local value needs
        // no copy either.
        let rhs = match self.try_direct_local(p, value)? {
            Some(reg) => reg,
            None => self.expr(p, value, depth)?,
        };
        let key = if primitive {
            key
        } else {
            self.assignment_key(base, key)?
        };
        let span = (p.expr(id).span.start.offset, p.expr(value).span.end.offset);
        self.expression_spans.insert(self.out.position(), span);
        self.set_member((base, key), rhs, false)?;
        Ok(Some(rhs))
    }

    // A compound operation must first snapshot the old value, since the
    // RHS can call another function that writes the same slot.
    pub(super) fn assignment(
        &mut self,
        p: &Program,
        op: AssignOp,
        id: ExprId,
        value: ExprId,
        depth: u16,
    ) -> Result<i32> {
        if matches!(p.expr(id).kind, ExprKind::Call { .. }) {
            return self.call_target_error(
                p,
                id,
                depth,
                "Left side of assignment is not a reference.",
            );
        }
        if op == AssignOp::Assign && p.expr(id).kind.is_pattern() {
            let rhs = self.expr(p, value, depth)?;
            // A target can overwrite the original binding, and defaults
            // can overwrite their value temporary. Keep the RHS separate.
            let source = self.snapshot(rhs)?;
            self.assign_pattern(p, id, source, depth)?;
            return Ok(source);
        }
        let target = self.target(p, id, depth)?;
        if op == AssignOp::Assign {
            let rhs = self.assignment_rhs(p, target, Self::assignment_name(p, id), value, depth)?;
            let target = match target {
                Target::Member(pair, (start, _)) => {
                    Target::Member(pair, (start, p.expr(value).span.end.offset))
                }
                Target::Private(name, pair, (start, _)) => {
                    Target::Private(name, pair, (start, p.expr(value).span.end.offset))
                }
                other => other,
            };
            self.write_target(target, rhs)?;
            return Ok(rhs);
        }
        let (target, left) = self.read_target(target)?;
        let binary = match op {
            AssignOp::Add => BinaryOp::Add,
            AssignOp::Sub => BinaryOp::Sub,
            AssignOp::Pow => BinaryOp::Pow,
            AssignOp::Mul => BinaryOp::Mul,
            AssignOp::Div => BinaryOp::Div,
            AssignOp::Rem => BinaryOp::Rem,
            AssignOp::BitAnd => BinaryOp::BitAnd,
            AssignOp::BitXor => BinaryOp::BitXor,
            AssignOp::BitOr => BinaryOp::BitOr,
            AssignOp::Shl => BinaryOp::Shl,
            AssignOp::Shr => BinaryOp::Shr,
            AssignOp::UShr => BinaryOp::UShr,
            AssignOp::And | AssignOp::Or | AssignOp::Nullish => {
                let skip = match op {
                    AssignOp::And => "op_jfalse",
                    AssignOp::Or => "op_jtrue",
                    _ => "op_jnundefined_or_null",
                };
                let done = self.out.new_label();
                self.out.branch(opcode(skip), &[Register(left)], done)?;
                let rhs = self.expr_with_name(p, value, depth, Self::assignment_name(p, id))?;
                self.write_captured_target(target, rhs)?;
                self.mov(left, rhs)?;
                self.out.bind(done)?;
                return Ok(left);
            }
            AssignOp::Assign => unreachable!(),
        };
        let rhs = self.expr(p, value, depth)?;
        let result = self.binary(binary, left, rhs, p.expr(id).span.start.offset)?;
        self.write_captured_target(target, result)?;
        Ok(result)
    }

    // An expression whose value nothing reads.
    pub(super) fn effect(&mut self, p: &Program, id: ExprId, depth: u16) -> Result<i32> {
        // `inc` and `dec` convert their operand themselves, so a discarded
        // update of a local needs neither a copy of the old value nor a
        // separate conversion. Functions the optimizing tier can accept keep
        // the separate form.
        if let ExprKind::Update { op, argument, .. } = p.expr(id).kind
            && self.fuses()
            && let Some(reg) = self.update_in_place(p, argument)?
        {
            let name = if op == UpdateOp::Increment {
                "op_inc"
            } else {
                "op_dec"
            };
            self.emit(name, &[Register(reg), Unsigned(0)])?;
            return Ok(reg);
        }
        if let ExprKind::Assignment {
            op: AssignOp::Assign,
            target,
            value,
        } = p.expr(id).kind
            && self.fuses()
        {
            let start = self.out.position();
            let previous = self.mark_location(p.expr(id).divot);
            let written = self.assign_to_local_base(p, target, value, depth)?;
            self.mark_location(previous);
            if let Some(result) = written {
                self.expression_range(p, id, start)?;
                return Ok(result);
            }
        }
        self.expr(p, id, depth)
    }

    // The register of a mutable local of this frame, which an update can
    // step without going through a copy.
    fn update_in_place(&mut self, p: &Program, id: ExprId) -> Result<Option<i32>> {
        let ExprKind::Identifier(name) = &p.expr(id).kind else {
            return Ok(None);
        };
        if self.dynamic_name(name)
            || !matches!(
                self.binding(name),
                Some(Binding::Local { slot, mutable: true }) if self.direct_local_reg(slot).is_some()
            )
        {
            return Ok(None);
        }
        self.try_direct_local(p, id)
    }

    pub(super) fn update(
        &mut self,
        p: &Program,
        op: UpdateOp,
        id: ExprId,
        prefix: bool,
        depth: u16,
    ) -> Result<i32> {
        if matches!(p.expr(id).kind, ExprKind::Call { .. }) {
            let position = if prefix { "Prefix" } else { "Postfix" };
            let operator = if op == UpdateOp::Increment {
                "++"
            } else {
                "--"
            };
            return self.call_target_error(
                p,
                id,
                depth,
                &format!(
                    "{position} {operator} operator applied to value that is not a reference."
                ),
            );
        }
        // A mutable local of this frame needs no copy: `to_numeric` leaves the
        // primitive of an object in both registers, which `inc` cannot reject.
        // The interpreter rejects an increment too large for a BigInt there.
        if let Some(reg) = self.update_in_place(p, id)? {
            let old = self.local()?;
            self.emit(
                "op_to_numeric",
                &[Register(old), Register(reg), Unsigned(0)],
            )?;
            self.emit(
                if op == UpdateOp::Increment {
                    "op_inc"
                } else {
                    "op_dec"
                },
                &[Register(reg), Unsigned(0)],
            )?;
            return if prefix { self.snapshot(reg) } else { Ok(old) };
        }
        let target = self.target(p, id, depth)?;
        // `read_target` gives a copy, even of a local, and it must stay one:
        // `to_numeric` writes the primitive of an object back to its operand,
        // and the target keeps the object unless the whole update succeeds.
        let (target, dst) = self.read_target(target)?;
        let old = self.local()?;
        self.emit(
            "op_to_numeric",
            &[Register(old), Register(dst), Unsigned(0)],
        )?;
        self.emit(
            if op == UpdateOp::Increment {
                "op_inc"
            } else {
                "op_dec"
            },
            &[Register(dst), Unsigned(0)],
        )?;
        self.write_captured_target(target, dst)?;
        Ok(if prefix { dst } else { old })
    }
}
