// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::baseline::aarch64::{
    runner::RuntimeObjects,
    script::BlockClass,
    word_runner::{WordConfig, WordRunner},
};
use jsc_rs::compiler::compile;
use jsc_rs::values::ValueBits;

const LOCAL_WRITES: &[(&str, i32)] = &[
    ("let n=0; {let k=2; k=k+4; n=k;} n;", 6),
    ("let s=0; for(let i=0;i<512;i=i+1) s=s+i;", 130816),
];

#[test]
fn local_writes_execute_as_scalar_entry_words() {
    for &(source, expected) in LOCAL_WRITES {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let value = ValueBits::from_i32(expected);
        assert_eq!(script.execute(100_000).unwrap(), value);
        let config = WordConfig::default();
        let mut runner = WordRunner::new(script.entry_block(), BlockClass::Entry, config).unwrap();
        let mut objects = RuntimeObjects::new(config.runner);
        let outcome = runner.run(&[], &mut objects).unwrap();
        assert!(outcome.side_exit.is_none(), "{source}");
        assert_eq!(outcome.value, value.raw(), "{source}");
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn local_writes_return_natively_without_slow_exits() {
    use jsc_rs::baseline::BaselineTier;

    for &(source, expected) in LOCAL_WRITES {
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let mut tier = BaselineTier::new(&script);
        assert_eq!(tier.compile_requested(None), Some(Ok(())));
        let result = tier.execute_value(100_000).unwrap();
        assert_eq!(result.as_scalar(), Some(ValueBits::from_i32(expected)));
        assert_eq!(tier.stats().native_entries, 1);
        assert_eq!(tier.stats().native_returns, 1);
        assert_eq!(tier.stats().slow_exits, 0);
    }
}
