// SPDX-License-Identifier: BSD-3-Clause
//! Native pieces of typed array operations. Bytecode performs all calls
//! into user code, including the new.target prototype lookup.

use super::*;

/// The pieces of the `DataView` constructor that a frame runs between the
/// conversions of its arguments.
#[derive(Clone, Copy, Debug)]
pub(crate) enum DataViewStep {
    /// The number of arguments the call made, and whether the first is a buffer.
    Buffer(u8),
    /// The offset, checked against the buffer; its byte length.
    Offset,
    /// The length, checked against the byte length the offset was.
    Length,
    /// The view, with the prototype `new.target` named.
    Construct,
}

/// The function whose constructed typed array was too short, which names it in the error.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Creator {
    Species,
    From,
    Of,
}

impl Creator {
    fn message(self) -> &'static str {
        match self {
            Self::Species => {
                "TypedArray.prototype.slice constructed typed array of insufficient length"
            }
            Self::From => "TypedArray.from constructed typed array of insufficient length",
            Self::Of => "TypedArray.of constructed typed array of insufficient length",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum TypedOp {
    DataView(DataViewStep),
    /// The `ToIndex` of the byte offset of a DataView accessor, from a primitive.
    DataViewIndex,
    /// Whether a typed array define converts an object value, after its other checks.
    DefineCheck,
    /// Store the converted value of a typed array define.
    DefineStore,
    /// Like `DefineCheck`, for the descriptor record of `Object.defineProperties`.
    DefineRecordCheck,
    /// Whether the object is a typed array.
    IsTypedArray,
    /// A DataView accessor from converted arguments: the view, the index, the value of a
    /// setter and the byte order.
    DataViewAccess(ElementType, bool),
    Atomic(AtomicOp),
    BufferOp(BufferOp),
    CheckLength,
    ElementDefault,
    JoinLength,
    Method(TypedMethod),
    Iterator(IteratorMethod),
    CheckStatic,
    FromFast,
    StoppedAtBounds,
    SetOffset,
    SetTyped,
    FillValue,
    CopyWithinTyped,
    AtIndex,
    WithCommit,
    Length {
        validate: bool,
    },
    DefaultConstructor,
    Buffer,
    ByteOffset,
    AutoLength,
    Subarray,
    Copy,
    CheckResult(Creator),
    IsBuffer,
    NeedsList,
    Offset,
    Construct,
}

impl Runtime<'_> {
    pub(crate) fn typed_op(&self, op: TypedOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let view_at = |i: usize| {
            args[i]
                .object()
                .ok()
                .and_then(ObjectRef::typed_array_view)
                .ok_or_else(|| self.throw_type_error("Receiver should be a typed array view", site))
        };
        match op {
            TypedOp::Atomic(op) => self.atomic_op(op, args, site),
            TypedOp::BufferOp(op) => self.buffer_op(op, args, site),
            TypedOp::Method(method) => {
                view_at(0)?;
                self.typed_array_method(method, args[0].object()?, &args[1..], site)
            }
            TypedOp::Iterator(method) => {
                self.validate_view(&view_at(0)?, site)?;
                self.iterator_method(method, args)
            }
            TypedOp::JoinLength => {
                let view = view_at(0)?;
                self.validate_view(&view, site)?;
                if view.length() > MAX_STRING_ELEMENTS {
                    return Err(Error::StringLimit);
                }
                Ok(number(view.length()))
            }
            TypedOp::Length { validate } => {
                let view = view_at(0)?;
                if validate {
                    self.validate_view(&view, site)?;
                }
                Ok(number(view.length()))
            }
            TypedOp::DefaultConstructor => {
                let element = view_at(0)?.element_type();
                let roots = self.realm.prototypes()?.buffers.ok_or(Error::Heap)?;
                self.realm.load(roots.constructors[element as usize])
            }
            TypedOp::Buffer => self.realm.buffer_object_of(args[0].object()?.identity()),
            TypedOp::ByteOffset => {
                let view = view_at(0)?;
                let start = args[1].try_to_number()? as usize;
                Ok(number(
                    view.byte_offset_raw() + start * view.element_type().size(),
                ))
            }
            TypedOp::AutoLength => Ok(Word::from_bool(
                view_at(0)?.is_auto_length() && args[1].as_scalar().is_some_and(Word::is_undefined),
            )
            .into()),
            TypedOp::Subarray => {
                let view = view_at(0)?;
                let element = view.element_type();
                if args[1].object()?.identity()
                    != self
                        .realm
                        .prototypes()?
                        .buffers
                        .ok_or(Error::Heap)?
                        .constructors[element as usize]
                {
                    return Ok(UNDEFINED);
                }
                if view.is_detached() {
                    return Err(self.buffer_error(buffers::TypeError::Detached.into(), site));
                }
                let offset = args[3].try_to_number()? as usize;
                let count = if args[5].as_scalar() == Some(Word::TRUE) {
                    None
                } else {
                    Some(args[4].try_to_number()? as usize)
                };
                let part =
                    TypedArray::new(&view.buffer(), element, offset, count).map_err(|error| {
                        let error = if error
                            == buffers::Error::Range(buffers::RangeError::ByteOffsetExceedsBuffer)
                        {
                            buffers::RangeError::LengthOutOfRangeOfBuffer.into()
                        } else {
                            error
                        };
                        self.buffer_error(error, site)
                    })?;
                self.realm.new_view_object(args[2].object()?, part)
            }
            TypedOp::Copy => {
                let source = view_at(0)?;
                let target = view_at(1)?;
                let start = args[2].try_to_number()? as i64;
                let count = args[3].try_to_number()? as i64;
                if count > 0 {
                    // The species constructor can detach or resize the source.
                    self.validate_view(&source, site)?;
                    if start < source.length() as i64 {
                        let range = source
                            .subarray(start, Some(start + count))
                            .map_err(|e| self.buffer_error(e, site))?;
                        target
                            .copy_left_to_right(&range)
                            .map_err(|e| self.buffer_error(e, site))?;
                    }
                }
                Ok(args[1].clone())
            }
            TypedOp::CheckStatic => {
                let native = if let R::Object(o) = &args[0] {
                    o.is_array_constructor()
                        || matches!(
                            o.host_constructor(),
                            Some(
                                HostConstructor::TypedArray(_)
                                    | HostConstructor::Object
                                    | HostConstructor::ArrayBuffer
                                    | HostConstructor::SharedArrayBuffer
                                    | HostConstructor::DataView
                                    | HostConstructor::Proxy
                                    | HostConstructor::Iterator
                                    | HostConstructor::WeakReference(_)
                                    | HostConstructor::Disposable(_)
                            )
                        )
                } else {
                    false
                };
                if !native && !self.custom_array_constructor(&args[0])? {
                    return Err(self.throw_type_error("this is not a constructor", site));
                }
                if let Some(map) = args.get(1)
                    && !map.as_scalar().is_some_and(Word::is_undefined)
                    && !matches!(map, R::Object(f) if f.is_callable()?)
                {
                    return Err(self.throw_type_error("mapFn must be a function", site));
                }
                Ok(UNDEFINED)
            }
            TypedOp::FromFast => {
                // `TypedArray.from` reaches this only with a mapper absent.
                if !args
                    .get(2)
                    .unwrap_or(&UNDEFINED)
                    .as_scalar()
                    .is_some_and(Word::is_undefined)
                {
                    return Ok(UNDEFINED);
                }
                let Ok(ctor) = args[0].object() else {
                    return Ok(UNDEFINED);
                };
                let Some(HostConstructor::TypedArray(Some(element))) = ctor.host_constructor()
                else {
                    return Ok(UNDEFINED);
                };
                let roots = self.realm.prototypes()?.buffers.ok_or(Error::Heap)?;
                if ctor.identity() != roots.constructors[element as usize] {
                    return Ok(UNDEFINED);
                }
                let R::Object(source) = &args[1] else {
                    return Ok(UNDEFINED);
                };
                let Some(view) = source.typed_array_view() else {
                    return Ok(UNDEFINED);
                };
                use super::super::iteration::IteratorMethodState;
                match self.realm().resolve_iterator(
                    source.identity(),
                    (CollectionKind::Map, CollectionFunction::TypedValues),
                )? {
                    IteratorMethodState::Intrinsic => {}
                    _ => return Ok(UNDEFINED),
                }
                if !self.realm().typed_iterator_protocol_is_fast()? {
                    return Ok(UNDEFINED);
                }
                let length = view.length();
                let made = self.fresh_view(element, length as u64, site)?;
                let R::Object(result) = &made else {
                    return Err(Error::Heap);
                };
                let Some(Slot::View(target)) = result.typed_slot() else {
                    return Err(Error::Heap);
                };
                target
                    .set_from_typed_array(&view, 0)
                    .map_err(|error| self.buffer_error(error, site))?;
                Ok(made)
            }
            TypedOp::SetOffset => {
                let number = args[0].try_to_number()?;
                let integer = if number.is_nan() { 0.0 } else { number.trunc() };
                if integer < 0.0 {
                    return Err(self.throw_range_error("Offset should not be negative", site));
                }
                Ok(Word::from_number_purified(integer.min(usize::MAX as f64)).into())
            }
            TypedOp::AtIndex => {
                let number = args[0].try_to_number()?;
                let integer = if number.is_nan() { 0.0 } else { number.trunc() };
                Ok(Word::from_number_purified(integer).into())
            }
            TypedOp::WithCommit => {
                let view = view_at(0)?;
                let index = args[1].try_to_number()?;
                let initial_length =
                    usize::try_from(args[3].try_to_number()? as u64).unwrap_or(usize::MAX);
                self.typed_with_commit(&view, index, &args[2], initial_length, site)
            }
            TypedOp::CopyWithinTyped => {
                let view = view_at(0)?;
                let target = args[1].try_to_number()? as i64;
                let start = args[2].try_to_number()? as i64;
                let end = args[3].try_to_number()? as i64;
                let initial_length =
                    usize::try_from(args[4].try_to_number()? as u64).unwrap_or(usize::MAX);
                view.copy_within_from_length(target, start, end, initial_length)
                    .map_err(|error| self.buffer_error(error, site))?;
                Ok(UNDEFINED)
            }
            TypedOp::FillValue => {
                let view = view_at(0)?;
                let value = &args[1];
                if view.element_type().is_bigint() {
                    element_bigint(view.element_type(), value)?;
                } else {
                    element_number(value)?;
                }
                Ok(value.clone())
            }
            TypedOp::SetTyped => {
                let target = view_at(0)?;
                let source = view_at(1)?;
                let offset = args[2].try_to_number()? as i64;
                target
                    .set_from_typed_array(&source, offset)
                    .map_err(|error| self.buffer_error(error, site))?;
                Ok(UNDEFINED)
            }
            TypedOp::StoppedAtBounds => {
                let stopped = match args[0].object().ok().and_then(ObjectRef::typed_array_view) {
                    Some(view) => {
                        let index = args[1].try_to_number()?;
                        view.is_detached()
                            || view.is_out_of_bounds()
                            || index >= view.length() as f64
                    }
                    None => false,
                };
                Ok(Word::from_bool(stopped).into())
            }
            TypedOp::CheckResult(creator) => {
                let Some(view) = args[0].object().ok().and_then(ObjectRef::typed_array_view) else {
                    return Err(self.throw_type_error("Expected a typed array", site));
                };
                self.validate_view(&view, site)?;
                if view.length() < args[1].try_to_number()? as usize {
                    return Err(self.throw_type_error(creator.message(), site));
                }
                if args.len() > 2
                    && view_at(2)?.element_type().is_bigint() != view.element_type().is_bigint()
                {
                    return Err(self.throw_type_error(
                        "Content types of source and created typed arrays are different",
                        site,
                    ));
                }
                Ok(args[0].clone())
            }
            TypedOp::ElementDefault => {
                if matches!(&args[0], R::Object(o) if o.has_view_intrinsics()) {
                    return Err(self.throw_type_error("No default value", site));
                }
                // A view's virtual toString joins its elements and validates
                // the backing buffer before either numeric conversion.
                if let R::Object(o) = &args[0]
                    && o.is_typed()
                    && !o.defines_method("toString")?
                    && let Some(text) = o.typed_text()?
                {
                    return Ok(R::text(&text));
                }
                self.symbol_for_default(&args[0], site)
            }
            TypedOp::CheckLength => {
                if !matches!(args[0], R::Object(_)) {
                    to_index(self, "length", &args[0], site)?;
                }
                Ok(args[0].clone())
            }
            TypedOp::IsBuffer => {
                Ok(Word::from_bool(matches!(&args[0], R::Object(o) if o.is_array_buffer())).into())
            }
            TypedOp::NeedsList => Ok(Word::from_bool(
                matches!(&args[0], R::Object(o) if !o.is_typed_array() && !o.is_array_buffer()),
            )
            .into()),
            TypedOp::Offset => {
                let Some(HostConstructor::TypedArray(Some(element))) =
                    args[0].object()?.host_constructor()
                else {
                    return Err(Error::Heap);
                };
                let offset = to_index(self, "byteOffset", &args[1], site)?;
                check_alignment(self, element, offset, site)?;
                Ok(Word::from_number_purified(offset as f64).into())
            }
            TypedOp::DataView(step) => self.data_view_step(step, args, site),
            TypedOp::DefineCheck => self.typed_define_check(args, site),
            TypedOp::DefineStore => self.typed_define_store(args, site),
            TypedOp::DefineRecordCheck => self.typed_define_record_check(args, site),
            TypedOp::IsTypedArray => Ok(Word::from_bool(
                matches!(args.first(), Some(R::Object(o)) if o.is_typed_array()),
            )
            .into()),
            TypedOp::DataViewIndex => Ok(number(
                to_index(self, "byteOffset", &args[0], site)? as usize
            )),
            TypedOp::DataViewAccess(element, set) => {
                self.data_view_access(element, set, args[0].object()?, &args[1..], site)
            }
            TypedOp::Construct => {
                let [callee, target, prototype, inputs @ ..] = args else {
                    return Err(Error::Heap);
                };
                let Some(HostConstructor::TypedArray(Some(element))) =
                    callee.object()?.host_constructor()
                else {
                    return Err(Error::Heap);
                };
                let parent = match prototype {
                    R::Object(object) if object.is_proxy() => return Err(self.unsupported(site)),
                    R::Object(object) => object.identity(),
                    _ => {
                        let mut target = target.clone();
                        while target.object()?.is_proxy() {
                            target = self.realm.load(target.object()?.live_slots()?.0)?;
                        }
                        self.realm
                            .constructor_roots(&target)?
                            .buffers
                            .ok_or(Error::Heap)?
                            .views[element as usize]
                    }
                };
                let result = self.construct_typed_array(element, inputs, true, site)?;
                if !self
                    .realm
                    .space
                    .set_prototype_of(result.object()?.identity(), Some(parent))
                    .map_err(|_| Error::Heap)?
                {
                    return Err(Error::Heap);
                }
                Ok(result)
            }
        }
    }
}
