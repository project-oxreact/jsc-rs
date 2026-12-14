// SPDX-License-Identifier: BSD-3-Clause
//! JSClassDefinition behavior, compared with pinned native JSC.

mod parity2_03_support;

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_class_lifecycle() {
    parity2_03_support::compare("tests/parity2_03/lifecycle.c", 11);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_class_definitions() {
    parity2_03_support::compare("tests/parity2_03/classes.c", 120);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_class_fields() {
    parity2_03_support::compare("tests/parity2_03/fields.c", 176);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_class_reflection() {
    parity2_03_support::compare("tests/parity2_03/reflection.c", 495);
}
