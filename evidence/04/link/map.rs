// SPDX-License-Identifier: BSD-3-Clause
//! Separate writer and reader processes. The reader owns freshly compiled
//! binding tables but executes the stream read from the writer's file.
use jsc_rs::baseline::safepoint::{MAX_FRAME_SLOTS, MapError};
use jsc_rs::compiler::{LinkError, compile};
use std::{
    error::Error,
    fs,
    io::{BufWriter, Write},
    time::Instant,
};
mod native;
type Result<T> = std::result::Result<T, Box<dyn Error>>;
const BUDGET: usize = 10_000_000;
fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let file = args.next().ok_or("missing input")?;
    let name = args.next().ok_or("missing name")?;
    let path = args.next().ok_or("missing cache")?;
    if file == "--native" {
        return native::inspect(&path, &name, args.next().ok_or("missing size")?.parse()?);
    }
    let source: Vec<_> = fs::read_to_string(&file)?.encode_utf16().collect();
    let mut original = compile(&source).map_err(|e| format!("{e:?}"))?;
    original.set_source_url(&name);
    let original_id = original.tier_id();
    let start = Instant::now();
    let (mut tables, image) = original.detach_bytecode().ok_or("encode failed")?;
    let detach = start.elapsed().as_nanos();
    let Some(report) = args.next() else {
        fs::write(path, &image)?;
        return Ok(());
    };
    let bytes = fs::read(path)?;
    assert_eq!(bytes, image);
    let n = bytes.len();
    let mut bad = bytes.clone();
    bad[n - 1] ^= 1;
    assert!(tables.relink(&bad, n).is_none());
    assert!(tables.relink(&bytes, n - 1).is_none());
    let start = Instant::now();
    let linked = tables.relink(&bytes, n).ok_or("relink miss")?;
    let relink = start.elapsed().as_nanos();
    assert_ne!(linked.tier_id(), original_id);
    let mut reference = compile(&source).map_err(|e| format!("{e:?}"))?;
    reference.set_source_url(&name);
    let restored = linked.layout();
    let expected = reference.layout();
    assert_eq!(restored, expected);
    let mut out = BufWriter::new(fs::File::create(report)?);
    writeln!(
        out,
        "block\tpc\tend\topcode\twidth\tposition\tspan\tline_column\tbranch\tfallthrough\toutline\thandler\treachable\tuses\tdefs\tlive_in"
    )?;
    let mut counts = [0usize; 14];
    let mut analysis = 0;
    for (i, block) in restored.iter().enumerate() {
        assert_eq!(block.tier_map(0), Err(LinkError::Limit));
        let start = Instant::now();
        let map = block
            .tier_map(BUDGET)
            .map_err(|e| format!("{name} block {i}: {e}"))?;
        analysis += start.elapsed().as_nanos();
        assert_eq!(map, expected[i].tier_map(BUDGET)?);
        counts[0] += block.bytes.len();
        counts[1] += map.sites.len();
        counts[2] += block
            .linked_sites()?
            .iter()
            .filter(|s| s.expression.as_ref().is_some_and(|r| !r.is_empty()))
            .count();
        counts[3] += map.live_ranges.values().map(Vec::len).sum::<usize>();
        for s in &map.sites {
            let op = &s.instruction;
            let pc = op.pc.start;
            if let Some(span) = &op.expression {
                assert!(source.get(span.clone()).is_some());
                counts[4] += 1;
            }
            if let Some((target, _)) = s.handler {
                assert!(map.at(target).is_some());
                counts[5] += 1;
            }
            if let Some(target) = op.branch_target {
                assert!(map.at(target).is_some());
                counts[6] += 1;
                counts[7] += usize::from(s.is_backedge());
                counts[8] += usize::from(s.out_of_line);
            }
            if let Some(target) = s.fallthrough {
                assert!(map.at(target).is_some());
            }
            if s.location.is_some() {
                counts[9] += 1;
            }
            if s.reachable {
                counts[10] += 1;
                match map.root_map(pc) {
                    Ok(_) => counts[11] += 1,
                    Err(LinkError::Unsupported(_)) if !block.eval_sites.is_empty() => {
                        counts[12] += 1
                    }
                    Err(LinkError::Frame(MapError::Limit)) if block.locals > MAX_FRAME_SLOTS => {
                        counts[13] += 1
                    }
                    Err(other) => return Err(format!("{name}/{i}/{pc}: {other:?}").into()),
                }
            }
            for r in &s.live_in {
                assert!(map.live_ranges[r].iter().any(|v| v.contains(&pc)));
            }
            let pos = |v: Option<usize>| v.map_or_else(|| "-".into(), |x| x.to_string());
            let coords = s
                .location
                .map_or_else(|| "-".into(), |v| format!("{}:{}", v.line, v.column));
            writeln!(
                out,
                "{i}\t{pc}\t{}\t{}\t{}\t{}\t{:?}\t{coords}\t{}\t{}\t{}\t{:?}\t{}\t{:?}\t{:?}\t{:?}",
                op.pc.end,
                op.opcode.name,
                8 * op.width as u8,
                pos(op.position),
                op.expression,
                pos(op.branch_target),
                pos(s.fallthrough),
                s.out_of_line,
                s.handler,
                s.reachable,
                s.uses,
                s.defs,
                s.live_in
            )?;
        }
    }
    out.flush()?;
    let result = linked
        .execute_value_with_output(BUDGET, |args| {
            println!(
                "{}",
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        })
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        result.to_string(),
        reference
            .execute_value(BUDGET)
            .map_err(|e| format!("{e:?}"))?
            .to_string()
    );
    eprint!("{name}\t{}\t{n}", restored.len());
    for value in counts {
        eprint!("\t{value}");
    }
    eprintln!("\t{detach}\t{relink}\t{analysis}");
    Ok(())
}
