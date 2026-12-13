// SPDX-License-Identifier: BSD-3-Clause
use super::*;

#[test]
fn repeated_integer_exits_retire_once_and_widen_the_failing_site() {
    for (body, inputs, expected) in [
        (
            "let x=0;for(var i=0;i<a;i++)x=x+b;return x",
            "3,2147483647",
            6442450941.,
        ),
        ("return a/b", "1,2", 0.5),
        ("return -a", "0,1", -0.),
        ("return a*b", "-1,0", -0.),
    ] {
        let source =
            format!("function f(a,b){{{body}}}for(var k=0;k<54;k++)f({inputs});f({inputs})");
        let (value, stats) = hot(&source);
        assert_eq!(
            value.to_number().to_bits(),
            f64::to_bits(expected),
            "{body}"
        );
        assert_eq!(
            (stats.retired, stats.widened, stats.compiled),
            (1, 1, 2),
            "{stats:?}"
        );
        assert_eq!(stats.exits, 8);
        assert!(stats.resident_bytes < stats.code_bytes && stats.native_returns > 0);
    }
}

#[test]
fn signatures_are_bounded_and_structural_refusals_shared() {
    let (value, stats) = hot("function f(x,y){return !x}for(var i=0;i<40;i++)f(1,1);
        for(var j=0;j<4;j++){
            f(1.5,1);f(1,true);f(true,1);f(false,true);f(1.5,1.5);f(true,0.5);f(1,2.5);f(1,1)
        }f(false,true)");
    assert_eq!(value, boolean(true));
    assert_eq!(stats.compiled, 8);
    assert_eq!(stats.retired, 4);
    assert!(stats.version_limit > 0 && stats.cache_hits > 0);
    let (value, stats) = hot("function f(x){return x**2}for(var i=0;i<45;i++)f(i);f(true);f(1.5)");
    assert_eq!(value.to_number(), 2.25);
    assert_eq!((stats.compiled, stats.refused), (0, 1));
}
