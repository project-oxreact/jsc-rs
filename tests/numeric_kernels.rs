// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::compiler::compile;
use jsc_rs::domjit::NumericKernel;
use jsc_rs::interpreter::Error;
use std::rc::Rc;

#[test]
fn owned_entries_are_guarded_and_scoped_to_the_run() {
    let source = r#"
    const f=globalThis.project, g=globalThis.inverse;
    if (f.length!==2 || f.name!=="project" || g.length!==1) throw Error("metadata");
    gc();
    if (!Number.isNaN(g(NaN)) || g(-0)!==-Infinity) throw Error("number");
    let rejected=0;
    for (const args of [[1], ["1",2], [true,1], [1,2,3]]) {
        try { f(...args) } catch(e) { if(e instanceof TypeError) rejected++ }
    }
    if(rejected!==4) throw Error("guards");
    globalThis.project = () => 5;
    f.call(null,2.5,2)+globalThis.project()
    "#;
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    for bias in [1.0, 2.0] {
        let owner = Rc::new(bias);
        let weak = Rc::downgrade(&owner);
        let kernels = [
            NumericKernel::binary("project", move |x, y| x * y + *owner),
            NumericKernel::unary("inverse", |x| 1. / x),
        ];
        let run = script
            .execute_with_kernels(100_000, &[], &kernels, |_| Ok(()))
            .unwrap();
        assert_eq!(run.value.to_number(), 10. + bias);
        assert_eq!(run.stats.direct, 3);
        assert!(matches!(
            script.execute_with_kernels(3, &[], &kernels, |_| Ok(())),
            Err(Error::BudgetExceeded(_))
        ));
        drop(run);
        drop(kernels);
        assert!(weak.upgrade().is_none());
    }
}

#[test]
fn repeated_numeric_calls_use_the_scalar_path() {
    let source = "const add=globalThis.add;function sum(n){let a=0; for(let i=0;i<n;i++)a=add(a,i);return a}sum(256)";
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let kernels = [NumericKernel::binary("add", |a, b| a + b)];
    let run = script
        .execute_with_kernels(100_000, &[], &kernels, |_| Ok(()))
        .unwrap();
    assert_eq!(run.value.to_number(), 32640.);
    assert_eq!(
        (run.stats.direct, run.stats.inline, run.stats.allocations),
        (256, 256, 0)
    );
    #[cfg(all(feature = "baseline-jit", target_arch = "x86_64", target_os = "linux"))]
    {
        let mut tier = jsc_rs::baseline::BaselineTier::new(&script);
        tier.install_numeric_kernel(kernels[0].clone());
        assert_eq!(tier.execute_value(100_000).unwrap().to_number(), 32640.);
        assert_eq!(tier.stats().host_calls.direct, 256);
    }
}

#[test]
fn predicates_preserve_js_reads_and_require_booleans() {
    use jsc_rs::domjit::ScalarKernel;
    let source = r#"
    const pred = globalThis.invert, test = globalThis.compare;
    let count = 0, errors = 0;
    const obj = {get done(){++count;return false}};
    for(const bad of [1,0,"",{},null]) {
        try { pred(bad) } catch(e) { if(e instanceof TypeError) errors++ }
    }
    if(errors!==5 || pred.length!==1 || test.length!==2) throw Error("guard");
    let total=0;
    for(let i=0;i<48;i++) if(test(pred(obj.done),true)===true) total++;
    total+count
    "#;
    let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let kernels = [
        ScalarKernel::predicate("invert", |done| !done),
        ScalarKernel::boolean_pair("compare", |a, b| a == b),
    ];
    let run = script
        .execute_with_kernels(100_000, &[], &kernels, |_| Ok(()))
        .unwrap();
    assert_eq!(run.value.to_number(), 96.);
    assert_eq!(run.stats.direct, 96);
    #[cfg(all(feature = "baseline-jit", target_arch = "x86_64", target_os = "linux"))]
    {
        let mut tier = jsc_rs::baseline::BaselineTier::new(&script);
        for k in kernels {
            tier.install_numeric_kernel(k);
        }
        assert_eq!(tier.execute_value(100_000).unwrap().to_number(), 96.);
        assert_eq!(tier.stats().host_calls.direct, 96);
    }
}
