// SPDX-License-Identifier: BSD-3-Clause
use super::*;

pub(in crate::embedding::context::objects) enum OwnedKey {
    Name(Vec<u16>),
    Symbol(usize),
}

impl From<Key<'_>> for OwnedKey {
    fn from(key: Key<'_>) -> Self {
        match key {
            Key::Name(name) => Self::Name(name.to_vec()),
            Key::Symbol(token) => Self::Symbol(token),
        }
    }
}

pub(super) fn symbol_key(value: RuntimeValue) -> Result<PropertyKey, Failure> {
    let RuntimeValue::Symbol(cell) = value else {
        return Err(Failure::Unsupported);
    };
    Ok(PropertyKey::Symbol(
        cell.symbol_id().map_err(|_| Failure::Execution)?,
    ))
}

impl OwnedKey {
    fn borrowed(&self) -> Key<'_> {
        match self {
            Self::Name(name) => Key::Name(name),
            Self::Symbol(id) => Key::Symbol(*id),
        }
    }

    fn resolve(
        &self,
        ctx: &OpaqueJSContext,
        session: &mut Persistent,
    ) -> Result<PropertyKey, Failure> {
        match self {
            Self::Name(name) => Ok(PropertyKey::string(name.as_slice())),
            Self::Symbol(id) => symbol_key(ctx.import(session, *id)?),
        }
    }
}

// Cross-realm object edges cannot carry an Rc into the other VM. Preserve
// the existing group-only C edge for these properties.
fn foreign(values: &Values, owner: usize, input: usize) -> bool {
    mutation::data(values.get(&input))
        .is_some_and(|(_, p)| p.typed.is_none() && p.live_owner.is_some_and(|realm| realm != owner))
}

fn external(values: &Values, owner: usize, id: usize, key: Key<'_>) -> Option<usize> {
    let (_, p) = mutation::data(values.get(&id))?;
    let slot = key.slot(p)?;
    foreign(values, owner, slot.id).then_some(slot.id)
}

impl OpaqueJSContext {
    pub(in crate::embedding::context::objects) fn live_get(
        &self,
        owner: usize,
        id: usize,
        key: OwnedKey,
    ) -> Result<usize, Failure> {
        self.on_object(owner, id, move |ctx, session, object| {
            {
                let values = ctx.values.lock().map_err(|_| Failure::Execution)?;
                if let Some(token) = external(&values, owner, id, key.borrowed()) {
                    return Ok(token);
                }
            }
            let key = key.resolve(ctx, session)?;
            let value = match object.embedding_get(key) {
                Ok(value) => value,
                Err(crate::interpreter::Error::Accessor(call)) => accessor(session, *call)?,
                Err(_) => return Err(Failure::Unsupported),
            };
            ctx.export(session, value)
        })
    }

    pub(in crate::embedding::context::objects) fn live_has(
        &self,
        owner: usize,
        id: usize,
        key: OwnedKey,
    ) -> Result<bool, Failure> {
        self.on_object(owner, id, move |ctx, session, object| {
            {
                let values = ctx.values.lock().map_err(|_| Failure::Execution)?;
                if external(&values, owner, id, key.borrowed()).is_some() {
                    return Ok(true);
                }
            }
            object
                .has(key.resolve(ctx, session)?)
                .map_err(|_| Failure::Unsupported)
        })
    }

    pub(in crate::embedding::context::objects) fn live_set(
        &self,
        owner: usize,
        id: usize,
        key: OwnedKey,
        input: usize,
        flags: u32,
    ) -> Result<(), Failure> {
        let slot = Slot::from_flags(input, flags)?;
        if key.borrowed().name().is_some_and(|n| n.len() > MAX_UNITS) {
            return Err(Failure::Unsupported);
        }
        self.on_object(owner, id, move |ctx, session, object| {
            {
                let mut values = ctx.values.lock().map_err(|_| Failure::Execution)?;
                if foreign(&values, owner, input) {
                    return ctx.assign(&mut values, id, key.borrowed(), input, flags);
                }
            }
            let prop = key.resolve(ctx, session)?;
            let value = if key.borrowed().name() == Some(mutation::LENGTH)
                && object.is_array().map_err(|_| Failure::Execution)?
            {
                let values = ctx.values.lock().map_err(|_| Failure::Execution)?;
                ValueBits::from_number_purified(date::number(&values, input)?).into()
            } else {
                ctx.import(session, input)?
            };
            let result =
                match object.embedding_put(prop, value, (flags != 0).then(|| slot.attributes())) {
                    // Integer-indexed writes have already coerced and stored
                    // the value in the shared backing. Never convert twice.
                    Ok(())
                        if object.is_typed()
                            && key.borrowed().name().is_some_and(|n| {
                                ctx.typed(id).is_some_and(|t| t.key(n).is_some())
                            }) =>
                    {
                        Ok(())
                    }
                    Ok(()) => {
                        // Keep the view used by C prototypes coherent with writes.
                        let mut values = ctx.values.lock().map_err(|_| Failure::Execution)?;
                        ctx.assign(&mut values, id, key.borrowed(), input, flags)
                    }
                    Err(crate::interpreter::Error::Accessor(call)) => {
                        accessor(session, *call).map(drop)
                    }
                    Err(_) => Err(Failure::Execution),
                };
            let symbol = match key {
                OwnedKey::Symbol(token) => token,
                OwnedKey::Name(_) => 0,
            };
            ctx.sweep_if_needed(session, [id, input, symbol])?;
            result
        })
    }

    pub(in crate::embedding::context::objects) fn live_delete(
        &self,
        owner: usize,
        id: usize,
        key: OwnedKey,
    ) -> Result<bool, Failure> {
        self.on_object(owner, id, move |ctx, session, object| {
            let removed = object
                .embedding_delete(key.resolve(ctx, session)?)
                .map_err(|_| Failure::Unsupported)?;
            if !removed {
                return Ok(false);
            }
            let mut values = ctx.values.lock().map_err(|_| Failure::Execution)?;
            Self::delete(&mut values, id, key.borrowed())
        })
    }

    pub(in crate::embedding::context::objects) fn live_names(
        &self,
        owner: usize,
        id: usize,
    ) -> Result<PropertyNames, Failure> {
        self.on_object(owner, id, move |ctx, _, object| {
            let mut keys = Vec::new();
            let mut seen = HashSet::new();
            let mut units = 0;
            let mut next = Some(object);
            let mut depth = 0;
            while let Some(cell) = next {
                depth += 1;
                if depth > MAX_OBJECTS {
                    return Err(Failure::Execution);
                }
                for key in cell.embedding_keys().map_err(|_| Failure::Execution)? {
                    let PropertyKey::String(name) = key else {
                        continue;
                    };
                    let name: Arc<[u16]> = name.into();
                    if seen.insert(name.clone()) {
                        units += name.len();
                        if keys.len() >= MAX_PROPERTIES || units > MAX_UNITS {
                            return Err(Failure::Execution);
                        }
                        keys.push(name);
                    }
                }
                next = cell.embedding_parent().map_err(|_| Failure::Execution)?;
            }
            let values = ctx.values.lock().map_err(|_| Failure::Execution)?;
            if let Some((_, p)) = mutation::data(values.get(&id)) {
                for name in &p.ordered {
                    if p.lookup[name].enumerable()
                        && foreign(&values, owner, p.lookup[name].id)
                        && seen.insert(name.clone())
                    {
                        keys.push(name.clone());
                    }
                }
            }
            Ok(PropertyNames::Keys(keys))
        })
    }

    pub(in crate::embedding::context::objects) fn live_prototype(
        &self,
        owner: usize,
        id: usize,
    ) -> Result<usize, Failure> {
        self.on_object(owner, id, move |ctx, session, object| {
            let parent = object.embedding_parent().map_err(|_| Failure::Execution)?;
            ctx.export(
                session,
                parent.map_or(ValueBits::NULL.into(), RuntimeValue::Object),
            )
        })
    }

    pub(in crate::embedding::context::objects) fn live_set_prototype(
        &self,
        owner: usize,
        id: usize,
        input: usize,
    ) -> Result<(), Failure> {
        self.on_object(owner, id, move |ctx, session, object| {
            if ctx.global.get() == Some(&id) || id == ctx.prototypes.object {
                return Err(Failure::Unsupported);
            }
            let parent = match ctx.import(session, input)? {
                RuntimeValue::Object(o) => Some(o),
                _ => None,
            };
            if !object
                .embedding_prototype(parent.as_ref())
                .map_err(|_| Failure::Execution)?
            {
                return Err(Failure::Unsupported);
            }
            {
                let mut values = ctx.values.lock().map_err(|_| Failure::Execution)?;
                ctx.change_prototype(&mut values, id, input, prototypes::Setter::Direct)?;
            }
            ctx.sweep_if_needed(session, [id, input])
        })
    }
}

// Property calls run only after the heap and group borrows have ended.
// These operations have no C dispatch channel. Refuse nested host requests
// and finish unwinding the inner request before returning to the caller.
fn invoke(
    session: &mut Persistent,
    function: RuntimeValue,
    receiver: RuntimeValue,
    args: &[RuntimeValue],
) -> Result<RuntimeValue, Failure> {
    use crate::compiler::{PersistentOutcome, PersistentStep};
    let mut step = session
        .call(
            function,
            receiver,
            args,
            crate::embedding::INSTRUCTION_BUDGET,
        )
        .map_err(|_| Failure::Execution)?;
    let mut refused = false;
    while let PersistentStep::Host(_) = step {
        refused = true;
        step = session
            .resume(Err(RuntimeValue::text("host function unavailable")))
            .map_err(|_| Failure::Execution)?;
    }
    match step {
        PersistentStep::Done(PersistentOutcome::Value(value)) if !refused => Ok(value),
        _ => Err(Failure::Execution),
    }
}

fn accessor(
    session: &mut Persistent,
    call: crate::interpreter::AccessorCall,
) -> Result<RuntimeValue, Failure> {
    let (function, receiver, argument) = call.embedding_call().map_err(|_| Failure::Unsupported)?;
    invoke(session, function, receiver, argument.as_slice())
}

impl OpaqueJSContext {
    pub(in crate::embedding::context::objects) fn live_json(
        &self,
        owner: usize,
        id: usize,
        indent: u32,
        limit: usize,
    ) -> Result<Option<String>, Failure> {
        let function = self.is_live_function(id);
        self.on_object(owner, id, move |_, session, object| {
            if function
                && !object
                    .has("toJSON".into())
                    .map_err(|_| Failure::Execution)?
            {
                return Ok(None);
            }
            let intrinsic = object
                .embedding_stringify()
                .map_err(|_| Failure::Execution)?;
            let result = invoke(
                session,
                intrinsic,
                ValueBits::UNDEFINED.into(),
                &[
                    RuntimeValue::Object(object),
                    ValueBits::UNDEFINED.into(),
                    ValueBits::from_u32(indent.min(10)).into(),
                ],
            )?;
            if matches!(result,RuntimeValue::Scalar(word) if word.is_undefined()) {
                return Ok(None);
            }
            let units = result
                .try_string_units(limit)
                .map_err(|_| Failure::Execution)?;
            let text = String::from_utf16(&units).map_err(|_| Failure::Execution)?;
            if text.len() > limit {
                return Err(Failure::Execution);
            }
            Ok(Some(text))
        })
    }
}

impl OpaqueJSContext {
    // Use the realm's original conversion functions, even if the global
    // bindings were overwritten. No VM or values borrow spans the call.
    pub(in crate::embedding::context::objects) fn live_conversion(
        &self,
        owner: usize,
        id: usize,
        numeric: bool,
    ) -> Result<Value, Failure> {
        self.on_object(owner, id, move |_, session, object| {
            // The portable C API formats dates in UTC. Read the current slot only
            // when both conversion hooks are intrinsic. User hooks still run in JS.
            #[cfg(not(feature = "system-icu"))]
            if !numeric
                && let Some(time) = object.date_value()
                && object.can_format_date().map_err(|_| Failure::Execution)?
            {
                let text = date::format_date(crate::date_utc::UtcDate::new(time))?;
                return Ok(Value::String(text.encode_utf16().collect()));
            }
            let function = object
                .embedding_conversion(numeric)
                .map_err(|_| Failure::Execution)?;
            let result = invoke(
                session,
                function,
                ValueBits::UNDEFINED.into(),
                &[RuntimeValue::Object(object)],
            )?;
            if numeric {
                let n = result
                    .as_scalar()
                    .and_then(ValueBits::as_number)
                    .ok_or(Failure::Execution)?;
                Ok(Value::Number(n))
            } else {
                Ok(Value::String(
                    result
                        .try_string_units(MAX_UNITS)
                        .map_err(|_| Failure::Execution)?
                        .into(),
                ))
            }
        })
    }

    pub(in crate::embedding::context::objects) fn live_regexp_slot(
        &self,
        owner: usize,
        id: usize,
    ) -> Result<(Arc<[u16]>, crate::regexp::Flags), Failure> {
        self.on_object(owner, id, |_, _, object| {
            let (raw, flags) = object.regex_parts().ok_or(Failure::Execution)?;
            Ok((raw.into(), flags))
        })
    }

    pub(in crate::embedding::context::objects) fn live_date_slot(
        &self,
        id: usize,
    ) -> Option<Result<f64, Failure>> {
        let owner = {
            let values = self.values.lock().ok()?;
            let (_, p) = mutation::data(values.get(&id))?;
            p.date?;
            p.live_owner?
        };
        Some(self.on_object(owner, id, |_, _, object| {
            object.date_value().ok_or(Failure::Execution)
        }))
    }
}
