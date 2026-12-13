// SPDX-License-Identifier: BSD-3-Clause
//! Native pieces of typed array operations. Bytecode performs all calls
//! into user code, including the new.target prototype lookup.

use super::*;

#[derive(Clone, Copy, Debug)]
pub(crate) enum TypedOp {
    CheckLength,
    CheckStatic,
    CheckResult,
    IsBuffer,
    NeedsList,
    Offset,
    Construct,
}

impl Runtime<'_> {
    pub(crate) fn typed_op(&self, op: TypedOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        match op {
            TypedOp::CheckStatic => {
                if !self.custom_array_constructor(&args[0])?
                    && !matches!(&args[0],R::Object(o)
                    if o.is_array_constructor() || matches!(o.host_constructor(), Some(HostConstructor::TypedArray(_) | HostConstructor::Object | HostConstructor::ArrayBuffer | HostConstructor::DataView | HostConstructor::Proxy | HostConstructor::Iterator)))
                {
                    return Err(self.throw_type_error("this is not a constructor", site));
                }
                if let Some(map) = args.get(1)
                    && !map.as_scalar().is_some_and(Word::is_undefined)
                    && !matches!(map,R::Object(f) if f.is_callable()?)
                {
                    return Err(self.throw_type_error("mapFn must be a function", site));
                }
                Ok(UNDEFINED)
            }
            TypedOp::CheckResult => {
                let Some(view) = args[0].object().ok().and_then(ObjectRef::typed_array_view) else {
                    return Err(self.throw_type_error("Expected a typed array", site));
                };
                self.validate_view(&view, site)?;
                if view.length() < args[1].try_to_number()? as usize {
                    return Err(self.throw_type_error("Typed array length is too small", site));
                }
                Ok(args[0].clone())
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
