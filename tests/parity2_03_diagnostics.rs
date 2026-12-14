// SPDX-License-Identifier: BSD-3-Clause
//! `line`, `column`, `sourceURL` and `stack` of errors seen through the C API,
//! compared with pinned native JSC.

mod parity2_03_support;

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_source_positions() {
    parity2_03_support::compare("tests/parity2_03/diagnostics.c", 55);
}

#[test]
#[ignore = "requires WEBKIT_RELEASE headers and libJavaScriptCore, cc and timeout"]
fn native_url_and_line_metadata() {
    parity2_03_support::compare("tests/parity2_03/positions.c", 527);
}
