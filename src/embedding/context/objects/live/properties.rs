// SPDX-License-Identifier: BSD-3-Clause
use super::*;

pub(in crate::embedding::context) enum OwnedKey {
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
    pub(super) fn borrowed(&self) -> Key<'_> {
        match self {
            Self::Name(name) => Key::Name(name),
            Self::Symbol(id) => Key::Symbol(*id),
        }
    }

    pub(super) fn resolve(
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
pub(super) fn foreign(values: &Values, owner: usize, input: usize) -> bool {
    mutation::data(values.get(&input)).is_some_and(|(_, p)| {
        p.typed.is_none()
            && (p.live_owner.is_none() && p.frozen
                || p.live_owner
                    .or_else(|| OpaqueJSContextGroup::owner_id(input))
                    .is_some_and(|realm| realm != owner))
    })
}

fn unmirrored(values: &Values, owner: usize, id: usize) -> bool {
    foreign(values, owner, id)
        && mutation::data(values.get(&id)).is_some_and(|(_, p)| p.live_owner.is_none())
}

fn external(values: &Values, owner: usize, id: usize, key: Key<'_>) -> Option<usize> {
    let (_, p) = mutation::data(values.get(&id))?;
    let slot = key.slot(p)?;
    // A live peer has a real VM binding. A later script assignment or
    // deletion must take precedence over the original C property metadata.
    unmirrored(values, owner, slot.id).then_some(slot.id)
}

impl OpaqueJSContext {
    pub(in crate::embedding::context::objects) fn live_get(
        &self,
        owner: usize,
        id: usize,
        key: OwnedKey,
    ) -> Result<usize, Failure> {
        if self.is_script_proxy(id) {
            return self.proxy_get(id, &key);
        }
        {
            let values = self.values.lock().map_err(|_| Failure::Execution)?;
            if let Some(token) = external(&values, owner, id, key.borrowed()) {
                return Ok(token);
            }
        }
        self.operation(owner, id, Operation::Get(key))
    }

    pub(in crate::embedding::context::objects) fn live_has(
        &self,
        owner: usize,
        id: usize,
        key: OwnedKey,
    ) -> Result<bool, Failure> {
        if self.is_script_proxy(id) {
            return self.proxy_has(id, &key);
        }
        {
            let values = self.values.lock().map_err(|_| Failure::Execution)?;
            if external(&values, owner, id, key.borrowed()).is_some() {
                return Ok(true);
            }
        }
        let found = self.operation(owner, id, Operation::Has(key))?;
        self.decode(found)
            .map(|value| matches!(value, Value::Boolean(true)))
            .ok_or(Failure::Execution)
    }

    pub(in crate::embedding::context::objects) fn live_set(
        &self,
        owner: usize,
        id: usize,
        key: OwnedKey,
        input: usize,
        flags: u32,
    ) -> Result<(), Failure> {
        if self.is_script_proxy(id) {
            return self.proxy_set(id, &key, input, flags);
        }
        if self.live_owner(input).is_some_and(|source| source != owner)
            && self.typed(input).is_none()
        {
            let receiver = OpaqueJSContextGroup::realm(owner)
                .filter(|ctx| ctx.group_id == self.group_id)
                .ok_or(Failure::Unsupported)?;
            receiver.bind_peer(input)?;
        }
        self.operation(owner, id, Operation::Set(key, input, flags))
            .map(drop)
    }

    /// Share live properties, never an Rc or a snapshot. The host hook
    /// runs on the calling thread with neither VM borrowed. Reuse the group
    /// token so aliases and round trips into C preserve identity.
    pub(in crate::embedding) fn bind_peer(&self, input: usize) -> Result<(), Failure> {
        if self
            .live_owner(input)
            .is_none_or(|source| source == self.id)
            || self.typed(input).is_some()
        {
            return Ok(());
        }
        let _request = self.worker()?.request()?;
        let global = self.global_object().ok_or(Failure::Execution)?;
        if self.on_object(self.id, global, move |_, session, _| {
            Ok(session.handles.roots.contains_key(&input))
        })? {
            return Ok(());
        }
        let hook = self.make_class_hook("\0peer", crate::embedding::ffi::ClassHook::Peer(input))?;
        let call = if self.is_live_function(input) {
            Some(self.make_class_hook(
                "\0peerCall",
                crate::embedding::ffi::ClassHook::PeerCall(input),
            )?)
        } else {
            None
        };
        let factory = "(function(h){return {__proto__:null,
            get:function(t,k){return h(0,k)},
            set:function(t,k,v){return h(1,k,v)},
            has:function(t,k){return h(2,k)},
            deleteProperty:function(t,k){return h(3,k)}
        }})";
        let crate::embedding::context::Evaluated::Normal(handler) =
            self.apply(global, factory, vec![hook])?
        else {
            return Err(Failure::Execution);
        };
        self.on_object(self.id, handler, move |ctx, session, handler| {
            let target = match call {
                Some(id) => ctx.import(session, id)?,
                None => handler
                    .embedding_object(false)
                    .map_err(|_| Failure::Execution)?,
            };
            let RuntimeValue::Object(target) = target else {
                return Err(Failure::Execution);
            };
            let proxy = handler
                .embedding_peer(&target)
                .map_err(|_| Failure::Execution)?;
            let mut values = ctx.values.lock().map_err(|_| Failure::Execution)?;
            if !foreign(&values, ctx.id, input) {
                return Err(Failure::Unsupported);
            }
            *values.peer_leases.entry(input).or_default() += 1;
            ctx.bind(session, input, proxy);
            Ok(())
        })
    }

    pub(super) fn put_live(
        &self,
        session: &mut Persistent,
        object: &ObjectRef,
        id: usize,
        key: &OwnedKey,
        input: usize,
        flags: u32,
    ) -> Result<Started, Failure> {
        let slot = Slot::from_flags(input, flags)?;
        if key.borrowed().name().is_some_and(|n| n.len() > MAX_UNITS) {
            return Err(Failure::Unsupported);
        }
        {
            let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
            if foreign(&values, self.id, input) && !session.handles.roots.contains_key(&input) {
                self.assign(&mut values, id, key.borrowed(), input, flags)?;
                return Ok(Started::Value(id));
            }
        }
        // Reject an over-budget replacement before mutating the VM
        // (notably RegExp.lastIndex and Error.message/cause).
        {
            let values = self.values.lock().map_err(|_| Failure::Execution)?;
            if let Some((_, p)) = mutation::data(values.get(&id))
                && (p.date.is_some() || p.error_kind.is_some() || p.regexp.is_some())
            {
                let old = key.borrowed().slot(p);
                let name = key.borrowed().name().map_or(0, <[u16]>::len);
                mutation::Cost {
                    units: mutation::payload_units(Some(value(&values, input)?))
                        + if old.is_none() { name } else { 0 },
                    properties: usize::from(old.is_none()),
                    ..Default::default()
                }
                .check(&values, vec![input, id], old.map(|s| (id, s.id)))?;
            }
        }
        let prop = key.resolve(self, session)?;
        if flags != 0
            && object
                .embedding_refuses(prop.clone())
                .map_err(|_| Failure::Execution)?
        {
            return Ok(Started::Value(id));
        }
        let value = if key.borrowed().name() == Some(mutation::LENGTH)
            && object.is_array().map_err(|_| Failure::Execution)?
        {
            let values = self.values.lock().map_err(|_| Failure::Execution)?;
            ValueBits::from_number_purified(date::number(&values, input)?).into()
        } else {
            self.import(session, input)?
        };
        let result =
            match object.embedding_put(prop, value, (flags != 0).then(|| slot.attributes())) {
                // Integer-indexed writes have already coerced and stored
                // the value in the shared backing. Never convert twice.
                Ok(())
                    if object.is_typed()
                        && key.borrowed().name().is_some_and(|n| {
                            self.typed(id).is_some_and(|t| t.key(n).is_some())
                        }) =>
                {
                    Ok(())
                }
                Ok(()) => {
                    // Keep the view used by C prototypes coherent with writes.
                    let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
                    self.assign(&mut values, id, key.borrowed(), input, flags)
                }
                Err(crate::interpreter::Error::Accessor(call)) => {
                    let (function, receiver, arg) =
                        call.embedding_call().map_err(|_| Failure::Unsupported)?;
                    return Ok(Started::Step(session.call(
                        function,
                        receiver,
                        arg.as_slice(),
                        crate::embedding::INSTRUCTION_BUDGET,
                    )));
                }
                Err(_) => Err(Failure::Execution),
            };
        let symbol = match key {
            OwnedKey::Symbol(token) => *token,
            OwnedKey::Name(_) => 0,
        };
        self.sweep_if_needed(session, [id, input, symbol])?;
        result.map(|_| Started::Value(id))
    }

    pub(in crate::embedding::context::objects) fn live_delete(
        &self,
        owner: usize,
        id: usize,
        key: OwnedKey,
    ) -> Result<bool, Failure> {
        if self.is_script_proxy(id) {
            return self.proxy_delete(id, &key);
        }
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
        if self.is_script_proxy(id) {
            return self.proxy_names(id);
        }
        self.on_object(owner, id, move |ctx, _, object| {
            let mut keys = Vec::new();
            let mut seen = HashSet::new();
            let mut units = 0;
            // A view's elements are virtual and come first.
            if let Some(length) = object.typed_array_length() {
                for index in 0..length {
                    let name: Arc<[u16]> = index.to_string().encode_utf16().collect();
                    units += name.len();
                    if keys.len() >= MAX_PROPERTIES || units > MAX_UNITS {
                        return Err(Failure::Execution);
                    }
                    seen.insert(name.clone());
                    keys.push(name);
                }
            }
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
                        && unmirrored(&values, owner, p.lookup[name].id)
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
        // The reference reads the proxy cell's own prototype, which is null.
        if self.is_script_proxy(id) {
            return self.immediate(ValueBits::NULL).ok_or(Failure::Execution);
        }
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
        if self.is_script_proxy(id) {
            return Ok(());
        }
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

impl OpaqueJSContext {
    pub(in crate::embedding::context::objects) fn live_json(
        &self,
        owner: usize,
        id: usize,
        indent: u32,
        limit: usize,
    ) -> Result<Option<String>, Failure> {
        use crate::embedding::context::dispatch::Action;
        let context = OpaqueJSContextGroup::realm(owner)
            .filter(|ctx| ctx.group_id == self.group_id)
            .ok_or(Failure::Unsupported)?;
        match context.drive_primitive(Action::Object(id, Operation::Json(indent)), limit)? {
            Some(Value::Undefined) => Ok(None),
            Some(Value::String(units)) => {
                let text = String::from_utf16(&units).map_err(|_| Failure::Execution)?;
                if text.len() > limit {
                    return Err(Failure::Execution);
                }
                Ok(Some(text))
            }
            _ => Err(Failure::Execution),
        }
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
