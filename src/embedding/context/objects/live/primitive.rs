// SPDX-License-Identifier: BSD-3-Clause
//! Reads and conversions can yield to C. Send only tokens across the
//! evaluator boundary and resume through the usual script request.
use super::*;
use crate::compiler::PersistentStep;
use crate::embedding::{
    INSTRUCTION_BUDGET,
    context::{Evaluated, dispatch::Action},
};
use crate::interpreter::{Error, WellKnown};
use date::Hint;

pub(in crate::embedding::context) enum Operation {
    Get(OwnedKey),
    Set(OwnedKey, usize, u32),
    Json(u32),
    Symbol(WellKnown),
    Method(usize, Option<&'static str>),
}

pub(in crate::embedding::context) enum Started {
    Value(usize),
    Step(Result<PersistentStep, Error>),
}

impl Operation {
    pub(in crate::embedding::context) fn start(
        self,
        ctx: &OpaqueJSContext,
        session: &mut Persistent,
        id: usize,
    ) -> Result<Started, Failure> {
        let receiver = ctx.import(session, ctx.proxy_target(id).unwrap_or(id))?;
        let RuntimeValue::Object(ref object) = receiver else {
            return Err(Failure::Unsupported);
        };
        let key = match &self {
            Self::Get(key) => key.resolve(ctx, session)?,
            Self::Set(key, input, flags) => {
                return ctx.put_live(session, object, id, key, *input, *flags);
            }
            Self::Json(indent) => {
                let function = object
                    .embedding_stringify()
                    .map_err(|_| Failure::Execution)?;
                let args = [
                    receiver,
                    ValueBits::UNDEFINED.into(),
                    ValueBits::from_u32((*indent).min(10)).into(),
                ];
                return Ok(Started::Step(session.call(
                    function,
                    ValueBits::UNDEFINED.into(),
                    &args,
                    INSTRUCTION_BUDGET,
                )));
            }
            Self::Symbol(symbol) => object
                .embedding_well_known(*symbol)
                .map_err(|_| Failure::Execution)?,
            Self::Method(method, hint) => {
                let function = ctx.import(session, *method)?;
                let argument = hint.map(RuntimeValue::text);
                return Ok(Started::Step(session.call(
                    function,
                    receiver,
                    argument.as_slice(),
                    INSTRUCTION_BUDGET,
                )));
            }
        };
        Ok(match object.embedding_get(key) {
            Ok(result) => {
                // Preserve the token of a C string only after a live read
                // confirms the slot still contains the same UTF-16 value.
                if let (Self::Get(key), RuntimeValue::String(text)) = (self, &result) {
                    let values = ctx.values.lock().map_err(|_| Failure::Execution)?;
                    if let Ok(Some(Field::Data(slot))) =
                        Chain::new(&values, Some(id)).lookup_key(key.borrowed())
                        && matches!(value(&values, slot.id), Ok(Value::String(old)) if old == text)
                    {
                        return Ok(Started::Value(slot.id));
                    }
                }
                Started::Value(ctx.export(session, result)?)
            }
            Err(Error::Accessor(call)) => {
                let (function, receiver, arg) =
                    call.embedding_call().map_err(|_| Failure::Unsupported)?;
                Started::Step(session.call(function, receiver, arg.as_slice(), INSTRUCTION_BUDGET))
            }
            Err(_) => return Err(Failure::Unsupported),
        })
    }
}

impl OpaqueJSContext {
    // None means OrdinaryToPrimitive should try the next method.
    pub(in crate::embedding::context) fn primitive_result(
        &self,
        session: &mut Persistent,
        result: RuntimeValue,
        limit: usize,
    ) -> Result<Option<Value>, Failure> {
        Ok(Some(match result {
            RuntimeValue::Object(_) | RuntimeValue::RegExp { .. } => return Ok(None),
            RuntimeValue::Scalar(word) => Value::scalar(word).ok_or(Failure::Unsupported)?,
            RuntimeValue::BigInt(n) => Value::BigInt(n),
            RuntimeValue::String(s) if s.len() <= limit => Value::String(s),
            RuntimeValue::String(_) => return Err(Failure::Execution),
            RuntimeValue::Rope(r) => {
                Value::String(r.flatten(limit).map_err(|_| Failure::Execution)?.into())
            }
            RuntimeValue::Symbol(_) => self
                .decode(self.export(session, result)?)
                .ok_or(Failure::Execution)?,
        }))
    }

    pub(super) fn operation(
        &self,
        owner: usize,
        id: usize,
        op: Operation,
    ) -> Result<usize, Failure> {
        let context = OpaqueJSContextGroup::realm(owner)
            .filter(|ctx| ctx.group_id == self.group_id)
            .ok_or(Failure::Unsupported)?;
        match context.drive(Action::Object(id, op), true)? {
            Evaluated::Normal(id) => Ok(id),
            Evaluated::Thrown(id) => Err(Failure::Thrown(id)),
            Evaluated::Discarded => Err(Failure::Execution),
        }
    }

    pub(in crate::embedding::context::objects) fn live_symbol(
        &self,
        owner: usize,
        id: usize,
        symbol: WellKnown,
    ) -> Result<usize, Failure> {
        self.operation(owner, id, Operation::Symbol(symbol))
    }

    pub(in crate::embedding::context::objects) fn live_primitive(
        &self,
        owner: usize,
        id: usize,
        hint: Hint,
    ) -> Result<Value, Failure> {
        // Reserve the realm across lookup and invocation. No values lock
        // spans user code, and the caller may reenter on the same thread.
        let context = OpaqueJSContextGroup::realm(owner)
            .filter(|ctx| ctx.group_id == self.group_id)
            .ok_or(Failure::Unsupported)?;
        let _request = context.worker()?.request()?;
        let callable = |method| self.is_live_function(method) || self.call_target(method).is_some();
        let call = |method, hint| {
            context.drive_primitive(
                Action::Object(id, Operation::Method(method, hint)),
                MAX_UNITS,
            )
        };
        let exotic = self.live_symbol(owner, id, WellKnown::ToPrimitive)?;
        if !matches!(self.decode(exotic), Some(Value::Undefined | Value::Null)) {
            if !callable(exotic) {
                return Err(Failure::Unsupported);
            }
            let name = match hint {
                Hint::Default => "default",
                Hint::Number => "number",
                Hint::String => "string",
            };
            return call(exotic, Some(name))?.ok_or(Failure::Unsupported);
        }
        let names = match hint {
            Hint::String => ["toString", "valueOf"],
            _ => ["valueOf", "toString"],
        };
        for name in names {
            let method = self.get_property(id, &name.encode_utf16().collect::<Vec<_>>())?;
            if callable(method)
                && let Some(result) = call(method, None)?
            {
                return Ok(result);
            }
        }
        Err(Failure::Unsupported)
    }
}
