// SPDX-License-Identifier: BSD-3-Clause
//! Validate real Test262 scripts, including their harness, supplied by replay.py.
use jsc_rs::{
    bytecode::{instructions, validate_branches},
    compiler::{ReparsableScript, compile},
    emitter::encode,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let source = std::fs::read_to_string(args.next().ok_or("missing script")?)?;
    let name = args.next().ok_or("missing test name")?;
    let units: Vec<_> = source.encode_utf16().collect();
    if let Some(goal) = args.next() {
        let error = match goal.as_str() {
            "module" => jsc_rs::parser::parse_module(&units).err(),
            "strict" => jsc_rs::parser::parse(&units).err(),
            _ => return Err("unexpected goal".into()),
        }
        .ok_or_else(|| format!("unexpected successful parse of {name}"))?;
        let span = error.span;
        let text = String::from_utf16(&units[span.range()])?;
        println!(
            "{}\t{}\t{}\t{}\t{text}",
            span.start.line,
            span.start.column + 1,
            span.start.offset,
            span.end.offset
        );
        return Ok(());
    }
    let describe = |error| format!("{name}: {error:?}");
    let eager = compile(&units).map_err(describe)?;
    let blocks = eager.layout();
    assert_eq!(blocks, compile(&units).map_err(describe)?.layout());

    // Use the shell's default budget. Scripts consisting of a labelled
    // literal have no function activation to trigger a deferred link.
    let lazy = ReparsableScript::new(&units).map_err(describe)?;
    let a = eager
        .execute_value(10_000_000)
        .map_err(|error| format!("{name}: {error:?}"))?;
    let b = lazy
        .execute_value(10_000_000)
        .map_err(|error| format!("{name}: {error:?}"))?;
    assert_eq!(a.to_string(), b.to_string());
    let cold = lazy.linked_layout();
    if let Some(layout) = &cold {
        assert_eq!(layout, &blocks);
    }
    let mut count = 0;
    let mut bytes = 0;
    let mut ranges = 0;
    for block in &blocks {
        let mut rebuilt = Vec::new();
        for item in instructions(block.bytes) {
            let item = item?;
            let args: Vec<_> = item.operands().map(|op| op.value).collect();
            rebuilt.extend(encode(item.opcode().id, &args, item.width())?);
            count += 1;
        }
        assert_eq!(rebuilt, block.bytes);
        validate_branches(&rebuilt, |pc| block.out_of_line.get(&pc).copied())?;
        for site in block.linked_sites()? {
            if let Some(pos) = site.position {
                assert!(pos <= units.len());
            }
            if let Some(span) = site.expression {
                assert!(units.get(span).is_some());
                ranges += 1;
            }
        }
        bytes += rebuilt.len();
    }
    println!(
        "{name}\t{}\t{count}\t{bytes}\t{ranges}\t{}",
        blocks.len(),
        cold.is_some()
    );
    Ok(())
}
