// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSCallbackFunction.cpp
// and JSObjectRef.cpp. See src/embedding/NOTICE for original terms.

use super::{
    Chain, Failure, Field, MAX_UNITS, Object, OpaqueJSContext, Properties, Prototypes,
    RuntimeValue, Slot, Snapshot, Value, ValueBits, Values, mutation::LENGTH, register_immediate,
    value,
};
use crate::embedding::{JSObjectCallAsFunctionCallback, JSValueRef};
use std::sync::Arc;

const NAME: &[u16] = &[110, 97, 109, 101];

// A function's own internal slot determines callability. Inheriting from
// a function does not copy it, and ordinary property edits cannot erase it.
#[derive(Clone, Copy, Debug)]
pub(in crate::embedding) enum Target {
    Prototype,
    ToString,
    Callback(JSObjectCallAsFunctionCallback),
    /// The C side of what scripts see of a class instance.
    Class(crate::embedding::ffi::ClassHook),
}

#[derive(Clone, Debug)]
pub(super) struct Function {
    pub(super) target: Target,
    // Native source formatting survives deletion of the public name slot.
    pub(super) original_name: Arc<[u16]>,
}

impl Value {
    pub(super) fn function(&self) -> Option<&Function> {
        if let Self::Object(object) = self
            && let Object::Data { properties, .. } = object.as_ref()
        {
            return properties.function.as_ref();
        }
        None
    }
}

impl Function {
    pub(super) fn primitive(&self, values: &Values, id: usize) -> Result<Value, Failure> {
        let key: Vec<_> = "toString".encode_utf16().collect();
        if let Some(Field::Data(slot)) = Chain::new(values, Some(id)).lookup(&key)?
            && matches!(
                value(values, slot.id)?.function().map(|f| f.target),
                Some(Target::ToString)
            )
        {
            return Ok(self.source());
        }
        Err(Failure::Unsupported)
    }

    // Use the internal label copied at creation. Formatting a function
    // does not read its properties or enter a client's callback.
    fn source(&self) -> Value {
        Value::String(
            "function "
                .encode_utf16()
                .chain(self.original_name.iter().copied())
                .chain("() {\n    [native code]\n}".encode_utf16())
                .collect(),
        )
    }
}

fn descriptor(id: usize) -> Slot {
    Slot::data(id, false, false, true)
}

pub(super) fn install_prototype(
    values: &mut Values,
    props: &mut Properties,
    zero: usize,
    roots: Prototypes,
) -> Option<Properties> {
    let name = props.prototype_string(values, "")?;
    props.add(LENGTH, descriptor(zero));
    props.add(NAME, descriptor(name));
    props.function = Some(Function {
        target: Target::Prototype,
        original_name: Arc::default(),
    });
    props.add(
        &"toString".encode_utf16().collect::<Vec<_>>(),
        Slot::data(roots.function_to_string, true, false, true),
    );
    let mut method = Properties {
        prototype: Some(roots.function),
        function: Some(Function {
            target: Target::ToString,
            original_name: "toString".encode_utf16().collect(),
        }),
        ..Properties::default()
    };
    let label = method.prototype_string(values, "toString")?;
    method.add(LENGTH, descriptor(zero));
    method.add(NAME, descriptor(label));
    Some(method)
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn make_function(
        &self,
        name: Option<&[u16]>,
        callback: JSObjectCallAsFunctionCallback,
    ) -> Result<usize, Failure> {
        let original_name: Arc<[u16]> = match name {
            None => "anonymous".encode_utf16().collect(),
            Some(units) if units.len() <= MAX_UNITS - NAME.len() - LENGTH.len() => units.into(),
            Some(_) => return Err(Failure::Execution),
        };
        let mut graph = Snapshot::new(self.prototypes);
        let id = graph.object_id()?;
        let zero = graph.value(ValueBits::from_u32(0).into())?;
        let name = graph.value(RuntimeValue::String(original_name.clone()))?;
        let mut props = Properties {
            prototype: Some(self.prototypes.function),
            function: Some(Function {
                target: Target::Callback(callback),
                original_name,
            }),
            ..Properties::default()
        };
        graph.insert(&mut props, LENGTH.to_vec(), descriptor(zero))?;
        graph.insert(&mut props, NAME.to_vec(), descriptor(name))?;
        graph.entries.insert(
            id,
            Value::Object(Arc::new(Object::Data {
                id,
                array: false,
                properties: Box::new(props),
            })),
        );
        self.publish(graph, id)
    }

    // Validate the copied frame in one group lookup. No heap references
    // escape. Preserve each original handle except C null, which APICast
    // converts to the group's JavaScript null value before dispatch.
    /// Fast combined dispatch prep for `JSObjectCallAsFunction`: checks whether
    /// `function` is a C target or a live JS function and validates `this` and
    /// `args` under a single `values` lock in the common live-script case.
    pub(in crate::embedding) fn resolve_and_prepare_call(
        &self,
        function: usize,
        this: usize,
        args: &mut [JSValueRef],
    ) -> Result<Option<Option<Target>>, Failure> {
        // A local script token is immutable until this realm sweeps it.
        // The actual invocation must still find the live session root.
        use std::sync::atomic::Ordering;
        if this == 0
            && function != 0
            && self.local_function.load(Ordering::Acquire) == function
            && args
                .iter()
                .all(|arg| Self::issued_number(self.id, arg.addr()).is_some())
        {
            return Ok(Some(None));
        }
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        let own_target = values
            .get(&function)
            .and_then(|e| e.value.function().map(|f| f.target));
        let is_live = own_target.is_none()
            && super::mutation::data(values.get(&function)).is_some_and(|(_, p)| p.script_function);
        if is_live
            && super::mutation::data(values.get(&function))
                .is_some_and(|(_, p)| p.live_owner == Some(self.id))
        {
            self.local_function.store(function, Ordering::Release);
        }
        if own_target.is_some() || is_live {
            if this != 0
                && !matches!(
                    value(&values, this)?,
                    Value::Object(_) | Value::Exception(_)
                )
            {
                return Err(Failure::Unsupported);
            }
            for arg in args {
                if arg.is_null() {
                    *arg = std::ptr::without_provenance(register_immediate(
                        &mut values,
                        ValueBits::NULL,
                    )?);
                } else if Self::issued_number(self.id, arg.addr()).is_none()
                    && !values.contains_key(&arg.addr())
                {
                    return Err(Failure::Unsupported);
                }
            }
            return Ok(Some(own_target));
        }
        drop(values);
        let Some(chain) = self.class_chain(function) else {
            return Ok(None);
        };
        let Some(callback) = chain.iter().find_map(|c| c.spec.call_as_function) else {
            return Ok(None);
        };
        self.prepare_call(this, args)?;
        Ok(Some(Some(Target::Callback(Some(callback)))))
    }

    pub(in crate::embedding) fn prepare_call(
        &self,
        this: usize,
        args: &mut [JSValueRef],
    ) -> Result<(), Failure> {
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        if this != 0
            && !matches!(
                value(&values, this)?,
                Value::Object(_) | Value::Exception(_)
            )
        {
            return Err(Failure::Unsupported);
        }
        for arg in args {
            if arg.is_null() {
                *arg =
                    std::ptr::without_provenance(register_immediate(&mut values, ValueBits::NULL)?);
            } else if !values.contains_key(&arg.addr()) {
                return Err(Failure::Unsupported);
            }
        }
        Ok(())
    }

    pub(in crate::embedding) fn function_source(
        &self,
        receiver: usize,
    ) -> Result<Option<Value>, Failure> {
        let input = self.decode(receiver).ok_or(Failure::Unsupported)?;
        Ok(input.function().map(Function::source))
    }

    pub(in crate::embedding) fn call_target(&self, id: usize) -> Option<Target> {
        let own = {
            let values = self.values.lock().ok()?;
            values.get(&id)?.value.function().map(|f| f.target)
        };
        own.or_else(|| {
            let chain = self.class_chain(id)?;
            let callback = chain.iter().find_map(|c| c.spec.call_as_function)?;
            Some(Target::Callback(Some(callback)))
        })
    }

    /// A function that reaches the C side of class instances.
    pub(in crate::embedding) fn make_class_hook(
        &self,
        name: &str,
        hook: crate::embedding::ffi::ClassHook,
    ) -> Result<usize, Failure> {
        let name: Vec<u16> = name.encode_utf16().collect();
        let id = self.make_function(Some(&name), None)?;
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        let function = super::mutation::edit(&mut values, id)
            .and_then(|props| props.function.as_mut())
            .ok_or(Failure::Execution)?;
        function.target = Target::Class(hook);
        Ok(id)
    }
}
