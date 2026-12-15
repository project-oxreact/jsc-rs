// SPDX-License-Identifier: BSD-3-Clause
//! Promote C-built data graphs on first use. Stage all nodes before
//! publishing any binding, so cycles and failed imports are both safe.
use super::*;
use crate::embedding::context::objects::mutation::NULL_CALLBACK;
use crate::embedding::ffi::{ClassHook, DONT_DELETE, DONT_ENUM, READ_ONLY};
use crate::interpreter::WellKnown;

struct Import<'a> {
    owner: usize,
    session: &'a mut Persistent,
    global: ObjectRef,
    prototypes: Prototypes,
    cells: HashMap<usize, RuntimeValue>,
    pending: Vec<(usize, ObjectRef)>,
    hosts: Vec<(u32, usize)>,
}

fn primitive(value: &Value) -> Option<RuntimeValue> {
    Some(match value {
        Value::Null => ValueBits::NULL.into(),
        Value::Undefined => ValueBits::UNDEFINED.into(),
        Value::Boolean(b) => ValueBits::from_bool(*b).into(),
        Value::Number(n) => ValueBits::from_number_purified(*n).into(),
        Value::String(s) => RuntimeValue::String(s.clone()),
        Value::BigInt(n) => RuntimeValue::BigInt(n.clone()),
        _ => return None,
    })
}

impl Import<'_> {
    fn resolve(&mut self, values: &Values, id: usize) -> Result<RuntimeValue, Failure> {
        if let Some(v) = self.session.handles.roots.get(&id) {
            return Ok(v.as_ref().clone());
        }
        if let Some(v) = self.cells.get(&id) {
            return Ok(v.clone());
        }
        let input = value(values, id)?;
        if let Some(v) = primitive(input) {
            return Ok(v);
        }
        let v = if let Value::Symbol(description) = input {
            self.global
                .embedding_symbol(description.as_deref().map(Into::into))
                .map_err(|_| Failure::Execution)?
        } else if matches!(mutation::data(values.get(&id)), Some((_, p)) if p.private.is_some() || p.constructor.is_some())
        {
            self.class_object(values, id)?
        } else {
            let (array, p) = mutation::data(values.get(&id)).ok_or(Failure::Unsupported)?;
            if (p.live_owner.is_some() && p.typed.is_none()) || p.intrinsic.is_some() || p.frozen {
                return Err(Failure::Unsupported);
            }
            let result = if let Some(t) = &p.typed {
                match t {
                    typed::Typed::Buffer(storage) => {
                        self.global.embedding_new_buffer(storage.clone())
                    }
                    typed::Typed::View(view) => {
                        let RuntimeValue::Object(parent) = self.resolve(values, view.buffer)?
                        else {
                            return Err(Failure::Unsupported);
                        };
                        parent.embedding_new_view(
                            view.kind,
                            view.offset,
                            (!view.tracking).then_some(view.length),
                        )
                    }
                }
            } else if let Some(InternalSlot::Detached(date)) = p.date {
                self.global.embedding_new_date(date.get_time())
            } else if let Some(InternalSlot::Detached(pattern)) = &p.regexp {
                self.global
                    .embedding_new_regexp(&pattern.raw, pattern.flags)
            } else if let Some(kind) = p.error_kind {
                self.global.embedding_new_error(kind)
            } else if let Some(f) = &p.function {
                if !matches!(
                    f.target,
                    function::Target::Callback(_) | function::Target::Class(_)
                ) {
                    return Err(Failure::Unsupported);
                }
                Ok(self.host_function(id, &f.original_name, false)?)
            } else {
                self.global.embedding_object(array)
            }
            .map_err(|_| Failure::Execution)?;
            let RuntimeValue::Object(object) = &result else {
                return Err(Failure::Execution);
            };
            // A sibling wrapper has its own realm's built-ins. Only its
            // storage and token are shared, never another VM's prototype.
            if p.live_owner.is_none() {
                self.pending.push((id, object.clone()));
            }
            result
        };
        self.cells.insert(id, v.clone());
        Ok(v)
    }

    fn host_function(
        &mut self,
        id: usize,
        name: &[u16],
        constructible: bool,
    ) -> Result<RuntimeValue, Failure> {
        let host = self.session.handles.next_host;
        self.session.handles.next_host = host.checked_add(1).ok_or(Failure::Execution)?;
        self.hosts.push((host, id));
        self.session
            .embedded_function(host, name, 0., constructible)
            .map_err(|_| Failure::Execution)
    }

    /// Instances, automatic prototypes and constructors of C classes. An
    /// instance that changes property operations is seen through a proxy.
    fn class_object(&mut self, values: &Values, id: usize) -> Result<RuntimeValue, Failure> {
        let (_, p) = mutation::data(values.get(&id)).ok_or(Failure::Unsupported)?;
        if p.live_owner.is_some() || p.frozen {
            return Err(Failure::Unsupported);
        }
        let private = p.private.as_deref();
        let chain = private.and_then(|private| private.class());
        let callable =
            chain.is_some_and(|chain| chain.iter().any(|c| c.spec.call_as_function.is_some()));
        let constructible = p.constructor.is_some()
            || chain
                .is_some_and(|chain| chain.iter().any(|c| c.spec.call_as_constructor.is_some()));
        let result = if callable || constructible {
            // A callable class instance has no name to print but the generic one.
            let name: Vec<_> = "CallbackObject".encode_utf16().collect();
            self.host_function(id, &name, constructible)?
        } else {
            self.global
                .embedding_object(false)
                .map_err(|_| Failure::Execution)?
        };
        let RuntimeValue::Object(object) = result.clone() else {
            return Err(Failure::Execution);
        };
        if callable || constructible {
            if !callable {
                object.embedding_uncallable();
            }
            for key in ["length", "name"] {
                object
                    .embedding_delete(key.into())
                    .map_err(|_| Failure::Execution)?;
            }
        }
        self.pending.push((id, object.clone()));
        if private.is_none() {
            return Ok(result);
        }
        // An instance names its class. An automatic prototype has none.
        let name = chain
            .and_then(|chain| chain.first())
            .map(|class| Arc::from(&*class.spec.name))
            .filter(|name: &Arc<[u16]>| !name.is_empty())
            .unwrap_or_else(|| "CallbackObject".encode_utf16().collect());
        self.define_hidden(
            &object,
            WellKnown::ToStringTag,
            RuntimeValue::String(name),
            DONT_ENUM,
        )?;
        let hook = self.hook(values, ClassHook::HasInstance)?;
        let unlisted: Vec<&[u16]> = chain
            .into_iter()
            .flat_map(crate::embedding::ffi::unlisted)
            .collect();
        let listed: Vec<&[u16]> = chain
            .into_iter()
            .flat_map(crate::embedding::ffi::listed)
            .collect();
        object
            .embedding_mark_class(&hook, &unlisted, &listed)
            .map_err(|_| Failure::Execution)?;
        if chain.is_some_and(|chain| chain.iter().any(|c| c.spec.convert_to_type.is_some())) {
            let function = self.hook(values, ClassHook::ToPrimitive)?;
            self.define_hidden(&object, WellKnown::ToPrimitive, function, DONT_ENUM)?;
        }
        let Some(target) = private.and_then(|private| private.target) else {
            return Ok(result);
        };
        let RuntimeValue::Object(handler) = self.hook(values, ClassHook::Handler)? else {
            return Err(Failure::Execution);
        };
        self.cells.insert(target, result);
        object
            .embedding_proxy(&handler)
            .map_err(|_| Failure::Execution)
    }

    fn hook(&mut self, values: &Values, hook: ClassHook) -> Result<RuntimeValue, Failure> {
        let token = values
            .class_hooks
            .get(&(self.prototypes.object, hook))
            .copied()
            .ok_or(Failure::Unsupported)?;
        self.resolve(values, token)
    }

    fn define_hidden(
        &self,
        object: &ObjectRef,
        symbol: WellKnown,
        value: RuntimeValue,
        flags: u32,
    ) -> Result<(), Failure> {
        let key = object
            .embedding_well_known(symbol)
            .map_err(|_| Failure::Execution)?;
        object
            .embedding_define(key, value, Slot::from_flags(0, flags)?.attributes())
            .map_err(|_| Failure::Execution)
    }

    fn populate(&mut self, values: &Values) -> Result<(), Failure> {
        while let Some((id, object)) = self.pending.pop() {
            let (array, p) = mutation::data(values.get(&id)).ok_or(Failure::Execution)?;
            let default = if matches!(p.typed, Some(typed::Typed::View(_))) {
                self.prototypes.typed_array
            } else if p.date.is_some() {
                self.prototypes.date
            } else if p.regexp.is_some() {
                self.prototypes.regexp
            } else if let Some(index) = p.error_kind {
                self.prototypes.error_prototype(index)
            } else if p.function.is_some() {
                self.prototypes.function
            } else if array {
                self.prototypes.array
            } else {
                self.prototypes.object
            };
            let typed_default = p.typed.is_some()
                && p.prototype.is_some_and(|token| {
                    mutation::data(values.get(&token)).is_some_and(|(_, parent)| {
                        matches!(
                            parent.intrinsic,
                            Some(prototypes::Intrinsic::TypedArray | prototypes::Intrinsic::Object)
                        )
                    })
                });
            // A callable instance keeps its class's chain, not Function's.
            let replaced = p.function.is_none() && object.embedded_id().is_some();
            if replaced || (p.prototype != Some(default) && !typed_default) {
                let parent = match p.prototype {
                    None => None,
                    Some(token) => {
                        let RuntimeValue::Object(parent) = self.resolve(values, token)? else {
                            return Err(Failure::Unsupported);
                        };
                        Some(parent)
                    }
                };
                if !object
                    .embedding_prototype(parent.as_ref())
                    .map_err(|_| Failure::Execution)?
                {
                    return Err(Failure::Unsupported);
                }
            }
            for key in &p.ordered {
                let slot = p.lookup[key];
                // A detached foreign cause remains a C edge. A live one
                // already has its own forwarding wrapper in this VM.
                if p.error_kind.is_some()
                    && properties::foreign(values, self.owner, slot.id)
                    && !self.session.handles.roots.contains_key(&slot.id)
                {
                    continue;
                }
                let v = self.resolve(values, slot.id)?;
                if array && key.as_ref() == mutation::LENGTH {
                    object.embedding_put(PropertyKey::string(key.as_ref()), v, None)
                } else {
                    object.embedding_define(PropertyKey::string(key.as_ref()), v, slot.attributes())
                }
                .map_err(|_| Failure::Execution)?;
            }
            for (name, flags) in p.private.iter().flat_map(|private| &private.functions) {
                object
                    .embedding_class_function(
                        PropertyKey::string(name.as_ref()),
                        flags & READ_ONLY != 0,
                        flags & DONT_ENUM != 0,
                        flags & DONT_DELETE != 0,
                        flags & NULL_CALLBACK != 0
                            && p.lookup
                                .get(name)
                                .is_some_and(|slot| slot.id == ValueBits::UNDEFINED.raw() as usize),
                    )
                    .map_err(|_| Failure::Execution)?;
            }
            for (&symbol, &slot) in &p.symbols {
                let key = symbol_key(self.resolve(values, symbol)?)?;
                let v = self.resolve(values, slot.id)?;
                object
                    .embedding_define(key, v, slot.attributes())
                    .map_err(|_| Failure::Execution)?;
            }
        }
        Ok(())
    }
}

impl OpaqueJSContext {
    /// Resolve one small retained call in its owning VM. The roots table
    /// holds the current generations, including after a full collection.
    /// Speculation only reads handles. Promotion and all observable effects
    /// stay on the ordinary path when any operand misses.
    pub(in crate::embedding::context) fn retained_call(
        &self,
        session: &Persistent,
        function: usize,
        receiver: usize,
        args: &[usize],
        lookup_done: Option<&mut std::time::Instant>,
    ) -> Option<(RuntimeValue, [RuntimeValue; 4])> {
        if args.len() > 3 {
            return None;
        }
        let roots = &session.handles.roots;
        let function = roots.get(&function)?.as_ref();
        let receiver = roots.get(&receiver)?.as_ref();
        if let Some(time) = lookup_done {
            *time = std::time::Instant::now();
        }
        let mut frame = [
            receiver.clone(),
            ValueBits::UNDEFINED.into(),
            ValueBits::UNDEFINED.into(),
            ValueBits::UNDEFINED.into(),
        ];
        if !args.is_empty() && !self.cached_args(args, &mut frame[1..]) {
            // A single authenticated group lookup for the entire span.
            // Never decode an arbitrary pointer as a NaN-boxed scalar.
            let values = self.values.lock().ok()?;
            for (&id, slot) in args.iter().zip(&mut frame[1..]) {
                *slot = primitive(value(&values, id).ok()?)?;
            }
        }
        Some((function.clone(), frame))
    }

    pub(in crate::embedding) fn import(
        &self,
        session: &mut Persistent,
        id: usize,
    ) -> Result<RuntimeValue, Failure> {
        if Self::issued_number(self.id, id).is_some() {
            return Ok(ValueBits::from_raw(id as u64).into());
        }
        if let Some(value) = session.handles.roots.get(&id) {
            return Ok(value.as_ref().clone());
        }
        if let Some(v) = primitive(&self.decode(id).ok_or(Failure::Unsupported)?) {
            return Ok(v);
        }
        self.bind_global(session)?;
        let RuntimeValue::Object(global) = session.global_this().map_err(|_| Failure::Execution)?
        else {
            return Err(Failure::Execution);
        };
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        let mut graph = Import {
            owner: self.id,
            session,
            global,
            prototypes: self.prototypes,
            cells: HashMap::new(),
            pending: Vec::new(),
            hosts: Vec::new(),
        };
        let root = graph.resolve(&values, id)?;
        graph.populate(&values)?;
        graph.session.handles.hosts.extend(graph.hosts);
        for (id, v) in graph.cells {
            if let Some(props) = mutation::edit(&mut values, id) {
                if props.live_owner.is_some_and(|owner| owner != self.id) {
                    debug_assert!(props.typed.is_some());
                    *values.peer_leases.entry(id).or_default() += 1;
                } else {
                    props.live_owner = Some(self.id);
                    if props.date.is_some() {
                        props.date = Some(InternalSlot::Live);
                    }
                    if props.regexp.is_some() {
                        props.regexp = Some(InternalSlot::Live);
                    }
                }
            }
            self.bind(graph.session, id, v);
        }
        Ok(root)
    }
}
