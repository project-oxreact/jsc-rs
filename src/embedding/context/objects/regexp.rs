// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust glue is BSD-3-Clause. Adaptations of WebKit
// Source/JavaScriptCore/runtime/{RegExpConstructor,RegExp,RegExpObject,RegExpPrototype}.cpp
// retain their upstream terms. See src/embedding/NOTICE and COPYING.LIB.

//! Live patterns stay in their owner VM. A detached graph retains the
//! raw pattern and handles for its public source and flags.

use super::prototypes::Intrinsic;
use super::{
    Chain, Failure, Field, InternalSlot, MAX_UNITS, Object, OpaqueJSContext, Properties, Property,
    RuntimeValue, Slot, Snapshot, Value, ValueBits, Values, register_immediate, value,
};
use crate::regex_exec::RegExp;
use crate::regexp::{Flags, flags_string, parse_flags};
use crate::yarr::CompileError;
use std::sync::Arc;

const MAX_GROUP_DEPTH: usize = 128;

const FLAG_KEYS: [(&str, Flags); 8] = [
    ("hasIndices", Flags::HAS_INDICES),
    ("global", Flags::GLOBAL),
    ("ignoreCase", Flags::IGNORE_CASE),
    ("multiline", Flags::MULTILINE),
    ("dotAll", Flags::DOT_ALL),
    ("unicode", Flags::UNICODE),
    ("unicodeSets", Flags::UNICODE_SETS),
    ("sticky", Flags::STICKY),
];

#[derive(Debug)]
pub(super) struct Pattern {
    pub(super) raw: Arc<[u16]>,
    pub(super) flags: Flags,
    source_id: usize,
    flags_id: usize,
}

impl Value {
    pub(super) fn regexp_receiver(&self) -> Option<&Properties> {
        if let Self::Object(object) = self
            && let Object::Data { properties, .. } = object.as_ref()
            && (properties.regexp.is_some() || properties.intrinsic == Some(Intrinsic::RegExp))
        {
            return Some(properties);
        }
        None
    }
}

fn named(key: &[u16], name: &str) -> bool {
    key.len() == name.len() && key.iter().copied().eq(name.encode_utf16())
}

pub(super) fn is_accessor(key: &[u16]) -> bool {
    named(key, "source")
        || named(key, "flags")
        || FLAG_KEYS.iter().any(|(name, _)| named(key, name))
}

// The slot holds the result for the prototype itself. For an instance,
// evaluating the getter uses the receiver's slots, not the prototype's.
pub(super) fn install_accessors(values: &mut Values, props: &mut Properties) -> Option<()> {
    for (key, text) in [("source", "(?:)"), ("flags", "")] {
        let id = props.prototype_string(values, text)?;
        props.add(
            &key.encode_utf16().collect::<Vec<_>>(),
            Slot::regexp_getter(id),
        );
    }
    let undefined = register_immediate(values, ValueBits::UNDEFINED).ok()?;
    for (key, _) in FLAG_KEYS {
        props.add(
            &key.encode_utf16().collect::<Vec<_>>(),
            Slot::regexp_getter(undefined),
        );
    }
    Some(())
}

pub(super) fn read(
    values: &Values,
    id: usize,
    receiver: &Properties,
    key: &[u16],
    default: usize,
) -> Result<Property, Failure> {
    // The flags getter reads all eight booleans. Use the cached canonical
    // string only while those getters are intact and unshadowed.
    if named(key, "flags") {
        for (name, _) in FLAG_KEYS {
            let units: Vec<_> = name.encode_utf16().collect();
            if !matches!(Chain::new(values, Some(id)).lookup(&units)?,
                Some(Field::Data(slot)) if slot.is_regexp_getter())
            {
                return Ok(Property::UnsupportedGetter);
            }
        }
    }
    if receiver.intrinsic == Some(Intrinsic::RegExp) {
        return Ok(Property::Handle(default));
    }
    let Some(InternalSlot::Detached(pattern)) = &receiver.regexp else {
        return Ok(Property::UnsupportedGetter);
    };
    if named(key, "source") {
        return Ok(Property::Handle(pattern.source_id));
    }
    if named(key, "flags") {
        return Ok(Property::Handle(pattern.flags_id));
    }
    for (name, flag) in FLAG_KEYS {
        if named(key, name) {
            return Ok(Property::Boolean(pattern.flags.contains(flag)));
        }
    }
    Err(Failure::Execution)
}

pub(super) fn primitive(
    values: &Values,
    id: usize,
    receiver: &Properties,
) -> Result<Value, Failure> {
    let to_string: Vec<_> = "toString".encode_utf16().collect();
    for level in Chain::new(values, Some(id)) {
        let (_, _, props) = level?;
        if props.lookup.contains_key(to_string.as_slice()) {
            return Err(Failure::Unsupported);
        }
        if props.intrinsic != Some(Intrinsic::RegExp) {
            continue;
        }
        let text = |name: &str| {
            let key: Vec<_> = name.encode_utf16().collect();
            if let Some(Field::Data(slot)) = Chain::new(values, Some(id)).lookup(&key)?
                && slot.is_regexp_getter()
                && let Property::Handle(token) = read(values, id, receiver, &key, slot.id)?
                && let Value::String(text) = value(values, token)?
            {
                return Ok(text);
            }
            Err(Failure::Unsupported)
        };
        let source = text("source")?;
        let flags = text("flags")?;
        let mut units = Vec::with_capacity(source.len() + flags.len() + 2);
        units.push(b'/' as u16);
        units.extend_from_slice(source);
        units.push(b'/' as u16);
        units.extend_from_slice(flags);
        return Ok(Value::String(units.into()));
    }
    Err(Failure::Unsupported)
}

// Escape only literal delimiters outside character classes and line
// terminators. An existing escape contributes its own backslash.
fn escaped_pattern(raw: &Arc<[u16]>) -> Result<Arc<[u16]>, Failure> {
    if raw.is_empty() {
        return Ok("(?:)".encode_utf16().collect());
    }
    let mut out = Vec::new();
    let mut start = 0;
    let mut escaped = false;
    let mut class = false;
    for (i, &unit) in raw.iter().enumerate() {
        let suffix = match unit {
            10 => Some("n"),
            13 => Some("r"),
            0x2028 => Some("u2028"),
            0x2029 => Some("u2029"),
            47 if !escaped && !class => Some("/"),
            _ => None,
        };
        if let Some(suffix) = suffix {
            out.extend_from_slice(&raw[start..i]);
            if !escaped {
                out.push(92);
            }
            out.extend(suffix.encode_utf16());
            if out.len() > MAX_UNITS {
                return Err(Failure::Execution);
            }
            start = i + 1;
        }
        if !escaped && (unit == 91 || unit == 93) {
            class = unit == 91;
        }
        escaped = !escaped && unit == 92;
    }
    if start == 0 {
        return Ok(raw.clone());
    }
    out.extend_from_slice(&raw[start..]);
    Ok(out.into())
}

impl Snapshot<'_> {
    pub(super) fn attach_regexp(
        &mut self,
        props: &mut Properties,
        raw: Arc<[u16]>,
        flags: Flags,
    ) -> Result<(), Failure> {
        let source = escaped_pattern(&raw)?;
        let flag_text: Arc<[u16]> = flags_string(flags).as_str().encode_utf16().collect();
        let extra = if Arc::ptr_eq(&raw, &source) {
            0
        } else {
            raw.len()
        };
        self.charge(extra)?;
        props.units += extra + source.len() + flag_text.len();
        if self.live.is_some() {
            // Charge the same payload without publishing temporary strings
            // or keeping a stale source and flags after RegExp.compile.
            // The non-configurable lastIndex is read lazily. Include its
            // name in the publication budget even before the first C write.
            self.charge(source.len() + flag_text.len() + "lastIndex".len())?;
            props.regexp = Some(InternalSlot::Live);
            return Ok(());
        }
        let source_id = self.value(RuntimeValue::String(source))?;
        let flags_id = self.value(RuntimeValue::String(flag_text))?;
        props.regexp = Some(InternalSlot::Detached(Arc::new(Pattern {
            raw,
            flags,
            source_id,
            flags_id,
        })));
        if props.prototype == Some(self.prototypes.object) {
            props.prototype = Some(self.prototypes.regexp);
        }
        Ok(())
    }
}

// The integrated parser descends recursively into groups. Bound nesting
// before entering it from a native caller, without interpreting the grammar.
fn validate(pattern: &[u16], flags: Flags) -> Result<(), Failure> {
    if pattern.len() > MAX_UNITS {
        return Err(Failure::Execution);
    }
    let mut depth = 0usize;
    let mut class = false;
    let mut units = pattern.iter();
    while let Some(&unit) = units.next() {
        match unit {
            92 => {
                units.next();
            }
            91 => class = true,
            93 => class = false,
            40 if !class => {
                depth += 1;
                if depth > MAX_GROUP_DEPTH {
                    return Err(Failure::Execution);
                }
            }
            41 if !class => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    RegExp::new_with_flags(pattern, flags)
        .map(|_| ())
        .map_err(|error| match error {
            CompileError::Unsupported(_) => Failure::Unsupported,
            CompileError::PatternTooLarge => Failure::Execution,
            _ => Failure::Syntax,
        })
}

impl OpaqueJSContext {
    fn regexp_argument(&self, id: usize) -> Result<Arc<[u16]>, Failure> {
        match self.string_input(id)? {
            Value::Symbol(_) => Err(self.type_error(super::coerce::SYMBOL_TO_STRING)),
            Value::String(text) => Ok(text),
            value => Ok(value.text()?.as_ref().into()),
        }
    }

    fn refused_regexp(
        &self,
        pattern: Arc<[u16]>,
        flags: Option<Arc<[u16]>>,
    ) -> Result<usize, Failure> {
        let text = |units| {
            self.allocate(Value::String(units))
                .ok_or(Failure::Execution)
        };
        let mut operands = vec![text(pattern)?];
        if let Some(flags) = flags {
            operands.push(text(flags)?);
        }
        self.construct_regexp(operands)
    }

    pub(in crate::embedding) fn make_regexp(&self, args: &[usize]) -> Result<usize, Failure> {
        // Validate even ignored arguments before observable conversions.
        let (mut input, mut flags_id) = {
            let values = self.values.lock().map_err(|_| Failure::Execution)?;
            for &id in args {
                value(&values, id)?;
            }
            let supplied = |i| {
                args.get(i)
                    .copied()
                    .filter(|&id| !matches!(value(&values, id), Ok(Value::Undefined)))
            };
            (supplied(0), supplied(1))
        };
        let mut from_source = false;
        if let Some(id) = input
            && let Some(owner) = self.live_owner(id)
        {
            // constructRegExp performs IsRegExp before reading private
            // slots. Even the native C API observes these getters.
            let branded = self.decode(id).is_some_and(|v| {
                v.regexp_receiver()
                    .is_some_and(|props| props.regexp.is_some())
            });
            let matcher = self.live_symbol(owner, id, crate::interpreter::WellKnown::Match)?;
            let regexp = match self.decode(matcher).ok_or(Failure::Execution)? {
                Value::Undefined => branded,
                flag => flag.truthy(),
            };
            let read = |name: &str| self.get_property(id, &name.encode_utf16().collect::<Vec<_>>());
            if regexp && flags_id.is_none() {
                read("constructor")?;
            }
            if regexp && !branded {
                let supplied = |token| {
                    (!matches!(self.decode(token), Some(Value::Undefined))).then_some(token)
                };
                from_source = true;
                input = supplied(read("source")?);
                if flags_id.is_none() {
                    flags_id = supplied(read("flags")?);
                }
            }
        }
        let (raw, original_flags) = match input {
            None => (Arc::from([]), Flags::EMPTY),
            Some(id) => {
                let object = self.decode(id).ok_or(Failure::Unsupported)?;
                if !from_source
                    && let Some(props) = object.regexp_receiver()
                    && let Some(pattern) = &props.regexp
                {
                    // Copy the private source and flags, never shadowable
                    // accessors or the current lastIndex.
                    match pattern {
                        InternalSlot::Live => {
                            self.live_regexp_slot(props.live_owner.ok_or(Failure::Execution)?, id)?
                        }
                        InternalSlot::Detached(pattern) => (pattern.raw.clone(), pattern.flags),
                    }
                } else {
                    (self.regexp_argument(id)?, Flags::EMPTY)
                }
            }
        };
        let flags_text = match flags_id {
            None => None,
            Some(id) => Some(self.regexp_argument(id)?),
        };
        let flags = match &flags_text {
            None => Some(original_flags),
            Some(text) => parse_flags(text),
        };
        let checked = flags.ok_or(Failure::Syntax).and_then(|flags| {
            validate(&raw, flags)?;
            Ok(flags)
        });
        let flags = match checked {
            Ok(flags) => flags,
            // The engine's constructor words the SyntaxError.
            Err(Failure::Syntax) => return self.refused_regexp(raw, flags_text),
            Err(failure) => return Err(failure),
        };
        self.new_live_builtin(move |global| global.embedding_new_regexp(&raw, flags))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructor_tracks_the_integrated_matchers_syntax_support() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let string = |s: &str| {
            ctx.allocate(Value::String(s.encode_utf16().collect()))
                .unwrap()
        };
        for (pattern, flags) in [
            ("(?=a)a", "iy"),
            ("a", "u"),
            ("a", "v"),
            ("(?<=a)b", ""),
            ("(?<a>b)", ""),
            ("(", "g"),
            ("a", "gg"),
        ] {
            let args = [string(pattern), string(flags)];
            let before = ctx.values.lock().unwrap().len();
            let expected = RegExp::new(pattern, flags)
                .map(|_| ())
                .map_err(|error| match error {
                    CompileError::Unsupported(_) => Failure::Unsupported,
                    _ => Failure::Syntax,
                });
            let made = ctx.make_regexp(&args).map(|_| ());
            match expected {
                // The engine's own constructor reports a bad pattern or flags.
                Err(Failure::Syntax) => {
                    assert!(
                        matches!(made, Err(Failure::Thrown(_))),
                        "/{pattern}/{flags}"
                    );
                }
                expected => {
                    assert_eq!(made, expected, "/{pattern}/{flags}");
                    if expected.is_err() {
                        assert_eq!(ctx.values.lock().unwrap().len(), before);
                    }
                }
            }
        }
        assert_eq!(
            ctx.make_regexp(&[0, 0, usize::MAX]),
            Err(Failure::Unsupported)
        );
        OpaqueJSContext::release(id);
    }

    #[test]
    fn deleting_a_flag_getter_does_not_expose_stale_cached_flags() {
        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let global: Vec<_> = "global".encode_utf16().collect();
        let flags: Vec<_> = "flags".encode_utf16().collect();
        let g = ctx
            .allocate(Value::String(Arc::from([u16::from(b'g')])))
            .unwrap();
        let re = ctx.make_regexp(&[g, g]).unwrap();
        assert_eq!(
            ctx.delete_property(ctx.prototype(re).unwrap(), &global),
            Ok(true)
        );
        assert!(!ctx.has_property(re, &global));
        assert!(ctx.has_property(re, &flags));
        let current = ctx.get_property(re, &flags).unwrap();
        assert!(ctx.decode(current).unwrap().text().unwrap().is_empty());
        assert_eq!(
            ctx.string_input(re).unwrap().text().unwrap().as_ref(),
            "/g/".encode_utf16().collect::<Vec<_>>()
        );
        OpaqueJSContext::release(id);
    }

    #[test]
    fn constructor_bounds_nested_groups_and_escaped_source() {
        let nested = |n| {
            format!("{}a{}", "([)]".repeat(n), ")".repeat(n))
                .encode_utf16()
                .collect::<Vec<_>>()
        };
        assert_eq!(validate(&nested(MAX_GROUP_DEPTH), Flags::EMPTY), Ok(()));
        assert_eq!(
            validate(&nested(MAX_GROUP_DEPTH + 1), Flags::EMPTY),
            Err(Failure::Execution)
        );
        let flat: Vec<_> = r"\([(]"
            .repeat(MAX_GROUP_DEPTH + 1)
            .encode_utf16()
            .collect();
        assert_eq!(validate(&flat, Flags::EMPTY), Ok(()));

        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let oversized = ctx
            .allocate(Value::String(vec![97; MAX_UNITS + 1].into()))
            .unwrap();
        let before = ctx.values.lock().unwrap().len();
        assert_eq!(ctx.make_regexp(&[oversized]), Err(Failure::Execution));
        assert_eq!(ctx.values.lock().unwrap().len(), before);

        let slash = ctx.allocate(Value::String(Arc::from([47]))).unwrap();
        let re = ctx.make_regexp(&[slash]).unwrap();
        let key: Vec<_> = "lastIndex".encode_utf16().collect();
        // One raw slash, two source units and the key occupy twelve units.
        let room = MAX_UNITS - key.len() - 3;
        let fill = |size| ctx.allocate(Value::String(vec![0; size].into())).unwrap();
        let exact = fill(room);
        ctx.set_property(re, &key, exact, 0).unwrap();
        assert_eq!(
            ctx.set_property(re, &key, fill(room + 1), 0),
            Err(Failure::Execution)
        );
        assert_eq!(ctx.get_property(re, &key), Ok(exact));
        OpaqueJSContext::release(id);
    }
}
