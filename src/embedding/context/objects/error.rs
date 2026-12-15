// SPDX-License-Identifier: BSD-3-Clause
//! Stage the error and its original cause handle together before importing
//! into the target realm. Group-only edges retain their C identity.

use super::{
    Failure, Key, Object, OpaqueJSContext, Properties, Property, RuntimeValue, Slot, Snapshot,
    Value, Values, live, mutation, value,
};
use crate::embedding::Construction;
use std::sync::Arc;

struct Cause {
    id: usize,
    units: usize,
}

fn cause(values: &Values, options: usize) -> Result<Option<Cause>, Failure> {
    if !matches!(value(values, options)?, Value::Object(_)) {
        return Ok(None);
    }
    let key: Vec<_> = "cause".encode_utf16().collect();
    match OpaqueJSContext::property(values, options, Key::Name(&key))? {
        None => Ok(None),
        Some(Property::Handle(id)) => Ok(Some(Cause {
            id,
            units: mutation::payload_units(Some(value(values, id)?)),
        })),
        // Only data slots can supply this key in the supported subset.
        Some(_) => Err(Failure::Unsupported),
    }
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn make_error(&self, args: &[usize]) -> Result<Construction, Failure> {
        {
            let values = self.values.lock().map_err(|_| Failure::Execution)?;
            for &arg in args {
                value(&values, arg)?;
            }
        }
        let message = if let Some(&first) = args.first() {
            let input = self.string_input(first)?;
            match &input {
                Value::Object(_) => return Err(Failure::Unsupported),
                Value::Undefined if matches!(self.decode(first), Some(Value::Undefined)) => None,
                Value::Symbol(_) => {
                    let crate::interpreter::Error::SymbolType(message) =
                        crate::interpreter::symbol_string_error()
                    else {
                        return Err(Failure::Execution);
                    };
                    return Ok(Construction::ThrowTypeError(message));
                }
                Value::String(text) => Some(text.clone()),
                other => Some(other.text()?.as_ref().into()),
            }
        } else {
            None
        };
        // Read options only after coercion. A present undefined is a real
        // property, distinct from absence. Retain the group's original ID.
        let cause = match args.get(1) {
            Some(&options) => self.error_cause(options)?,
            None => None,
        };
        self.publish_error("Error", message, cause)
            .map(Construction::Object)
    }

    fn error_cause(&self, options: usize) -> Result<Option<Cause>, Failure> {
        let Some(owner) = self.live_owner(options) else {
            let values = self.values.lock().map_err(|_| Failure::Execution)?;
            return cause(&values, options);
        };
        let key = || live::OwnedKey::Name("cause".encode_utf16().collect());
        if !self.live_has(owner, options, key())? {
            return Ok(None);
        }
        let id = self.live_get(owner, options, key())?;
        let values = self.values.lock().map_err(|_| Failure::Execution)?;
        Ok(Some(Cause {
            id,
            units: mutation::payload_units(Some(value(&values, id)?)),
        }))
    }

    /// The exception from reading a static function without a callback.
    pub(super) fn null_function_error(&self) -> Result<usize, Failure> {
        let message = crate::interpreter::NULL_CALLBACK.encode_utf16().collect();
        self.publish_error("ReferenceError", Some(message), None)
    }

    pub(in crate::embedding) fn make_syntax_error(&self, message: &str) -> Result<usize, Failure> {
        self.publish_error("SyntaxError", Some(message.encode_utf16().collect()), None)
    }

    pub(in crate::embedding) fn make_range_error(&self, message: &str) -> Result<usize, Failure> {
        self.publish_error("RangeError", Some(message.encode_utf16().collect()), None)
    }

    pub(in crate::embedding) fn make_type_error(&self, message: &str) -> Result<usize, Failure> {
        self.publish_error("TypeError", Some(message.encode_utf16().collect()), None)
    }

    pub(in crate::embedding) fn make_reference_error(
        &self,
        message: &str,
    ) -> Result<usize, Failure> {
        self.publish_error(
            "ReferenceError",
            Some(message.encode_utf16().collect()),
            None,
        )
    }

    fn publish_error(
        &self,
        kind: &str,
        message: Option<Arc<[u16]>>,
        cause: Option<Cause>,
    ) -> Result<usize, Failure> {
        let mut graph = Snapshot::new(self.prototypes);
        let prototype = Some(self.prototypes.error(kind)?);
        let mut props = Properties {
            prototype,
            error_kind: self.prototypes.error_index(prototype),
            ..Properties::default()
        };
        // Existing handles are absent from graph.entries. Charge the
        // payload here and let publish check the connected component.
        if let Some(cause) = &cause {
            graph.charge(cause.units)?;
            // Unlike a later property write, the initial cause enters the
            // graph before promotion. Prepare a live sibling binding first.
            self.bind_peer(cause.id)?;
            props.units += cause.units;
        }
        let id = graph.object_id()?;
        let message = message
            .map(|text| graph.value(RuntimeValue::String(text)))
            .transpose()?;
        for (name, handle) in [("message", message), ("cause", cause.map(|c| c.id))] {
            if let Some(token) = handle {
                graph.insert(
                    &mut props,
                    name.encode_utf16().collect(),
                    Slot::data(token, true, false, true),
                )?;
            }
        }
        graph.entries.insert(
            id,
            Value::Object(Arc::new(Object::Data {
                id,
                array: false,
                properties: Box::new(props),
            })),
        );
        self.promote_builtin(self.publish(graph, id)?)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{MAX_UNITS, ValueBits};
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn make(ctx: &OpaqueJSContext, args: &[usize]) -> usize {
        let Construction::Object(id) = ctx.make_error(args).unwrap() else {
            panic!("unexpected exception");
        };
        id
    }

    #[test]
    fn cause_and_prototype_survive_the_creating_context() {
        let id = OpaqueJSContext::create().unwrap();
        let sibling =
            OpaqueJSContext::create_in_group(OpaqueJSContext::group(id).unwrap()).unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let peer = OpaqueJSContext::lookup(sibling).unwrap();
        let options = peer.make_object(None).unwrap();
        let cause = units("cause");
        peer.set_property(options, &cause, options, 0).unwrap();
        let message = peer.immediate(ValueBits::from_i32(42)).unwrap();
        let error = make(&ctx, &[message, options]);
        let proto = ctx.prototype(error).unwrap();
        assert_ne!(peer.prototype(make(&peer, &[])), Some(proto));
        assert_eq!(ctx.protect(error, true), Some(1));
        drop(ctx);
        OpaqueJSContext::release(id);
        assert_eq!(peer.prototype(error), Some(proto));
        assert_eq!(peer.get_property(error, &cause), Ok(options));
        assert_eq!(
            peer.get_property(error, &units("name")),
            peer.get_property(proto, &units("name"))
        );
        let text = peer.get_property(error, &units("message")).unwrap();
        assert_eq!(
            peer.decode(text).unwrap().text().unwrap().as_ref(),
            units("42")
        );
        assert_eq!(peer.stringify_json(error, 0), Ok(Some("{}".into())));
        assert_eq!(peer.protect(error, false), Some(0));
        OpaqueJSContext::release(sibling);
    }

    #[test]
    fn invalid_inputs_never_publish_a_partial_error() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let foreign = OpaqueJSContext::create().unwrap();
        let other = OpaqueJSContext::lookup(foreign).unwrap();
        let cell = other.make_object(None).unwrap();
        let plain = ctx.make_object(None).unwrap();
        let symbol = ctx.allocate(Value::Symbol(Arc::new(None))).unwrap();
        let count = ctx.values.lock().unwrap().len();
        for args in [
            &[plain][..],
            &[cell],
            &[0, cell],
            &[0, plain, cell],
            &[usize::MAX],
        ] {
            assert_eq!(ctx.make_error(args), Err(Failure::Unsupported));
        }
        // Discarding the exception must not retain a TypeError in the group.
        assert!(matches!(
            ctx.make_error(&[symbol]),
            Ok(Construction::ThrowTypeError(_))
        ));
        assert_eq!(ctx.values.lock().unwrap().len(), count);
        OpaqueJSContext::release(foreign);
        OpaqueJSContext::release(id);
    }

    #[test]
    fn existing_cause_payloads_and_object_links_count_toward_graph_limits() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let options = ctx.make_object(None).unwrap();
        let cause = units("cause");
        let payload = ctx
            .allocate(Value::String(vec![97; MAX_UNITS - 12].into()))
            .unwrap();
        ctx.set_property(options, &cause, payload, 0).unwrap();
        let count = ctx.values.lock().unwrap().len();
        assert_eq!(ctx.make_error(&[0, options]), Err(Failure::Execution));
        assert_eq!(ctx.values.lock().unwrap().len(), count);
        let undef = ctx.immediate(ValueBits::UNDEFINED).unwrap();
        let error = make(&ctx, &[undef, options]);
        assert_eq!(ctx.get_property(error, &cause), Ok(payload));
        assert_eq!(ctx.delete_property(error, &cause), Ok(true));

        let child = ctx.make_object(None).unwrap();
        ctx.set_property(options, &cause, child, 0).unwrap();
        // The error alone fills its budget. The options object also links
        // to the child and must be counted before publication.
        let count = ctx.values.lock().unwrap().len();
        assert_eq!(ctx.make_error(&[payload, options]), Err(Failure::Execution));
        assert_eq!(ctx.values.lock().unwrap().len(), count);
        let error = make(&ctx, &[undef, options]);
        assert_eq!(
            ctx.set_property(child, &units("tag"), payload, 0),
            Err(Failure::Execution)
        );
        assert_eq!(ctx.delete_property(error, &cause), Ok(true));
        ctx.set_property(child, &units("tag"), payload, 0).unwrap();
        OpaqueJSContext::release(id);
    }
}
