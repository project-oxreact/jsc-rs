// SPDX-License-Identifier: BSD-3-Clause
//! A single root activation owns disjoint module scopes. Imports share the
//! original slot and initialization flag. Only the local view is read-only.
//! Nested functions capture the root through ordinary static links.

use super::*;
use crate::modules::{
    AsyncGraph, DEFAULT, Error as ModuleError, Graph, LoadedCode, Loader, ModuleBody, ModulePlan,
    ModuleType, Registry, Target, Unit,
};
use crate::parser::ExportSource;

struct Namespace {
    object: i32,
    cell: i32,
}

struct Plan<'a> {
    tree: &'a Program,
    references: arguments::References,
    names: block_functions::BlockNames<'a>,
    source: std::rc::Rc<interpreter::ModuleSource>,
}

impl Graph {
    /// Compile a linked graph into a single execution with a shared budget,
    /// global object and job queue. Each run starts with fresh bindings.
    /// The return value of the script is the entry module namespace.
    pub fn compile(&self) -> std::result::Result<Script, ModuleError> {
        if let Some(unit) = self.units.iter().find(|unit| unit.syntax.top_level_await) {
            return Err(ModuleError::AsyncRequired {
                module: unit.id.clone(),
            });
        }
        self.compile_graph(false, None, &Registry::default(), None, true, None)
    }

    /// Compile a graph (including synchronous graphs) for promise-based
    /// evaluation. One interpreter checkpoint drains all ready branches.
    pub fn compile_async(&self) -> std::result::Result<AsyncGraph, ModuleError> {
        self.compile_async_with_source_url("[Command Line]")
    }

    /// Compile for promise-based evaluation and record `source_url` as the
    /// origin reported by shell source probes.
    pub fn compile_async_with_source_url(
        &self,
        source_url: &str,
    ) -> std::result::Result<AsyncGraph, ModuleError> {
        let origin = (source_url != "[Command Line]").then_some(source_url);
        let mut script =
            self.compile_graph(true, None, &Registry::default(), None, true, origin)?;
        script.set_source_url(source_url);
        Ok(AsyncGraph(script))
    }

    pub(super) fn loader(
        sources: crate::modules::Sources,
        globals: Option<Scope>,
        shell: bool,
    ) -> Loader<Builtin> {
        // Each uncached compilation copies the script's lexical addresses.
        // Account for the names as well as the incoming source and code.
        let scope_cost = globals.as_ref().map_or(0, |scope| {
            scope.keys().map(|name| name.len() + 1).sum::<usize>()
        });
        std::rc::Rc::new(move |entry, registry, base, budget| {
            let entry = ModuleType::decode(entry).ok_or(ModuleError::Limit)?;
            let graph = crate::modules::link_static(entry, &sources, registry, budget)?;
            *budget = budget
                .checked_sub(scope_cost)
                .ok_or(crate::modules::LoadError::Budget)?;
            let script =
                graph.compile_graph(true, Some(base), registry, globals.as_ref(), shell, None)?;
            Ok(LoadedCode {
                source: std::rc::Rc::from(script.source.as_ref()),
                main: script.main,
                functions: script.functions,
            })
        })
    }

    fn compile_graph(
        &self,
        asynchronous: bool,
        base: Option<usize>,
        registry: &Registry,
        globals: Option<&Scope>,
        shell: bool,
        entry_origin: Option<&str>,
    ) -> std::result::Result<Script, ModuleError> {
        let instances = &registry.instances;
        let scheduled =
            asynchronous || self.sources.is_some() || self.units.iter().any(|u| u.deferred);
        let order: Vec<_> = self
            .order
            .iter()
            .copied()
            .filter(|&i| !instances.contains_key(&self.units[i].key))
            .collect();
        let mut source = Vec::new();
        let mut plans = Vec::new();
        for (index, unit) in self.units.iter().enumerate() {
            // Keep approximate one-line diagnostics within the originating unit.
            if !source.is_empty() {
                source.push(b'\n' as u16);
            }
            let tree = &unit.syntax.program;
            let mut references = arguments::references(tree);
            // Modules need real lexical slots even for const function
            // literals. Free names resolve in the realm's global object.
            references.dynamic = true;
            plans.push(Plan {
                tree,
                references,
                names: block_functions::block_names(tree),
                source: std::rc::Rc::new(interpreter::ModuleSource {
                    // The shell supplies a path for the entry only. Keep
                    // virtual ids for dependencies and for import resolution.
                    id: if index == 0 {
                        entry_origin.unwrap_or(&unit.id)
                    } else {
                        &unit.id
                    }
                    .into(),
                    range: source.len()..source.len() + unit.source.len(),
                    lines: Default::default(),
                }),
            });
            source.extend_from_slice(&unit.source);
        }
        let mut functions = FunctionTable {
            base,
            ..Default::default()
        };
        let mut scopes = vec![globals.cloned().unwrap_or_default()];
        let mut root = Compiler::new(
            &mut scopes,
            &mut functions,
            shell,
            &plans[0].references,
            &plans[0].names,
        );
        // Script imports have a lexical link to the script global.
        // Standalone graphs allocate their own global register at level 0.
        root.level = u32::from(globals.is_some());
        root.strict = true;
        root.module_body = true;
        let mut bodies = Vec::new();
        let mut rank = vec![0; self.order.len()];
        for (position, &id) in order.iter().enumerate() {
            rank[id] = position;
        }
        let mut origins = Vec::new();
        let mut current = 0;
        let mut main = (|| -> Result<_> {
            root.emit("op_enter", &[])?;
            if globals.is_none() {
                let global = root.static_identifier("globalThis", 0)?;
                root.scopes[0].insert(
                    eval_bindings::VAR_OBJECT.into(),
                    Entry::local(0, global, false),
                );
                root.global_eval = Some(root.eval_compiler(false)?);
            }
            let mut environments = Vec::new();
            for (index, plan) in plans.iter().enumerate() {
                current = index;
                root.argument_references = &plan.references;
                root.block_names = &plan.names;
                if !instances.contains_key(&self.units[index].key) {
                    root.reserve_module(plan.tree)?;
                    if self.units[index].binary {
                        for export in &self.units[index].syntax.exports {
                            if let ExportSource::Local(name) = &export.source {
                                root.reserve_local_lexical(name, true)?;
                            }
                        }
                    }
                    if self.units[index].kind != ModuleType::JavaScript {
                        let slot = root.local()?;
                        root.scopes[1]
                            .insert(DEFAULT.into(), Entry::local(root.level, slot, false));
                    }
                    root.module_metadata(&self.units[index])?;
                }
                environments.push(std::mem::take(&mut root.scopes[1]));
            }
            let mut namespaces = Vec::new();
            let mut deferred = Vec::new();
            let mut cells = HashMap::new();
            for (index, unit) in self.units.iter().enumerate() {
                current = index;
                let existing = instances.get(&unit.key);
                namespaces.push(root.namespace(existing.map(|old| &old.namespace))?);
                let previous = existing.and_then(|old| old.deferred.as_ref());
                deferred.push(
                    if unit.deferred
                        || previous.is_some()
                        || base.is_some()
                        || self.sources.is_some()
                    {
                        Some(root.namespace(previous)?)
                    } else {
                        None
                    },
                );
                let key = root.constant(RuntimeValue::text("value"))?;
                for (_, target) in &unit.exports {
                    if let Target::Local(owner, name) = target
                        && *owner == index
                        && let std::collections::hash_map::Entry::Vacant(item) = cells.entry(target)
                    {
                        if let Some(old) = existing {
                            let cell = root.constant(old.cells[name].clone())?;
                            let reg = root.snapshot(cell)?;
                            let mut entry = Entry::local(root.level, reg, false);
                            entry.module_cell();
                            environments[index].insert(name.clone(), entry);
                            item.insert(reg);
                            continue;
                        }
                        let (reg, initialized) = environments[index]
                            .get_mut(name)
                            .ok_or_else(|| Error::Binding {
                                offset: 0,
                                name: name.clone(),
                            })?
                            .module_cell();
                        root.empty_object(reg)?;
                        if initialized {
                            let value = match unit.kind {
                                ModuleType::JavaScript => root.constant(Word::UNDEFINED)?,
                                ModuleType::Text => {
                                    root.constant(RuntimeValue::String(unit.source.clone().into()))?
                                }
                                ModuleType::Json => {
                                    let text = root.constant(RuntimeValue::String(
                                        unit.source.clone().into(),
                                    ))?;
                                    root.emit_call(Callee::ModuleJson, &[text], (0, 0), false)?
                                }
                            };
                            root.set_member((reg, key), value, true)?;
                        }
                        item.insert(reg);
                    }
                }
            }
            for (index, unit) in self.units.iter().enumerate() {
                current = index;
                if instances.contains_key(&unit.key) {
                    continue;
                }
                bind_imports(
                    unit,
                    index,
                    &mut environments,
                    &namespaces,
                    &deferred,
                    root.level,
                );
                let object = namespaces[index].object;
                for (name, target) in &unit.exports {
                    let cell = match target {
                        Target::Namespace(owner, false) => namespaces[*owner].cell,
                        Target::Namespace(owner, true) => {
                            deferred[*owner].as_ref().ok_or(Error::Limit)?.cell
                        }
                        Target::Local(..) => cells[target],
                    };
                    let key = root.constant(RuntimeValue::text(name))?;
                    root.define_data(object, key, cell, interpreter::GLOBAL_VAR_ATTRIBUTES)?;
                    if let Some(ns) = &deferred[index]
                        && name != "then"
                    {
                        root.define_data(ns.object, key, cell, interpreter::GLOBAL_VAR_ATTRIBUTES)?;
                    }
                }
                if let Some(ns) = &deferred[index] {
                    root.emit_call(
                        Callee::Host(Host::FinishNamespace(true)),
                        &[ns.object],
                        (0, 0),
                        false,
                    )?;
                }
                root.emit_call(
                    Callee::Host(Host::FinishNamespace(false)),
                    &[object],
                    (0, 0),
                    false,
                )?;
            }

            // Declaration instantiation precedes the first body, even when
            // a back edge exposes a function from a not-yet-evaluated module.
            for phase in [Phase::Instantiate, Phase::Evaluate] {
                for &index in &order {
                    current = index;
                    let plan = &plans[index];
                    root.argument_references = &plan.references;
                    root.block_names = &plan.names;
                    std::mem::swap(&mut root.scopes[1], &mut environments[index]);
                    origins.push((root.out.position(), plan.source.clone()));
                    let first = root.functions.blocks.len();
                    match phase {
                        Phase::Instantiate => root.module_functions(plan.tree)?,
                        Phase::Evaluate if scheduled => {
                            let unit = &self.units[index];
                            let has_await = unit.syntax.top_level_await;
                            bodies.push(ModuleBody {
                                register: match unit.binary {
                                    true => root.module_callback(|body| body.wasm_body(unit))?,
                                    false => {
                                        root.module_callback_statements(plan.tree, has_await)?
                                    }
                                },
                                linkage: unit.linkage(),
                                cycle_root: rank[unit.cycle_root],
                                name: unit.key.clone(),
                                namespace: namespaces[index].object,
                                deferred: deferred[index].as_ref().map(|n| n.object),
                                cells: unit
                                    .exports
                                    .iter()
                                    .filter_map(|(_, target)| match target {
                                        Target::Local(owner, name) if *owner == index => {
                                            Some((name.clone(), cells[target]))
                                        }
                                        _ => None,
                                    })
                                    .collect(),
                                requested: unit.requested.as_ref().map(|list| {
                                    list.iter().map(|&id| self.units[id].key.clone()).collect()
                                }),
                                dependencies: unit
                                    .dependencies
                                    .iter()
                                    .map(|&id| self.units[id].key.clone())
                                    .collect(),
                            });
                        }
                        Phase::Evaluate if self.units[index].binary => {
                            root.wasm_body(&self.units[index])?;
                        }
                        Phase::Evaluate => {
                            root.scoped_statements(plan.tree, &plan.tree.body, 0)?;
                            root.leave_scope();
                            root.scopes.push(Scope::new());
                        }
                    }
                    for block in root.functions.blocks[first..].iter_mut().flatten() {
                        let start = plan.source.range.start;
                        relocate(block, |_| start);
                        if let Some(info) = &mut block.function_info {
                            info.span.start += start;
                            info.span.end += start;
                        }
                        if let FunctionKind::FieldInitializer(
                            interpreter::FieldSite::Base(Some(at))
                            | interpreter::FieldSite::Static(at),
                        ) = &mut block.kind
                        {
                            *at += start;
                        }
                        block.module_sources.push((0, plan.source.clone()));
                    }
                    std::mem::swap(&mut root.scopes[1], &mut environments[index]);
                }
            }
            let result = namespaces[0].object;
            root.emit("op_ret", &[Register(result)])?;
            root.finish(0, FunctionKind::Callable)
        })()
        .map_err(|error| ModuleError::Compile {
            module: self.units[current].id.clone(),
            error,
        })?;
        // Module roots have a synthetic outer scope, so finish() cannot
        // recognize this as the shell entry using base == 0. Dynamic reads
        // and indirect eval must see the same global registry as scripts.
        main.shell_eval = shell.then(eval::shell_compiler);
        if scheduled {
            main.module_plan = Some(Box::new(ModulePlan::Graph {
                bodies,
                synchronous: !asynchronous,
                loader: self
                    .sources
                    .clone()
                    .map(|sources| Self::loader(sources, None, shell)),
            }));
        }
        relocate(&mut main, |pc| {
            let n = origins.partition_point(|&(start, _)| start <= pc);
            if n == 0 {
                0
            } else {
                origins[n - 1].1.range.start
            }
        });
        main.module_sources = origins;
        Ok(Script {
            #[cfg(feature = "baseline-jit")]
            chain_inputs: Default::default(),
            main,
            functions: functions.finish(),
            source: source.into(),
            loader: None,
            source_url: "[Command Line]".into(),
            tier_id: NEXT_TIER_SCRIPT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        })
    }
}

enum Phase {
    Instantiate,
    Evaluate,
}

fn bind_imports(
    unit: &Unit,
    index: usize,
    scopes: &mut [Scope],
    namespaces: &[Namespace],
    deferred: &[Option<Namespace>],
    level: u32,
) {
    for (local, origin) in &unit.imports {
        let mut entry = match origin {
            Target::Namespace(owner, false) => {
                Entry::local(level, namespaces[*owner].object, false)
            }
            Target::Namespace(owner, true) => Entry::local(
                level,
                deferred[*owner]
                    .as_ref()
                    .expect("linked deferred namespace")
                    .object,
                false,
            ),
            Target::Local(owner, name) => scopes[*owner][name],
        };
        let Binding::Local { mutable, .. } = &mut entry.binding else {
            unreachable!()
        };
        *mutable = false;
        entry.lexical = true;
        scopes[index].insert(local.clone(), entry);
    }
}

impl Compiler<'_> {
    // Allocate every identity before populating re-exports, even when
    // namespaces refer back to each other.
    fn namespace(&mut self, existing: Option<&RuntimeValue>) -> Result<Namespace> {
        let object = self.local()?;
        if let Some(previous) = existing {
            let value = self.constant(previous.clone())?;
            self.mov(object, value)?;
        } else {
            self.empty_object(object)?;
        }
        let cell = self.local()?;
        self.empty_object(cell)?;
        let key = self.constant(RuntimeValue::text("value"))?;
        self.set_member((cell, key), object, true)?;
        Ok(Namespace { object, cell })
    }

    fn empty_object(&mut self, reg: i32) -> Result<()> {
        self.emit("op_new_object", &[Register(reg), Unsigned(0)])?;
        let null = self.constant(Word::NULL)?;
        self.emit_call(
            Callee::Host(Host::LiteralPrototype),
            &[reg, null],
            (0, 0),
            false,
        )?;
        Ok(())
    }

    pub(super) fn dynamic_import(
        &mut self,
        p: &Program,
        specifier: ExprId,
        options: Option<&parser::ImportOptions>,
        depth: u16,
        call: (usize, usize),
    ) -> Result<i32> {
        // GetValue of the argument can throw synchronously. Conversion
        // exceptions instead become the new promise's rejection reason.
        let mut input = self.expr(p, specifier, depth)?;
        let deferred = options.is_some_and(|opt| opt.deferred);
        let options = if let Some(id) = options.and_then(|opt| opt.options) {
            input = self.snapshot(input)?;
            let arg = self.expr(p, id, depth)?;
            Some(self.snapshot(arg)?)
        } else {
            None
        };
        let reason = self.local()?;
        let result = self.local()?;
        let first = self.locals as usize;
        let start = self.out.position();
        let primitive = self.primitive(input, call, conversion::Hint::Specifier)?;
        let text = self.emit_call(
            Callee::Host(Host::FunctionString),
            &[primitive],
            call,
            false,
        )?;
        let kind = options
            .map(|options| self.import_options(options, call))
            .transpose()?;
        let end = self.out.position();
        let mut arguments = vec![text];
        if let Some(Binding::Local { slot, .. }) = self.binding("import.referrer") {
            arguments.push(self.load(slot)?);
            arguments.extend(kind);
        }
        let promise = self.emit_call(
            Callee::Import {
                rejected: false,
                deferred,
            },
            &arguments,
            call,
            false,
        )?;
        self.mov(result, promise)?;
        let done = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.handlers.push(interpreter::Handler {
            range: start..end,
            target: self.out.position(),
            binding: reason,
            temporaries: first..self.locals as usize,
        });
        let promise = self.emit_call(
            Callee::Import {
                rejected: true,
                deferred,
            },
            &[reason],
            call,
            false,
        )?;
        self.mov(result, promise)?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn import_referrer(&mut self, id: &str) -> Result<()> {
        let value = self.constant(RuntimeValue::text(id))?;
        let private = self.snapshot(value)?;
        self.scopes[self.base].insert(
            "import.referrer".into(),
            Entry::local(self.level, private, false),
        );
        Ok(())
    }

    fn module_metadata(&mut self, unit: &Unit) -> Result<()> {
        let expressions = &unit.syntax.program.expressions;
        if unit.needs_loader() {
            self.import_referrer(&unit.id)?;
        }
        if expressions
            .iter()
            .any(|e| matches!(e.kind, ExprKind::ImportMeta))
        {
            let object = self.local()?;
            self.empty_object(object)?;
            let value = self.constant(RuntimeValue::text(&unit.id))?;
            for name in ["filename", "url"] {
                let key = self.constant(RuntimeValue::text(name))?;
                self.set_member((object, key), value, true)?;
            }
            // The unspellable binding lives in the lexical environment,
            // including for closures invoked from a different module.
            self.scopes[self.base].insert(
                "import.meta".into(),
                Entry::local(self.level, object, false),
            );
        }
        Ok(())
    }

    fn reserve_module(&mut self, tree: &Program) -> Result<()> {
        let this = self.local()?;
        self.scopes[1].insert("this".into(), Entry::local(self.level, this, false));
        self.hoist_vars(tree, &tree.body)?;
        self.reserve_lexicals(tree, &tree.body)?;
        for &stmt in &tree.body {
            if let StmtKind::Function(id) = tree.stmt(stmt).kind {
                let name = tree.function(id).name.clone().unwrap();
                let slot = self.local()?;
                self.scopes[1].insert(name, Entry::local(self.level, slot, true));
            }
        }
        Ok(())
    }

    // Each body has its own suspendable instruction pointer and temporaries.
    // Its declarations still initialize the slots reserved in the root before
    // any body runs. No function parameters, arguments or receiver are bound.
    fn module_callback_statements(&mut self, tree: &Program, has_await: bool) -> Result<i32> {
        let index = self.reserve_function();
        let kind = if has_await {
            FunctionKind::Async {
                name: None,
                length: 0,
                class_member: false,
            }
        } else {
            FunctionKind::Callable
        };
        self.module_function(index, kind, |body| {
            body.scoped_statements(tree, &tree.body, 0)
        })
    }

    fn module_callback(
        &mut self,
        emit: impl FnOnce(&mut Compiler<'_>) -> Result<()>,
    ) -> Result<i32> {
        let index = self.reserve_function();
        self.module_function(index, FunctionKind::Callable, emit)
    }

    fn module_function(
        &mut self,
        index: usize,
        kind: FunctionKind,
        emit: impl FnOnce(&mut Compiler<'_>) -> Result<()>,
    ) -> Result<i32> {
        let mut child = Compiler::new(
            self.scopes,
            self.functions,
            self.shell,
            self.argument_references,
            self.block_names,
        );
        child.level = self.level + 1;
        child.strict = true;
        child.module_body = true;
        child.scopes.swap(self.base, child.base);
        child.emit("op_enter", &[])?;
        emit(&mut child)?;
        let result = child.constant(Word::UNDEFINED)?;
        child.emit("op_ret", &[Register(result)])?;
        self.functions[index] = Some(child.finish(0, kind)?);
        self.function_value(index, false)
    }

    // The body of an imported WebAssembly module: link an instance from the
    // imported bindings, read without a check as they are a snapshot, fill
    // each export binding and only then run the start function.
    fn wasm_body(&mut self, unit: &Unit) -> Result<()> {
        let step = |step| Callee::Host(Host::WasmModule(step));
        let mut args = vec![self.constant(RuntimeValue::String(unit.source.clone().into()))?];
        for import in &unit.syntax.imports {
            let binding = self.wasm_binding(&import.local)?.binding;
            let Binding::Local { slot, .. } = binding else {
                return Err(Error::Limit);
            };
            let value = if Compiler::is_module_cell(slot) {
                let cell = self.object_register(slot)?;
                self.emit_call(step(WasmModuleStep::Read), &[cell], (0, 0), false)?
            } else {
                self.load(slot)?
            };
            args.push(self.snapshot(value)?);
        }
        let instance = self.emit_call(step(WasmModuleStep::Link), &args, (0, 0), false)?;
        let instance = self.snapshot(instance)?;
        for export in &unit.syntax.exports {
            let ExportSource::Local(local) = &export.source else {
                continue;
            };
            let entry = self.wasm_binding(local)?;
            let (Binding::Local { slot, .. }, Some(ready)) = (entry.binding, entry.ready_slot())
            else {
                return Err(Error::Limit);
            };
            let cell = self.object_register(slot)?;
            let name = self.constant(RuntimeValue::text(&export.name))?;
            let bound = self.emit_call(
                step(WasmModuleStep::Bind),
                &[instance, name, cell],
                (0, 0),
                false,
            )?;
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(bound)], skip)?;
            let initialized = self.constant(Word::TRUE)?;
            self.store(ready, initialized)?;
            self.out.bind(skip)?;
        }
        self.emit_call(step(WasmModuleStep::Start), &[instance], (0, 0), false)?;
        Ok(())
    }

    fn wasm_binding(&self, name: &str) -> Result<Entry> {
        self.scopes[self.base]
            .get(name)
            .copied()
            .ok_or(Error::Limit)
    }

    fn module_functions(&mut self, tree: &Program) -> Result<()> {
        for &stmt in &tree.body {
            if let StmtKind::Function(id) = tree.stmt(stmt).kind {
                let function = tree.function(id);
                let name = function.name.as_deref().unwrap();
                let slot = self.reserve_function();
                self.compile_function(tree, id, slot, None, 1)?;
                let label = if name == "*default*" { "default" } else { name };
                let key = self.constant(RuntimeValue::text(label))?;
                let value = self.named_function(tree, Some(id), slot, key)?;
                self.initialize_name(DeclKind::Var, name, function.span.start.offset, value)?;
            }
        }
        Ok(())
    }
}

// The script owns one diagnostic source buffer. AST offsets stay local to
// each module until emission is complete, including nested function bodies.
fn relocate(block: &mut Block<Builtin>, base: impl Fn(usize) -> usize) {
    for range in &mut block.ranges {
        // Graph source (including separators) is bounded well below u32.
        let start = base(range.bytecode.start as usize) as u32;
        range.source.start += start;
        range.source.end += start;
        range.divot += start;
    }
    for (pc, pos) in &mut block.locations {
        *pos += base(*pc);
    }
    for (&pc, span) in &mut block.expression_spans {
        let start = base(pc);
        span.0 += start;
        span.1 += start;
    }
    for (&pc, (_, target)) in &mut block.calls {
        if let Callee::Host(builtin) = target {
            let start = base(pc);
            builtin.call.0 += start;
            builtin.call.1 += start;
        }
    }
}
