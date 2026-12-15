// SPDX-License-Identifier: BSD-3-Clause
//! Translation between the strict JSON parser and context handles.
//! Live roots use the VM intrinsic. Detached data uses the bounded writer.

use super::{Failure, MAX_PROPERTIES, Object, OpaqueJSContext, Slot, Snapshot, Value, ValueBits};
use crate::json::{self, Value as Json};
use std::{collections::HashSet, sync::Arc};

const MAX_INPUT_UNITS: usize = 8 << 20;
const MAX_OUTPUT_BYTES: usize = 8 << 20;
const MAX_EXPANDED_SLOTS: usize = 65_536;
const MAX_PROPERTY_PROBES: usize = 1 << 20;

fn index_key(index: usize) -> Vec<u16> {
    index.to_string().encode_utf16().collect()
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn parse_json(&self, input: &[u16]) -> Option<usize> {
        if input.len() > MAX_INPUT_UNITS {
            return None;
        }
        let parsed = json::parse_limited(input, MAX_PROPERTIES + 1).ok()?;
        let mut graph = Snapshot::new(self.prototypes);
        let mut pending = Vec::new();
        let root = graph.import(parsed, &mut pending).ok()?;
        while let Some((id, container)) = pending.pop() {
            let array = matches!(container, Json::Array(_));
            let mut properties = self.prototypes.properties(array);
            match container {
                Json::Object(object) => {
                    for (key, item) in object.into_entries() {
                        let token = graph.import(item, &mut pending).ok()?;
                        graph
                            .insert(&mut properties, key, Slot::plain(token))
                            .ok()?;
                    }
                }
                Json::Array(items) => {
                    let length = items.len();
                    for (index, item) in items.into_iter().enumerate() {
                        let token = graph.import(item, &mut pending).ok()?;
                        graph
                            .insert(&mut properties, index_key(index), Slot::plain(token))
                            .ok()?;
                    }
                    let token = graph
                        .value(ValueBits::from_u32(length as u32).into())
                        .ok()?;
                    graph
                        .insert(
                            &mut properties,
                            "length".encode_utf16().collect(),
                            Slot::plain(token),
                        )
                        .ok()?;
                }
                _ => return None,
            }
            graph.entries.insert(
                id,
                Value::Object(Arc::new(Object::Data {
                    id,
                    array,
                    properties: Box::new(properties),
                })),
            );
        }
        self.publish(graph, root).ok()
    }

    pub(in crate::embedding) fn stringify_json(
        &self,
        id: usize,
        indent: u32,
    ) -> Result<Option<String>, Failure> {
        if let Some(owner) = self.live_owner(id) {
            return self.live_json(owner, id, indent, MAX_OUTPUT_BYTES);
        }
        // Copy just the reachable C entries under their group lock. Holding
        // it while a live child runs a getter would deadlock its evaluator.
        let values = self.json_view(id)?;
        let value = if id == 0 {
            &Value::Null
        } else {
            &values.get(&id).ok_or(Failure::Unsupported)?.value
        };
        if omitted(value) {
            return Ok(None);
        }
        let mut writer = Writer {
            context: self,
            values: &values,
            output: String::new(),
            indent: indent.min(10) as usize,
            active: HashSet::new(),
            stack: Vec::new(),
            remaining: MAX_EXPANDED_SLOTS,
            probes: MAX_PROPERTY_PROBES,
        };
        writer.write(id, value)?;
        writer.finish().map(Some)
    }

    fn json_view(&self, root: usize) -> Result<super::Values, Failure> {
        let values = self.values.lock().map_err(|_| Failure::Execution)?;
        let mut view = super::Values::default();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            if id == 0 || view.contains_key(&id) {
                continue;
            }
            let entry = values.get(&id).ok_or(Failure::Unsupported)?;
            if let Some((_, p)) = super::mutation::data(Some(entry)) {
                pending.extend(p.prototype);
                if p.live_owner.is_none() || p.intrinsic.is_some() {
                    pending.extend(p.lookup.values().map(|s| s.id));
                }
            }
            view.insert(
                id,
                super::Entry {
                    value: entry.value.clone(),
                    protections: 0,
                },
            );
        }
        Ok(view)
    }
}

impl Snapshot<'_> {
    fn import(&mut self, value: Json, pending: &mut Vec<(usize, Json)>) -> Result<usize, Failure> {
        let word = match value {
            Json::Null => ValueBits::NULL,
            Json::Bool(b) => ValueBits::from_bool(b),
            Json::Number(n) => ValueBits::from_number_purified(n),
            Json::String(s) => return self.value(super::RuntimeValue::String(s.into())),
            Json::Array(_) | Json::Object(_) => {
                let id = self.object_id()?;
                pending.push((id, value));
                return Ok(id);
            }
        };
        self.value(word.into())
    }
}

fn omitted(value: &Value) -> bool {
    matches!(value, Value::Undefined | Value::Symbol(_)) || value.function().is_some()
}

// Only the active path is cyclic. A sibling alias must serialize again and
// consume its own budget. Array holes count even though they have no handle.
struct Writer<'a> {
    context: &'a OpaqueJSContext,
    values: &'a super::Values,
    output: String,
    indent: usize,
    active: HashSet<usize>,
    stack: Vec<Frame>,
    remaining: usize,
    probes: usize,
}

struct Frame {
    id: usize,
    object: Arc<Object>,
    next: usize,
    length: usize,
    start: usize,
}

impl Writer<'_> {
    fn newline(&mut self) -> Result<(), Failure> {
        if self.indent != 0 {
            let spaces = self.indent * self.active.len();
            if self.output.len() + spaces + 1 > MAX_OUTPUT_BYTES {
                return Err(Failure::Execution);
            }
            self.output.push('\n');
            self.output.extend(std::iter::repeat_n(' ', spaces));
        }
        Ok(())
    }

    fn quote(&mut self, units: &[u16]) -> Result<(), Failure> {
        if !json::push_quoted_json_string_limited(&mut self.output, units, MAX_OUTPUT_BYTES) {
            return Err(Failure::Execution);
        }
        Ok(())
    }

    fn check_size(&self) -> Result<(), Failure> {
        if self.output.len() > MAX_OUTPUT_BYTES {
            return Err(Failure::Execution);
        }
        Ok(())
    }

    fn write(&mut self, id: usize, value: &Value) -> Result<(), Failure> {
        match value {
            Value::Null | Value::Undefined | Value::Symbol(_) => self.output.push_str("null"),
            Value::Object(_) if value.function().is_some() => self.output.push_str("null"),
            Value::Boolean(b) => self.output.push_str(if *b { "true" } else { "false" }),
            Value::Number(n) => json::push_json_number(&mut self.output, *n),
            Value::String(s) => self.quote(s)?,
            Value::BigInt(_) | Value::Exception(_) => return Err(Failure::Unsupported),
            Value::Object(object) => match object.as_ref() {
                Object::Boxed(Value::Symbol(_)) => self.output.push_str("{}"),
                Object::Boxed(primitive) => return self.write(id, primitive),
                Object::Data {
                    array, properties, ..
                } => {
                    // Date.toJSON runs before cycle detection, even when
                    // the Date has an enumerable property pointing to itself.
                    if let Some(super::InternalSlot::Detached(date)) = properties.date
                        && super::date::uses_date_json(self.values, id, date, &mut self.probes)?
                    {
                        if let Ok(iso) = date.to_iso_string() {
                            return self.quote(&iso.encode_utf16().collect::<Vec<_>>());
                        }
                        self.output.push_str("null");
                        return self.check_size();
                    }
                    if self.active.len() >= json::MAX_NESTING_DEPTH || !self.active.insert(id) {
                        return Err(Failure::Execution);
                    }
                    let length = if *array {
                        super::mutation::length(self.values, properties)? as usize
                    } else {
                        properties.ordered.len()
                    };
                    self.remaining = self
                        .remaining
                        .checked_sub(length)
                        .ok_or(Failure::Execution)?;
                    self.output.push(if *array { '[' } else { '{' });
                    self.stack.push(Frame {
                        id,
                        object: object.clone(),
                        next: 0,
                        length,
                        start: self.output.len(),
                    });
                    if let Some(super::typed::Typed::View(view)) = properties.typed {
                        let values = self.context.values.lock().map_err(|_| Failure::Execution)?;
                        let view = view.resolve(&values).ok_or(Failure::Execution)?;
                        self.remaining = self
                            .remaining
                            .checked_sub(view.length)
                            .ok_or(Failure::Execution)?;
                        for i in 0..view.length {
                            let crate::buffers::Value::Number(n) = view.read(&values, i)? else {
                                return Err(Failure::Unsupported);
                            };
                            if i != 0 {
                                self.output.push(',');
                            }
                            self.newline()?;
                            self.quote(&index_key(i))?;
                            self.output
                                .push_str(if self.indent == 0 { ":" } else { ": " });
                            json::push_json_number(&mut self.output, n);
                            self.check_size()?;
                        }
                    }
                }
            },
        }
        self.check_size()
    }

    // A long chain under a sparse array would multiply the slot budget
    // by the maximum chain depth. Bound all index probes across the walk.
    fn array_slot(&mut self, frame: &Frame) -> Result<Option<usize>, Failure> {
        let key = index_key(frame.next);
        for level in super::Chain::new(self.values, Some(frame.id)) {
            self.probes = self.probes.checked_sub(1).ok_or(Failure::Execution)?;
            let (_, _, props) = level?;
            if let Some(slot) = props.lookup.get(key.as_slice()) {
                return Ok(Some(slot.id));
            }
        }
        Ok(None)
    }

    fn finish(mut self) -> Result<String, Failure> {
        while let Some(mut frame) = self.stack.pop() {
            let Object::Data {
                array, properties, ..
            } = frame.object.as_ref()
            else {
                return Err(Failure::Unsupported);
            };
            let first = self.output.len() == frame.start;
            if frame.next == frame.length {
                self.active.remove(&frame.id);
                if !first {
                    self.newline()?;
                }
                self.output.push(if *array { ']' } else { '}' });
                self.check_size()?;
                continue;
            }

            let (key, token) = if *array {
                (None, self.array_slot(&frame)?)
            } else {
                let key = &properties.ordered[frame.next];
                let slot = properties.lookup.get(key).ok_or(Failure::Execution)?;
                if !slot.enumerable() {
                    frame.next += 1;
                    self.stack.push(frame);
                    continue;
                }
                (Some(key), Some(slot.id))
            };
            frame.next += 1;
            let value = match token {
                None => &Value::Undefined,
                Some(id) => &self.values.get(&id).ok_or(Failure::Unsupported)?.value,
            };
            let live = if let Some(id) = token
                && let Some((_, p)) = super::mutation::data(self.values.get(&id))
                && let Some(owner) = p.live_owner
            {
                match self.context.live_json(
                    owner,
                    id,
                    self.indent as u32,
                    MAX_OUTPUT_BYTES - self.output.len(),
                )? {
                    Some(text) => Some(text),
                    None if key.is_some() => {
                        self.stack.push(frame);
                        continue;
                    }
                    None => Some("null".into()),
                }
            } else {
                None
            };
            if live.is_none() && key.is_some() && omitted(value) {
                self.stack.push(frame);
                continue;
            }
            if !first {
                self.output.push(',');
            }
            self.newline()?;
            if let Some(key) = key {
                self.quote(key)?;
                self.output
                    .push_str(if self.indent == 0 { ":" } else { ": " });
            }
            self.stack.push(frame);
            if let Some(text) = live {
                for (index, line) in text.split('\n').enumerate() {
                    if index != 0 {
                        self.newline()?;
                    }
                    self.output.push_str(line);
                    self.check_size()?;
                }
            } else {
                self.write(token.unwrap_or_default(), value)?;
            }
        }
        Ok(self.output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::{Completion, INSTRUCTION_BUDGET, evaluate};

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn script(ctx: &OpaqueJSContext, source: &str) -> usize {
        let Completion::Normal(value) = evaluate(&units(source), INSTRUCTION_BUDGET).unwrap()
        else {
            panic!("expected a normal completion");
        };
        ctx.store_result(value).unwrap()
    }

    #[test]
    fn parse_preserves_order_and_context_ownership() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let mut input = units(r#"{"z":false,"0":null,"2":1,"a":[-0,""#);
        input.extend([0xd800, 0x78, 0xdc00]);
        input.extend(units(r#""],"z":true}"#));
        let root = ctx.parse_json(&input).unwrap();
        drop(input);
        let expected = r#"{"0":null,"2":1,"z":true,"a":[0,"\ud800x\udc00"]}"#;
        assert_eq!(
            ctx.stringify_json(root, 0).unwrap().as_deref(),
            Some(expected)
        );
        let a = ctx.get_property(root, &units("a")).unwrap();
        let zero = ctx.get_property(a, &units("0")).unwrap();
        assert!(
            ctx.decode(zero)
                .unwrap()
                .number()
                .unwrap()
                .is_sign_negative()
        );
        assert_eq!(ctx.get_property(root, &units("a")), Ok(a));
        let other = OpaqueJSContext::create().unwrap();
        let foreign = OpaqueJSContext::lookup(other).unwrap();
        assert_eq!(foreign.stringify_json(a, 0), Err(Failure::Unsupported));
        OpaqueJSContext::release(other);
        OpaqueJSContext::release(id);
    }

    #[test]
    fn malformed_and_oversized_inputs_publish_nothing() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let count = ctx.values.lock().unwrap().len();
        for text in [
            r#"{"data":[1,]}"#.to_owned(),
            format!("[{}0]", "{},".repeat(super::super::MAX_OBJECTS)),
            format!("[{}0]", "1,".repeat(MAX_PROPERTIES - 1)),
            format!("{{{}\"a\":1}}", "\"a\":0,".repeat(MAX_PROPERTIES)),
            format!("[\"{}\"]", "a".repeat(super::super::MAX_UNITS)),
            "[".repeat(json::MAX_NESTING_DEPTH + 1),
        ] {
            assert_eq!(ctx.parse_json(&units(&text)), None);
            assert_eq!(ctx.values.lock().unwrap().len(), count);
        }
        let depth = json::MAX_NESTING_DEPTH;
        let deepest = format!("{}0{}", "[".repeat(depth), "]".repeat(depth));
        let root = ctx.parse_json(&units(&deepest)).unwrap();
        assert_eq!(ctx.stringify_json(root, 0), Ok(Some(deepest)));
        OpaqueJSContext::release(id);
    }

    #[test]
    fn serialization_distinguishes_aliases_from_cycles_and_holes() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let root = script(&ctx, "let x={a:undefined,b:[,undefined,Infinity]}; [x,x]");
        assert_eq!(
            ctx.stringify_json(root, 0).unwrap().unwrap(),
            r#"[{"b":[null,null,null]},{"b":[null,null,null]}]"#
        );
        let cycle = script(&ctx, "let a={}; a.x=[a]; a");
        assert_eq!(ctx.stringify_json(cycle, 0), Err(Failure::Execution));
        let sparse = script(&ctx, "let a=[]; a[2]=1; a.extra=a; a");
        assert_eq!(
            ctx.stringify_json(sparse, 2).unwrap().unwrap(),
            "[\n  null,\n  null,\n  1\n]"
        );
        OpaqueJSContext::release(id);
    }

    #[test]
    fn serialization_bounds_sparse_arrays_shared_graphs_depth_and_bytes() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        for source in [
            "let a=[]; a[4294967294]=1; a",
            "let x=1; for(let i=0;i<30;i++) x=[x,x]; x",
            "let x=1; for(let i=0;i<513;i++) x=[x]; x",
            // Only one string is stored. Its escaped text expands on every visit.
            "let s='\\0'; while(s.length<65536) s+=s; let x=[s]; for(let i=0;i<5;i++) x=[x,x]; x",
        ] {
            let root = script(&ctx, source);
            let count = ctx.values.lock().unwrap().len();
            assert_eq!(
                ctx.stringify_json(root, 0),
                Err(Failure::Execution),
                "{source}"
            );
            assert_eq!(ctx.values.lock().unwrap().len(), count);
        }
        OpaqueJSContext::release(id);
    }
}
