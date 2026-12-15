// SPDX-License-Identifier: BSD-3-Clause
// Adapted from WebKit Source/JavaScriptCore/bytecompiler/BytecodeGenerator.cpp
// (direct and cloned arguments, parameter loads/stores,
// initializeDefaultParameterValuesAndSetupFunctionScopeStack and
// emitRestParameter). See WEBKIT-LICENSES.

use super::*;
use std::collections::HashSet;

#[derive(Clone, Default)]
pub(super) struct FunctionReferences {
    pub(super) arguments: bool,
    receiver: bool,
    new_target: bool,
    pub(super) uses_super: bool,
    object_method: bool,
    derived: bool,
    static_method: bool,
    pub(super) kind: FunctionKind,
    /// The body accesses a property, which the optimizing tier does not admit.
    pub(super) accesses_properties: bool,
    /// The body holds code that can write this activation's locals: a
    /// function, a class member or field, or a direct eval.
    pub(super) shares_locals: bool,
}

impl FunctionReferences {
    // Arrows have no implicit bindings of their own. Resolve the context
    // before parameter defaults, even if only nested eval uses the binding.
    pub(super) fn eval_context(&self, outer: parser::Context) -> parser::Context {
        if self.derived {
            parser::Context::DerivedConstructor
        } else if self.object_method || self.kind.is_class_member() {
            parser::Context::Method
        } else if matches!(self.kind, FunctionKind::Ordinary) {
            parser::Context::Function
        } else {
            outer
        }
    }
}

pub(super) struct References {
    pub(super) templates: HashMap<ExprId, interpreter::TemplateSite>,
    pub(super) direct_eval: bool,
    /// Source offsets of the direct eval calls, in order.
    pub(super) eval_calls: Vec<usize>,
    pub(super) dynamic: bool,
    pub(super) functions: Vec<FunctionReferences>,
    pub(super) block_arguments: HashSet<usize>,
}

fn method_kind(
    p: &Program,
    id: parser::FunctionId,
    kind: parser::MethodKind,
    class_member: bool,
) -> FunctionKind {
    if kind == parser::MethodKind::Ordinary {
        return if class_member {
            FunctionKind::ClassMethod
        } else {
            FunctionKind::Callable
        };
    }
    let default = p
        .parameter_patterns
        .get(&id)
        .and_then(|params| params.first())
        .is_some_and(|param| param.init.is_some());
    let length = u32::from(kind == parser::MethodKind::Setter && !default);
    FunctionKind::Accessor {
        length,
        class_member,
    }
}

// Mark every function whose body holds code that can write its locals: a
// function of any kind (an arrow included), a class field initializer or static
// block, or a direct eval. A site belongs to the innermost function around it.
fn mark_shared_locals(
    p: &Program,
    needed: &mut [FunctionReferences],
    eval_calls: &[usize],
    initializers: &[usize],
) {
    // A site that is not a function sorts before a function at the same offset.
    let mut sites: Vec<(usize, Option<(usize, usize)>)> = eval_calls
        .iter()
        .chain(initializers)
        .map(|&offset| (offset, None))
        .collect();
    for index in 0..p.functions.len() {
        let span = p.function(parser::FunctionId(index)).span;
        sites.push((span.start.offset, Some((span.end.offset, index))));
    }
    sites.sort_unstable_by_key(|&(offset, function)| (offset, function.is_some()));
    let mut enclosing: Vec<(usize, usize)> = Vec::new();
    for (offset, function) in sites {
        while enclosing.last().is_some_and(|&(end, _)| end <= offset) {
            enclosing.pop();
        }
        if let Some(&(_, outer)) = enclosing.last() {
            needed[outer].shares_locals = true;
        }
        if let Some(entry) = function {
            enclosing.push(entry);
        }
    }
}

// Associate each use with the innermost ordinary function. Arrows do
// not introduce arguments. A block shadow can still cause an extra copy,
// but nested ordinary functions never force one on their callers.
pub(super) fn references(p: &Program) -> References {
    let mut needed = vec![FunctionReferences::default(); p.functions.len()];
    let mut block_arguments = HashSet::new();
    #[derive(Clone, Copy)]
    enum Owner {
        Function(parser::FunctionId),
        StaticBlock(usize),
        Field,
    }
    enum Event {
        Enter(parser::FunctionId),
        Initializer(usize, Owner),
        Arguments,
        Receiver,
        NewTarget,
        Super,
        Eval,
        Member,
    }
    let mut events = Vec::new();
    let mut direct_eval = false;
    let mut eval_calls = Vec::new();
    let mut initializers = Vec::new();
    for expr in &p.expressions {
        match &expr.kind {
            // A dynamic source can reference any implicit binding,
            // including through an arrow with no static uses of its own.
            ExprKind::Call {
                callee,
                optional: false,
                ..
            } if matches!(&p.expr(*callee).kind, ExprKind::Identifier(name) if name == "eval") => {
                direct_eval = true;
                eval_calls.push(expr.span.start.offset);
                events.push((expr.span.start.offset, Event::Eval));
                events.push((expr.span.start.offset, Event::Arguments));
                events.push((expr.span.start.offset, Event::Receiver));
                events.push((expr.span.start.offset, Event::NewTarget));
            }
            ExprKind::Identifier(name) if name == "arguments" => {
                events.push((expr.span.start.offset, Event::Arguments))
            }
            ExprKind::Member { .. } => events.push((expr.span.start.offset, Event::Member)),
            ExprKind::Super => events.push((expr.span.start.offset, Event::Super)),
            ExprKind::NewTarget => events.push((expr.span.start.offset, Event::NewTarget)),
            ExprKind::This => events.push((expr.span.start.offset, Event::Receiver)),
            ExprKind::ObjectLiteral(properties) => {
                for property in properties {
                    if let parser::ObjectProperty::Method {
                        key,
                        function,
                        kind,
                    } = property
                    {
                        needed[function.0].object_method = true;
                        needed[function.0].kind = method_kind(p, *function, *kind, false);
                        // The key still belongs to the enclosing function.
                        // Parameter defaults and the body belong to the method.
                        let start = match key {
                            parser::ObjectKey::Computed(id) => p.expr(*id).span.end.offset,
                            _ => p.function(*function).span.start.offset,
                        };
                        events.push((start, Event::Enter(*function)));
                    }
                }
            }
            ExprKind::Function(id) => {
                needed[id.0].kind = FunctionKind::Ordinary;
                events.push((p.function(*id).span.start.offset, Event::Enter(*id)))
            }
            _ => {}
        }
    }
    for stmt in &p.statements {
        if let StmtKind::Function(id) = &stmt.kind {
            needed[id.0].kind = FunctionKind::Ordinary;
            events.push((p.function(*id).span.start.offset, Event::Enter(*id)));
        }
    }
    for class in classes::definitions(p) {
        use parser::{ClassElementKind, ClassKey, ObjectKey};
        for element in &class.elements {
            let (id, kind, start) = match &element.kind {
                ClassElementKind::Constructor(id) => (
                    *id,
                    FunctionKind::ClassConstructor(class.name.clone()),
                    p.function(*id).span.start.offset,
                ),
                ClassElementKind::Method {
                    function,
                    key,
                    kind,
                } => {
                    let start = match key {
                        ClassKey::Public(ObjectKey::Computed(id)) => p.expr(*id).span.end.offset,
                        _ => p.function(*function).span.start.offset,
                    };
                    (*function, method_kind(p, *function, *kind, true), start)
                }
                ClassElementKind::Field {
                    initializer: Some(id),
                    ..
                } => {
                    // A field initializer has its own this, super and
                    // new.target. Its computed key stays in the outer scope.
                    let span = p.expr(*id).span;
                    initializers.push(span.start.offset);
                    events.push((
                        span.start.offset,
                        Event::Initializer(span.end.offset, Owner::Field),
                    ));
                    continue;
                }
                ClassElementKind::StaticBlock(_) => {
                    let span = element.span;
                    initializers.push(span.start.offset);
                    events.push((
                        span.start.offset,
                        Event::Initializer(span.end.offset, Owner::StaticBlock(span.start.offset)),
                    ));
                    continue;
                }
                _ => continue,
            };
            needed[id.0].derived =
                class.extends.is_some() && matches!(kind, FunctionKind::ClassConstructor(_));
            needed[id.0].static_method = element.is_static;
            needed[id.0].kind = kind;
            events.push((start, Event::Enter(id)));
        }
    }
    eval_calls.sort_unstable();
    // An initializer can start at the exact offset of a reference or function.
    events.sort_unstable_by_key(|(pos, event)| (*pos, !matches!(event, Event::Initializer(..))));
    let mut enclosing = Vec::new();
    let mut global_receiver = false;
    for (pos, event) in events {
        while enclosing.last().is_some_and(|&(end, _)| end <= pos) {
            enclosing.pop();
        }
        match (event, enclosing.last().map(|&(_, owner)| owner)) {
            (Event::Enter(id), _) => {
                enclosing.push((p.function(id).span.end.offset, Owner::Function(id)))
            }
            (Event::Initializer(end, owner), _) => enclosing.push((end, owner)),
            (Event::Member, Some(Owner::Function(id))) => needed[id.0].accesses_properties = true,
            (Event::Eval, Some(Owner::Function(id))) => {
                let refs = &mut needed[id.0];
                refs.uses_super |= refs.object_method || refs.kind.is_class_member();
            }
            (Event::Super, Some(Owner::Function(id))) => {
                needed[id.0].uses_super = true;
                needed[id.0].receiver = true;
            }
            (Event::Receiver, None) => global_receiver = true,
            (Event::Receiver, Some(Owner::Function(id))) => needed[id.0].receiver = true,
            (Event::Arguments, Some(Owner::Function(id))) => needed[id.0].arguments = true,
            (Event::NewTarget, Some(Owner::Function(id))) => needed[id.0].new_target = true,
            (Event::Arguments, Some(Owner::StaticBlock(offset))) => {
                block_arguments.insert(offset);
            }
            _ => {}
        }
    }
    mark_shared_locals(p, &mut needed, &eval_calls, &initializers);
    References {
        templates: super::templates::sites(p),
        functions: needed,
        direct_eval,
        eval_calls,
        dynamic: global_receiver || dynamic_names::observes_bindings(p),
        block_arguments,
    }
}

// If a name exists only in the body, a default cannot resolve it. Defer
// the error to execution: a supplied argument skips the entire expression,
// and a default callback might never run.
pub(super) fn body_names<'a>(
    p: &'a Program,
    body: &[StmtId],
    outer: Option<&HashSet<&'a str>>,
) -> HashSet<&'a str> {
    let mut names = outer.cloned().unwrap_or_default();
    names.extend(
        Compiler::var_bindings(p, body)
            .into_iter()
            .map(|(name, _, _)| name),
    );
    for &stmt in body {
        match &p.stmt(stmt).kind {
            StmtKind::Class(class) => names.extend(class.name.as_deref()),
            StmtKind::Function(id) => names.extend(p.function(*id).name.as_deref()),
            StmtKind::PatternDeclaration(decl) if decl.kind != DeclKind::Var => {
                for element in &decl.bindings {
                    let mut bound = Vec::new();
                    element.names(&mut bound);
                    names.extend(bound.into_iter().map(|(name, _)| name));
                }
            }
            StmtKind::Declaration(decl) if decl.kind != DeclKind::Var => {
                names.extend(decl.bindings.iter().map(|b| b.name.as_str()))
            }
            _ => {}
        }
    }
    names
}

impl Compiler<'_> {
    pub(super) fn hidden_in_default(&self, name: &str) -> bool {
        self.hidden_body_names
            .is_some_and(|names| names.contains(name))
    }

    pub(super) fn missing_in_default(&mut self, name: &str) -> Result<i32> {
        self.throw_error("ReferenceError", &format!("Can't find variable: {name}"))?;
        self.constant(Word::UNDEFINED)
    }

    pub(super) fn parameters(
        &mut self,
        p: &Program,
        id: parser::FunctionId,
        depth: u16,
    ) -> Result<usize> {
        let params = &p.function(id).params;
        let patterns = p.parameter_patterns.get(&id);
        let shadows = match patterns {
            Some(list) => {
                // Reserve every bound name before evaluating even the first
                // computed key. A nested binding can shadow arguments too.
                let mut names = Vec::new();
                for param in list {
                    param.names(&mut names);
                }
                for (name, _) in names {
                    self.reserve_parameter(name)?;
                }
                self.scopes[self.base].contains_key("arguments")
            }
            None => params.iter().any(|name| name == "arguments"),
        };
        // Non-simple lists see an independent snapshot of actuals,
        // including supplied undefined values, before any initializer runs.
        let mut mapped = None;
        let refs = &self.argument_references.functions[id.0];
        // Base fields precede even the first parameter default. A derived
        // constructor initializes fields only after binding its super result.
        if matches!(refs.kind, FunctionKind::ClassConstructor(_)) && !refs.derived {
            self.initialize_instance_fields(FIRST_ARGUMENT as i32 - 1)?;
        }
        if refs.uses_super {
            if !refs.object_method && !refs.kind.is_class_member() {
                return Err(Error::Unsupported {
                    offset: p.function(id).span.start.offset,
                    feature: "super outside class methods",
                });
            }
            // Capture the defining object, not its current prototype. Arrows
            // keep this binding even when the method is detached or returns.
            let key = if refs.object_method {
                "object.home"
            } else if refs.static_method {
                "class.constructor"
            } else {
                "class.prototype"
            };
            let home = self.identifier(key, p.function(id).span.start.offset)?;
            self.scopes[self.base]
                .insert("super.home".into(), Entry::local(self.level, home, false));
        }
        if refs.new_target || refs.derived {
            let target = self.snapshot(interpreter::NEW_TARGET as i32)?;
            self.scopes[self.base]
                .insert("new.target".into(), Entry::local(self.level, target, false));
        }
        if refs.derived {
            let callee = self.snapshot(interpreter::CALLEE as i32)?;
            self.scopes[self.base].insert(
                "super.callee".into(),
                Entry::local(self.level, callee, false),
            );
            let receiver = self.local()?;
            self.derived_this = Some(receiver);
            self.scopes[self.base].insert("this".into(), Entry::derived_this(self.level, receiver));
        } else if refs.receiver {
            // The reference pass attributes lexical uses in arrows to
            // their ordinary owner. Never convert at the forwarding call.
            let raw = FIRST_ARGUMENT as i32 - 1;
            let receiver = if self.strict {
                self.snapshot(raw)?
            } else {
                self.sloppy_receiver(raw)?
            };
            self.scopes[self.base].insert("this".into(), Entry::local(self.level, receiver, false));
        }
        if refs.arguments && !shadows {
            let object = self.local()?;
            let visible = if !self.strict && patterns.is_none() {
                self.emit("op_create_direct_arguments", &[Register(object)])?;
                mapped = Some(object);
                // Keep a private reference separate from the reassignable binding.
                self.snapshot(object)?
            } else {
                self.emit("op_create_cloned_arguments", &[Register(object)])?;
                object
            };
            self.scopes[self.base]
                .insert("arguments".into(), Entry::local(self.level, visible, true));
        }
        if let Some(list) = patterns {
            return self.initialize_parameters(p, list, depth);
        }
        // Only the final occurrence of a duplicate name is addressable,
        // even if that actual is absent. Other indices remain ordinary data.
        for (index, name) in params.iter().enumerate() {
            let entry = if let Some(object) = mapped {
                Entry::mapped(
                    self.level,
                    object,
                    index.try_into().map_err(|_| Error::Limit)?,
                )
            } else {
                Entry::parameter(self.level, self.snapshot(argument_register(index)?)?)
            };
            self.scopes[self.base].insert(name.clone(), entry);
        }
        Ok(params.len())
    }

    fn initialize_parameters(
        &mut self,
        p: &Program,
        list: &[parser::BindingElement],
        depth: u16,
    ) -> Result<usize> {
        // Each pattern consumes one actual position regardless of how many
        // names it binds. Rest collects the remaining actuals before binding.
        for (index, param) in list.iter().enumerate() {
            let value = if param.rest {
                let dst = self.local()?;
                let skip = u32::try_from(index).map_err(|_| Error::Limit)?;
                self.emit("op_create_rest", &[Register(dst), Unsigned(skip)])?;
                dst
            } else {
                let actual = argument_register(index)?;
                // Actuals are read-only. A default may replace its input.
                if param.init.is_some() {
                    self.snapshot(actual)?
                } else {
                    actual
                }
            };
            // Like let, each parameter becomes mutable only after its own
            // initialization. The reserved entry still identifies a formal
            // when a body var needs a separate copy.
            self.bind_element(p, DeclKind::Let, param, value, depth + 1)?;
        }
        // Only fixed parameters need padding when a call has too few actuals.
        Ok(list.len() - usize::from(list.last().is_some_and(|p| p.rest)))
    }
}

fn argument_register(index: usize) -> Result<i32> {
    i32::try_from(index)
        .ok()
        .and_then(|i| i.checked_add(FIRST_ARGUMENT as i32))
        .filter(|&reg| reg < FIRST_CONSTANT_REGISTER)
        .ok_or(Error::Limit)
}

#[test]
fn arguments_bytecodes_follow_function_kind_and_binding() {
    let source = "
        function mapped(x){x++;return arguments[0]}
        function cloned(x){'use strict';x++;return arguments[0]}
        function shadow(arguments){return arguments[0]}
        function unused(x){return x+1}
        function outer(x){function inner(){return arguments[0]} return inner(x)}
        function arrow(x){return (()=>arguments[0])()}
    ";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let ops = |i: usize| {
        crate::bytecode::instructions(&script.functions[i].code.bytes)
            .map(|inst| inst.unwrap().opcode().name)
            .filter(|name| name.contains("arguments"))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ops(0),
        [
            "op_create_direct_arguments",
            "op_get_from_arguments",
            "op_put_to_arguments"
        ]
    );
    assert_eq!(ops(1), ["op_create_cloned_arguments"]);
    assert!(ops(2).is_empty());
    assert!(ops(3).is_empty());
    assert!(ops(4).is_empty());
    assert_eq!(ops(5), ["op_create_direct_arguments"]);
    assert_eq!(ops(6), ["op_create_direct_arguments"]);
    assert!(ops(7).is_empty());
}

#[test]
fn non_simple_lists_clone_arguments_and_materialize_rest() {
    for source in [
        "function f(a=1,...xs){a++; return arguments[0]+xs.length}",
        "function f(a,{b},...[c]){a++; return arguments[0]+b+c}",
    ] {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let ops = crate::bytecode::instructions(&script.functions[0].code.bytes)
            .map(|inst| inst.unwrap().opcode().name)
            .filter(|name| name.contains("arguments") || *name == "op_create_rest")
            .collect::<Vec<_>>();
        assert_eq!(ops, ["op_create_cloned_arguments", "op_create_rest"]);
    }
}
