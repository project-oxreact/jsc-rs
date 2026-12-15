// SPDX-License-Identifier: BSD-3-Clause
// Adapted from WebKit Source/JavaScriptCore/bytecompiler/BytecodeGenerator.cpp
// (hoistSloppyModeFunctionIfNecessary). Full terms in WEBKIT-LICENSES.

use super::*;
use parser::FunctionId;
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub(super) enum Destination {
    Local(bindings::Slot),
    Property(bindings::Slot),
}

pub(super) struct BlockNames<'a> {
    hidden: HashSet<&'a str>,
    pub(super) has_classes: bool,
    pub(super) mutable_names: HashSet<&'a str>,
}

// A strict block function can be referred to outside its block. If no
// enclosing binding resolves, reads and calls then throw at runtime.
pub(super) fn block_names(p: &Program) -> BlockNames<'_> {
    let mut names = HashSet::new();
    let mut has_classes = false;
    for class in classes::definitions(p) {
        has_classes = true;
        names.extend(class.name.as_deref());
        for element in &class.elements {
            if let parser::ClassElementKind::StaticBlock(body) = &element.kind {
                names.extend(arguments::body_names(p, body, None));
            }
        }
    }
    let mut callable_names = HashSet::new();
    for stmt in &p.statements {
        if let StmtKind::Function(id) = stmt.kind {
            callable_names.extend(p.function(id).name.as_deref());
        }
        if let StmtKind::Block(body) = &stmt.kind {
            for &id in body {
                if let StmtKind::Function(f) = p.stmt(id).kind {
                    names.extend(p.function(f).name.as_deref());
                }
            }
        }
    }
    // Assignments like f = f.bind(receiver) need a mutable slot, and
    // a sloppy global callee may first be assigned in a different scope.
    // Collect candidates across closures. Ordinary lexical resolution
    // still decides which binding a read or write actually reaches.
    let mut writes = HashSet::new();
    for expr in &p.expressions {
        let (id, set) = match expr.kind {
            ExprKind::Call { callee, .. } | ExprKind::Construct { callee, .. } => {
                (callee, &mut callable_names)
            }
            ExprKind::Assignment { target, .. } => (target, &mut writes),
            _ => continue,
        };
        if let ExprKind::Identifier(name) = &p.expr(id).kind {
            set.insert(name.as_str());
        }
    }
    let mut mutable_names = bindings::pattern_writes(p);
    // Unresolved sloppy writes create globals even when the new binding
    // is only read as a value. Declared script variables keep local slots.
    if !writes.is_empty() {
        let declared = arguments::body_names(p, &p.body, None);
        mutable_names.extend(writes.difference(&declared).copied());
        mutable_names.extend(writes.intersection(&callable_names).copied());
    }
    BlockNames {
        hidden: names,
        mutable_names,
        has_classes,
    }
}

impl Compiler<'_> {
    pub(super) fn is_hidden_name(&self, name: &str) -> bool {
        // In a sloppy single-statement body, ASI can leave a bare
        // 'let' reference. Throw only if that body actually executes.
        (!self.strict && name == "let")
            || self.hidden_in_default(name)
            || ((self.functions.base.is_some()
                || self.in_static_block
                || self.block_names.hidden.contains(name))
                && !self.host_global(name))
    }

    /// Whether `name`, which nothing in the script declares, is one that no
    /// engine defines as a global: the standard and the shell's names are
    /// not (the compiler knows what it supports of them and refuses the
    /// rest by name). A reference to it is a lookup of the global object when
    /// it runs, a `ReferenceError` unless the script or another one made the
    /// property, as in a script that mentions a helper only on a path it never
    /// takes.
    pub(super) fn plain_free_name(&self, name: &str) -> bool {
        const KNOWN: &[&str] = &[
            "AggregateError",
            "Array",
            "BigInt64Array",
            "BigUint64Array",
            "Boolean",
            "DataView",
            "Error",
            "EvalError",
            "Float16Array",
            "Float32Array",
            "Float64Array",
            "Int16Array",
            "Int32Array",
            "Int8Array",
            "Number",
            "RangeError",
            "ReferenceError",
            "RegExp",
            "String",
            "SuppressedError",
            "SyntaxError",
            "TypeError",
            "URIError",
            "Uint16Array",
            "Uint32Array",
            "Uint8Array",
            "Uint8ClampedArray",
            "decodeURI",
            "decodeURIComponent",
            "encodeURI",
            "encodeURIComponent",
            "escape",
            "isFinite",
            "isNaN",
            "parseFloat",
            "parseInt",
            "unescape",
            "arguments",
            "console",
            "print",
            "printErr",
            "debug",
            "gc",
            "fullGC",
            "edenGC",
            "gcHeapSize",
            "noInline",
            "noFTL",
            "noDFG",
            "noOSRExitFuzzing",
            "numberOfDFGCompiles",
            "optimizeNextInvocation",
            "jscStack",
            "readline",
            "readFile",
            "read",
            "load",
            "loadString",
            "run",
            "runString",
            "quit",
            "abort",
            "sleepSeconds",
            "setTimeout",
            "clearTimeout",
            "$vm",
            "$262",
            "$",
            "testRunner",
            "WebAssembly",
            "let",
            "async",
            "await",
            "yield",
            "of",
            "get",
            "set",
            "static",
        ];
        // The embedding's contract is to name a binding it cannot resolve.
        self.shell
            && self.binding(name).is_none()
            && !self.host_global(name)
            && !KNOWN.contains(&name)
            && !self.has_with(name)
            && self.environments_for(name).next().is_none()
    }

    pub(super) fn host_global(&self, name: &str) -> bool {
        self.builtin(name).is_some()
            || matches!(
                name,
                "undefined"
                    | "Infinity"
                    | "NaN"
                    | "Date"
                    | "Math"
                    | "WebAssembly"
                    | "JSON"
                    | "Object"
                    | "Reflect"
                    | "Symbol"
                    | "Intl"
                    | "Temporal"
                    | "eval"
                    | "globalThis"
                    | "Function"
                    | "BigInt"
                    | "Promise"
                    | "Iterator"
                    | "DisposableStack"
                    | "AsyncDisposableStack"
                    | "Map"
                    | "Set"
                    | "FinalizationRegistry"
                    | "WeakRef"
                    | "WeakMap"
                    | "WeakSet"
                    | "Proxy"
                    | "ArrayBuffer"
                    | "SharedArrayBuffer"
                    | "Atomics"
            )
            || self.shell
                && matches!(
                    name,
                    "finalizationRegistryLiveCount"
                        | "finalizationRegistryDeadCount"
                        | "releaseWeakRefs"
                        | "$"
                        | "$262"
                        | "waiterListSize"
                        | "drainMicrotasks"
                        | "createGlobalObject"
                        | "runString"
                        | "checkModuleSyntax"
                        | "checkScriptSyntax"
                        | "setTimeout"
                        | "quit"
                        | "testLoopCount"
                        | "WebAssemblyMemoryMode"
                        | "wasmTestLoopCount"
                        | "noInline"
                        | "neverInlineFunction"
                        | "noDFG"
                        | "noFTL"
                        | "noOSRExitFuzzing"
                        | "optimizeNextInvocation"
                )
            || (self.module_body && self.shell && name == "drainMicrotasks")
            || interpreter::is_error_global(name)
    }

    // Eligible declarations share one var per name. Keep the destination
    // for each declaration, bypassing intervening simple catch bindings.
    pub(super) fn reserve_hoists<'p>(
        &mut self,
        p: &'p Program,
        owner: Option<FunctionId>,
    ) -> Result<HashSet<&'p str>> {
        let mut aliases = HashSet::new();
        let scope = self.scopes.len() - 1;
        for &id in p.sloppy_hoists.get(&owner).into_iter().flatten() {
            let function = p.function(id);
            let name = function.name.as_deref().unwrap();
            if self.object_vars() {
                let owner = eval_bindings::var_scope(self.scopes).expect("prepared variable scope");
                if self.annex_blocked(owner, name) {
                    continue;
                }
                let environment = &self.scopes[owner];
                let destination = match environment.get(name).map(|entry| entry.binding) {
                    Some(Binding::Local {
                        slot,
                        mutable: true,
                    }) => Destination::Local(slot),
                    None => {
                        let Binding::Local { slot, .. } =
                            environment[eval_bindings::VAR_OBJECT].binding
                        else {
                            unreachable!()
                        };
                        Destination::Property(slot)
                    }
                    _ => {
                        return Err(Error::Unsupported {
                            offset: function.span.start.offset,
                            feature: "eval block function binding",
                        });
                    }
                };
                self.annex.insert(id, destination);
                aliases.insert(name);
                continue;
            }
            let entry = if let Some(entry) = self.scopes[scope].get(name) {
                *entry
            } else {
                // Non-simple parameter lists can put the implicit arguments
                // object one scope outside the var environment.
                let entry = if name == "arguments"
                    && scope != self.base
                    && let Some(entry) = self.scopes[self.base].get(name)
                {
                    *entry
                } else {
                    Entry::local(self.level, self.local()?, true)
                };
                self.scopes[scope].insert(name.into(), entry);
                entry
            };
            let Binding::Local {
                slot,
                mutable: true,
            } = entry.binding
            else {
                return Err(Error::Binding {
                    offset: function.span.start.offset,
                    name: name.into(),
                });
            };
            self.annex.insert(id, Destination::Local(slot));
            aliases.insert(name);
        }
        Ok(aliases)
    }

    // All switch clauses form one block, even when execution starts in
    // the middle. Install declarations before evaluating any case test.
    pub(super) fn enter_block(&mut self, p: &Program, body: &[StmtId], depth: u16) -> Result<()> {
        self.scopes.push(HashMap::new());
        if !self.controls.is_empty()
            && body.iter().any(|&id| match &p.stmt(id).kind {
                StmtKind::Function(_) | StmtKind::Class(_) => true,
                StmtKind::Declaration(d) => d.kind != DeclKind::Var,
                StmtKind::PatternDeclaration(d) => d.kind != DeclKind::Var,
                _ => false,
            })
        {
            self.fresh_environment()?;
        }
        self.reserve_lexicals(p, body)?;
        self.block_functions(p, body, depth)
    }

    fn block_functions(&mut self, p: &Program, body: &[StmtId], depth: u16) -> Result<()> {
        // Reserve every name before compiling any body, for mutual recursion.
        // The final declaration supplies the initial value for sloppy duplicates.
        let mut declarations = Vec::new();
        let mut last = HashMap::new();
        for &stmt in body {
            let StmtKind::Function(id) = p.stmt(stmt).kind else {
                continue;
            };
            let name = p.function(id).name.as_deref().unwrap();
            if last.insert(name, id).is_none() {
                let mut entry = Entry::local(self.level, self.local()?, true);
                entry.lexical = true;
                self.scopes.last_mut().unwrap().insert(name.into(), entry);
            }
            declarations.push((id, name));
        }
        for (id, name) in declarations {
            let slot = self.reserve_function();
            self.compile_function(p, id, slot, None, depth + 1)?;
            if last[name] == id {
                // A fresh callback on every block entry, including loop trips.
                let value = self.function_value(slot, false)?;
                self.initialize_name(DeclKind::Var, name, p.function(id).span.start.offset, value)?;
            }
        }
        Ok(())
    }

    pub(super) fn publish_function(&mut self, p: &Program, id: FunctionId) -> Result<()> {
        if let Some(&dst) = self.annex.get(&id) {
            let function = p.function(id);
            let name = function.name.as_deref().unwrap();
            // The mutable lexical may have been reassigned since entry.
            let current = self.identifier(name, function.span.start.offset)?;
            match dst {
                Destination::Local(slot) => self.store(slot, current)?,
                Destination::Property(slot) => {
                    let object = self.load(slot)?;
                    let key = self.constant(RuntimeValue::text(name))?;
                    self.set_member((object, key), current, false)?;
                }
            }
        }
        Ok(())
    }
}
