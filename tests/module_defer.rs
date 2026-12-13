// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::modules::{self, Evaluation};
use std::collections::HashMap;
#[path = "modules/fixture.rs"]
mod fixture;
type Files = &'static [(&'static str, &'static str)];
fn run(files: Files) -> String {
    let sources = files.iter().copied().collect::<HashMap<_, _>>();
    let graph = modules::link("main", &sources).unwrap();
    let mut lines = vec![];
    let state = graph
        .compile_async()
        .unwrap()
        .execute_with_output(150000, |args| {
            lines.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .unwrap();
    assert!(
        matches!(state, Evaluation::Fulfilled(_)),
        "{state:?} {lines:?}"
    );
    lines.join("\n")
}
const SIMPLE: Files = &[
    (
        "main",
        r#"import defer * as a from './lib';
 import defer * as b from './lib';
 print("before",a===b,a.then,a[Symbol.toStringTag]);
 gc();print(a.n);a.inc();gc();print(b.n);
 "#,
    ),
    (
        "lib",
        "import './sub';print('lib');export let n=41;export function inc(){++n}",
    ),
    ("sub", "print('sub')"),
];
const THROW: Files = &[
    (
        "main",
        r#"import defer * as ns from './bad';let reason;print("before");
 try{print(ns.x)}catch(e){reason=e;print(e.message)}
 gc();try{print(ns.unknown)}catch(e){print(e===reason)}"#,
    ),
    ("bad", "print('bad');throw new Error('marker');export var x"),
];
const TLA: Files = &[
    (
        "main",
        "import defer * as ns from './lib';print('before');print(ns.x)",
    ),
    (
        "lib",
        "import {value} from './dep';print('lib');export let x=value",
    ),
    (
        "dep",
        "print('start');export let value=await 42;print('done')",
    ),
];
const KEYS: Files = &[
    (
        "main",
        r#"import defer * as ns from './lib';print('before');print(Object.keys(ns).join(','));print(ns.x)"#,
    ),
    ("lib", "print('lib');export let x=42"),
];
const MIXED: Files = &[
    (
        "main",
        r#"import defer * as a from './lib'; import * as b from './lib';
 print('before',a===b,a===b);print(a.n);b.inc();print(a.n)"#,
    ),
    (
        "lib",
        "print('lib');export let n=41;export function inc(){++n}",
    ),
];
#[test]
fn deferred_reads() {
    for (files, expected) in [
        (
            SIMPLE,
            "before true undefined Deferred Module\nsub\nlib\n41\n42",
        ),
        (THROW, "before\nbad\nmarker\ntrue"),
        (TLA, "start\ndone\nbefore\nlib\n42"),
        (KEYS, "before\nlib\nx\n42"),
        (MIXED, "lib\nbefore false false\n41\n42"),
    ] {
        assert_eq!(run(files), expected)
    }
}
#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_deferred_reads() {
    for (id, files) in [SIMPLE, THROW, TLA, KEYS, MIXED].into_iter().enumerate() {
        let out = fixture::native(id, files);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            run(files),
            String::from_utf8(out.stdout).unwrap().trim_end()
        );
    }
}
