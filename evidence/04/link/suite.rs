// SPDX-License-Identifier: BSD-3-Clause
//! One Test262 mode per process, with exactly the source the runner supplied.
use jsc_rs::{compiler::compile, interpreter::Error};
use std::io;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let units: Vec<_> = io::read_to_string(io::stdin())?.encode_utf16().collect();
    let original = compile(&units).map_err(|e| format!("{e:?}"))?;
    let (mut bindings, image) = original.detach_bytecode().ok_or("detach failed")?;
    let loaded = bindings.relink(&image, image.len()).ok_or("cache miss")?;
    let blocks = loaded.layout();
    let mut sites = 0;
    let mut branches = 0;
    let mut ranges = 0;
    for (index, block) in blocks.iter().enumerate() {
        let map = block
            .tier_map(10_000_000)
            .map_err(|e| format!("block {index}: {e}"))?;
        sites += map.sites.len();
        branches += map
            .sites
            .iter()
            .filter(|s| s.instruction.branch_target.is_some())
            .count();
        ranges += map.live_ranges.values().map(Vec::len).sum::<usize>();
    }
    let result = match loaded.execute_value(10_000_000) {
        Ok(_) => "pass".into(),
        Err(Error::Thrown { value, .. }) => format!("throw {value}"),
        Err(error) => return Err(format!("{error:?}").into()),
    };
    println!(
        "{}\t{}\t{sites}\t{branches}\t{ranges}\t{result}",
        image.len(),
        blocks.len()
    );
    Ok(())
}
