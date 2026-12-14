// SPDX-License-Identifier: BSD-3-Clause
//! Promote C-built data graphs on first use. Stage all nodes before
//! publishing any binding, so cycles and failed imports are both safe.
use super::*;

struct Import<'a> {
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
        } else {
            let (array, p) = mutation::data(values.get(&id)).ok_or(Failure::Unsupported)?;
            if (p.live_owner.is_some() && p.typed.is_none())
                || p.intrinsic.is_some()
                || p.private.is_some()
                || p.frozen
            {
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
            } else if let Some(date) = p.date {
                self.global.embedding_new_date(date.get_time())
            } else if let Some(pattern) = &p.regexp {
                self.global
                    .embedding_new_regexp(&pattern.raw, pattern.flags)
            } else if let Some(kind) = p.error_kind {
                self.global.embedding_new_error(kind)
            } else if let Some(f) = &p.function {
                if !matches!(f.target, function::Target::Callback(_)) {
                    return Err(Failure::Unsupported);
                }
                let host = self.session.handles.next_host;
                self.session.handles.next_host = host.checked_add(1).ok_or(Failure::Execution)?;
                self.hosts.push((host, id));
                self.session
                    .embedded_function(host, &f.original_name, 0., false)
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
            if p.prototype != Some(default) && !typed_default {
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
                let v = self.resolve(values, slot.id)?;
                if array && key.as_ref() == mutation::LENGTH {
                    object.embedding_put(PropertyKey::string(key.as_ref()), v, None)
                } else {
                    object.embedding_define(PropertyKey::string(key.as_ref()), v, slot.attributes())
                }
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
    pub(in crate::embedding) fn import(
        &self,
        session: &mut Persistent,
        id: usize,
    ) -> Result<RuntimeValue, Failure> {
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
                    *values.typed_peers.entry(id).or_default() += 1;
                } else {
                    props.live_owner = Some(self.id);
                }
            }
            self.bind(graph.session, id, v);
        }
        Ok(root)
    }
}
