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
    Iterator(Rc<Sequence>),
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
            return realm.segment_object(
                parent,
                Slot::Segmenter(Rc::new(Settings {
                    locale,
                    granularity,
                    kind,
                })),
            );
        }
        let slot = match first {
            R::Object(o) => realm.locales.segments.borrow().get(&o.identity()).cloned(),
            _ => None,
        };
        let sequence = |settings: Rc<Settings>, input| -> Result<_, Error> {
            let cursor =
                Cursor::new(&settings.locale, settings.kind, input).ok_or_else(unavailable)?;
            Ok(Rc::new(Sequence {
                settings,
                cursor: RefCell::new(cursor),
            }))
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
                realm.segment_object(proto, Slot::Segments(sequence(s, input)?))
            }
            ("containing", Some(Slot::Segments(s))) => {
                let span = s.cursor.borrow_mut().containing(args[1].try_to_number()?);
                match span {
                    Some(span) => self.segment_data(&s, span),
                    None => Ok(Word::UNDEFINED.into()),
                }
            }
            ("[Symbol.iterator]", Some(Slot::Segments(s))) => {
                let input = Arc::clone(s.cursor.borrow().input());
                let proto = realm.prototypes()?.services.segmenter.iterator;
                realm.segment_object(
                    proto,
                    Slot::Iterator(sequence(Rc::clone(&s.settings), input)?),
                )
            }
            ("next", Some(Slot::Iterator(s))) => {
                let span = s.cursor.borrow_mut().advance();
                match span {
                    Some(span) => realm.iterator_result(self.segment_data(&s, span)?, false),
                    None => realm.iterator_result(Word::UNDEFINED.into(), true),
                }
            }
            _ => Err(self.throw_type_error(
                &format!("Intl.Segmenter {name} called on incompatible receiver"),
                site,
            )),
        }
    }

    fn segment_data(&self, sequence: &Sequence, span: Span) -> Result<R, Error> {
        let input = Arc::clone(sequence.cursor.borrow().input());
        let obj = self.realm().create(None)?;
        self.number_field(
            &obj,
            "segment",
            R::String(input[span.start..span.end].into()),
        )?;
        self.number_field(&obj, "index", Word::from_u32(span.start as u32).into())?;
        self.number_field(&obj, "input", R::String(input))?;
        if sequence.settings.granularity == "word" {
            self.number_field(&obj, "isWordLike", Word::from_bool(span.word).into())?;
        }
        Ok(obj)
    }
}
