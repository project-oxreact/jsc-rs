// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use crate::baseline::safepoint::Layout;

#[test]
fn wide_locations_match_a_full_scan_and_rebuild_after_vm_writes() {
    let code = crate::compiler::compile(&"print({}, Symbol())".encode_utf16().collect::<Vec<_>>())
        .unwrap();
    let mut calls = 0;
    code.execute_value_with_output(10_000, |roots| {
        calls += 1;
        let mut scratch = FrameScratch::default();
        let mut stats = RootStats::default();
        for n in [1, 63, 64, 65, 137] {
            let layout = Layout::new(n, 3, 0).unwrap();
            let map = RootMap::new(layout, &[Slot::Local(n - 1), Slot::Argument(1)]).unwrap();
            let captured = [0, n + 2];
            let mut locals = vec![RuntimeValue::text("s"); n];
            let mut args = vec![roots[1].clone(); 4];
            for shift in 0..3 {
                for (i, v) in locals.iter_mut().enumerate() {
                    if (i + shift) % 3 == 0 {
                        *v = roots[i % 2].clone();
                    }
                }
                args[0] = roots[0].clone();
                let mut expected = locals.clone();
                for (i, value) in expected.iter_mut().enumerate() {
                    if matches!(value, RuntimeValue::Object(_) | RuntimeValue::Symbol(_))
                        && !map.contains(Slot::Local(i))
                        && !captured.contains(&i)
                    {
                        *value = RuntimeValue::Scalar(ValueBits::UNDEFINED);
                    }
                }
                scratch.marshal(&locals, &args, &[]).unwrap();
                let input = Incoming::Mapped {
                    args: &mut args,
                    captured: &captured,
                    map: &map,
                    stats: &mut stats,
                    keep_locals: &[],
                    keep_args: &[],
                };
                let values = input.recover(&mut locals, &mut scratch);
                assert_eq!(locals, expected);
                assert_eq!(values[0], RuntimeValue::Scalar(ValueBits::UNDEFINED));
                assert!(values[1..].iter().all(|v| v == &roots[1]));
                // Simulate a native write at the end of the local bank.
                scratch.words[n - 1] = scratch.words[n + 1];
                scratch.materialize(&mut locals, values, &[], None).unwrap();
                expected[n - 1] = roots[1].clone();
                assert_eq!(locals, expected);
                assert!(scratch.cells.indices().any(|i| i == n - 1));
                scratch.recycle();
            }
        }
        assert!(stats.live_cell_slots > 0 && stats.cleared_argument_cells == 15);
    })
    .unwrap();
    assert_eq!(calls, 1);
}

#[test]
fn absent_pc_or_incompatible_shape_does_not_prune() {
    let code =
        crate::compiler::compile(&"function f(a){return a}".encode_utf16().collect::<Vec<_>>())
            .unwrap();
    let block = code.function_block(0).unwrap();
    let mut maps = Maps::default();
    maps.install(Some(0), Some(FramePlan::build(block).unwrap()));
    let mut args = vec![RuntimeValue::text("keep"); 8];
    for (pc, n) in [(usize::MAX, block.locals()), (0, block.locals() + 1)] {
        assert!(matches!(
            maps.enter(Some(0), EntryKind::OsrLoop(pc), n, &mut args, &[], &[], &[]),
            Incoming::Direct(_)
        ));
    }
    assert_eq!(maps.stats.conservative_frames, 2);
    assert_eq!(maps.stats.scanned_slots, 0);
    maps.forget(Some(0));
    assert_eq!(maps.stats.plan_allocations, 0);
    assert_eq!(maps.stats.plan_bytes, 0);
}
