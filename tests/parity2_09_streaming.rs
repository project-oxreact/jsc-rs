// SPDX-License-Identifier: BSD-3-Clause
//! The chunked decoder against the one-shot validator, over every module the
//! programs of `parity2_09_gc/` build (atomics, GC types, `v128`, tags and the
//! rest): the verdict is the same wherever the input is split.

use jsc_rs::wasm_stream::{FinishError, StreamingParser};
use jsc_rs::wasm_validate::{ValidateError, validate};

/// The bytes of each module, one per line, in hex.
const MODULES: &str = include_str!("parity2_09_gc/modules.hex");

fn modules() -> Vec<Vec<u8>> {
    MODULES
        .lines()
        .map(|line| {
            (0..line.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(&line[at..at + 2], 16).expect("hex"))
                .collect()
        })
        .collect()
}

fn one_shot(bytes: &[u8]) -> Option<String> {
    validate(bytes).err().map(|error| error.to_string())
}

/// The verdict on `chunks` pushed in turn.
fn streamed<'a>(chunks: impl IntoIterator<Item = &'a [u8]>) -> Option<String> {
    let mut parser = StreamingParser::new();
    for chunk in chunks {
        // An early failure is kept, and `finish` reports it.
        let _ = parser.push(chunk);
    }
    parser.finish().err().map(|error| match error {
        FinishError::Module(error) => ValidateError::Module(error).to_string(),
        FinishError::Function(error) => ValidateError::Function(error).to_string(),
        FinishError::Cancelled => unreachable!("nothing cancels"),
    })
}

/// Checks every two-way split and the byte-at-a-time feed, and gives the
/// verdict.
fn agree(bytes: &[u8], what: &str) -> Option<String> {
    let expected = one_shot(bytes);
    for split in 0..=bytes.len() {
        let (first, second) = bytes.split_at(split);
        assert_eq!(
            streamed([first, second]),
            expected,
            "{what}, split at {split}"
        );
    }
    assert_eq!(streamed(bytes.chunks(1)), expected, "{what}, byte by byte");
    expected
}

#[test]
fn every_split_gives_the_one_shot_verdict() {
    let modules = modules();
    assert!(modules.len() > 40);
    let mut rejected = 0;
    for (index, module) in modules.iter().enumerate() {
        let accepted = agree(module, &format!("module {index}"));
        assert_eq!(accepted, None, "module {index}");
        // Cut short, and with one byte changed in the middle and at the end.
        let mut broken = vec![module[..module.len() - 1].to_vec()];
        for at in [module.len() / 2, module.len() - 1] {
            let mut changed = module.clone();
            changed[at] ^= 0x41;
            broken.push(changed);
        }
        for (variant, bytes) in broken.iter().enumerate() {
            rejected +=
                usize::from(agree(bytes, &format!("module {index}, variant {variant}")).is_some());
        }
    }
    // The changed inputs are a control only if most of them fail.
    assert!(rejected > 2 * modules.len(), "{rejected}");
}
