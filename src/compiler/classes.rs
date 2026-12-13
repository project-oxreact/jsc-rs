// SPDX-License-Identifier: BSD-3-Clause
//! Base class declarations. The outer name behaves like a let binding.
//! Methods capture a separate immutable name, even if that binding is
//! reassigned after the declaration.

use super::*;
use parser::{Class, ClassElementKind, ClassKey, FunctionId, MethodKind};

impl Compiler<'_> {
    pub(super) fn class_declaration(
        &mut self,
        p: &Program,
        class: &Class,
        offset: usize,
        depth: u16,
    ) -> Result<()> {
        if class.extends.is_some() {
            return Err(Error::Unsupported {
                offset,
                feature: "class heritage",
            });
        }
        let name = class.name.as_deref().expect("declaration has a name");
        let outer_strict = self.strict;
        self.strict = true;
        self.scopes.push(Scope::new());
        if !self.controls.is_empty() {
            self.fresh_environment()?;
        }
        self.reserve_class_name(name, false)?;

        let constructor = class
            .elements
            .iter()
            .find_map(|element| match element.kind {
                ClassElementKind::Constructor(id) => Some(id),
                _ => None,
            });
        let index = match constructor {
            Some(id) => self.direct_function(p, id, None, depth)?,
            None => self.default_constructor(name)?,
        };
        let class_name = self.constant(RuntimeValue::text(name))?;
        let function = self.class_function(p, constructor, index, class_name)?;
        let prototype = self.local()?;
        self.emit("op_new_object", &[Register(prototype), Unsigned(0)])?;
        let key = self.constant(RuntimeValue::text("prototype"))?;
        self.define_data(function, key, prototype, interpreter::PROTOTYPE_ATTRIBUTES)?;
        let key = self.constant(RuntimeValue::text("constructor"))?;
        self.define_data(prototype, key, function, interpreter::METHOD_ATTRIBUTES)?;

        // Compute keys in source order with both class bindings still in
        // their TDZ. A computed "constructor" is an ordinary method.
        for element in &class.elements {
            let unsupported = |feature| Error::Unsupported {
                offset: element.span.start.offset,
                feature,
            };
            let (key, id) = match &element.kind {
                ClassElementKind::Constructor(_) => continue,
                ClassElementKind::Method {
                    key: ClassKey::Public(key),
                    kind: MethodKind::Ordinary,
                    function,
                } => (key, *function),
                ClassElementKind::Method {
                    key: ClassKey::Private(_),
                    ..
                } => return Err(unsupported("private class method")),
                ClassElementKind::Method { .. } => return Err(unsupported("class accessor")),
                ClassElementKind::Field { .. } => return Err(unsupported("class field")),
                ClassElementKind::StaticBlock(_) => return Err(unsupported("class static block")),
            };
            let key = self.literal_key(p, key, depth)?;
            let index = self.direct_function(p, id, None, depth)?;
            let method = self.class_function(p, Some(id), index, key)?;
            let owner = if element.is_static {
                function
            } else {
                prototype
            };
            self.define_data(owner, key, method, interpreter::METHOD_ATTRIBUTES)?;
        }
        self.initialize_name(DeclKind::Const, name, offset, function)?;
        self.leave_scope();
        self.strict = outer_strict;
        self.initialize_name(DeclKind::Let, name, offset, function)
    }

    // The implicit base constructor has an empty body. Returning undefined
    // lets op_construct keep the allocated receiver as usual.
    fn default_constructor(&mut self, name: &str) -> Result<usize> {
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
        child.emit("op_enter", &[])?;
        let result = child.constant(Word::UNDEFINED)?;
        child.emit("op_ret", &[Register(result)])?;
        self.functions[index] = Some(child.finish(0, FunctionKind::ClassConstructor(name.into()))?);
        Ok(index)
    }

    fn class_function(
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

    fn define_data(&mut self, base: i32, key: i32, value: i32, attributes: u32) -> Result<()> {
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
}
