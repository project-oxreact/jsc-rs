// SPDX-License-Identifier: BSD-3-Clause
use jsc_rs::{
    baseline::safepoint::{FramePlan, Slot},
    bytecode::{Value, instructions},
    compiler::{LinkError, ReparsableScript, compile},
    liveness, modules,
};
use std::collections::HashMap;

fn text(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

#[test]
fn numeric_backedge_matches_independent_analysis_and_baseline() {
    let script = compile(&text(
        "function sum(x){ var n=0; while(x>0){n+=x; x--} return n; } sum(9)",
    ))
    .unwrap();
    let block = script.function_block(0).unwrap();
    let locals = block.locals() as u32;
    let reference = liveness::analyze(
        block.bytecode(),
        liveness::Frame {
            num_vars: locals,
            num_callee_locals: locals,
        },
    )
    .unwrap();
    let plan = FramePlan::build(block).unwrap();
    let layout = script.layout();
    let map = layout[1].tier_map(100_000).unwrap();
    assert!(map.sites.iter().any(|s| s.is_backedge()));
    for site in map.sites.iter().filter(|s| s.reachable) {
        let pc = site.instruction.pc.start;
        let point = reference.at(pc).unwrap();
        let roots = map.root_map(pc).unwrap();
        assert_eq!(plan.at(pc).unwrap(), &roots, "at {pc}");
        for local in 0..locals {
            let r = !(local as i32);
            let live = point.before_use.contains(&local);
            assert_eq!(live, site.live_in.contains(&r));
            assert_eq!(
                live,
                map.live_ranges
                    .get(&r)
                    .is_some_and(|v| v.iter().any(|range| range.contains(&pc)))
            );
        }
        if site.instruction.pc.len() > 1 {
            assert!(map.at(pc + 1).is_none());
            assert_eq!(map.root_map(pc + 1), Err(LinkError::Invalid(pc + 1)));
        }
    }
    assert_eq!(script.execute_value(100000).unwrap().to_string(), "45");
}

#[test]
fn receiver_argument_window_and_successful_resume() {
    let script=compile(&text("function outer(f,x,n){let keep=x.a;for(var i=0;i<n;i++){keep=f(x,keep)}return keep} outer((x,n)=>x.a+n,{a:14},2)")).unwrap();
    let block = script.function_block(0).unwrap();
    let plan = FramePlan::build(block).unwrap();
    let layout = script.layout();
    let map = layout[1].tier_map(100_000).unwrap();
    let mut calls = 0;
    for item in instructions(layout[1].bytes) {
        let ins = item.unwrap();
        if ins.opcode().name != "op_call" {
            continue;
        }
        calls += 1;
        let args: Vec<_> = ins.operands().collect();
        let end = args[3].raw as usize - 5;
        assert_eq!(args[2].raw, 3);
        let pc = ins.offset();
        let site = map.at(pc).unwrap();
        let before = map.root_map(pc).unwrap();
        let after = map.root_map(ins.next_offset()).unwrap();
        assert_eq!(&before, plan.at(pc).unwrap());
        for slot in end - 3..end {
            assert!(before.contains(Slot::Local(slot)));
            assert!(site.uses.contains(&!(slot as i32)));
        }
        let Value::Register(dst) = args[0].value else {
            panic!()
        };
        assert_eq!(site.defs, [dst]);
        assert!(after.contains(Slot::Local((!dst) as usize)));
    }
    assert_eq!(calls, 1);
    assert_eq!(script.execute_value(100000).unwrap().to_string(), "42");
}

#[test]
fn unicode_exceptions_and_cold_reparse_keep_the_original_source() {
    let input = include_str!("../evidence/04/link/source.js")
        .replace('\n', "\r\n")
        .replace("try {\r\n", "try {\u{2028}");
    let src = text(&input);
    let mut script = compile(&src).unwrap();
    script.set_source_url("unit.js");
    let layout = script.layout();
    let map = layout[1].tier_map(100_000).unwrap();
    let get = map
        .sites
        .iter()
        .find(|s| {
            s.instruction.opcode.name == "op_get_by_val"
                && s.instruction
                    .expression
                    .as_ref()
                    .is_some_and(|r| src[r.clone()] == text("x.missing"))
        })
        .unwrap();
    let (name, point) = map.origin(get.instruction.pc.start, 0).unwrap();
    assert_eq!((name, point.line, point.column), ("unit.js", 4, 18));
    assert_eq!(src[point.offset], b'.' as u16);
    assert!(map.origin(get.instruction.pc.start, 1).is_none());
    let (handler, binding) = get.handler.unwrap();
    let catch = map.at(handler).unwrap();
    assert!(catch.reachable && catch.live_in.contains(&binding));
    assert!(!get.live_in.contains(&binding));
    assert!(
        catch
            .live_in
            .iter()
            .any(|&r| r < 0 && r != binding && get.live_in.contains(&r))
    );
    let mut lazy = ReparsableScript::new(&src).unwrap();
    lazy.set_source_url("unit.js");
    assert!(lazy.linked_layout().is_none());
    assert_eq!(
        lazy.execute_value(100_000).unwrap().to_string(),
        "undefined"
    );
    assert_eq!(
        lazy.linked_layout().unwrap()[1].tier_map(100_000).unwrap(),
        map
    );
}

#[test]
fn relocated_module_sources_survive_cache_and_relink() {
    let lib = "export function read(x){\r\n '😀';\u{2029}return x+1}";
    let files = HashMap::from([
        ("main", "import {read} from './lib';export let n=read(41)"),
        ("lib", lib),
    ]);
    let build = || modules::link("main", &files).unwrap().compile().unwrap();
    let first = build();
    let layout = first.layout();
    let (mut bindings, bytes) = build().detach_bytecode().unwrap();
    let loaded = bindings.relink(&bytes, bytes.len()).unwrap();
    let restored = loaded.layout();
    let map = restored[1].tier_map(100_000).unwrap();
    assert_eq!(map, layout[1].tier_map(100_000).unwrap());
    let add = map
        .sites
        .iter()
        .find(|s| s.instruction.opcode.name == "op_add")
        .unwrap();
    let (id, point) = map.origin(add.instruction.pc.start, 0).unwrap();
    assert_eq!((id, point.line, point.column), ("lib", 3, 8));
    assert_eq!(
        text(lib)[add.instruction.expression.clone().unwrap()],
        text("x+1")
    );
    loaded.execute_value(100_000).unwrap();
}

#[test]
fn rejects_bad_edges_and_exhausted_work_without_publishing_partial_maps() {
    let src = format!(
        "function f(x){{try{{if(x){{ {} }}return x}}catch(e){{return 0}}}}f(1)",
        "x+=1;".repeat(80)
    );
    let script = compile(&text(&src)).unwrap();
    let mut layout = script.layout();
    let block = &mut layout[1];
    assert_eq!(block.tier_map(3), Err(LinkError::Limit));
    let map = block.tier_map(1_000_000).unwrap();
    assert!(
        map.sites
            .iter()
            .any(|s| s.out_of_line && s.instruction.branch_target.is_some())
    );
    for site in &map.sites {
        if let Some(target) = site.instruction.branch_target {
            assert!(map.at(target).is_some());
        }
    }
    block.handlers[0].target = block.bytes.len() + 1;
    assert!(matches!(
        block.tier_map(1_000_000),
        Err(LinkError::Invalid(_))
    ));
    assert_eq!(script.execute_value(100_000).unwrap().to_string(), "81");
}

#[test]
fn direct_eval_keeps_the_whole_frame_and_captures_stay_rooted() {
    let script = compile(&text("function f(){let x=42;return ()=>eval('x')} f()()")).unwrap();
    let layout = script.layout();
    let outer = layout[1].tier_map(100_000).unwrap();
    assert!(!outer.captured.is_empty());
    for &reg in outer.captured {
        assert!(outer.root_map(0).unwrap().contains(Slot::Local(reg)));
    }
    let inner = layout[2].tier_map(100_000).unwrap();
    assert!(matches!(inner.root_map(0), Err(LinkError::Unsupported(0))));
    assert_eq!(script.execute_value(100_000).unwrap().to_string(), "42");
}

#[test]
fn baseline_save_and_restore_use_the_linked_register_ranges() {
    use jsc_rs::{interpreter::RuntimeValue, values::ValueBits};
    let source = "function get(f,a,b){let k=a+b;return f(k)+a}get(x=>x,10,22)";
    let script = compile(&text(source)).unwrap();
    let layout = script.layout();
    let block = &layout[1];
    let map = block.tier_map(100_000).unwrap();
    let site = map
        .sites
        .iter()
        .find(|s| s.instruction.opcode.name == "op_call")
        .unwrap();
    let roots = map.root_map(site.instruction.pc.start).unwrap();
    let value = |n: usize| RuntimeValue::from(ValueBits::from_i32(n as i32 + 1));
    let mut locals: Vec<_> = (0..block.locals).map(value).collect();
    let mut args: Vec<_> = (0..6 + block.parameters).map(value).collect();
    let saved = roots.save(&locals, &args, &[]).unwrap();
    assert!(roots.save(&locals[1..], &args, &[]).is_err());
    locals.fill(value(999));
    args.fill(value(999));
    saved.restore(&mut locals, &mut args, &mut []).unwrap();
    for (i, x) in locals.iter().enumerate() {
        let live = site.live_in.contains(&!(i as i32));
        assert_eq!(
            x.to_string(),
            if live {
                value(i).to_string()
            } else {
                "undefined".into()
            }
        );
    }
    for (i, x) in args.iter().enumerate() {
        let live = i < 6 || site.live_in.contains(&(i as i32));
        assert_eq!(
            x.to_string(),
            if live {
                value(i).to_string()
            } else {
                "undefined".into()
            }
        );
    }
    assert_eq!(script.execute_value(100_000).unwrap().to_string(), "42");
}

#[test]
fn async_and_generator_resume_and_checkpoint_origins() {
    let s=compile(&text("function* g(a){yield a;return 42} function F(){} function run(x){return x instanceof F} run(g(1))")).unwrap();
    let layout = s.layout();
    let generator = layout[1].tier_map(100_000).unwrap();
    assert!(
        generator
            .sites
            .iter()
            .any(|s| s.instruction.opcode.name == "op_yield"
                && s.defs.len() == 2
                && s.fallthrough.is_some())
    );
    let map = layout[3].tier_map(100_000).unwrap();
    let site = map
        .sites
        .iter()
        .find(|s| s.instruction.opcode.name == "op_instanceof")
        .unwrap();
    let pc = site.instruction.pc.start;
    assert!(map.origin(pc, 0).is_some());
    assert_eq!(map.origin(pc, 0), map.origin(pc, 2));
    assert!(map.origin(pc, 3).is_none());
    let files = HashMap::from([
        (
            "main",
            "import {f} from './lib';export const answer=await f()",
        ),
        (
            "lib",
            "export async function f(){try{await 0;return 42}catch(e){throw e}}",
        ),
    ]);
    let graph = modules::link("main", &files)
        .unwrap()
        .compile_async()
        .unwrap();
    let mut origins = Vec::new();
    for block in graph.layout() {
        let map = block.tier_map(100_000).unwrap();
        for site in map
            .sites
            .iter()
            .filter(|s| s.instruction.opcode.name == "op_yield")
        {
            assert_eq!(site.defs, site.uses);
            assert!(site.fallthrough.is_some());
            origins.push(site.instruction.source_id.unwrap());
        }
    }
    assert!(origins.contains(&"lib") && origins.contains(&"main"));
    assert!(matches!(
        graph.execute(100_000).unwrap(),
        modules::Evaluation::Fulfilled(_)
    ));
}

#[test]
fn widened_instructions_have_one_entry_and_no_phantom_edges() {
    use jsc_rs::bytecode::{Value::Register, Width};
    use jsc_rs::emitter::{Emitter, opcode_id};
    let mut emitter = Emitter::new();
    emitter
        .emit_with_min_width(
            opcode_id("op_mov").unwrap(),
            &[Register(-1), Register(6)],
            Width::Wide32,
        )
        .unwrap();
    let ret = emitter.position();
    emitter
        .emit_with_min_width(opcode_id("op_ret").unwrap(), &[Register(-1)], Width::Wide16)
        .unwrap();
    let code = emitter.finish().unwrap();
    let script = compile(&text("")).unwrap();
    let mut block = script.layout().remove(0);
    block.bytes = &code.bytes;
    block.out_of_line = &code.out_of_line;
    block.metadata_counts = &code.metadata_counts;
    block.locals = 1;
    block.parameters = 1;
    let map = block.tier_map(1024).unwrap();
    assert_eq!(map.at(0).unwrap().instruction.width, Width::Wide32);
    assert_eq!(map.at(ret).unwrap().instruction.width, Width::Wide16);
    assert!(map.at(1).is_none() && map.at(ret + 1).is_none());
    assert_eq!(
        map.live_ranges[&6].as_slice(),
        std::slice::from_ref(&(0..ret))
    );
    assert_eq!(
        map.live_ranges[&-1].as_slice(),
        std::slice::from_ref(&(ret..code.bytes.len()))
    );
    let extra = std::collections::BTreeMap::from([(0, 1)]);
    block.out_of_line = &extra;
    assert_eq!(block.tier_map(1024), Err(LinkError::Invalid(0)));
    block.out_of_line = &code.out_of_line;
    block.captured = &[1];
    assert_eq!(block.tier_map(1024), Err(LinkError::Invalid(0)));
}

#[test]
fn aliased_formals_stay_rooted_after_direct_arguments_creation() {
    let script = compile(&text(
        "function f(x,y){arguments[0]=y;gc();return x}f(1,42)",
    ))
    .unwrap();
    let block = script.layout().remove(1);
    let map = block.tier_map(100_000).unwrap();
    assert!(
        map.sites
            .iter()
            .any(|s| s.instruction.opcode.name == "op_create_direct_arguments")
    );
    let ret = map
        .sites
        .iter()
        .find(|s| s.instruction.opcode.name == "op_ret" && s.reachable)
        .unwrap();
    let roots = map.root_map(ret.instruction.pc.start).unwrap();
    for arg in 6..8 {
        assert!(!ret.live_in.contains(&(arg as i32)));
        assert!(roots.contains(Slot::Argument(arg)));
    }
    assert_eq!(script.execute_value(100_000).unwrap().to_string(), "42");
}

#[test]
fn debugger_hook_keeps_resume_values_without_reading_the_scope_placeholder() {
    let source = include_str!("../evidence/04/link/debug.js");
    let script = compile(&text(source)).unwrap();
    let map = script.layout()[1].tier_map(100_000).unwrap();
    let hook = map
        .sites
        .iter()
        .find(|s| s.instruction.opcode.name == "op_debug")
        .unwrap();
    let next = map.at(hook.fallthrough.unwrap()).unwrap();
    assert!(hook.reachable && hook.handler.is_none());
    assert!(hook.uses.is_empty() && hook.defs.is_empty());
    assert!(!hook.live_in.is_empty());
    assert_eq!(hook.live_in, next.live_in);
    let (_, location) = map.origin(hook.instruction.pc.start, 0).unwrap();
    assert_eq!((location.line, location.column), (4, 9));
    let mut log = Vec::new();
    script
        .execute_value_with_output(100_000, |args| log.push(args[0].to_string()))
        .unwrap();
    assert_eq!(log, ["42"]);
}

#[test]
fn decodable_but_unsupported_vm_effects_do_not_publish_a_frame() {
    use jsc_rs::bytecode::Value::Register;
    use jsc_rs::emitter::{Emitter, opcode_id};
    let mut emitter = Emitter::new();
    emitter
        .emit(
            opcode_id("op_catch").unwrap(),
            &[Register(-1), Register(-2)],
        )
        .unwrap();
    emitter
        .emit(opcode_id("op_ret").unwrap(), &[Register(-2)])
        .unwrap();
    let code = emitter.finish().unwrap();
    let script = compile(&text("")).unwrap();
    let mut block = script.layout().remove(0);
    block.bytes = &code.bytes;
    block.metadata_counts = &code.metadata_counts;
    block.locals = 2;
    assert_eq!(block.linked_sites().unwrap().len(), 2);
    assert_eq!(block.tier_map(1024), Err(LinkError::Unsupported(0)));
}
