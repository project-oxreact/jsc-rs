// SPDX-License-Identifier: BSD-3-Clause
//! Live arrays through the exported C ABI, including pointer lifetime.
#![allow(unsafe_code)]
use jsc_rs::{api_string::*, embedding::*};
use std::ptr::{null, null_mut};

fn eval(c: JSContextRef, source: &str) -> JSObjectRef {
    let text: Vec<_> = source.encode_utf16().collect();
    let mut ex = null();
    // SAFETY: The string copies the live UTF-16 input. The context stays
    // live throughout each test and ex is a separate writable slot.
    unsafe {
        let script = JSStringCreateWithCharacters(text.as_ptr(), text.len());
        let result = JSEvaluateScript(c, script, null_mut(), null_mut(), 1, &mut ex);
        JSStringRelease(script);
        assert!(!result.is_null() && ex.is_null(), "{source}");
        result.cast_mut()
    }
}

fn number(c: JSContextRef, value: JSValueRef) -> f64 {
    // SAFETY: All operands are immediate numbers or live group tokens.
    unsafe { JSValueToNumber(c, value, null_mut()) }
}

fn install(c: JSContextRef, name: &str, value: JSValueRef) {
    let text: Vec<_> = name.encode_utf16().collect();
    let mut ex = null();
    // SAFETY: The name and group handles are live, ex is disjoint.
    unsafe {
        let key = JSStringCreateWithCharacters(text.as_ptr(), text.len());
        JSObjectSetProperty(c, JSContextGetGlobalObject(c), key, value, 0, &mut ex);
        JSStringRelease(key);
    }
    assert!(ex.is_null(), "{name}");
}

#[test]
fn overlapping_views_and_c_pointer_share_the_vm_allocation() {
    let c = JSGlobalContextCreate(null_mut());
    let a = eval(c, "var a=new Uint8Array([3,4,5,6,7,8]); a");
    let b = eval(c, "var b=new Uint16Array(a.buffer,2,2); b");
    let parent = JSObjectGetTypedArrayBuffer(c, a, null_mut());
    assert_eq!(parent, JSObjectGetTypedArrayBuffer(c, b, null_mut()));
    assert_eq!(parent, eval(c, "b.buffer"));
    assert_eq!(a, eval(c, "a"));
    assert_eq!(JSObjectGetTypedArrayByteOffset(c, b, null_mut()), 2);
    assert_eq!(JSObjectGetTypedArrayByteLength(c, b, null_mut()), 4);
    assert_eq!(JSObjectGetArrayBufferByteLength(c, parent, null_mut()), 6);
    let mut ex = null();
    // SAFETY: Global bindings root both views. Each pointer is used only
    // before the next API call, within the six initialized bytes.
    unsafe {
        JSObjectSetPropertyAtIndex(c, a, 0, JSValueMakeNumber(c, 77.), &mut ex);
        assert!(ex.is_null());
        assert_eq!(number(c, eval(c, "a[0]")), 77.);
        eval(c, "a[1]=88");
        assert_eq!(number(c, JSObjectGetPropertyAtIndex(c, a, 1, &mut ex)), 88.);
        let bytes = JSObjectGetTypedArrayBytesPtr(c, b, &mut ex).cast::<u8>();
        assert!(!bytes.is_null());
        assert_eq!(*bytes, 77);
        *bytes.add(2) = 19;
        assert_eq!(
            number(c, eval(c, "b[0]")),
            u16::from_ne_bytes([19, 6]) as f64
        );
        eval(c, "new DataView(a.buffer).setUint8(3,91)");
        assert_eq!(
            *JSObjectGetArrayBufferBytesPtr(c, parent, &mut ex)
                .cast::<u8>()
                .add(3),
            91
        );
        let alias = JSObjectMakeTypedArrayWithArrayBufferAndOffset(
            c,
            JSTypedArrayType(3),
            parent,
            2,
            3,
            &mut ex,
        );
        assert!(!alias.is_null() && ex.is_null());
        install(c, "alias", alias);
        assert_eq!(eval(c, "alias"), alias);
        eval(c, "alias[0]=49");
        assert_eq!(number(c, JSObjectGetPropertyAtIndex(c, a, 2, &mut ex)), 49.);
        assert!(
            JSObjectMakeTypedArrayWithArrayBufferAndOffset(
                c,
                JSTypedArrayType(5),
                parent,
                1,
                1,
                &mut ex
            )
            .is_null()
        );
        assert!(!ex.is_null());
        JSGarbageCollect(c);
        assert_eq!(eval(c, "alias.buffer"), parent);
        assert_eq!(number(c, eval(c, "a.buffer.transfer(); a.length")), 6.);
        JSGlobalContextRelease(c);
    }
}

#[test]
fn fixed_and_tracking_ranges_recover_then_detach() {
    let c = JSGlobalContextCreate(null_mut());
    let b = eval(c, "var b=new ArrayBuffer(8,{maxByteLength:16}); b");
    let v = eval(c, "var v=new Uint16Array(b,2,2); v");
    let t = eval(c, "var t=new Uint8Array(b,2); t");
    // SAFETY: All handles are live until release. No byte pointer is
    // requested before transfer, so the backing remains detachable.
    unsafe {
        let a = JSObjectMakeTypedArrayWithArrayBuffer(c, JSTypedArrayType(3), b, null_mut());
        assert!(!a.is_null());
        JSValueProtect(c, a);
        eval(c, "v[0]=255; b.resize(3)");
        assert_eq!(JSObjectGetTypedArrayLength(c, v, null_mut()), 0);
        assert_eq!(JSObjectGetTypedArrayByteOffset(c, v, null_mut()), 0);
        assert_eq!(JSObjectGetTypedArrayLength(c, t, null_mut()), 1);
        assert_eq!(JSObjectGetTypedArrayLength(c, a, null_mut()), 3);
        eval(c, "b.resize(12)");
        assert_eq!(JSObjectGetTypedArrayLength(c, v, null_mut()), 2);
        assert_eq!(JSObjectGetTypedArrayByteOffset(c, v, null_mut()), 2);
        assert_eq!(JSObjectGetTypedArrayLength(c, t, null_mut()), 10);
        assert_eq!(JSObjectGetTypedArrayLength(c, a, null_mut()), 12);
        assert_eq!(
            number(c, JSObjectGetPropertyAtIndex(c, a, 11, null_mut())),
            0.
        );
        eval(c, "var moved=b.transfer(); moved");
        assert_eq!(JSObjectGetArrayBufferByteLength(c, b, null_mut()), 0);
        for view in [a, t, v] {
            assert_eq!(JSObjectGetTypedArrayLength(c, view, null_mut()), 0);
            assert_eq!(JSObjectGetTypedArrayBuffer(c, view, null_mut()), b);
            assert!(JSObjectGetTypedArrayBytesPtr(c, view, null_mut()).is_null());
        }
        let mut ex = null();
        assert!(
            JSObjectMakeTypedArrayWithArrayBuffer(c, JSTypedArrayType(3), b, &mut ex).is_null()
        );
        assert!(!ex.is_null());
        JSValueUnprotect(c, a);
        JSGlobalContextRelease(c);
    }
}

#[test]
fn peer_vm_retains_the_backing_and_original_tokens() {
    let a = JSGlobalContextCreate(null_mut());
    let b = JSGlobalContextCreateInGroup(JSContextGetGroup(a), null_mut());
    let v = eval(a, "var v=new Uint8Array([7,2,3]); v");
    let buffer = JSObjectGetTypedArrayBuffer(a, v, null_mut());
    install(b, "foreign", v);
    install(b, "backing", buffer);
    assert_eq!(eval(b, "foreign"), v);
    assert_eq!(eval(b, "foreign.buffer"), buffer);
    assert_eq!(
        number(
            b,
            eval(
                b,
                "var other=new Uint8Array(backing,1); other[0]=55; foreign[1]"
            )
        ),
        55.
    );
    assert_eq!(number(a, eval(a, "v[1]")), 55.);
    eval(a, "v[2]=31; v=null");
    JSGarbageCollect(a);
    JSGarbageCollect(b);
    assert_eq!(number(b, eval(b, "other[1]")), 31.);
    assert_eq!(eval(b, "other.buffer"), buffer);
    // SAFETY: Both globals share a group. The peer remains live for
    // accesses through the original handle, which is rooted by foreign.
    unsafe {
        JSGlobalContextRelease(a);
        JSObjectSetPropertyAtIndex(b, v, 0, JSValueMakeNumber(b, 11.), null_mut());
        assert_eq!(number(b, eval(b, "foreign[0]")), 11.);
        JSGlobalContextRelease(b);
    }
}

#[test]
fn external_storage_survives_gc_and_releases_once() {
    use std::{
        ffi::c_void,
        sync::atomic::{AtomicUsize, Ordering},
    };
    static RELEASES: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn release(bytes: *mut c_void, context: *mut c_void) {
        // SAFETY: Only this callback takes back ownership of the Box.
        let data = unsafe { Box::from_raw(context.cast::<[u8; 6]>()) };
        let correct =
            bytes == context.cast::<u8>().wrapping_add(1).cast() && *data == [1, 2, 42, 77, 5, 6];
        RELEASES.fetch_add(if correct { 1 } else { 100 }, Ordering::SeqCst);
    }
    let c = JSGlobalContextCreate(null_mut());
    let owner = Box::into_raw(Box::new([1u8, 2, 3, 4, 5, 6]));
    let bytes = owner.cast::<u8>().wrapping_add(1);
    // SAFETY: Four initialized bytes inside the Box stay live until
    // release. Direct reads and writes are sequenced between API calls.
    unsafe {
        let v = JSObjectMakeTypedArrayWithBytesNoCopy(
            c,
            JSTypedArrayType(3),
            bytes.cast(),
            4,
            Some(release),
            owner.cast(),
            null_mut(),
        );
        assert!(!v.is_null());
        install(c, "external", v);
        eval(
            c,
            "var keep=new Uint8Array(external.buffer,1,2); external=null",
        );
        JSGarbageCollect(c);
        assert_eq!(RELEASES.load(Ordering::SeqCst), 0);
        *bytes.add(1) = 42;
        assert_eq!(number(c, eval(c, "keep[1]=77; keep[0]")), 42.);
        assert_eq!(*bytes.add(2), 77);
        assert_eq!(
            JSObjectGetTypedArrayBytesPtr(c, eval(c, "keep"), null_mut()),
            bytes.cast()
        );
        eval(c, "keep=null");
        JSGarbageCollect(c);
        JSGarbageCollect(c);
        assert_eq!(RELEASES.load(Ordering::SeqCst), 1);
        JSGlobalContextRelease(c);
    }
    assert_eq!(RELEASES.load(Ordering::SeqCst), 1);
}

#[test]
fn data_view_and_out_of_bounds_peer_restore_their_original_ranges() {
    let c = JSGlobalContextCreate(null_mut());
    let peer = JSGlobalContextCreateInGroup(JSContextGetGroup(c), null_mut());
    let b = eval(c, "var b=new ArrayBuffer(8,{maxByteLength:12}); b");
    let dv = eval(c, "var dv=new DataView(b,2,4); dv");
    let v = eval(c, "var v=new Uint8Array(b,3,2); v");
    assert_eq!(
        JSValueGetTypedArrayType(c, dv, null_mut()),
        JSTypedArrayType::NONE
    );
    assert_eq!(JSObjectGetTypedArrayBuffer(c, dv, null_mut()), b);
    assert_eq!(JSObjectGetTypedArrayLength(c, dv, null_mut()), 4);
    assert_eq!(JSObjectGetTypedArrayByteOffset(c, dv, null_mut()), 2);
    eval(c, "b.resize(1)");
    assert_eq!(JSObjectGetTypedArrayByteLength(c, dv, null_mut()), 0);
    install(peer, "view", dv);
    install(peer, "arr", v);
    assert_eq!(number(peer, eval(peer, "arr.length")), 0.);
    eval(c, "b.resize(10)");
    eval(peer, "view.setUint8(1,72)");
    assert_eq!(number(peer, eval(peer, "arr[0]")), 72.);
    assert_eq!(number(c, eval(c, "v[0]")), 72.);
    assert_eq!(eval(peer, "view.buffer"), b);
    // SAFETY: Both handles are explicitly owned through these releases.
    unsafe {
        JSGlobalContextRelease(c);
        JSGlobalContextRelease(peer);
    }
}
