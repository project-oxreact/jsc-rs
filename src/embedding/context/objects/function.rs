// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSCallbackFunction.cpp
// and JSObjectRef.cpp. See src/embedding/NOTICE for original terms.

use super::{
    Chain, Failure, MAX_UNITS, Object, OpaqueJSContext, Properties, RuntimeValue, Slot, Snapshot,
    Value, ValueBits, Values, mutation::LENGTH, prototypes::Intrinsic, register_immediate, value,
};
use crate::embedding::{JSObjectCallAsFunctionCallback, JSValueRef};
use std::sync::Arc;

const NAME: &[u16] = &[110, 97, 109, 101];

// A function's own internal slot determines callability. Inheriting from
// a function does not copy it, and ordinary property edits cannot erase it.
#[derive(Clone, Copy, Debug)]
pub(in crate::embedding) enum Target {
    Prototype,
    Callback(JSObjectCallAsFunctionCallback),
}

#[derive(Clone, Debug)]
pub(super) struct Function {
    target: Target,
    // Native source formatting survives deletion of the public name slot.
    original_name: Arc<[u16]>,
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
        // Only model the unshadowed Function.prototype.toString path.
        let key: Vec<_> = "toString".encode_utf16().collect();
        for level in Chain::new(values, Some(id)) {
            let (_, _, props) = level?;
            if props.lookup.contains_key(key.as_slice()) {
                break;
            }
            if props.intrinsic == Some(Intrinsic::Function) {
                let text = "function "
                    .encode_utf16()
                    .chain(self.original_name.iter().copied())
                    .chain("() {\n    [native code]\n}".encode_utf16())
                    .collect();
                return Ok(Value::String(text));
            }
        }
        Err(Failure::Unsupported)
    }
}

fn descriptor(id: usize) -> Slot {
    Slot::data(id, false, false, true)
}

pub(super) fn install_prototype(
    values: &mut Values,
    props: &mut Properties,
    zero: usize,
) -> Option<()> {
    let name = props.prototype_string(values, "")?;
    props.add(LENGTH, descriptor(zero));
    props.add(NAME, descriptor(name));
    props.function = Some(Function {
        target: Target::Prototype,
        original_name: Arc::default(),
    });
    Some(())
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

    pub(in crate::embedding) fn call_target(&self, id: usize) -> Option<Target> {
        let values = self.values.lock().ok()?;
        Some(values.get(&id)?.value.function()?.target)
    }
}
