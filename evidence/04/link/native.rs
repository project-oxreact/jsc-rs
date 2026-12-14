// SPDX-License-Identifier: BSD-3-Clause
//! Decode the two actual C++ streams extracted from a new disk cache.
//! Only numeric layout metadata is consumed. No foreign code is executed.
use jsc_rs::{compiler::compile, emitter::opcode_id};

pub fn inspect(cache: &str, name: &str, size: usize) -> super::Result<()> {
    let image = std::fs::read(cache)?;
    let enter = opcode_id("op_enter").ok_or("no enter")?;
    let ret = opcode_id("op_ret").ok_or("no ret")?;
    let mut candidates = image
        .windows(size)
        .filter(|b| b[0] == enter && b[size - 2] == ret);
    let bytes = candidates.next().ok_or("no function in native cache")?;
    assert!(candidates.next().is_none(), "ambiguous native stream");
    let script = compile(&[]).map_err(|e| format!("{e:?}"))?;
    let mut block = script.layout().remove(0);
    block.bytes = bytes;
    block.locals = 8;
    (block.parameters, block.constants) = match name {
        "loop" => (2, 2),
        "choose" => (3, 0),
        _ => return Err("unexpected function".into()),
    };
    let map = block.tier_map(super::BUDGET)?;
    println!(
        "bytes\t{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    );
    for site in &map.sites {
        assert!(site.reachable);
        let op = &site.instruction;
        let roots = map.root_map(op.pc.start)?;
        let live: Vec<_> = (0..block.locals)
            .filter(|&i| roots.contains(jsc_rs::baseline::safepoint::Slot::Local(i)))
            .collect();
        let pc = |v: Option<usize>| v.map_or_else(|| "-".into(), |n| n.to_string());
        println!(
            "{}\t{}\t{}\t{}\t{}\t{live:?}",
            op.pc.start,
            op.pc.end,
            op.opcode.name,
            pc(op.branch_target),
            pc(site.fallthrough)
        );
    }
    Ok(())
}
