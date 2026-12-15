// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSCallbackObjectFunctions.h.
// See src/embedding/NOTICE.
//! What a class adds to its instances' property operations. C calls run it
//! directly. Scripts reach it through a proxy whose traps call `Dispatch`,
//! and do the ordinary operation themselves when the class has no answer.
//!
//! C callbacks run on the caller's thread with no lock held.

use super::{
    ClassSpec, DONT_DELETE, DONT_ENUM, Evaluated, Failure, JSContextRef, JSStringRef, JSValueRef,
    OpaqueJSContext, READ_ONLY, Value, values::copy_units,
};
use crate::api_string::JSStringRelease;
use crate::compiler::SourceOrigin;
use crate::embedding::context::private::ClassChain;

use std::ffi::{c_int, c_void};
use std::ptr;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::embedding) enum ClassHook {
    /// The proxy handler object. Only a cache key.
    Handler,
    Dispatch,
    /// A group-authenticated token, never a pointer into a sibling VM.
    Peer(usize),
    PeerCall(usize),
    HasInstance,
    ToPrimitive,
}

// Operations of `Dispatch`, in the order HANDLER passes them.
const GET: u32 = 0;
const SET: u32 = 1;
const HAS: u32 = 2;
const DELETE: u32 = 3;
const DESCRIBE: u32 = 4;
const KEYS: u32 = 5;
const GLOBAL: u32 = 6;
const HOLD: u32 = 7;

/// Uses no global after it has run, so later script changes to Reflect do
/// not reach the traps. `h` doubles as the answer "no class property". The
/// engine holds no trap result of this handler to the Proxy invariants, and
/// asks `\0query` instead of for a descriptor when only existence matters.
const HANDLER: &str = "(function (h) {
var D = Reflect.getOwnPropertyDescriptor, G = Reflect.get, S = Reflect.set, O = Reflect.ownKeys;
var P = Reflect.defineProperty, X = Reflect.isExtensible, I = Object.is;
return {
'\\0class': true,
// For C operations on an object which inherits from a proxy. The traps need a
// frame, so they cannot run from the host side.
'\\0get': G,
'\\0set': S,
'\\0has': function (t, k) { return k in t; },
'\\0query': function (t, k) {
  if (typeof k !== 'symbol' && h(2, t, k) === true) return true;
},
get: function (t, k, r) {
  if (typeof k !== 'symbol') { var v = h(0, t, k); if (v !== h) return v; }
  return G(t, k, r);
},
set: function (t, k, v, r) {
  // Only a write to the instance itself is the class's. A script's proxy
  // around it must not reach the host.
  if (typeof k !== 'symbol' && r === this['\\0self']) {
    var x = h(1, t, k, v, r);
    if (x !== h) return x;
  }
  return S(t, k, v, r);
},
has: function (t, k) {
  if (typeof k !== 'symbol') { var v = h(2, t, k); if (v !== h) return v; }
  return k in t;
},
deleteProperty: function (t, k) {
  if (typeof k !== 'symbol') { var v = h(3, t, k); if (v !== h) return v; }
  return delete t[k];
},
getOwnPropertyDescriptor: function (t, k) {
  if (typeof k !== 'symbol') {
    var v = h(4, t, k);
    if (v !== h) {
      // A static function is the ordinary value of the object itself.
      if (v === t) v = G(t, k);
      return { value: v, writable: false, enumerable: false, configurable: true };
    }
  }
  return D(t, k);
},
defineProperty: function (t, k, n) {
  if (typeof k !== 'symbol') {
    var v = h(4, t, k);
    // A static function is the object's own property, which takes the
    // definition itself. For any other class property the current one is the
    // class's, so nothing is refused; the class goes on answering for it.
    if (v !== h && v !== t) {
      var d = D(n, 'get') || D(n, 'set') ? {} : { value: v, writable: false };
      d.enumerable = false;
      d.configurable = true;
      var f = O(n), same = !!D(n, 'value') && I(n.value, v);
      for (var i = 0; i < f.length; i++) {
        if (f[i] !== 'value' && n[f[i]] !== d[f[i]]) same = false;
        d[f[i]] = n[f[i]];
      }
      if (f.length && !same) {
        if (D(t, k) || X(t)) P(t, k, d);
        // A non-extensible object holds the result of a freeze all the same,
        // which is what refuses a later write.
        else if (!D(d, 'get') && !D(d, 'set')) h(7, t, k, d.value, d.writable, d.configurable);
      }
      return true;
    }
  }
  return P(t, k, n);
},
ownKeys: function (t) {
  var own = O(t), a = h(5, t), n = a.length, g = h(6, t);
  for (var i = 0; i < own.length; i++) {
    var j = 0;
    while (j < n && a[j] !== own[i]) j++;
    // A global object with a class lists no declared variable or function.
    if (j === n && !(g && !D(t, own[i]).configurable)) a[n++] = own[i];
  }
  return a;
}
};
})";

/// Whether a class chain changes what a property operation does.
pub(in crate::embedding) fn hooked(chain: &ClassChain) -> bool {
    chain.iter().any(|class| {
        let spec = &class.spec;
        spec.has_property.is_some()
            || spec.get_property.is_some()
            || spec.set_property.is_some()
            || spec.delete_property.is_some()
            || spec.get_property_names.is_some()
            || !spec.static_values.is_empty()
            || (!class.automatic_prototype && !spec.static_functions.is_empty())
    })
}

/// The static values which the chain lists among the enumerable names.
pub(in crate::embedding) fn listed(chain: &ClassChain) -> impl Iterator<Item = &[u16]> {
    chain
        .iter()
        .flat_map(|class| &class.spec.static_values)
        .filter(|v| v.get.is_some() && v.attributes & DONT_ENUM == 0)
        .map(|v| &*v.name)
}

/// The static values which the chain lists only among all property names.
pub(in crate::embedding) fn unlisted(chain: &ClassChain) -> impl Iterator<Item = &[u16]> {
    chain
        .iter()
        .flat_map(|class| &class.spec.static_values)
        .filter(|v| v.attributes & DONT_ENUM != 0)
        .map(|v| &*v.name)
}

/// An owned JSStringRef for one callback.
struct Name(JSStringRef);

impl Name {
    fn new(units: &[u16]) -> Self {
        Self(copy_units(units))
    }
}

impl Drop for Name {
    fn drop(&mut self) {
        // SAFETY: copy_units returned the one reference this releases.
        unsafe { JSStringRelease(self.0) };
    }
}

fn handle(token: usize) -> *mut c_void {
    ptr::without_provenance_mut(token)
}

/// Err holds the value a callback threw.
pub(super) type Thrown<T> = Result<T, usize>;

/// An instance whose class changes its property operations.
pub(super) struct Instance {
    context: JSContextRef,
    ctx: Arc<OpaqueJSContext>,
    id: usize,
    chain: ClassChain,
}

macro_rules! throwing {
    ($thrown:ident => $call:expr) => {{
        let mut $thrown: JSValueRef = ptr::null();
        let result = $call;
        if !$thrown.is_null() {
            return Err($thrown.addr());
        }
        result
    }};
}

impl Instance {
    pub(super) fn of(ctx: &Arc<OpaqueJSContext>, context: JSContextRef, id: usize) -> Option<Self> {
        let chain = ctx.class_chain(id).filter(hooked)?;
        Some(Self {
            context,
            ctx: ctx.clone(),
            id,
            chain,
        })
    }

    fn static_value(&self, name: &[u16]) -> Thrown<Option<usize>> {
        let key = Name::new(name);
        for class in self.chain.iter() {
            let found = class.spec.static_values.iter().find(|v| *v.name == *name);
            let Some(get) = found.and_then(|v| v.get) else {
                continue;
            };
            let value = throwing!(thrown => {
                // SAFETY: JSClassCreate requires callbacks to stay callable
                // while instances live. All handles are live tokens.
                unsafe { get(self.context, handle(self.id), key.0, &mut thrown) }
            });
            if !value.is_null() {
                return Ok(Some(value.addr()));
            }
        }
        Ok(None)
    }

    fn get_property(&self, spec: &ClassSpec, key: &Name) -> Thrown<Option<usize>> {
        let Some(get) = spec.get_property else {
            return Ok(None);
        };
        let value = throwing!(thrown => {
            // SAFETY: As in static_value.
            unsafe { get(self.context, handle(self.id), key.0, &mut thrown) }
        });
        Ok((!value.is_null()).then(|| value.addr()))
    }

    /// The value of a property that a hasProperty callback claimed.
    fn claimed(&self, key: &Name) -> Thrown<usize> {
        for class in self.chain.iter() {
            if let Some(value) = self.get_property(&class.spec, key)? {
                return Ok(value);
            }
        }
        Err(self.reference_error(
            "hasProperty callback returned true for a property that doesn't exist.",
        ))
    }

    fn reference_error(&self, message: &str) -> usize {
        self.ctx
            .make_reference_error(message)
            .unwrap_or_else(|failure| self.ctx.exception(failure))
    }

    /// Ask the classes, derived first, who has a property. A hasProperty
    /// answer is enough: no value is read for it here.
    fn find(&self, name: &[u16]) -> Thrown<Option<Found>> {
        let key = Name::new(name);
        for class in self.chain.iter() {
            let spec = &class.spec;
            if let Some(has) = spec.has_property {
                // SAFETY: As in static_value.
                if unsafe { has(self.context, handle(self.id), key.0) } {
                    return Ok(Some(Found::Claimed));
                }
            } else if let Some(found) = self.get_property(spec, &key)? {
                return Ok(Some(Found::Value(found)));
            }
            if spec.static_values.iter().any(|v| *v.name == *name)
                && let Some(found) = self.static_value(name)?
            {
                return Ok(Some(Found::Value(found)));
            }
            if !class.automatic_prototype && spec.static_functions.iter().any(|f| *f.name == *name)
            {
                return Ok(Some(Found::Own));
            }
        }
        Ok(None)
    }

    /// None leaves the read to the ordinary object.
    pub(super) fn get(&self, name: &[u16]) -> Thrown<Option<usize>> {
        Ok(match self.find(name)? {
            Some(Found::Value(value)) => Some(value),
            Some(Found::Claimed) => Some(self.claimed(&Name::new(name))?),
            Some(Found::Own) | None => None,
        })
    }

    /// False leaves the question to the ordinary object.
    pub(super) fn has(&self, name: &[u16]) -> Thrown<bool> {
        Ok(self.find(name)?.is_some())
    }

    pub(super) fn set(&self, name: &[u16], value: usize) -> Thrown<Written> {
        let key = Name::new(name);
        let value = handle(value).cast_const();
        for class in self.chain.iter() {
            let spec = &class.spec;
            if let Some(set) = spec.set_property {
                let taken = throwing!(thrown => {
                    // SAFETY: As in static_value.
                    unsafe { set(self.context, handle(self.id), key.0, value, &mut thrown) }
                });
                if taken {
                    return Ok(Written::Taken);
                }
            }
            if let Some(entry) = spec.static_values.iter().find(|v| *v.name == *name) {
                if entry.attributes & READ_ONLY != 0 {
                    return Ok(Written::Refused);
                }
                if let Some(set) = entry.set {
                    let taken = throwing!(thrown => {
                        // SAFETY: As in static_value.
                        unsafe { set(self.context, handle(self.id), key.0, value, &mut thrown) }
                    });
                    if taken {
                        return Ok(Written::Taken);
                    }
                }
            }
            // A static function is the object's own property, which answers
            // for itself.
            if !class.automatic_prototype && spec.static_functions.iter().any(|f| *f.name == *name)
            {
                break;
            }
        }
        Ok(Written::Ordinary)
    }

    /// None leaves the deletion to the ordinary object.
    pub(super) fn delete(&self, name: &[u16]) -> Thrown<Option<bool>> {
        let key = Name::new(name);
        for class in self.chain.iter() {
            let spec = &class.spec;
            if let Some(delete) = spec.delete_property {
                let taken = throwing!(thrown => {
                    // SAFETY: As in static_value.
                    unsafe { delete(self.context, handle(self.id), key.0, &mut thrown) }
                });
                if taken {
                    return Ok(Some(true));
                }
            }
            if let Some(entry) = spec.static_values.iter().find(|v| *v.name == *name) {
                return Ok(Some(entry.attributes & DONT_DELETE == 0));
            }
            if !class.automatic_prototype
                && let Some(entry) = spec.static_functions.iter().find(|f| *f.name == *name)
            {
                return Ok(Some(entry.attributes & DONT_DELETE == 0));
            }
        }
        Ok(None)
    }

    /// What a class property's descriptor holds: a value, or `Own` for a
    /// static function. None leaves the question to the ordinary object.
    fn describe(&self, name: &[u16]) -> Thrown<Option<Found>> {
        Ok(match self.find(name)? {
            Some(Found::Claimed) => Some(Found::Value(self.claimed(&Name::new(name))?)),
            found => found,
        })
    }
}

/// The class property that answers a name.
enum Found {
    Value(usize),
    /// hasProperty answered. getProperty has not been asked.
    Claimed,
    /// A static function, which the object holds as its own property.
    Own,
}

/// What the classes did with a write.
pub(super) enum Written {
    Taken,
    Refused,
    Ordinary,
}

// The C property entry points. Each returns None when the ordinary object
// operation still has to run.

/// # Safety
/// A non-null exception slot must be exclusively writable for one JSValueRef.
unsafe fn report(exception: *mut JSValueRef, thrown: usize) {
    if !exception.is_null() {
        // SAFETY: The caller grants an exclusive aligned slot.
        unsafe { exception.write(ptr::without_provenance(thrown)) };
    }
}

pub(super) fn has_property(
    ctx: &Arc<OpaqueJSContext>,
    context: JSContextRef,
    object: usize,
    name: &[u16],
) -> Option<bool> {
    match Instance::of(ctx, context, object)?.has(name) {
        Ok(true) => Some(true),
        Ok(false) => None,
        // There is no exception output. The reference answers false.
        Err(_) => Some(false),
    }
}

/// # Safety
/// As for [report].
pub(super) unsafe fn get_property(
    ctx: &Arc<OpaqueJSContext>,
    context: JSContextRef,
    object: usize,
    name: &[u16],
    exception: *mut JSValueRef,
) -> Option<usize> {
    match Instance::of(ctx, context, object)?.get(name) {
        Ok(value) => value,
        Err(thrown) => {
            // SAFETY: The caller grants the slot.
            unsafe { report(exception, thrown) };
            // A read which threw returns NULL.
            Some(0)
        }
    }
}

/// True when nothing remains to be done.
///
/// # Safety
/// As for [report].
pub(super) unsafe fn set_property(
    ctx: &Arc<OpaqueJSContext>,
    context: JSContextRef,
    object: usize,
    name: &[u16],
    value: usize,
    exception: *mut JSValueRef,
) -> bool {
    let Some(instance) = Instance::of(ctx, context, object) else {
        return false;
    };
    match instance.set(name, value) {
        Ok(written) => !matches!(written, Written::Ordinary),
        Err(thrown) => {
            // SAFETY: The caller grants the slot.
            unsafe { report(exception, thrown) };
            true
        }
    }
}

/// # Safety
/// As for [report].
pub(super) unsafe fn delete_property(
    ctx: &Arc<OpaqueJSContext>,
    context: JSContextRef,
    object: usize,
    name: &[u16],
    exception: *mut JSValueRef,
) -> Option<bool> {
    match Instance::of(ctx, context, object)?.delete(name) {
        Ok(deleted) => deleted,
        Err(thrown) => {
            // SAFETY: The caller grants the slot.
            unsafe { report(exception, thrown) };
            Some(false)
        }
    }
}

/// Which static values to list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::embedding) enum Listing {
    Enumerable,
    All,
}

/// What the classes of an instance list: getPropertyNames results and the
/// static values which `listing` asks for.
pub(in crate::embedding) fn class_names(
    ctx: &OpaqueJSContext,
    object: usize,
    listing: Listing,
) -> Option<Vec<Arc<[u16]>>> {
    let chain = ctx.class_chain(object)?;
    let mut names: Vec<Arc<[u16]>> = Vec::new();
    for class in chain.iter() {
        if let Some(callback) = class.spec.get_property_names {
            let mut listed = super::enumerate(ctx.context_token(), vec![(object, callback)])?;
            names.extend(listed.remove(&object).unwrap_or_default());
        }
        names.extend(
            class
                .spec
                .static_values
                .iter()
                .filter(|v| {
                    v.get.is_some() && (listing == Listing::All || v.attributes & DONT_ENUM == 0)
                })
                .map(|v| Arc::from(&*v.name)),
        );
        if !class.automatic_prototype {
            names.extend(
                class
                    .spec
                    .static_functions
                    .iter()
                    .filter(|f| {
                        f.callback.is_some()
                            && (listing == Listing::All || f.attributes & DONT_ENUM == 0)
                    })
                    .map(|f| Arc::from(&*f.name)),
            );
        }
    }
    let mut seen = std::collections::HashSet::new();
    names.retain(|name| seen.insert(name.clone()));
    Some(names)
}

fn completed(result: Evaluated) -> Result<usize, Failure> {
    match result {
        Evaluated::Normal(value) => Ok(value),
        Evaluated::Thrown(_) | Evaluated::Discarded => Err(Failure::Execution),
    }
}

/// The per-context C function or object for one hook, made on first use.
fn cached(ctx: &Arc<OpaqueJSContext>, hook: ClassHook) -> Result<usize, Failure> {
    if let Some(token) = ctx.cached_class_hook(hook) {
        return Ok(token);
    }
    let token = match hook {
        ClassHook::Handler => {
            let source: Vec<u16> = HANDLER.encode_utf16().collect();
            // The label hides the trap frames from error stacks.
            let origin = SourceOrigin {
                url: Some("\0class".into()),
                first_line: 1,
            };
            let factory = completed(ctx.evaluate_with_receiver(&source, 0, origin, true)?)?;
            let dispatch = cached(ctx, ClassHook::Dispatch)?;
            let receiver = ctx.global_object().ok_or(Failure::Execution)?;
            completed(ctx.call_script(factory, receiver, vec![dispatch], true)?)?
        }
        // A leading NUL keeps these two out of error stacks.
        ClassHook::Peer(_) | ClassHook::PeerCall(_) => return Err(Failure::Unsupported),
        ClassHook::Dispatch => ctx.make_class_hook("\0classProperty", hook)?,
        ClassHook::HasInstance => ctx.make_class_hook("\0[Symbol.hasInstance]", hook)?,
        ClassHook::ToPrimitive => ctx.make_class_hook("[Symbol.toPrimitive]", hook)?,
    };
    ctx.cache_class_hook(hook, token)?;
    Ok(token)
}

/// Make what scripts will need of a class before an instance can reach them:
/// realm import runs where no script can be evaluated.
pub(super) fn prepare(ctx: &Arc<OpaqueJSContext>, chain: &ClassChain) -> Result<(), Failure> {
    if hooked(chain) {
        cached(ctx, ClassHook::Handler)?;
    }
    // Without the callback an instance answers `instanceof` with false.
    cached(ctx, ClassHook::HasInstance)?;
    if chain.iter().any(|c| c.spec.convert_to_type.is_some()) {
        cached(ctx, ClassHook::ToPrimitive)?;
    }
    Ok(())
}

/// Give a new context's global object a class, then run its initialize
/// callbacks, base class first.
pub(super) fn install_global(ctx: &Arc<OpaqueJSContext>, chain: &ClassChain) -> Option<()> {
    prepare(ctx, chain).ok()?;
    cached(ctx, ClassHook::Handler).ok()?;
    let object = ctx.install_class_global(chain).ok()?;
    ctx.register_class_finalizer(object, chain);
    let context = ptr::without_provenance(ctx.context_token());
    for initialize in chain.iter().rev().filter_map(|c| c.spec.initialize) {
        // SAFETY: The class creator guarantees live C functions. The context
        // and its global object are live, and no lock is held.
        unsafe { initialize(context, handle(object)) };
    }
    Some(())
}

/// Make an instance and run its initialize callbacks, base class first.
pub(super) fn instantiate(
    ctx: &Arc<OpaqueJSContext>,
    class: usize,
    data: *mut c_void,
) -> Option<usize> {
    let object = ctx.make_class_object(class, data)?;
    prepare(ctx, &ctx.class_chain(object)?).ok()?;
    let context = ptr::without_provenance(ctx.context_token());
    for initialize in ctx.initializers(object) {
        // SAFETY: The class creator guarantees live C functions. The context
        // and the new object are live, and no lock is held.
        unsafe { initialize(context, handle(object)) };
    }
    Some(object)
}

/// Run the class's hasInstance callback, if it has one.
pub(super) fn has_instance(
    ctx: &OpaqueJSContext,
    context: JSContextRef,
    constructor: usize,
    value: usize,
) -> Option<Thrown<bool>> {
    let chain = ctx.class_chain(constructor)?;
    let test = chain.iter().find_map(|c| c.spec.has_instance)?;
    let value = ptr::without_provenance(value);
    Some((|| {
        Ok(throwing!(thrown => {
            // SAFETY: JSClassCreate requires callbacks to stay callable while
            // instances live. All handles are live tokens.
            unsafe { test(context, handle(constructor), value, &mut thrown) }
        }))
    })())
}

/// The value a C conversion continues from: the convertToType result of an
/// instance that answers this hint, otherwise the value itself.
pub(super) fn converted(
    ctx: &OpaqueJSContext,
    context: JSContextRef,
    value: usize,
    hint: c_int,
) -> Thrown<usize> {
    Ok(convert(ctx, context, value, hint)?.unwrap_or(value))
}

/// The convertToType result for a hint, if the chain has one that answers.
pub(super) fn convert(
    ctx: &OpaqueJSContext,
    context: JSContextRef,
    object: usize,
    hint: c_int,
) -> Thrown<Option<usize>> {
    let Some(chain) = ctx.class_chain(object) else {
        return Ok(None);
    };
    for class in chain.iter() {
        let Some(convert) = class.spec.convert_to_type else {
            continue;
        };
        let value = throwing!(thrown => {
            // SAFETY: JSClassCreate requires callbacks to stay callable while
            // instances live. All handles are live tokens.
            unsafe { convert(context, handle(object), hint, &mut thrown) }
        });
        if !value.is_null() {
            return Ok(Some(value.addr()));
        }
    }
    Ok(None)
}

pub(super) const STRING_HINT: c_int = 4;
pub(super) const NUMBER_HINT: c_int = 3;

struct Call<'a> {
    ctx: &'a Arc<OpaqueJSContext>,
    context: JSContextRef,
    function: usize,
    this: usize,
    args: &'a [JSValueRef],
}

impl Call<'_> {
    fn made(&self, value: Result<usize, Failure>) -> Thrown<usize> {
        value.map_err(|failure| self.ctx.exception(failure))
    }

    fn boolean(&self, value: bool) -> Thrown<usize> {
        self.allocate(Value::Boolean(value))
    }

    fn allocate(&self, value: Value) -> Thrown<usize> {
        self.made(self.ctx.allocate(value).ok_or(Failure::Execution))
    }

    fn string_argument(&self, index: usize) -> Option<Arc<[u16]>> {
        let value = self.ctx.decode(self.args.get(index)?.addr())?;
        value.text().ok().map(|units| Arc::from(&*units))
    }

    fn forwarded(&self, token: usize) -> Thrown<usize> {
        self.ctx
            .bind_peer(token)
            .map_err(|e| self.ctx.exception(e))?;
        Ok(token)
    }

    fn peer_call(&self, id: usize) -> Thrown<usize> {
        let realm = self
            .ctx
            .realm_of(id)
            .ok_or_else(|| self.ctx.exception(Failure::Unsupported))?;
        let args: Vec<_> = self.args.iter().map(|arg| arg.addr()).collect();
        let result = realm
            .call_script(id, self.this, args, true)
            .map_err(|e| self.ctx.exception(e))?;
        match result {
            Evaluated::Normal(token) => self.forwarded(token),
            Evaluated::Thrown(token) => Err(self.forwarded(token)?),
            Evaluated::Discarded => Err(self.ctx.exception(Failure::Execution)),
        }
    }

    fn peer(&self, id: usize) -> Thrown<usize> {
        let fail = || self.ctx.exception(Failure::Unsupported);
        let op = self.args.first().ok_or_else(fail)?.addr();
        let key = self.args.get(1).ok_or_else(fail)?.addr();
        match self.ctx.to_uint64(op).map_err(|e| self.ctx.exception(e))? as u32 {
            GET => self.forwarded(self.made(self.ctx.get_for_key(id, key))?),
            SET => {
                let value = self.args.get(2).ok_or_else(fail)?.addr();
                self.ctx
                    .set_for_key(id, key, value, 0)
                    .map_err(|e| self.ctx.exception(e))?;
                self.boolean(true)
            }
            HAS => self.boolean(
                self.ctx
                    .has_for_key(id, key)
                    .map_err(|e| self.ctx.exception(e))?,
            ),
            DELETE => self.boolean(
                self.ctx
                    .delete_for_key(id, key)
                    .map_err(|e| self.ctx.exception(e))?,
            ),
            _ => Err(fail()),
        }
    }

    fn dispatch(&self) -> Thrown<usize> {
        let fail = || self.ctx.exception(Failure::Unsupported);
        let operation = self
            .args
            .first()
            .and_then(|a| self.ctx.to_uint64(a.addr()).ok())
            .ok_or_else(fail)?;
        let target = self.args.get(1).ok_or_else(fail)?.addr();
        let id = self.ctx.proxied_instance(target);
        if operation == u64::from(GLOBAL) {
            let global = self
                .ctx
                .global_object()
                .is_some_and(|global| global != id && self.ctx.stands_for(global, id));
            return self.allocate(Value::Boolean(global));
        }
        if operation == u64::from(KEYS) {
            let names = class_names(self.ctx, id, Listing::All).ok_or_else(fail)?;
            let mut items = Vec::with_capacity(names.len());
            for name in names {
                items.push(self.allocate(Value::String(name))?);
            }
            return self.made(self.ctx.make_object(Some(&items)));
        }
        let name = self.string_argument(2).ok_or_else(fail)?;
        if operation == u64::from(HOLD) {
            let value = self.args.get(3).ok_or_else(fail)?.addr();
            let flag = |index: usize| {
                self.args
                    .get(index)
                    .and_then(|a| self.ctx.decode(a.addr()))
                    .is_some_and(|v| matches!(v, Value::Boolean(true)))
            };
            self.ctx
                .hold_class_property(id, name, value, (flag(4), flag(5)))
                .map_err(|_| fail())?;
            return self.boolean(true);
        }
        let miss = self.function;
        // A global object's class may change no property operation.
        let Some(instance) = Instance::of(self.ctx, self.context, id) else {
            return Ok(miss);
        };
        match u32::try_from(operation).map_err(|_| fail())? {
            GET => Ok(instance.get(&name)?.unwrap_or(miss)),
            SET => {
                let value = self.args.get(3).ok_or_else(fail)?.addr();
                // A write to an inheriting object is an ordinary one.
                if self
                    .args
                    .get(4)
                    .is_none_or(|r| !self.ctx.stands_for(r.addr(), id))
                {
                    return Ok(miss);
                }
                match instance.set(&name, value)? {
                    Written::Taken => self.boolean(true),
                    Written::Refused => self.allocate(Value::Number(0.0)),
                    Written::Ordinary => Ok(miss),
                }
            }
            HAS => {
                if instance.has(&name)? {
                    self.boolean(true)
                } else {
                    Ok(miss)
                }
            }
            DELETE => match instance.delete(&name)? {
                Some(deleted) => self.boolean(deleted),
                None => Ok(miss),
            },
            DESCRIBE => {
                let found = instance.describe(&name)?;
                // A for-in over a proxy lists what the class claims, whatever
                // the attributes of a property the object holds there.
                if matches!(found, Some(Found::Value(_) | Found::Claimed)) {
                    self.ctx
                        .note_class_claimed(id, name.clone())
                        .map_err(|_| fail())?;
                }
                Ok(match found {
                    Some(Found::Value(value)) => value,
                    Some(_) => target,
                    None => miss,
                })
            }
            _ => Err(fail()),
        }
    }

    fn has_instance(&self) -> Thrown<usize> {
        let value = self.args.first().map_or(0, |a| a.addr());
        let answer = has_instance(self.ctx, self.context, self.this, value);
        self.boolean(answer.unwrap_or(Ok(false))?)
    }

    fn to_primitive(&self) -> Thrown<usize> {
        // The global object is not an instance that converts itself.
        if self.ctx.class_chain(self.this).is_none() || self.ctx.is_global(self.this) {
            let message =
                "JSCallbackObject[Symbol.toPrimitive] method called on incompatible |this| value.";
            let error = self.ctx.make_type_error(message);
            return Err(error.unwrap_or_else(|failure| self.ctx.exception(failure)));
        }
        let string: Vec<u16> = "string".encode_utf16().collect();
        let hint = if self.string_argument(0).is_some_and(|h| *h == *string) {
            STRING_HINT
        } else {
            NUMBER_HINT
        };
        if let Some(value) = convert(self.ctx, self.context, self.this, hint)? {
            return Ok(value);
        }
        // No conversion answered. An instance's ordinary primitive is its
        // class string.
        let name = self
            .ctx
            .class_chain(self.this)
            .and_then(|chain| chain.first().map(|c| c.spec.name.clone()))
            .filter(|name| !name.is_empty());
        let text: Vec<u16> = "[object "
            .encode_utf16()
            .chain(name.map_or_else(
                || "CallbackObject".encode_utf16().collect(),
                |name| name.into_vec(),
            ))
            .chain("]".encode_utf16())
            .collect();
        self.allocate(Value::String(text.into()))
    }
}

/// Run one hook function. A throw is written to `exception`.
pub(in crate::embedding) fn class_hook(
    ctx: &Arc<OpaqueJSContext>,
    hook: ClassHook,
    function: usize,
    this: usize,
    args: &[JSValueRef],
    exception: &mut JSValueRef,
) -> JSValueRef {
    let call = Call {
        ctx,
        context: ptr::without_provenance(ctx.context_token()),
        function,
        this,
        args,
    };
    let result = match hook {
        ClassHook::Dispatch => call.dispatch(),
        ClassHook::Peer(id) => call.peer(id),
        ClassHook::PeerCall(id) => call.peer_call(id),
        ClassHook::HasInstance => call.has_instance(),
        ClassHook::ToPrimitive => call.to_primitive(),
        ClassHook::Handler => Err(ctx.exception(Failure::Unsupported)),
    };
    match result {
        Ok(value) => ptr::without_provenance(value),
        Err(thrown) => {
            *exception = ptr::without_provenance(thrown);
            ptr::null()
        }
    }
}
