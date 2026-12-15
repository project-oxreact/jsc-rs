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

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_class_inheritance_and_descriptors() {
    parity2_03_support::compare("tests/parity2_03/inherit.c", 1198);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_c_constructors() {
    parity2_03_support::compare("tests/parity2_03/construct.c", 300);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_global_classes() {
    parity2_03_support::compare("tests/parity2_03/global.c", 196);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_callback_exceptions() {
    parity2_03_support::compare("tests/parity2_03/exceptions.c", 156);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_protection_and_finalization() {
    parity2_03_support::compare("tests/parity2_03/lifetime.c", 24);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_class_regressions() {
    parity2_03_support::compare("tests/parity2_03/class_gaps.c", 8);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_callback_stacks() {
    parity2_03_support::compare("tests/parity2_03/stacks.c", 19);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_inheritance_from_c() {
    parity2_03_support::compare("tests/parity2_03/chain.c", 185);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_static_function_semantics() {
    parity2_03_support::compare("tests/parity2_03/statics.c", 1600);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_static_value_semantics() {
    parity2_03_support::compare("tests/parity2_03/values.c", 1100);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_static_member_order_and_receivers() {
    parity2_03_support::compare("tests/parity2_03/members.c", 140);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_replaced_static_functions() {
    parity2_03_support::compare("tests/parity2_03/replaced_static.c", 13);
    parity2_03_support::compare("tests/parity2_03/accessor_statics.c", 2750);
    parity2_03_support::compare("tests/parity2_03/static_traps.c", 40);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_static_functions_without_callbacks() {
    parity2_03_support::compare("tests/parity2_03/null_statics.c", 700);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_static_member_listings() {
    parity2_03_support::compare("tests/parity2_03/listing.c", 236);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_global_class_intercepts_warmed_host_call() {
    parity2_03_support::compare("tests/parity2_03/global_forward.c", 3);
}
