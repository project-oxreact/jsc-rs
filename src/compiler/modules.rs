// SPDX-License-Identifier: BSD-3-Clause
//! A single root activation owns disjoint module scopes. Imports share the
//! original slot and initialization flag. Only the local view is read-only.
//! Nested functions capture the root through ordinary static links.

use super::*;
use crate::modules::{AsyncGraph, Error as ModuleError, Graph, ModuleBody, Target, Unit};

struct Namespace {
    object: i32,
    cell: i32,
}

struct Plan<'a> {
    tree: &'a Program,
    references: arguments::References,
    names: block_functions::BlockNames<'a>,
    start: usize,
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
        self.compile_graph(false)
    }

    /// Compile a graph (including synchronous graphs) for promise-based
    /// evaluation. One interpreter checkpoint drains all ready branches.
    pub fn compile_async(&self) -> std::result::Result<AsyncGraph, ModuleError> {
        self.compile_graph(true).map(AsyncGraph)
    }

    fn compile_graph(&self, asynchronous: bool) -> std::result::Result<Script, ModuleError> {
        let mut source = Vec::new();
        let mut plans = Vec::new();
        for unit in &self.units {
            let tree = &unit.syntax.program;
            let mut references = arguments::references(tree);
            // Modules need real lexical slots even for const function
            // literals. Free names resolve in the realm's global object.
            references.dynamic = true;
            plans.push(Plan {
                tree,
                references,
                names: block_functions::block_names(tree),
                start: source.len(),
            });
            source.extend_from_slice(&unit.source);
        }
        let mut functions = FunctionTable::default();
        let mut scopes = vec![Scope::new()];
        let mut root = Compiler::new(
            &mut scopes,
            &mut functions,
            true,
            &plans[0].references,
            &plans[0].names,
        );
        root.strict = true;
        root.module_body = true;
        let mut bodies = Vec::new();
        let mut rank = vec![0; self.order.len()];
        for (position, &id) in self.order.iter().enumerate() {
            rank[id] = position;
        }
        let mut origins = Vec::new();
        let mut current = 0;
        let mut main = (|| -> Result<_> {
            root.emit("op_enter", &[])?;
            let global = root.static_identifier("globalThis", 0)?;
            root.scopes[0].insert(
                eval_bindings::VAR_OBJECT.into(),
                Entry::local(0, global, false),
            );
            root.global_eval = Some(root.eval_compiler(false)?);
            let mut environments = Vec::new();
            for (index, plan) in plans.iter().enumerate() {
                current = index;
                root.argument_references = &plan.references;
                root.block_names = &plan.names;
                root.reserve_module(plan.tree)?;
                root.module_metadata(&self.units[index])?;
                environments.push(std::mem::take(&mut root.scopes[1]));
            }
            let mut namespaces = Vec::new();
            let mut cells = HashMap::new();
            for (index, unit) in self.units.iter().enumerate() {
                current = index;
                namespaces.push(root.namespace()?);
                let key = root.constant(RuntimeValue::text("value"))?;
                for (_, target) in &unit.exports {
                    if let Target::Local(owner, name) = target
                        && *owner == index
                        && let std::collections::hash_map::Entry::Vacant(item) = cells.entry(target)
                    {
                        let (reg, initialized) = environments[index]
                            .get_mut(name)
                            .ok_or_else(|| Error::Binding {
                                offset: 0,
                                name: name.clone(),
                            })?
                            .module_cell();
                        root.empty_object(reg)?;
                        if initialized {
                            let undefined = root.constant(Word::UNDEFINED)?;
                            root.set_member((reg, key), undefined, true)?;
                        }
                        item.insert(reg);
                    }
                }
            }
            for (index, unit) in self.units.iter().enumerate() {
                current = index;
                bind_imports(unit, index, &mut environments, &namespaces);
                let object = namespaces[index].object;
                for (name, target) in &unit.exports {
                    let cell = match target {
                        Target::Namespace(owner) => namespaces[*owner].cell,
                        Target::Local(..) => cells[target],
                    };
                    let key = root.constant(RuntimeValue::text(name))?;
                    root.define_data(object, key, cell, interpreter::GLOBAL_VAR_ATTRIBUTES)?;
                }
                root.emit_call(
                    Callee::Host(Host::FinishNamespace),
                    &[object],
                    (0, 0),
                    false,
                )?;
            }

            // Declaration instantiation precedes the first body, even when
            // a back edge exposes a function from a not-yet-evaluated module.
            for phase in [Phase::Instantiate, Phase::Evaluate] {
                for &index in &self.order {
                    current = index;
                    let plan = &plans[index];
                    root.argument_references = &plan.references;
                    root.block_names = &plan.names;
                    std::mem::swap(&mut root.scopes[1], &mut environments[index]);
                    origins.push((root.out.position(), plan.start));
                    let first = root.functions.blocks.len();
                    match phase {
                        Phase::Instantiate => root.module_functions(plan.tree)?,
                        Phase::Evaluate if asynchronous => {
                            let unit = &self.units[index];
                            let has_await = unit.syntax.top_level_await;
                            bodies.push(ModuleBody {
                                register: root.module_callback(plan.tree, has_await)?,
                                has_await,
                                cycle_root: rank[unit.cycle_root],
                                waits: unit.async_dependencies.iter().map(|&d| rank[d]).collect(),
                            });
                        }
                        Phase::Evaluate => {
                            for &id in &plan.tree.body {
                                root.statement(plan.tree, id, 0)?;
                            }
                            root.leave_scope();
                            root.scopes.push(Scope::new());
                        }
                    }
                    for block in root.functions.blocks[first..].iter_mut().flatten() {
                        relocate(block, |_| plan.start);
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
        if asynchronous {
            main.module_plan = Some(bodies.into_boxed_slice());
        }
        relocate(&mut main, |pc| {
            let n = origins.partition_point(|&(start, _)| start <= pc);
            if n == 0 { 0 } else { origins[n - 1].1 }
        });
        Ok(Script {
            main,
            functions: functions.finish(),
            source: source.into(),
        })
    }
}

enum Phase {
    Instantiate,
    Evaluate,
}

fn bind_imports(unit: &Unit, index: usize, scopes: &mut [Scope], namespaces: &[Namespace]) {
    for (local, origin) in &unit.imports {
        let mut entry = match origin {
            Target::Namespace(owner) => Entry::local(0, namespaces[*owner].object, false),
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
    fn namespace(&mut self) -> Result<Namespace> {
        let object = self.local()?;
        self.empty_object(object)?;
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
        depth: u16,
        call: (usize, usize),
    ) -> Result<i32> {
        // GetValue of the argument can throw synchronously. Conversion
        // exceptions instead become the new promise's rejection reason.
        let input = self.expr(p, specifier, depth)?;
        let reason = self.local()?;
        let result = self.local()?;
        let first = self.locals as usize;
        let start = self.out.position();
        let primitive = self.primitive(input, call, conversion::Hint::String)?;
        let text = self.emit_call(
            Callee::Host(Host::FunctionString),
            &[primitive],
            call,
            false,
        )?;
        let end = self.out.position();
        let promise = self.emit_call(Callee::Import { rejected: false }, &[text], call, false)?;
        self.mov(result, promise)?;
        let done = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.handlers.push(interpreter::Handler {
            range: start..end,
            target: self.out.position(),
            binding: reason,
            temporaries: first..self.locals as usize,
        });
        let promise = self.emit_call(Callee::Import { rejected: true }, &[reason], call, false)?;
        self.mov(result, promise)?;
        self.out.bind(done)?;
        Ok(result)
    }

    fn module_metadata(&mut self, unit: &Unit) -> Result<()> {
        let expressions = &unit.syntax.program.expressions;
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
        self.scopes[1].insert("this".into(), Entry::local(0, this, false));
        self.hoist_vars(tree, &tree.body)?;
        self.reserve_lexicals(tree, &tree.body)?;
        for &stmt in &tree.body {
            if let StmtKind::Function(id) = tree.stmt(stmt).kind {
                let name = tree.function(id).name.clone().unwrap();
                let slot = self.local()?;
                self.scopes[1].insert(name, Entry::local(0, slot, true));
            }
        }
        Ok(())
    }

    // Each body has its own suspendable instruction pointer and temporaries.
    // Its declarations still initialize the slots reserved in the root before
    // any body runs. No function parameters, arguments or receiver are bound.
    fn module_callback(&mut self, tree: &Program, has_await: bool) -> Result<i32> {
        let index = self.reserve_function();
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
        for &id in &tree.body {
            child.statement(tree, id, 0)?;
        }
        let result = child.constant(Word::UNDEFINED)?;
        child.emit("op_ret", &[Register(result)])?;
        let kind = if has_await {
            FunctionKind::Async {
                name: None,
                length: 0,
                class_member: false,
            }
        } else {
            FunctionKind::Callable
        };
        self.functions[index] = Some(child.finish(0, kind)?);
        self.function_value(index, false)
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
