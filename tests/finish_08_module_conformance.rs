// SPDX-License-Identifier: BSD-3-Clause
//! Module conformance regressions: deferred cycle entry, deferred failure
//! propagation, static/dynamic identity, TLA, thenable namespaces and native
//! JSC parity (Agent 08).

use jsc_rs::{
    interpreter::RuntimeValue,
    modules::{self, Evaluation},
};
use std::collections::HashMap;
use std::process::Command;

struct ModuleCase {
    name: &'static str,
    files: &'static [(&'static str, &'static str)],
    expected: &'static str,
}

const CASES: &[ModuleCase] = &[
    ModuleCase {
        name: "defer_chain_fail_propagates_to_active_ancestors_only",
        files: &[
            (
                "main.js",
                r#"
import defer * as parent from './parent.js';
let e1;
try { void parent.p; } catch (e) { e1 = e; }
async function check(spec) {
    try {
        await import.defer(spec);
        return 'resolved';
    } catch (e) {
        return 'rejected:' + (e === e1) + ':' + e.message;
    }
}
print('parent:', await check('./parent.js'));
print('mid:', await check('./mid.js'));
print('child:', await check('./child.js'));
print('sibling:', await check('./sibling.js'));
print('after:', await check('./after.js'));
"#,
            ),
            (
                "parent.js",
                "import './sibling.js'; import './mid.js'; import './after.js'; export const p = 1;",
            ),
            ("sibling.js", "globalThis.sib = true; export const s = 1;"),
            ("mid.js", "import './child.js'; export const m = 1;"),
            ("child.js", "export const c = 1; throw new Error('boom');"),
            ("after.js", "globalThis.after = true; export const a = 1;"),
        ],
        expected: "parent: rejected:true:boom\nmid: rejected:true:boom\nchild: rejected:true:boom\nsibling: resolved\nafter: resolved\n",
    },
    ModuleCase {
        name: "defer_parent_remains_fresh_until_observed_then_caches_child_failure",
        files: &[
            (
                "main.js",
                r#"
import defer * as parent from './parent.js';
let e1, e2;
try { await import('./child.js'); } catch (e) { e1 = e; }
const d = await import.defer('./parent.js');
print('fresh_resolved:', d === parent);
try { void parent.p; } catch (e) { e2 = e; }
try {
    await import.defer('./parent.js');
    print('unexpected');
} catch (e) {
    print('after_observe_rejected:', e === e1, e === e2, e.message);
}
"#,
            ),
            ("parent.js", "import './child.js'; export const p = 1;"),
            (
                "child.js",
                "export const c = 1; throw new Error('child-first');",
            ),
        ],
        expected: "fresh_resolved: true\nafter_observe_rejected: true true child-first\n",
    },
    ModuleCase {
        name: "defer_cycle_entered_at_non_root_evaluates_in_dynamic_dfs_order",
        files: &[
            (
                "main.js",
                r#"
import defer * as a from './a.js';
import defer * as b from './b.js';
print('b.y:', b.y, 'log:', globalThis.log.join(','));
"#,
            ),
            (
                "a.js",
                "import './b.js'; globalThis.log = globalThis.log || []; globalThis.log.push('a'); export const x = 40;",
            ),
            (
                "b.js",
                "import { x } from './a.js'; globalThis.log = globalThis.log || []; globalThis.log.push('b'); export const y = x + 2;",
            ),
        ],
        expected: "b.y: 42 log: a,b\n",
    },
    ModuleCase {
        name: "dynamic_import_of_deferred_cycle_non_root_evaluates_in_dynamic_dfs_order",
        files: &[
            (
                "main.js",
                r#"
import defer * as a from './a.js';
import defer * as b from './b.js';
const ns = await import('./b.js');
print('ns.y:', ns.y, 'log:', globalThis.log.join(','));
"#,
            ),
            (
                "a.js",
                "import './b.js'; globalThis.log = globalThis.log || []; globalThis.log.push('a'); export const x = 40;",
            ),
            (
                "b.js",
                "import { x } from './a.js'; globalThis.log = globalThis.log || []; globalThis.log.push('b'); export const y = x + 2;",
            ),
        ],
        expected: "ns.y: 42 log: a,b\n",
    },
    ModuleCase {
        name: "defer_cycle_non_root_throw_marks_whole_active_cycle_failed",
        files: &[
            (
                "main.js",
                r#"
import defer * as a from './a.js';
import defer * as b from './b.js';
let e1;
try { void b.y; } catch (e) { e1 = e; }
print('e1:', e1 && e1.message);
for (const s of ['./a.js', './b.js']) {
    try { await import.defer(s); print(s, 'resolved'); }
    catch (e) { print(s, 'rejected', e === e1, e.message); }
}
"#,
            ),
            (
                "a.js",
                "import './b.js'; export const x = 1; throw new Error('a-boom');",
            ),
            (
                "b.js",
                "import { x } from './a.js'; export const y = x + 1;",
            ),
        ],
        expected: "e1: a-boom\n./a.js rejected true a-boom\n./b.js rejected true a-boom\n",
    },
    ModuleCase {
        name: "identity_normalization_tla_tampered_then_and_gc",
        files: &[
            (
                "main.js",
                r#"
import * as s from './dep.js';
const origThen = Promise.prototype.then;
Promise.prototype.then = function(f) { f('tampered'); };
fullGC();
const d1 = await origThen.call(import('./sub/../dep.js'), x => x);
Promise.prototype.then = origThen;
edenGC();
const [a1, a2] = await Promise.all([import('./tla.js'), import('./tla.js')]);
fullGC();
print('same_dep:', s === d1, 'same_tla:', a1 === a2, a1.count, a1.v, s.read());
"#,
            ),
            (
                "dep.js",
                "let n = 40; export function read() { return ++n; }",
            ),
            (
                "tla.js",
                "export let count = 0; count++; export const v = await Promise.resolve(99);",
            ),
        ],
        expected: "same_dep: true same_tla: true 1 99 41\n",
    },
    ModuleCase {
        name: "cached_errors_across_referrers_and_tla_cycles",
        files: &[
            (
                "main.js",
                r#"
let s1, s2, t1, t2;
try { await import('./ref1.js'); } catch (e) { s1 = e; }
try { await import('./ref2.js'); } catch (e) { s2 = e; }
try { await import('./ca.js'); } catch (e) { t1 = e; }
try { await import('./cb.js'); } catch (e) { t2 = e; }
print('syntax_same:', s1 === s2, s1.name, 'tla_same:', t1 === t2, t1.message);
"#,
            ),
            ("ref1.js", "import './bad.js';"),
            ("ref2.js", "import './bad.js';"),
            ("bad.js", "export const = ;"),
            (
                "ca.js",
                "import './cb.js'; await Promise.resolve(); throw new Error('cycle-boom');",
            ),
            ("cb.js", "import './ca.js'; await Promise.resolve();"),
        ],
        expected: "syntax_same: true SyntaxError tla_same: true cycle-boom\n",
    },
];

fn line(output: &mut String, args: &[RuntimeValue]) {
    let values: Vec<_> = args.iter().map(|v| v.try_display(128).unwrap()).collect();
    output.push_str(&values.join(" "));
    output.push('\n');
}

fn run_rust(case: &ModuleCase) -> String {
    let map: HashMap<&str, &str> = case.files.iter().copied().collect();
    let graph = modules::link("main.js", &map)
        .unwrap_or_else(|e| panic!("{}: link failed: {e:?}", case.name));
    let compiled = graph
        .compile_async()
        .unwrap_or_else(|e| panic!("{}: compile failed: {e:?}", case.name));
    let mut output = String::new();
    let eval = compiled
        .execute_with_output(400_000, |args| line(&mut output, args))
        .unwrap_or_else(|e| panic!("{}: execute failed: {e:?}", case.name));
    assert!(
        matches!(eval, Evaluation::Fulfilled(_)),
        "{}: expected fulfilled evaluation, got {eval:?}\noutput: {output}",
        case.name
    );
    output
}

#[test]
fn module_conformance_cases_pass() {
    for case in CASES {
        assert_eq!(run_rust(case), case.expected, "{}", case.name);
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_module_conformance_parity() {
    let native = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    let root = std::env::temp_dir().join(format!("finish08_modules_{}", std::process::id()));
    for case in CASES {
        let dir = root.join(case.name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for &(name, text) in case.files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let out = Command::new(&native)
            .args(["-m"])
            .arg(dir.join("main.js"))
            .output()
            .unwrap_or_else(|e| panic!("failed to run {native:?} in {dir:?}: {e}"));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{}: native failed: {out:?}",
            case.name
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            case.expected,
            "{}: native output mismatch",
            case.name
        );
        assert_eq!(
            out.stdout,
            run_rust(case).as_bytes(),
            "{}: rust vs native mismatch",
            case.name
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}
