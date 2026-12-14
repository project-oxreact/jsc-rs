// SPDX-License-Identifier: BSD-3-Clause
//! ECMA-402 Segmenter. Only the JS keys need weak tracking. Each cursor owns
//! its immutable UTF-16 buffer, so iterators also survive collection of Segments.
mod icu;
use super::*;
use crate::intl::{self, Service};
use icu::{Cursor, Span};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct Roots {
    segmenter: Value,
    segments: Value,
    iterator: Value,
}
impl Roots {
    pub(super) fn values(self) -> [Value; 3] {
        [self.segmenter, self.segments, self.iterator]
    }
}

impl Realm {
    pub(super) fn install_segmenter(
        self: &Rc<Self>,
        namespace: Value,
        object: Value,
        function: Value,
        iterator_parent: Value,
    ) -> Result<Roots, ObjError> {
        let roots = Roots {
            segmenter: self.space.new_object(Some(object))?,
            segments: self.space.new_object(Some(object))?,
            iterator: self.space.new_object(Some(iterator_parent))?,
        };
        let ctor = self.vm_function(function)?;
        let define = |owner: Value, name: &str, value: Value, mutable: bool| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        let method = |name| {
            self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::IntlServiceMethod(Service::Segmenter, name)),
            )
        };
        define(
            ctor,
            "supportedLocalesOf",
            method("supportedLocalesOf")?,
            true,
        )?;
        self.name_intrinsic(ctor, function, "Segmenter", 0.)?;
        self.host_constructors
            .borrow_mut()
            .insert(ctor, HostConstructor::IntlService(Service::Segmenter));
        define(namespace, "Segmenter", ctor, true)?;
        define(ctor, "prototype", roots.segmenter, false)?;
        self.define_tag(roots.segmenter, "Intl.Segmenter")?;
        for name in ["segment", "resolvedOptions"] {
            define(roots.segmenter, name, method(name)?, true)?;
        }
        define(roots.segmenter, "constructor", ctor, true)?;
        define(roots.segments, "containing", method("containing")?, true)?;
        self.space.define_own_property(
            roots.segments,
            &self.well_known_key(WellKnown::Iterator)?,
            &Descriptor::data(
                Some(method("[Symbol.iterator]")?),
                Some(true),
                Some(false),
                Some(true),
            ),
        )?;
        define(roots.iterator, "next", method("next")?, true)?;
        self.define_tag(roots.iterator, "Segment String Iterator")?;
        Ok(roots)
    }

    fn segment_object(self: &Rc<Self>, parent: Value, slot: Slot) -> Result<R, Error> {
        let obj = self.create_with_prototype(parent)?;
        self.locales
            .segments
            .borrow_mut()
            .insert(obj.object()?.identity(), slot);
        Ok(obj)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Settings {
    locale: String,
    granularity: &'static str,
    kind: i32,
}

pub(super) struct Sequence {
    settings: Rc<Settings>,
    cursor: RefCell<Cursor>,
}

#[derive(Clone)]
pub(super) enum Slot {
    Segmenter(Rc<Settings>),
    Segments(Rc<Sequence>),
    Iterator(Rc<RefCell<SegmentIterator>>),
}

// A completed iterator is still a valid receiver, but must no longer pin
// its ICU cursor or the backing string. Returned records own their input.
pub(super) struct SegmentIterator {
    cursor: Option<Cursor>,
    granularity: &'static str,
}

impl SegmentIterator {
    fn step(&mut self) -> Option<(Arc<[u16]>, Span)> {
        let cursor = self.cursor.as_mut()?;
        let span = cursor.advance();
        let done = span.as_ref().is_none_or(|s| s.end == cursor.input().len());
        let result = span.map(|s| (Arc::clone(cursor.input()), s));
        if done {
            self.cursor = None;
        }
        result
    }
}

pub(super) fn retain_live(slots: &mut HashMap<Value, Slot>, live: &mut impl FnMut(Value) -> bool) {
    slots.retain(|id, _| live(*id));
    // HashMap::retain visits empty buckets too. Reclaim a large peak after a
    // burst of ephemeral cursors, leaving room for normal allocation churn.
    let len = slots.len();
    if slots.capacity() > 64 && len < slots.capacity() / 4 {
        slots.shrink_to(len.saturating_mul(2));
    }
}

impl Runtime<'_> {
    pub(super) fn intl_segmenter(
        &self,
        name: &str,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let realm = self.realm();
        let first = &args[0];
        let unavailable = || self.throw_type_error("failed to initialize Segmenter", site);
        if name == "supportedLocalesOf" {
            let supported = intl::lookup_supported_locales(
                icu::locales().ok_or_else(unavailable)?,
                &number::list(first)?,
            );
            return self.array(supported.iter().map(|tag| R::text(tag)).collect());
        }
        if name == "create" {
            let requested = number::list(&args[2])?;
            let locale =
                intl::lookup_matcher(icu::locales().ok_or_else(unavailable)?, &requested, "en-US")
                    .locale;
            let (granularity, kind) = match number::text(&args[3])?.as_deref() {
                None | Some("grapheme") => ("grapheme", 0),
                Some("word") => ("word", 1),
                Some("sentence") => ("sentence", 3),
                _ => {
                    return Err(self.throw_range_error(
                        "granularity must be either \"grapheme\", \"word\", or \"sentence\"",
                        site,
                    ));
                }
            };
            let parent = match &args[1] {
                R::Object(o) => o.identity(),
                _ => realm.constructor_roots(first)?.services.segmenter.segmenter,
            };
            let settings = realm.locales.segment_cache.resolve(
                realm.current_global(),
                Settings {
                    locale,
                    granularity,
                    kind,
                },
                |key| Ok::<_, Error>(key.clone()),
            )?;
            return realm.segment_object(parent, Slot::Segmenter(settings));
        }
        let slot = match first {
            R::Object(o) => realm.locales.segments.borrow().get(&o.identity()).cloned(),
            _ => None,
        };
        let open = |settings: &Settings, input| {
            Cursor::new(&settings.locale, settings.kind, input).ok_or_else(unavailable)
        };
        match (name, slot) {
            ("resolvedOptions", Some(Slot::Segmenter(s))) => {
                let obj = realm.create(None)?;
                self.number_field(&obj, "locale", R::text(&s.locale))?;
                self.number_field(&obj, "granularity", R::text(s.granularity))?;
                Ok(obj)
            }
            // First pass checks the brand before any user conversion.
            ("segment", Some(Slot::Segmenter(_))) | ("containing", Some(Slot::Segments(_)))
                if args.len() == 1 =>
            {
                Ok(Word::UNDEFINED.into())
            }
            ("segment", Some(Slot::Segmenter(s))) => {
                let input = match &args[1] {
                    R::String(units) => Arc::clone(units),
                    value => Arc::from(value.try_string_units(HOST_STRING_LIMIT)?.as_ref()),
                };
                let proto = realm.prototypes()?.services.segmenter.segments;
                let cursor = RefCell::new(open(&s, input)?);
                realm.segment_object(
                    proto,
                    Slot::Segments(Rc::new(Sequence {
                        settings: s,
                        cursor,
                    })),
                )
            }
            ("containing", Some(Slot::Segments(s))) => {
                let span = s.cursor.borrow_mut().containing(args[1].try_to_number()?);
                match span {
                    Some(span) => self.segment_data(
                        Arc::clone(s.cursor.borrow().input()),
                        span,
                        s.settings.granularity,
                    ),
                    None => Ok(Word::UNDEFINED.into()),
                }
            }
            ("[Symbol.iterator]", Some(Slot::Segments(s))) => {
                let input = Arc::clone(s.cursor.borrow().input());
                let proto = realm.prototypes()?.services.segmenter.iterator;
                realm.segment_object(
                    proto,
                    Slot::Iterator(Rc::new(RefCell::new(SegmentIterator {
                        cursor: Some(open(&s.settings, input)?),
                        granularity: s.settings.granularity,
                    }))),
                )
            }
            ("next", Some(Slot::Iterator(s))) => {
                let (item, granularity) = {
                    let mut iter = s.borrow_mut();
                    (iter.step(), iter.granularity)
                };
                match item {
                    Some((input, span)) => {
                        realm.iterator_result(self.segment_data(input, span, granularity)?, false)
                    }
                    None => realm.iterator_result(Word::UNDEFINED.into(), true),
                }
            }
            _ => Err(self.throw_type_error(
                &format!("Intl.Segmenter {name} called on incompatible receiver"),
                site,
            )),
        }
    }

    fn segment_data(&self, input: Arc<[u16]>, span: Span, granularity: &str) -> Result<R, Error> {
        let obj = self.realm().create(None)?;
        self.number_field(
            &obj,
            "segment",
            R::String(input[span.start..span.end].into()),
        )?;
        self.number_field(&obj, "index", Word::from_u32(span.start as u32).into())?;
        self.number_field(&obj, "input", R::String(input))?;
        if granularity == "word" {
            self.number_field(&obj, "isWordLike", Word::from_bool(span.word).into())?;
        }
        Ok(obj)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_iterator_releases_input_and_sparse_storage() {
        let input: Arc<[u16]> = "e\u{301}🇫🇷".encode_utf16().collect();
        let weak = Arc::downgrade(&input);
        let mut iter = SegmentIterator {
            cursor: Some(Cursor::new("fr", 0, input).expect("ICU break cursor")),
            granularity: "grapheme",
        };
        let first = iter.step().expect("combining sequence");
        assert_eq!(first.1.end, 2);
        drop(first);
        assert_eq!(weak.strong_count(), 1);
        let last = iter.step().expect("flag");
        assert_eq!(last.1.end, 6);
        assert_eq!(weak.strong_count(), 1);
        drop(last);
        assert!(weak.upgrade().is_none());
        assert!(iter.step().is_none());

        let mut slots = HashMap::new();
        let slot = Slot::Iterator(Rc::new(RefCell::new(iter)));
        for id in 0..512 {
            slots.insert(Value::number(f64::from(id)), slot.clone());
        }
        let peak = slots.capacity();
        retain_live(&mut slots, &mut |id| id == Value::number(3.));
        assert_eq!(slots.len(), 1);
        assert!(slots.capacity() < peak / 4);
    }
}
