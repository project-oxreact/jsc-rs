// SPDX-License-Identifier: BSD-3-Clause
//! Script class definitions. A declaration also initializes an outer let
//! binding. Only an explicit name introduces an immutable inner binding,
//! independently of the constructor's inferred name property.

use super::*;
use interpreter::FieldSite;
use parser::{Class, ClassElementKind, ClassKey, FunctionId, MethodKind, ObjectKey};

pub(super) fn definitions(p: &Program) -> impl Iterator<Item = &Class> {
    let declarations = p.statements.iter().filter_map(|stmt| match &stmt.kind {
        StmtKind::Class(class) => Some(class),
        _ => None,
    });
    let expressions = p.expressions.iter().filter_map(|expr| match &expr.kind {
        ExprKind::Class(class) => Some(class),
        _ => None,
    });
    declarations.chain(expressions)
}

#[derive(Clone, Copy)]
pub(super) enum InferredName<'a> {
    None,
    Binding(&'a str),
    Property(i32),
    Computed(i32),
}

impl InferredName<'_> {
    pub(super) fn property(key: &ObjectKey, reg: i32) -> Self {
        match key {
            ObjectKey::Computed(_) => Self::Computed(reg),
            _ => Self::Property(reg),
        }
    }
}

// Keep the start of the prototype lookup separate from the actual this
// value across calls, compound assignments and accessor frames.
#[derive(Clone, Copy)]
pub(super) struct SuperReference {
    base: i32,
    receiver: i32,
    key: i32,
}

enum Initializer<'a> {
    Field {
        key: &'a ClassKey,
        value: Option<ExprId>,
    },
    StaticBlock {
        body: &'a [StmtId],
        span: (usize, usize),
    },
}

impl Compiler<'_> {
    pub(super) fn class_declaration(
        &mut self,
        p: &Program,
        class: &Class,
        offset: usize,
        depth: u16,
    ) -> Result<()> {
        let name = class.name.as_deref().expect("declaration has a name");
        let function = self.class_definition(p, class, offset, depth, InferredName::None)?;
        self.initialize_name(DeclKind::Let, name, offset, function)
    }

    pub(super) fn class_definition(
        &mut self,
        p: &Program,
        class: &Class,
        offset: usize,
        depth: u16,
        inferred_name: InferredName<'_>,
    ) -> Result<i32> {
        let name = class.name.as_deref();
        let outer_strict = self.strict;
        self.strict = true;
        self.scopes.push(Scope::new());
        if !self.controls.is_empty() {
            self.fresh_environment()?;
        }
        if let Some(name) = name {
            self.reserve_local_lexical(name, false)?;
        }

        let heritage = if let Some(id) = class.extends {
            if let ExprKind::Identifier(name) = &p.expr(id).kind
                && self.binding(name).is_none()
                && self.host_global(name)
                && !self.dynamic_name(name)
                && !interpreter::is_error_global(name)
                && !(self.shell && builtins::constructs_by_frame(name))
                && !matches!(
                    name.as_str(),
                    "undefined"
                        | "Infinity"
                        | "NaN"
                        | "globalThis"
                        | "Number"
                        | "String"
                        | "Boolean"
                        | "Symbol"
                        | "Promise"
                        | "Array"
                        | "Object"
                        | "Date"
                        | "Iterator"
                        | "SharedArrayBuffer"
                        | "ArrayBuffer"
                        | "DisposableStack"
                        | "AsyncDisposableStack"
                        | "Map"
                        | "FinalizationRegistry"
                        | "WeakRef"
                        | "WeakMap"
                        | "WeakSet"
                        | "Set"
                )
            {
                return Err(Error::Unsupported {
                    offset: p.expr(id).span.start.offset,
                    feature: "class heritage from a native constructor",
                });
            }
            Some((self.expr(p, id, depth)?, p.expr(id).span))
        } else {
            None
        };
        // Heritage sees the enclosing private scope. The entire body,
        // including forward references in keys and constructors, sees
        // fresh identities for this evaluation of the class.
        let brands = self.reserve_private_names(class)?;
        let prototype = self.local()?;
        self.scopes.last_mut().unwrap().insert(
            "class.prototype".into(),
            Entry::local(self.level, prototype, false),
        );
        // Reserve the initializer before compiling super calls. Its body
        // needs the complete list of computed keys, available only later.
        let instance_fields = (brands.instance.is_some()
            || class
                .elements
                .iter()
                .any(|e| !e.is_static && matches!(e.kind, ClassElementKind::Field { .. })))
        .then(|| self.reserve_function());
        let constructor = class
            .elements
            .iter()
            .find_map(|element| match element.kind {
                ClassElementKind::Constructor(id) => Some(id),
                _ => None,
            });
        let enclosing_fields = self.instance_fields;
        self.instance_fields = instance_fields;
        let index = match constructor {
            Some(id) => self.direct_function(p, id, None, depth)?,
            None => self.default_constructor(name, heritage.is_some())?,
        };
        // A class constructor prints the complete class, even when the
        // executable body is a synthesized default constructor.
        let span = class.span.start.offset..class.span.end.offset;
        let block = self.functions[index]
            .as_mut()
            .expect("compiled class constructor");
        if let Some(info) = &mut block.function_info {
            info.span = span;
        } else {
            block.function_info = Some(interpreter::FunctionInfo {
                needs_callee: false,
                span,
                name: name.map(str::to_owned),
                length: 0,
            });
        }
        self.instance_fields = enclosing_fields;
        let class_name = match (name, inferred_name) {
            (Some("*default*"), _) => self.constant(RuntimeValue::text("default"))?,
            (None, InferredName::Binding(name)) => self.constant(RuntimeValue::text(name))?,
            (None, InferredName::Property(key)) => key,
            _ => self.constant(RuntimeValue::text(name.unwrap_or_default()))?,
        };
        let function = self.named_function(p, constructor, index, class_name)?;
        if let Some(brand) = brands.constructor {
            self.mov(brand, function)?;
        }
        self.scopes.last_mut().unwrap().insert(
            "class.constructor".into(),
            Entry::local(self.level, function, false),
        );
        self.emit("op_new_object", &[Register(prototype), Unsigned(0)])?;
        if let Some((base, span)) = heritage {
            // ClassExprNode checks the superclass at the heritage expression.
            // A throwing [[Construct]] is valid here and fails later at super.
            let previous = self.mark_location(span.start.offset);
            self.emit_call(
                Callee::Host(Host::ClassHeritage),
                &[base, function, prototype],
                (span.start.offset, span.end.offset),
                false,
            )?;
            self.mark_location(previous);
        }
        let key = self.constant(RuntimeValue::text("prototype"))?;
        self.define_data(function, key, prototype, interpreter::PROTOTYPE_ATTRIBUTES)?;
        let key = self.constant(RuntimeValue::text("constructor"))?;
        self.define_data(prototype, key, function, interpreter::METHOD_ATTRIBUTES)?;

        // Evaluate keys in source order while the inner name is in its
        // TDZ. A computed "constructor" is an ordinary method.
        let mut instance = Vec::new();
        let mut statics = Vec::new();
        for element in &class.elements {
            let (key, id, kind) = match &element.kind {
                ClassElementKind::Constructor(_) => continue,
                ClassElementKind::Method {
                    key: ClassKey::Public(key),
                    kind,
                    function,
                } => (key, *function, *kind),
                ClassElementKind::Method {
                    key: ClassKey::Private(name),
                    kind,
                    function,
                } => {
                    let index = self.direct_function(p, *function, None, depth)?;
                    let value = if *kind == MethodKind::Ordinary {
                        let label = self.constant(RuntimeValue::text(name))?;
                        self.named_function(p, Some(*function), index, label)?
                    } else {
                        self.function_value(index, false)?
                    };
                    self.initialize_private_method(name, *kind, value)?;
                    continue;
                }
                ClassElementKind::Field { key, initializer } => {
                    if let ClassKey::Public(computed @ ObjectKey::Computed(id)) = key {
                        let reg = self.class_key(p, computed, depth)?;
                        if element.is_static {
                            self.check_static_field_key(reg)?;
                        }
                        self.scopes
                            .last_mut()
                            .unwrap()
                            .insert(field_key_name(*id), Entry::local(self.level, reg, false));
                    }
                    let fields = if element.is_static {
                        &mut statics
                    } else {
                        &mut instance
                    };
                    fields.push(Initializer::Field {
                        key,
                        value: *initializer,
                    });
                    continue;
                }
                ClassElementKind::StaticBlock(body) => {
                    statics.push(Initializer::StaticBlock {
                        body,
                        span: (element.span.start.offset, element.span.end.offset),
                    });
                    continue;
                }
            };
            let computed = matches!(key, ObjectKey::Computed(_));
            let key = self.class_key(p, key, depth)?;
            let index = self.direct_function(p, id, None, depth)?;
            let owner = if element.is_static {
                function
            } else {
                prototype
            };
            if kind == MethodKind::Ordinary {
                let method = self.named_function(p, Some(id), index, key)?;
                if computed {
                    self.note_computed_name(method, key, "")?;
                }
                self.define_data(owner, key, method, interpreter::METHOD_ATTRIBUTES)?;
            } else {
                let accessor = self.function_value(index, false)?;
                self.put_accessor(
                    owner,
                    key,
                    accessor,
                    kind,
                    interpreter::CLASS_ACCESSOR_ATTRIBUTES,
                )?;
                if computed {
                    let prefix = if kind == MethodKind::Getter {
                        "get "
                    } else {
                        "set "
                    };
                    self.note_computed_name(accessor, key, prefix)?;
                }
            }
        }
        if let Some(name) = name {
            self.initialize_name(DeclKind::Const, name, offset, function)?;
        }
        // A static initializer can instantiate its own class. All methods
        // and the instance initializer must already be available at that point.
        if let Some(index) = instance_fields {
            let site = if heritage.is_some() {
                FieldSite::Derived(0, 0)
            } else {
                FieldSite::Base(constructor.map(|id| p.function(id).span.end.offset))
            };
            self.compile_initializers(p, index, &instance, site, brands.instance.is_some(), depth)?;
        }
        if !statics.is_empty() {
            let index = self.reserve_function();
            self.compile_initializers(p, index, &statics, FieldSite::Static(offset), false, depth)?;
            self.emit_call_with_receiver(
                Callee::Function(index),
                &[],
                (offset, offset),
                false,
                Some(function),
            )?;
        }
        // A computed property provides its name only after evaluating
        // the entire class, including static initializers. SetFunctionName
        // preserves a name already observed or defined by the class.
        if let (None, InferredName::Computed(key)) = (name, inferred_name) {
            self.name_computed(function, key)?;
        }
        self.leave_scope();
        self.strict = outer_strict;
        Ok(function)
    }

    // The default derived constructor forwards all actual arguments without
    // invoking user iteration. A base constructor keeps its allocated receiver.
    /// The built-in Number and String convert their argument themselves,
    /// which cannot run a script hook. When the parent is one of them, the
    /// first of the forwarded arguments is converted here, where the hooks are
    /// ordinary calls. `list` holds the arguments.
    pub(super) fn convert_boxing_arguments(
        &mut self,
        parent: i32,
        list: i32,
        call: (usize, usize),
    ) -> Result<()> {
        let kind = self.emit_call(Callee::Host(Host::BoxingKind), &[parent], call, false)?;
        let skip = self.out.new_label();
        let none = self.constant(Word::from_i32(0))?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(kind), Register(none)],
            skip,
        )?;
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let length = self.get_member((list, length_key))?;
        let zero = self.constant(Word::from_i32(0))?;
        let any = self.binary(BinaryOp::Gt, length, zero, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(any)], skip)?;
        let first = self.get_member((list, zero))?;
        let converted = self.convert_boxing_argument(kind, first, call)?;
        self.set_member((list, zero), converted, false)?;
        self.out.bind(skip)?;
        Ok(())
    }

    /// The argument of a Number or String constructor, converted with the hint
    /// of the one that `kind` names: 1 for Number, 2 for String, and unchanged
    /// for any other constructor.
    fn convert_boxing_argument(
        &mut self,
        kind: i32,
        first: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let converted = self.snapshot(first)?;
        let number = self.out.new_label();
        let string = self.out.new_label();
        let done = self.out.new_label();
        let one = self.constant(Word::from_i32(1))?;
        let two = self.constant(Word::from_i32(2))?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(kind), Register(one)],
            number,
        )?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(kind), Register(two)],
            string,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(number)?;
        let primitive = self.primitive(first, call, conversion::Hint::Number)?;
        self.mov(converted, primitive)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(string)?;
        let primitive = self.string_argument(first, call)?;
        self.mov(converted, primitive)?;
        self.out.bind(done)?;
        Ok(converted)
    }

    fn default_constructor(&mut self, name: Option<&str>, derived: bool) -> Result<usize> {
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
        child.instance_fields = self.instance_fields;
        child.emit("op_enter", &[])?;
        let result = if derived {
            let parent = child.get_parent(interpreter::CALLEE as i32)?;
            let args = child.local()?;
            child.emit("op_create_rest", &[Register(args), Unsigned(0)])?;
            child.convert_boxing_arguments(parent, args, (0, 0))?;
            let receiver = child.emit_varargs(
                Callee::Register(parent),
                interpreter::NEW_TARGET as i32,
                args,
                (0, 0),
                CallKind::SuperConstruct,
            )?;
            child.derived_this = Some(receiver);
            child.initialize_instance_fields(receiver)?;
            receiver
        } else {
            child.initialize_instance_fields(FIRST_ARGUMENT as i32 - 1)?;
            child.constant(Word::UNDEFINED)?
        };
        child.emit("op_ret", &[Register(result)])?;
        self.functions[index] =
            Some(child.finish(0, FunctionKind::ClassConstructor(name.map(str::to_owned)))?);
        Ok(index)
    }

    pub(super) fn named_function(
        &mut self,
        p: &Program,
        id: Option<FunctionId>,
        index: usize,
        name: i32,
    ) -> Result<i32> {
        let function = self.function_value(index, false)?;
        let length = id.map_or(0, |id| {
            p.parameter_patterns.get(&id).map_or_else(
                || p.function(id).params.len(),
                |params| {
                    params
                        .iter()
                        .take_while(|param| !param.rest && param.init.is_none())
                        .count()
                },
            )
        });
        let length = self.constant(Word::from_u32(length.try_into().map_err(|_| Error::Limit)?))?;
        let key = self.constant(RuntimeValue::text("length"))?;
        self.define_data(function, key, length, interpreter::FUNCTION_INFO_ATTRIBUTES)?;
        self.emit(
            "op_set_function_name",
            &[Register(function), Register(name)],
        )?;
        Ok(function)
    }

    pub(super) fn define_data(
        &mut self,
        base: i32,
        key: i32,
        value: i32,
        attributes: u32,
    ) -> Result<()> {
        let attributes = self.constant(Word::from_u32(attributes))?;
        self.emit(
            "op_define_data_property",
            &[
                Register(base),
                Register(key),
                Register(value),
                Register(attributes),
            ],
        )
    }
    fn get_parent(&mut self, object: i32) -> Result<i32> {
        let parent = self.local()?;
        self.emit(
            "op_get_prototype_of",
            &[Register(parent), Register(object), Unsigned(0)],
        )?;
        Ok(parent)
    }

    pub(super) fn super_call(
        &mut self,
        p: &Program,
        arguments: &[ExprId],
        call: (usize, usize),
        depth: u16,
    ) -> Result<i32> {
        let callee = self.identifier("super.callee", call.0)?;
        let parent = self.get_parent(callee)?;
        let target = self.identifier("new.target", call.0)?;
        let result = if spread::contains(p, arguments) {
            let args = self.spread_list(
                p,
                arguments.iter().copied().map(Some),
                depth,
                spread::List::Arguments,
            )?;
            self.convert_boxing_arguments(parent, args, call)?;
            self.emit_varargs(
                Callee::Register(parent),
                target,
                args,
                call,
                CallKind::SuperConstruct,
            )?
        } else {
            let mut args = arguments
                .iter()
                .map(|&id| self.expr(p, id, depth))
                .collect::<Result<Vec<_>>>()?;
            if let Some(first) = args.first().copied() {
                // The built-in Number and String convert their argument
                // themselves, which cannot run a script hook, so the hooks
                // run here first.
                let kind =
                    self.emit_call(Callee::Host(Host::BoxingKind), &[parent], call, false)?;
                args[0] = self.convert_boxing_argument(kind, first, call)?;
            }
            self.emit_call_kind(
                Callee::Register(parent),
                &args,
                call,
                CallKind::SuperConstruct,
                Some(target),
            )?
        };

        // BindThisValue happens after construction, even for a second call.
        // The call itself can throw or initialize this through a nested arrow.
        let Some(Binding::Local { slot, .. }) = self.binding("this") else {
            return Err(Error::Unsupported {
                offset: call.0,
                feature: "super binding",
            });
        };
        let current = self.load(slot)?;
        let initialize = self.out.new_label();
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(current)],
            initialize,
        )?;
        self.throw_error(
            "ReferenceError",
            "'super()' can't be called more than once in a constructor.",
        )?;
        self.out.bind(initialize)?;
        self.store(slot, result)?;
        self.initialize_fields_at(result, call)?;
        Ok(result)
    }

    pub(super) fn super_member(
        &mut self,
        p: &Program,
        property: &parser::Property,
        offset: usize,
        depth: u16,
    ) -> Result<(i32, i32, i32)> {
        let reference = self.super_reference(p, property, offset, depth)?;
        let value = self.read_super(reference)?;
        Ok((reference.receiver, value, reference.key))
    }

    // Keep the base and the actual receiver distinct, and evaluate a
    // computed key only once even for a compound assignment.
    pub(super) fn super_reference(
        &mut self,
        p: &Program,
        property: &parser::Property,
        offset: usize,
        depth: u16,
    ) -> Result<SuperReference> {
        let receiver = self.identifier("this", offset)?;
        let key = match property {
            parser::Property::Named(name) => self.constant(RuntimeValue::text(name))?,
            parser::Property::Computed(id) => {
                let raw = self.expr(p, *id, depth)?;
                self.property_key_with_hooks(raw, p.operation_span(*id))?
            }
            parser::Property::Private(_) => {
                return Err(Error::Unsupported {
                    offset,
                    feature: "private super property",
                });
            }
        };
        let home = self.identifier("super.home", offset)?;
        let base = self.get_parent(home)?;
        Ok(SuperReference {
            base,
            receiver,
            key,
        })
    }

    // Pattern assignments snapshot the lookup base and the raw subscript
    // before IteratorNext or Get. Conversion belongs to the later store.
    pub(super) fn pattern_super_reference(
        &mut self,
        p: &Program,
        id: ExprId,
        offset: usize,
        depth: u16,
    ) -> Result<SuperReference> {
        let receiver = self.identifier("this", offset)?;
        let home = self.identifier("super.home", offset)?;
        let base = self.get_parent(home)?;
        let key = self.expr(p, id, depth)?;
        Ok(SuperReference {
            base,
            receiver,
            key,
        })
    }

    pub(super) fn write_pattern_super(
        &mut self,
        mut reference: SuperReference,
        value: i32,
    ) -> Result<()> {
        reference.key = self.assignment_key(reference.base, reference.key)?;
        self.write_super(reference, value)
    }

    pub(super) fn read_super(&mut self, reference: SuperReference) -> Result<i32> {
        let SuperReference {
            base,
            receiver,
            key,
        } = reference;
        let value = self.local()?;
        self.emit(
            "op_get_by_val_with_this",
            &[
                Register(value),
                Register(base),
                Register(receiver),
                Register(key),
                Unsigned(0),
            ],
        )?;
        Ok(value)
    }

    pub(super) fn write_super(&mut self, reference: SuperReference, value: i32) -> Result<()> {
        self.emit(
            "op_put_by_val_with_this",
            &[
                Register(reference.base),
                Register(reference.receiver),
                Register(reference.key),
                Register(value),
                Unsigned(u32::from(!self.strict)),
            ],
        )
    }
}

// The expression arena gives each computed field a distinct private slot,
// including when two expressions evaluate to the same property key.
fn field_key_name(id: ExprId) -> String {
    format!("class.key.{}", id.0)
}

impl Compiler<'_> {
    fn check_static_field_key(&mut self, key: i32) -> Result<()> {
        let allowed = self.out.new_label();
        let prototype = self.constant(RuntimeValue::text("prototype"))?;
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(key), Register(prototype)],
            allowed,
        )?;
        self.throw_error(
            "TypeError",
            "Cannot declare a static field named 'prototype'",
        )?;
        self.out.bind(allowed)?;
        Ok(())
    }

    pub(super) fn initialize_instance_fields(&mut self, receiver: i32) -> Result<()> {
        self.initialize_fields_at(receiver, (0, 0))
    }

    fn initialize_fields_at(&mut self, receiver: i32, call: (usize, usize)) -> Result<()> {
        if let Some(index) = self.instance_fields {
            self.emit_call_with_receiver(
                Callee::Function(index),
                &[],
                call,
                false,
                Some(receiver),
            )?;
        }
        Ok(())
    }

    // Both blocks are lexical children of the class definition, independent
    // of constructor parameters and locals. Each invocation gives escaping
    // arrows a stable receiver and the right home object for super.
    fn compile_initializers(
        &mut self,
        p: &Program,
        index: usize,
        initializers: &[Initializer<'_>],
        site: FieldSite,
        install_brand: bool,
        depth: u16,
    ) -> Result<()> {
        let mut child = Compiler::new(
            self.scopes,
            self.functions,
            self.shell,
            self.argument_references,
            self.block_names,
        );
        child.level = self.level + 1;
        child.strict = true;
        child.hidden_body_names = self.hidden_body_names;
        child.field_initializer = true;
        child.eval_context = parser::Context::FieldEval;
        child.emit("op_enter", &[])?;
        let receiver = child.snapshot(FIRST_ARGUMENT as i32 - 1)?;
        if install_brand {
            let brand = child.identifier("class.brand", 0)?;
            child.emit(
                "op_set_private_brand",
                &[Register(receiver), Register(brand)],
            )?;
        }
        let home = match site {
            FieldSite::Static(_) => "class.constructor",
            _ => "class.prototype",
        };
        let home = child.identifier(home, 0)?;
        let target = child.snapshot(interpreter::NEW_TARGET as i32)?;
        for (name, reg) in [
            ("this", receiver),
            ("super.home", home),
            ("new.target", target),
        ] {
            child.scopes[child.base].insert(name.into(), Entry::local(child.level, reg, false));
        }
        let undefined = child.constant(Word::UNDEFINED)?;
        for initializer in initializers {
            let (source_key, value) = match *initializer {
                Initializer::Field { key, value } => (key, value),
                Initializer::StaticBlock { body, span } => {
                    child.static_block(p, body, span, depth)?;
                    continue;
                }
            };
            let (key, inferred_name) = match source_key {
                ClassKey::Public(ObjectKey::Computed(id)) => {
                    let key =
                        child.identifier(&field_key_name(*id), p.expr(*id).span.start.offset)?;
                    (key, InferredName::Computed(key))
                }
                ClassKey::Public(key) => {
                    let key = child.class_key(p, key, depth)?;
                    (key, InferredName::Property(key))
                }
                ClassKey::Private(name) => {
                    // Only the spelling is visible through inferred function names.
                    let label = child.constant(RuntimeValue::text(name))?;
                    (label, InferredName::Property(label))
                }
            };
            let value = match value {
                Some(id) => child.field_value(p, id, inferred_name, key, depth)?,
                None => undefined,
            };
            match source_key {
                ClassKey::Public(_) => {
                    child.define_data(receiver, key, value, interpreter::FIELD_ATTRIBUTES)?
                }
                ClassKey::Private(name) => {
                    let identity = child.identifier(name, 0)?;
                    child.put_private(receiver, identity, value, interpreter::PRIVATE_DEFINE)?;
                }
            }
        }
        child.emit("op_ret", &[Register(undefined)])?;
        self.functions[index] = Some(child.finish(0, FunctionKind::FieldInitializer(site))?);
        Ok(())
    }

    // A static block shares the initializer's this, home object and
    // new.target, but owns its vars, lexical declarations and control flow.
    fn static_block(
        &mut self,
        p: &Program,
        body: &[StmtId],
        span: (usize, usize),
        depth: u16,
    ) -> Result<()> {
        let index = self.reserve_function();
        let mut block = Compiler::new(
            self.scopes,
            self.functions,
            self.shell,
            self.argument_references,
            self.block_names,
        );
        block.level = self.level + 1;
        block.strict = true;
        block.in_static_block = true;
        block.eval_context = parser::Context::Method;
        block.hidden_body_names = self.hidden_body_names;
        block.emit("op_enter", &[])?;
        // Pinned JSC rejects direct arguments references, but arrows in
        // the block can capture its empty, unmapped arguments object.
        if self.argument_references.block_arguments.contains(&span.0) {
            let args = block.local()?;
            block.emit("op_create_cloned_arguments", &[Register(args)])?;
            block.scopes[block.base]
                .insert("arguments".into(), Entry::local(block.level, args, true));
        }
        block.hoist_vars(p, body)?;
        block.enter_block(p, body, depth)?;
        block.scoped_statements(p, body, depth)?;
        block.leave_scope();
        let undefined = block.constant(Word::UNDEFINED)?;
        block.emit("op_ret", &[Register(undefined)])?;
        self.functions[index] = Some(block.finish(0, FunctionKind::Callable)?);
        self.emit_call(Callee::Function(index), &[], span, false)?;
        Ok(())
    }

    fn field_value(
        &mut self,
        p: &Program,
        id: ExprId,
        inferred_name: InferredName<'_>,
        key: i32,
        depth: u16,
    ) -> Result<i32> {
        // Only a literal receives the field name. Never rename an
        // existing function obtained by evaluating an arbitrary expression.
        let (ExprKind::Function(function) | ExprKind::Arrow { function, .. }) = p.expr(id).kind
        else {
            return self.expr_with_name(p, id, depth, inferred_name);
        };
        let index = self.direct_function(p, function, None, depth + 1)?;
        let name = match &p.function(function).name {
            Some(name) => self.constant(RuntimeValue::text(name))?,
            None => key,
        };
        let value = self.named_function(p, Some(function), index, name)?;
        if p.function(function).name.is_none() && matches!(inferred_name, InferredName::Computed(_))
        {
            self.note_computed_name(value, key, "")?;
        }
        Ok(value)
    }
}
