// SPDX-License-Identifier: BSD-3-Clause
//! C access to typed arrays and errors, compared with pinned native JSC.
//! Includes rejected C ranges and native constructor stack frames.

mod parity2_03_support;

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_typed_array_and_error_access() {
    parity2_03_support::compare("tests/parity2_03/access.c", 113);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_peer_and_long_string_lifetimes() {
    parity2_03_support::compare("tests/parity2_03/boundary.c", 4);
}
