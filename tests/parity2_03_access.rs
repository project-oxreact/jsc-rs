// SPDX-License-Identifier: BSD-3-Clause
//! C access to typed arrays and errors, compared with pinned native JSC.
//! `access.c gaps` prints the cases which still differ.

mod parity2_03_support;

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_typed_array_and_error_access() {
    parity2_03_support::compare("tests/parity2_03/access.c", 106);
}
