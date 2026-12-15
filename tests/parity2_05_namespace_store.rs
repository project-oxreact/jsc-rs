// SPDX-License-Identifier: BSD-3-Clause
//! A store to a deferred module namespace must not evaluate the module.
//! `native.txt` is what the pinned shell printed for `main.js`.

use jsc_rs::modules::{self, Evaluation};
use std::collections::HashMap;

#[test]
fn refused_store_leaves_the_module_unevaluated() {
    let sources = HashMap::from([
        ("main", include_str!("parity2_05_namespace_store/main.js")),
        ("dep.js", include_str!("parity2_05_namespace_store/dep.js")),
    ]);
    let graph = modules::link("main", &sources).unwrap();
    let mut lines = String::new();
    let state = graph
        .compile_async()
        .unwrap()
        .execute_with_output(10_000, |args| {
            let line = args.iter().map(ToString::to_string).collect::<Vec<_>>();
            lines.push_str(&line.join(" "));
            lines.push('\n');
        })
        .unwrap();
    assert!(
        matches!(state, Evaluation::Fulfilled(_)),
        "{state:?} {lines:?}"
    );
    assert_eq!(lines, include_str!("parity2_05_namespace_store/native.txt"));
}
