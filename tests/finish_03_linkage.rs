// SPDX-License-Identifier: BSD-3-Clause
//! Every name declared by the pinned public headers, checked two ways. The
//! table is the headers' signatures written in Rust: each export must coerce
//! to it, so a changed argument or result fails to compile. The ignored test
//! keeps the table complete and links a separate C client for each name.
// The table mirrors C argument lists.
#![allow(clippy::type_complexity, non_snake_case)]

use jsc_rs::api_string::*;
use jsc_rs::embedding::*;
use std::collections::BTreeSet;
use std::ffi::{c_char, c_int, c_uint, c_void};
use std::path::{Path, PathBuf};
use std::process::Command;

// The header typedefs, spelled out so the library's own aliases are checked.
type JSChar = u16;
type JSPropertyAttributes = c_uint;
type JSTypedArrayBytesDeallocator = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;
type JSObjectCallAsFunctionCallback = Option<
    unsafe extern "C" fn(
        JSContextRef,
        JSObjectRef,
        JSObjectRef,
        usize,
        *const JSValueRef,
        *mut JSValueRef,
    ) -> JSValueRef,
>;
type JSObjectCallAsConstructorCallback = Option<
    unsafe extern "C" fn(
        JSContextRef,
        JSObjectRef,
        usize,
        *const JSValueRef,
        *mut JSValueRef,
    ) -> JSObjectRef,
>;

macro_rules! signatures {
    ($($name:ident: fn($($argument:ty),*) $(-> $result:ty)?;)*) => {
        const FUNCTIONS: &[&str] = &[$(stringify!($name)),*];
        $(const _: unsafe extern "C" fn($($argument),*) $(-> $result)? = $name;)*
    };
}

signatures! {
    JSEvaluateScript: fn(JSContextRef, JSStringRef, JSObjectRef, JSStringRef, c_int, *mut JSValueRef) -> JSValueRef;
    JSCheckScriptSyntax: fn(JSContextRef, JSStringRef, JSStringRef, c_int, *mut JSValueRef) -> bool;
    JSGarbageCollect: fn(JSContextRef);
    JSValueGetType: fn(JSContextRef, JSValueRef) -> JSType;
    JSValueIsUndefined: fn(JSContextRef, JSValueRef) -> bool;
    JSValueIsNull: fn(JSContextRef, JSValueRef) -> bool;
    JSValueIsBoolean: fn(JSContextRef, JSValueRef) -> bool;
    JSValueIsNumber: fn(JSContextRef, JSValueRef) -> bool;
    JSValueIsString: fn(JSContextRef, JSValueRef) -> bool;
    JSValueIsSymbol: fn(JSContextRef, JSValueRef) -> bool;
    JSValueIsBigInt: fn(JSContextRef, JSValueRef) -> bool;
    JSValueIsObject: fn(JSContextRef, JSValueRef) -> bool;
    JSValueIsObjectOfClass: fn(JSContextRef, JSValueRef, JSClassRef) -> bool;
    JSValueIsArray: fn(JSContextRef, JSValueRef) -> bool;
    JSValueIsDate: fn(JSContextRef, JSValueRef) -> bool;
    JSValueGetTypedArrayType: fn(JSContextRef, JSValueRef, *mut JSValueRef) -> JSTypedArrayType;
    JSValueIsEqual: fn(JSContextRef, JSValueRef, JSValueRef, *mut JSValueRef) -> bool;
    JSValueIsStrictEqual: fn(JSContextRef, JSValueRef, JSValueRef) -> bool;
    JSValueIsInstanceOfConstructor: fn(JSContextRef, JSValueRef, JSObjectRef, *mut JSValueRef) -> bool;
    JSValueCompare: fn(JSContextRef, JSValueRef, JSValueRef, *mut JSValueRef) -> JSRelationCondition;
    JSValueCompareInt64: fn(JSContextRef, JSValueRef, i64, *mut JSValueRef) -> JSRelationCondition;
    JSValueCompareUInt64: fn(JSContextRef, JSValueRef, u64, *mut JSValueRef) -> JSRelationCondition;
    JSValueCompareDouble: fn(JSContextRef, JSValueRef, f64, *mut JSValueRef) -> JSRelationCondition;
    JSValueMakeUndefined: fn(JSContextRef) -> JSValueRef;
    JSValueMakeNull: fn(JSContextRef) -> JSValueRef;
    JSValueMakeBoolean: fn(JSContextRef, bool) -> JSValueRef;
    JSValueMakeNumber: fn(JSContextRef, f64) -> JSValueRef;
    JSValueMakeString: fn(JSContextRef, JSStringRef) -> JSValueRef;
    JSValueMakeSymbol: fn(JSContextRef, JSStringRef) -> JSValueRef;
    JSBigIntCreateWithDouble: fn(JSContextRef, f64, *mut JSValueRef) -> JSValueRef;
    JSBigIntCreateWithInt64: fn(JSContextRef, i64, *mut JSValueRef) -> JSValueRef;
    JSBigIntCreateWithUInt64: fn(JSContextRef, u64, *mut JSValueRef) -> JSValueRef;
    JSBigIntCreateWithString: fn(JSContextRef, JSStringRef, *mut JSValueRef) -> JSValueRef;
    JSValueMakeFromJSONString: fn(JSContextRef, JSStringRef) -> JSValueRef;
    JSValueCreateJSONString: fn(JSContextRef, JSValueRef, c_uint, *mut JSValueRef) -> JSStringRef;
    JSValueToBoolean: fn(JSContextRef, JSValueRef) -> bool;
    JSValueToNumber: fn(JSContextRef, JSValueRef, *mut JSValueRef) -> f64;
    JSValueToInt32: fn(JSContextRef, JSValueRef, *mut JSValueRef) -> i32;
    JSValueToUInt32: fn(JSContextRef, JSValueRef, *mut JSValueRef) -> u32;
    JSValueToInt64: fn(JSContextRef, JSValueRef, *mut JSValueRef) -> i64;
    JSValueToUInt64: fn(JSContextRef, JSValueRef, *mut JSValueRef) -> u64;
    JSValueToStringCopy: fn(JSContextRef, JSValueRef, *mut JSValueRef) -> JSStringRef;
    JSValueToObject: fn(JSContextRef, JSValueRef, *mut JSValueRef) -> JSObjectRef;
    JSValueProtect: fn(JSContextRef, JSValueRef);
    JSValueUnprotect: fn(JSContextRef, JSValueRef);
    JSClassCreate: fn(*const JSClassDefinition) -> JSClassRef;
    JSClassRetain: fn(JSClassRef) -> JSClassRef;
    JSClassRelease: fn(JSClassRef);
    JSObjectMake: fn(JSContextRef, JSClassRef, *mut c_void) -> JSObjectRef;
    JSObjectMakeFunctionWithCallback: fn(JSContextRef, JSStringRef, JSObjectCallAsFunctionCallback) -> JSObjectRef;
    JSObjectMakeConstructor: fn(JSContextRef, JSClassRef, JSObjectCallAsConstructorCallback) -> JSObjectRef;
    JSObjectMakeArray: fn(JSContextRef, usize, *const JSValueRef, *mut JSValueRef) -> JSObjectRef;
    JSObjectMakeDate: fn(JSContextRef, usize, *const JSValueRef, *mut JSValueRef) -> JSObjectRef;
    JSObjectMakeError: fn(JSContextRef, usize, *const JSValueRef, *mut JSValueRef) -> JSObjectRef;
    JSObjectMakeRegExp: fn(JSContextRef, usize, *const JSValueRef, *mut JSValueRef) -> JSObjectRef;
    JSObjectMakeDeferredPromise: fn(JSContextRef, *mut JSObjectRef, *mut JSObjectRef, *mut JSValueRef) -> JSObjectRef;
    JSObjectMakeFunction: fn(JSContextRef, JSStringRef, c_uint, *const JSStringRef, JSStringRef, JSStringRef, c_int, *mut JSValueRef) -> JSObjectRef;
    JSObjectGetPrototype: fn(JSContextRef, JSObjectRef) -> JSValueRef;
    JSObjectSetPrototype: fn(JSContextRef, JSObjectRef, JSValueRef);
    JSObjectHasProperty: fn(JSContextRef, JSObjectRef, JSStringRef) -> bool;
    JSObjectGetProperty: fn(JSContextRef, JSObjectRef, JSStringRef, *mut JSValueRef) -> JSValueRef;
    JSObjectSetProperty: fn(JSContextRef, JSObjectRef, JSStringRef, JSValueRef, JSPropertyAttributes, *mut JSValueRef);
    JSObjectDeleteProperty: fn(JSContextRef, JSObjectRef, JSStringRef, *mut JSValueRef) -> bool;
    JSObjectHasPropertyForKey: fn(JSContextRef, JSObjectRef, JSValueRef, *mut JSValueRef) -> bool;
    JSObjectGetPropertyForKey: fn(JSContextRef, JSObjectRef, JSValueRef, *mut JSValueRef) -> JSValueRef;
    JSObjectSetPropertyForKey: fn(JSContextRef, JSObjectRef, JSValueRef, JSValueRef, JSPropertyAttributes, *mut JSValueRef);
    JSObjectDeletePropertyForKey: fn(JSContextRef, JSObjectRef, JSValueRef, *mut JSValueRef) -> bool;
    JSObjectGetPropertyAtIndex: fn(JSContextRef, JSObjectRef, c_uint, *mut JSValueRef) -> JSValueRef;
    JSObjectSetPropertyAtIndex: fn(JSContextRef, JSObjectRef, c_uint, JSValueRef, *mut JSValueRef);
    JSObjectGetPrivate: fn(JSObjectRef) -> *mut c_void;
    JSObjectSetPrivate: fn(JSObjectRef, *mut c_void) -> bool;
    JSObjectIsFunction: fn(JSContextRef, JSObjectRef) -> bool;
    JSObjectCallAsFunction: fn(JSContextRef, JSObjectRef, JSObjectRef, usize, *const JSValueRef, *mut JSValueRef) -> JSValueRef;
    JSObjectIsConstructor: fn(JSContextRef, JSObjectRef) -> bool;
    JSObjectCallAsConstructor: fn(JSContextRef, JSObjectRef, usize, *const JSValueRef, *mut JSValueRef) -> JSObjectRef;
    JSObjectCopyPropertyNames: fn(JSContextRef, JSObjectRef) -> JSPropertyNameArrayRef;
    JSPropertyNameArrayRetain: fn(JSPropertyNameArrayRef) -> JSPropertyNameArrayRef;
    JSPropertyNameArrayRelease: fn(JSPropertyNameArrayRef);
    JSPropertyNameArrayGetCount: fn(JSPropertyNameArrayRef) -> usize;
    JSPropertyNameArrayGetNameAtIndex: fn(JSPropertyNameArrayRef, usize) -> JSStringRef;
    JSPropertyNameAccumulatorAddName: fn(JSPropertyNameAccumulatorRef, JSStringRef);
    JSContextGroupCreate: fn() -> JSContextGroupRef;
    JSContextGroupRetain: fn(JSContextGroupRef) -> JSContextGroupRef;
    JSContextGroupRelease: fn(JSContextGroupRef);
    JSGlobalContextCreate: fn(JSClassRef) -> JSGlobalContextRef;
    JSGlobalContextCreateInGroup: fn(JSContextGroupRef, JSClassRef) -> JSGlobalContextRef;
    JSGlobalContextRetain: fn(JSGlobalContextRef) -> JSGlobalContextRef;
    JSGlobalContextRelease: fn(JSGlobalContextRef);
    JSContextGetGlobalObject: fn(JSContextRef) -> JSObjectRef;
    JSContextGetGroup: fn(JSContextRef) -> JSContextGroupRef;
    JSContextGetGlobalContext: fn(JSContextRef) -> JSGlobalContextRef;
    JSGlobalContextCopyName: fn(JSGlobalContextRef) -> JSStringRef;
    JSGlobalContextSetName: fn(JSGlobalContextRef, JSStringRef);
    JSGlobalContextIsInspectable: fn(JSGlobalContextRef) -> bool;
    JSGlobalContextSetInspectable: fn(JSGlobalContextRef, bool);
    JSStringCreateWithCharacters: fn(*const JSChar, usize) -> JSStringRef;
    JSStringCreateWithUTF8CString: fn(*const c_char) -> JSStringRef;
    JSStringRetain: fn(JSStringRef) -> JSStringRef;
    JSStringRelease: fn(JSStringRef);
    JSStringGetLength: fn(JSStringRef) -> usize;
    JSStringGetCharactersPtr: fn(JSStringRef) -> *const JSChar;
    JSStringGetMaximumUTF8CStringSize: fn(JSStringRef) -> usize;
    JSStringGetUTF8CString: fn(JSStringRef, *mut c_char, usize) -> usize;
    JSStringIsEqual: fn(JSStringRef, JSStringRef) -> bool;
    JSStringIsEqualToUTF8CString: fn(JSStringRef, *const c_char) -> bool;
    JSObjectMakeTypedArray: fn(JSContextRef, JSTypedArrayType, usize, *mut JSValueRef) -> JSObjectRef;
    JSObjectMakeTypedArrayWithBytesNoCopy: fn(JSContextRef, JSTypedArrayType, *mut c_void, usize, JSTypedArrayBytesDeallocator, *mut c_void, *mut JSValueRef) -> JSObjectRef;
    JSObjectMakeTypedArrayWithArrayBuffer: fn(JSContextRef, JSTypedArrayType, JSObjectRef, *mut JSValueRef) -> JSObjectRef;
    JSObjectMakeTypedArrayWithArrayBufferAndOffset: fn(JSContextRef, JSTypedArrayType, JSObjectRef, usize, usize, *mut JSValueRef) -> JSObjectRef;
    JSObjectGetTypedArrayBytesPtr: fn(JSContextRef, JSObjectRef, *mut JSValueRef) -> *mut c_void;
    JSObjectGetTypedArrayLength: fn(JSContextRef, JSObjectRef, *mut JSValueRef) -> usize;
    JSObjectGetTypedArrayByteLength: fn(JSContextRef, JSObjectRef, *mut JSValueRef) -> usize;
    JSObjectGetTypedArrayByteOffset: fn(JSContextRef, JSObjectRef, *mut JSValueRef) -> usize;
    JSObjectGetTypedArrayBuffer: fn(JSContextRef, JSObjectRef, *mut JSValueRef) -> JSObjectRef;
    JSObjectMakeArrayBufferWithBytesNoCopy: fn(JSContextRef, *mut c_void, usize, JSTypedArrayBytesDeallocator, *mut c_void, *mut JSValueRef) -> JSObjectRef;
    JSObjectGetArrayBufferBytesPtr: fn(JSContextRef, JSObjectRef, *mut JSValueRef) -> *mut c_void;
    JSObjectGetArrayBufferByteLength: fn(JSContextRef, JSObjectRef, *mut JSValueRef) -> usize;
}

/// The only exported data object.
const DATA: &str = "kJSClassDefinitionEmpty";
const _: &JSClassDefinition = &kJSClassDefinitionEmpty;
const _: () = assert!(size_of::<JSClassDefinition>() == 16 * size_of::<usize>());

/// Names the preprocessed public headers mark for export.
fn declared(include: &Path) -> BTreeSet<String> {
    let source = Path::new(env!("CARGO_TARGET_TMPDIR")).join("linkage-headers.c");
    std::fs::write(&source, "#include <JavaScriptCore/JavaScript.h>\n").unwrap();
    let output = Command::new("timeout")
        .args(["30s", "cc", "-E", "-P", "-I"])
        .arg(include)
        .arg(&source)
        .output()
        .unwrap();
    assert!(output.status.success(), "preprocessing failed");
    let text = String::from_utf8(output.stdout).unwrap();
    text.split(r#"__attribute__((visibility("default")))"#)
        .skip(1)
        .map(|rest| {
            let declaration = rest.split(';').next().unwrap();
            let head = declaration.split('(').next().unwrap();
            head.split_whitespace().next_back().unwrap().to_owned()
        })
        .collect()
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers, cc and timeout"]
fn every_public_name_links_on_its_own() {
    let native = PathBuf::from(std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE"));
    let include = native.join("JavaScriptCore/Headers");
    let deps = std::env::current_exe().unwrap();
    let deps = deps.parent().unwrap();
    let library = [Some(deps), deps.parent()]
        .into_iter()
        .flatten()
        .find(|dir| dir.join("libjsc_rs.so").is_file())
        .expect("build the cdylib first");
    let names = declared(&include);
    let listed: BTreeSet<_> = FUNCTIONS
        .iter()
        .chain([&DATA])
        .map(|name| (*name).to_owned())
        .collect();
    assert_eq!(names, listed, "headers and signature table differ");

    let temporary = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let source = temporary.join("linkage.c");
    let mut missing = Vec::new();
    for name in &names {
        std::fs::write(
            &source,
            format!(
                "#include <JavaScriptCore/JavaScript.h>\n\
                 int main(void) {{ const void *volatile p = (const void *)&{name}; return !p; }}\n"
            ),
        )
        .unwrap();
        let output = Command::new("timeout")
            .args(["30s", "cc", "-std=c11", "-Wall", "-Wextra", "-Werror", "-I"])
            .arg(&include)
            .arg(&source)
            .arg("-L")
            .arg(library)
            .arg("-ljsc_rs")
            .arg("-o")
            .arg(temporary.join("linkage"))
            .output()
            .unwrap();
        if !output.status.success() {
            missing.push(format!(
                "{name}: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
