// SPDX-License-Identifier: BSD-3-Clause
//! Whether a function of an instance made by `new WebAssembly.Instance`
//! reaches compiled code, for each feature this engine executes. Read from the
//! profile of its first function when the instance is dropped.

use std::cell::RefCell;

use crate::compiler::compile;
use crate::wasm_compiler::Profile;
use crate::wasm_exec::Instance;

/// The module builder of the feature fixture: `build(body, sections)`.
const FEATURES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/parity2_09_features/features.js"
));

thread_local! {
    static PROFILES: RefCell<Vec<Option<Profile>>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn record(instance: &Instance) {
    PROFILES.with(|profiles| profiles.borrow_mut().push(instance.b3_profile(0)));
}

/// What the all-feature build does with a hot loop holding the instructions.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tier {
    /// The loop is entered in compiled code.
    Enters,
    /// The function stays interpreted.
    Declines,
}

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
    use Tier::{Declines, Enters};
    let body = |text: String| -> &'static str { text.leak() };
    vec![
        case("scalar control", "", Enters),
        case(
            "v128 load, splat, i32x4.add, store",
            "0x41,16, 0x41,16, 0xfd,0,4,0, 0x20,0, 0xfd,0x11, 0xfd,0xae,1, 0xfd,0x0b,4,0,",
            Declines,
        ),
        case(
            "lane operations",
            body(format!("{ZERO}, 0x20,0, 0xfd,0x1c,1, 0xfd,0x1b,1, 0x1a,")),
            Declines,
        ),
        with(
            "locals: [1,1,0x7b],",
            case("v128 local", "0x20,1, 0x21,1,", Declines),
        ),
        case(
            "v128 block type, never entered",
            "0x20,0, 0x41,0x7b, 0x46, 0x04,0x40, 0x02,0x7b, 0x00, 0x0b, 0x1a, 0x0b,",
            Enters,
        ),
        case(
            "relaxed simd",
            body(format!("{ZERO}, {ZERO}, 0xfd,0x80,2, 0x1a,")),
            Declines,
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
                Declines,
            ),
        ),
        with(
            TAG,
            case(
                "legacy try and throw",
                "0x06,0x40, 0x08,0, 0x19, 0x0b,",
                Declines,
            ),
        ),
        case("atomic fence", "0xfe,3,0,", Enters),
        case(
            "atomic read-modify-write",
            "0x41,16, 0x41,1, 0xfe,0x1e,2,0, 0x1a,",
            Declines,
        ),
        case("i31", "0x20,0, 0xfb,0x1c, 0xfb,0x1d, 0x1a,", Declines),
        case("ref.eq", "0xd0,0x6d, 0xd0,0x6d, 0xd3, 0x1a,", Declines),
        with(
            "types: [[0x5f,1,0x7f,1]],",
            case("struct", "0x20,0, 0xfb,0,1, 0xfb,2,1,0, 0x1a,", Declines),
        ),
        with(
            "types: [[0x5e,0x7f,1]],",
            case(
                "array",
                "0x20,0, 0x41,2, 0xfb,6,1, 0xfb,15, 0x1a,",
                Declines,
            ),
        ),
        with(
            "global: [1,0x7b,1, 0xfd,0x0c,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0, 0x0b],",
            case("v128 global", "0x23,0, 0x24,0,", Declines),
        ),
        case(
            "wide arithmetic",
            "0x42,1, 0x42,0, 0x42,2, 0x42,0, 0xfc,0x13, 0x1a, 0x1a,",
            Declines,
        ),
        case("memory.grow", "0x41,0, 0x40,0, 0x1a,", Enters),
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
    for case in cases() {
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
        let as_expected = match case.tier {
            Tier::Enters => entered,
            Tier::Declines => declined,
        };
        if !as_expected {
            wrong.push(format!("{}: {profile:?}", case.feature));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
