// SPDX-License-Identifier: BSD-3-Clause
//! Whether a function of an instance made by `new WebAssembly.Instance`
//! reaches compiled code, for each feature this engine executes. Read from the
//! profile of its first function when the instance is dropped.

use std::cell::{Cell, RefCell};

use crate::compiler::compile;
use crate::wasm::tier::ALL_HERE;
use crate::wasm_compiler::Profile;
use crate::wasm_exec::Instance;
use crate::wasm_exec::tier_differential_tests::{HOT_THRESHOLD, Program, programs};

/// The module builder of the feature fixture: `build(body, sections)`.
const FEATURES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/parity2_09_features/features.js"
));

thread_local! {
    static PROFILES: RefCell<Vec<Option<Profile>>> = const { RefCell::new(Vec::new()) };
    static TRAPS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static COMPILED: Cell<usize> = const { Cell::new(0) };
    /// The fuel a realm of this thread starts with, in place of the usual.
    pub(super) static FUEL_LIMIT: Cell<Option<u64>> = const { Cell::new(None) };
}

pub(super) fn record(instance: &Instance) {
    PROFILES.with(|profiles| profiles.borrow_mut().push(instance.b3_profile(0)));
    COMPILED.set(COMPILED.get() + instance.b3_report().compiled_functions);
    let traps = (0..8).filter_map(|f| {
        let profile = instance.b3_profile(f)?;
        let trap = profile.last_trap?;
        Some(format!("{f} {} {trap:?}", profile.traps))
    });
    TRAPS.with(|all| all.borrow_mut().extend(traps));
}

/// What the all-feature build does with a hot loop holding the instructions.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tier {
    /// The loop is entered in compiled code.
    Enters,
    /// Every turn catches, which leaves compiled code: the loop is entered
    /// again from its backedge each time and never stays there.
    Reenters,
    /// The dispatcher would do most of the loop's work, so the function is
    /// refused, unless everything is to be compiled: then it is entered.
    Dense,
    /// The function stays interpreted.
    Declines,
}

#[derive(Clone, Copy)]
struct Case {
    feature: &'static str,
    /// Instructions of the loop body. They leave the operand stack as it was.
    body: &'static str,
    /// What follows the loop, to give the total.
    end: &'static str,
    /// Further sections, as `build` takes them.
    sections: &'static str,
    tier: Tier,
}

const LOAD_TOTAL: &str = "0x41,0, 0x28,2,0";
const ZERO: &str = "0xfd,0x0c,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0";
/// A second function `[] -> [i32]`, declared so that `ref.func` may name it.
const CALLEE: &str = "types: [[0x60,0,1,0x7f]], more: [[1,[0,0x41,5,0x0b]]], element: [1,3,0,1,1],";
const TAG: &str = "types: [[0x60,0,0]], tag: [1,0,1],";

const fn case(feature: &'static str, body: &'static str, tier: Tier) -> Case {
    Case {
        feature,
        body,
        end: LOAD_TOTAL,
        sections: "",
        tier,
    }
}

const fn with(sections: &'static str, case: Case) -> Case {
    Case { sections, ..case }
}

fn cases() -> Vec<Case> {
    use Tier::{Declines, Dense, Enters, Reenters};
    let body = |text: String| -> &'static str { text.leak() };
    vec![
        case("scalar control", "", Enters),
        case(
            "v128 load, splat, i32x4.add, store",
            "0x41,16, 0x41,16, 0xfd,0,4,0, 0x20,0, 0xfd,0x11, 0xfd,0xae,1, 0xfd,0x0b,4,0,",
            Dense,
        ),
        case(
            "lane operations",
            body(format!("{ZERO}, 0x20,0, 0xfd,0x1c,1, 0xfd,0x1b,1, 0x1a,")),
            Enters,
        ),
        with(
            "locals: [1,1,0x7b],",
            case("v128 local", "0x20,1, 0x21,1,", Enters),
        ),
        case(
            "v128 block type, never entered",
            "0x20,0, 0x41,0x7b, 0x46, 0x04,0x40, 0x02,0x7b, 0x00, 0x0b, 0x1a, 0x0b,",
            Enters,
        ),
        case(
            "relaxed simd",
            body(format!("{ZERO}, {ZERO}, 0xfd,0x80,2, 0x1a,")),
            Enters,
        ),
        case("sign extension", "0x20,0, 0xc0, 0x1a,", Enters),
        case(
            "saturating truncation",
            "0x20,0, 0xb2, 0xfc,0, 0x1a,",
            Enters,
        ),
        with(
            "types: [[0x60,0,2,0x7f,0x7f]],",
            case(
                "multi-value",
                "0x02,1, 0x41,2, 0x41,3, 0x0b, 0x1a, 0x1a,",
                Enters,
            ),
        ),
        case("bulk memory", "0x41,8, 0x41,7, 0x41,4, 0xfc,11,0,", Enters),
        case("reference types", "0xd0,0x70, 0xd1, 0x1a,", Enters),
        with(CALLEE, case("call", "0x10,1, 0x1a,", Enters)),
        with(CALLEE, case("call_ref", "0xd2,1, 0x14,1, 0x1a,", Enters)),
        with(
            CALLEE,
            Case {
                end: "0x12,1",
                ..case("return_call", "", Enters)
            },
        ),
        with(
            TAG,
            case(
                "try_table and throw",
                "0x02,0x40, 0x1f,0x40,1,0x02,0, 0x08,0, 0x0b, 0x0b,",
                Reenters,
            ),
        ),
        with(
            TAG,
            case(
                "legacy try and throw",
                "0x06,0x40, 0x08,0, 0x19, 0x0b,",
                Reenters,
            ),
        ),
        case("atomic fence", "0xfe,3,0,", Enters),
        case(
            "atomic read-modify-write",
            "0x41,16, 0x41,1, 0xfe,0x1e,2,0, 0x1a,",
            Enters,
        ),
        case("i31", "0x20,0, 0xfb,0x1c, 0xfb,0x1d, 0x1a,", Dense),
        case("ref.eq", "0xd0,0x6d, 0xd0,0x6d, 0xd3, 0x1a,", Enters),
        with(
            "types: [[0x5f,1,0x7f,1]],",
            case("struct", "0x20,0, 0xfb,0,1, 0xfb,2,1,0, 0x1a,", Dense),
        ),
        with(
            "types: [[0x5e,0x7f,1]],",
            case("array", "0x20,0, 0x41,2, 0xfb,6,1, 0xfb,15, 0x1a,", Enters),
        ),
        with(
            "global: [1,0x7b,1, 0xfd,0x0c,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0, 0x0b],",
            case("v128 global", "0x23,0, 0x24,0,", Dense),
        ),
        case(
            "wide arithmetic",
            "0x42,1, 0x42,0, 0x42,2, 0x42,0, 0xfc,0x13, 0x1a, 0x1a,",
            Enters,
        ),
        case("memory.grow", "0x41,0, 0x40,0, 0x1a,", Enters),
        // The control: one more slot than a block passes on.
        with(
            "locals: [1,64,0x7f],",
            case("more than 64 slots", "", Declines),
        ),
    ]
}

/// `f(n)` adds n, n-1, ... 1 into memory in a loop, running the case's
/// instructions on each turn, and returns the total.
fn script(case: &Case) -> String {
    let prelude = FEATURES.split("//== ").next().unwrap_or_default();
    let Case {
        body,
        end,
        sections,
        ..
    } = case;
    format!(
        "{prelude}
         var code = [0x03,0x40, {body}
             0x41,0, 0x41,0, 0x28,2,0, 0x20,0, 0x6a, 0x36,2,0,
             0x20,0, 0x41,1, 0x6b, 0x22,0, 0x0d,0, 0x0b, {end}];
         var bytes = build(code, {{ sig: [0x60,1,0x7f,1,0x7f], memory: [1,0,1], {sections} }});
         var f = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports.f;
         var total = 0;
         for (var i = 0; i < 16; ++i) total = f(1000);
         print(total);"
    )
}

#[test]
fn a_js_instance_enters_compiled_code_as_the_feature_table_says() {
    let mut wrong = Vec::new();
    // As the engine decides, and again with every hot function compiled.
    for (case, all) in cases().into_iter().flat_map(|c| [(c, false), (c, true)]) {
        ALL_HERE.set(all);
        // `return_call` returns what its target loads; the rest load it.
        let total = if case.end == "0x12,1" { "5" } else { "8008000" };
        PROFILES.take();
        let source: Vec<u16> = script(&case).encode_utf16().collect();
        let mut printed = Vec::new();
        compile(&source)
            .unwrap()
            .execute_value_with_output(100_000_000, |args| {
                printed.push(args[0].to_string());
            })
            .unwrap_or_else(|error| panic!("{}: {error:?}", case.feature));
        assert_eq!(printed, [total], "{}", case.feature);
        let profiles = PROFILES.take();
        let [profile] = profiles[..] else {
            panic!("{}: {} instances", case.feature, profiles.len());
        };
        if !cfg!(feature = "wasm-b3") {
            assert_eq!(profile, None, "the default build only interprets");
            continue;
        }
        let profile = profile.expect("the embedding profiles its instances");
        let native_loops = cfg!(all(
            feature = "baseline-jit",
            target_os = "linux",
            target_arch = "x86_64"
        ));
        let entered = profile.osr_entries > 0 && (!native_loops || profile.native_backedges > 0);
        let declined = (profile.osr_entries, profile.native_backedges) == (0, 0);
        let tier = match case.tier {
            Tier::Dense if all => Tier::Enters,
            Tier::Dense => Tier::Declines,
            other => other,
        };
        let as_expected = match tier {
            Tier::Enters => entered,
            Tier::Reenters => profile.osr_entries > 1000 && profile.native_backedges == 0,
            Tier::Declines => declined,
            Tier::Dense => unreachable!(),
        };
        if !as_expected {
            wrong.push(format!("{} (all={all}): {profile:?}", case.feature));
        }
    }
    ALL_HERE.set(false);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What a script saw: the lines it printed and how it ended.
#[derive(Debug, PartialEq)]
struct Seen {
    printed: Vec<String>,
    ended: String,
    /// Traps the functions recorded, with instruction and remaining fuel.
    traps: Vec<String>,
}

/// Warms `run`, then calls it with `(n, k)` and shows what it left behind.
fn differential_script(program: &Program, n: i32, k: i32) -> Vec<u16> {
    let bytes: Vec<_> = program.bytes().iter().map(u8::to_string).collect();
    format!(
        "var m = new WebAssembly.Instance(new WebAssembly.Module(
             new Uint8Array([{}]))).exports;
         for (var i = 0; i < 3; ++i) {{ try {{ m.run(12, 0) }} catch (e) {{}} }}
         print('warm');
         var r;
         try {{ r = 'ok ' + m.run({n}, {k}) }} catch (e) {{ r = 'threw ' + e }}
         print(r);
         print(Array.from(new Uint8Array(m.m.buffer).slice(0, 64)).join());
         print(m.g.value);",
        bytes.join(",")
    )
    .encode_utf16()
    .collect()
}

fn observe(script: &crate::compiler::Script, threshold: u32, fuel: Option<u64>) -> Seen {
    HOT_THRESHOLD.set(Some(threshold));
    FUEL_LIMIT.set(fuel);
    TRAPS.take();
    let mut printed = Vec::new();
    let ended = script
        .execute_value_with_output(100_000_000, |args| printed.push(args[0].to_string()))
        .map_or_else(|error| format!("{error:?}"), |_| "returned".to_string());
    HOT_THRESHOLD.set(None);
    FUEL_LIMIT.set(None);
    Seen {
        printed,
        ended,
        traps: TRAPS.take(),
    }
}

/// The least fuel with which the interpreter prints `lines` lines.
fn fuel_to_print(script: &crate::compiler::Script, lines: usize) -> u64 {
    let (mut low, mut high) = (0, 1_000_000);
    while low < high {
        let middle = (low + high) / 2;
        if observe(script, u32::MAX, Some(middle)).printed.len() >= lines {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

/// The same programs as `wasm_exec::tier_differential_tests`, through the
/// engine, which performs the GC, table and exception requests.
#[test]
fn the_engine_runs_compiled_functions_as_it_interprets_them() {
    let mut wrong = Vec::new();
    let mut total = 0;
    // These programs are small and mostly dispatcher steps: compile them.
    ALL_HERE.set(true);
    for program in programs() {
        let mut compared = 0;
        let mut errors = 0;
        let before = wrong.len();
        for (n, k) in [(7, 0), (12, 3), (12, -3), (5, 5)] {
            let source = differential_script(&program, n, k);
            let script = compile(&source).unwrap();
            // Without this an invalid program would search, and sweep, the
            // whole range of fuel.
            let unlimited = observe(&script, u32::MAX, None);
            assert_eq!(
                unlimited.printed.len(),
                4,
                "{}: {unlimited:?}",
                program.name
            );
            let warm = fuel_to_print(&script, 1);
            let done = fuel_to_print(&script, 4);
            let early = (0..warm).step_by(11);
            for fuel in early.chain(warm..=done + 1).map(Some).chain([None]) {
                let reference = observe(&script, u32::MAX, fuel);
                if fuel.is_none() {
                    assert_eq!(
                        reference.printed.len(),
                        4,
                        "{}: {reference:?}",
                        program.name
                    );
                }
                errors += usize::from(
                    reference.ended != "returned"
                        || reference
                            .printed
                            .get(1)
                            .is_some_and(|r| r.starts_with("threw")),
                );
                for threshold in [1, 8] {
                    let before = COMPILED.get();
                    let other = observe(&script, threshold, fuel);
                    compared += 1;
                    if fuel.is_none() && cfg!(feature = "wasm-b3") {
                        assert!(
                            COMPILED.get() > before,
                            "{}: nothing compiled",
                            program.name
                        );
                    }
                    if other != reference && wrong.len() < before + 3 {
                        wrong.push(format!(
                            "{} n={n} k={k} fuel={fuel:?} threshold={threshold}:\n{reference:?}\n{other:?}",
                            program.name
                        ));
                    }
                }
            }
        }
        total += compared;
        println!(
            "{}: compared={compared} errors={errors} differences={}",
            program.name,
            wrong.len() - before
        );
    }
    ALL_HERE.set(false);
    println!("total compared={total}");
    assert!(wrong.is_empty(), "{wrong:#?}");
}
