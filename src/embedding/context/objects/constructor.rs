// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSCallbackConstructor.cpp,
// APICallbackFunction.h and JSValueRef.cpp. See src/embedding/NOTICE.
//! C constructor objects and `instanceof` over the group's published graph.
//! A constructor is not a function: it has construct behavior only.

use super::{
    Chain, Failure, Object, OpaqueJSContext, Properties, Slot, Snapshot, Value, Values, private,
    value,
};
use crate::embedding::JSObjectCallAsConstructorCallback;
use std::sync::Arc;

const PROTOTYPE: &str = "prototype";

/// One owned class reference, as JSCallbackConstructor holds for its life.
#[derive(Debug)]
pub(in crate::embedding) struct ClassHandle(usize);

impl ClassHandle {
    fn retain(class: usize) -> Option<Self> {
        private::retain(class).map(Self)
    }
}

impl Clone for ClassHandle {
    fn clone(&self) -> Self {
        // The source handle keeps the class registered during this call.
        private::retain(self.0);
        Self(self.0)
    }
}

impl Drop for ClassHandle {
    fn drop(&mut self) {
        private::release(self.0);
    }
}

#[derive(Clone, Debug)]
pub(super) struct Constructor {
    callback: JSObjectCallAsConstructorCallback,
    class: Option<ClassHandle>,
}

/// How `new` on a group value behaves.
pub(in crate::embedding) enum Construct {
    /// The callAsConstructor of a class, whose result is used as it is.
    Class(JSObjectCallAsConstructorCallback),
    /// The callback of a constructor object, whose result takes the
    /// prototype of a derived constructor.
    Callback(JSObjectCallAsConstructorCallback),
    /// Without a callback, `new` makes an object of the constructor's class.
    Default(Option<ClassHandle>),
}

/// The outcome of an `instanceof` test over published objects.
pub(in crate::embedding) enum InstanceOf {
    Answer(bool),
    InvalidPrototype,
    Thrown(usize),
}

impl ClassHandle {
    pub(in crate::embedding) fn id(&self) -> usize {
        self.0
    }
}

impl OpaqueJSContext {
    /// Create a constructor whose read-only `prototype` is the class prototype
    /// of this context, or its Object.prototype without one.
    pub(in crate::embedding) fn make_constructor(
        &self,
        class: usize,
        callback: JSObjectCallAsConstructorCallback,
    ) -> Result<usize, Failure> {
        let (class, prototype) = if class == 0 {
            (None, None)
        } else {
            let class = ClassHandle::retain(class).ok_or(Failure::Unsupported)?;
            let prototype = self.class_prototype(class.id()).ok_or(Failure::Execution)?;
            (Some(class), prototype)
        };
        let mut graph = Snapshot::new(self.prototypes);
        let id = graph.object_id()?;
        let mut props = Properties {
            prototype: Some(self.prototypes.object),
            constructor: Some(Constructor { callback, class }),
            ..Properties::default()
        };
        let name: Vec<_> = PROTOTYPE.encode_utf16().collect();
        let prototype = prototype.unwrap_or(self.prototypes.object);
        graph.insert(&mut props, name, Slot::data(prototype, false, false, false))?;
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

    pub(in crate::embedding) fn construct_target(&self, id: usize) -> Option<Construct> {
        if let Some(chain) = self.class_chain(id)
            && let Some(callback) = chain.iter().find_map(|c| c.spec.call_as_constructor)
        {
            return Some(Construct::Class(Some(callback)));
        }
        let values = self.values.lock().ok()?;
        let Value::Object(object) = &values.get(&id)?.value else {
            return None;
        };
        let Object::Data { properties, .. } = object.as_ref() else {
            return None;
        };
        let constructor = properties.constructor.as_ref()?;
        Some(match constructor.callback {
            Some(callback) => Construct::Callback(Some(callback)),
            None => Construct::Default(constructor.class.clone()),
        })
    }

    /// OrdinaryHasInstance for C constructors and C functions, which read
    /// `prototype` as a property. Other objects have no instances.
    pub(in crate::embedding) fn instance_of(
        &self,
        input: usize,
        constructor: usize,
    ) -> Result<InstanceOf, Failure> {
        let values = self.values.lock().map_err(|_| Failure::Execution)?;
        let target = value(&values, constructor)?;
        let Value::Object(object) = target else {
            return Ok(InstanceOf::Answer(false));
        };
        let Object::Data { properties, .. } = object.as_ref() else {
            return Ok(InstanceOf::Answer(false));
        };
        if properties.constructor.is_none() && properties.function.is_none() {
            return Ok(InstanceOf::Answer(false));
        }
        if !matches!(
            value(&values, input)?,
            Value::Object(_) | Value::Exception(_)
        ) {
            return Ok(InstanceOf::Answer(false));
        }
        let name: Vec<_> = PROTOTYPE.encode_utf16().collect();
        match Chain::new(&values, Some(constructor)).lookup(&name)? {
            Some(super::Field::Data(slot)) => inherits(&values, input, slot.id),
            _ => Ok(InstanceOf::InvalidPrototype),
        }
    }

    /// Whether `prototype` is on the published chain of the object `input`.
    pub(super) fn inherits_from(
        &self,
        input: usize,
        prototype: usize,
    ) -> Result<InstanceOf, Failure> {
        let values = self.values.lock().map_err(|_| Failure::Execution)?;
        inherits(&values, input, prototype)
    }
}

fn inherits(values: &Values, input: usize, prototype: usize) -> Result<InstanceOf, Failure> {
    if !matches!(value(values, prototype)?, Value::Object(_)) {
        return Ok(InstanceOf::InvalidPrototype);
    }
    if matches!(value(values, input)?, Value::Exception(_)) {
        return Ok(InstanceOf::Answer(false));
    }
    // The chain starts at the value itself, which is not its own instance.
    for (index, level) in Chain::new(values, Some(input)).enumerate() {
        let (id, _, _) = level?;
        if index != 0 && id == prototype {
            return Ok(InstanceOf::Answer(true));
        }
    }
    Ok(InstanceOf::Answer(false))
}
