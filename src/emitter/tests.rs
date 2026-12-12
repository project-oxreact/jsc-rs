// SPDX-License-Identifier: BSD-3-Clause

use super::*;
use crate::bytecode::{FIRST_CONSTANT_REGISTER, GET_BY_ID, WIDE16, WIDE32, instructions};
use Value::*;
use Width::*;

const JMP: u8 = 72;
const JFALSE: u8 = 74;
const RET: u8 = 107;
const NOP: u8 = 130;
const ENTER: u8 = 135;
const ADD: u8 = 161;
const GET: [Value; 4] = [Register(-6), Register(6), Unsigned(0), Unsigned(1)];

#[test]
fn round_trip_every_schema_field_at_each_width() {
    use OperandKind as K;
    for op in OPCODES.iter().filter(|op| !op.is_prefix()) {
        let values: Vec<_> = op
            .operands
            .iter()
            .map(|spec| match spec.kind {
                K::VirtualRegister => Register(-7),
                K::Int => Int(127),
                K::BoundLabel => BranchOffset(-8),
                K::Bool => Bool(true),
                K::OperandTypes => OperandTypes {
                    first: 126,
                    second: 3,
                },
                K::PutByIdFlags => PutByIdFlags {
                    direct: true,
                    strict: false,
                },
                K::GetPutInfo => GetPutInfo {
                    resolve_type: 12,
                    initialization_mode: 2,
                    resolve_mode: 1,
                    strict: true,
                },
                _ => Unsigned(1),
            })
            .collect();
        for width in [Narrow, Wide16, Wide32] {
            let bytes = encode(op.id, &values, width).unwrap();
            let item = decode_at(&bytes, 0).unwrap();
            assert_eq!(item.opcode(), op);
            assert_eq!(item.width(), width);
            assert_eq!(item.next_offset(), bytes.len());
            assert!(
                item.operands().map(|o| o.value).eq(values.iter().copied()),
                "{}",
                op.name
            );
        }
    }
}

#[test]
fn automatic_register_widths_and_constants() {
    let first = FIRST_CONSTANT_REGISTER;
    for (offset, width, raw) in [
        (i32::MIN, Wide32, 0x8000_0000),
        (-32769, Wide32, 0xffff_7fff),
        (-32768, Wide16, 0x8000),
        (-129, Wide16, 0xff7f),
        (-128, Narrow, 0x80),
        (15, Narrow, 15),
        (16, Wide16, 16),
        (63, Wide16, 63),
        (64, Wide32, 64),
        (first, Narrow, 16),
        (first + 111, Narrow, 127),
        (first + 112, Wide16, 176),
        (first + 32703, Wide16, 32767),
        (first + 32704, Wide32, 0x4000_7fc0),
        (i32::MAX, Wide32, 0x7fff_ffff),
    ] {
        let bytes = encode(RET, &[Register(offset)], Narrow).unwrap();
        let op = decode_at(&bytes, 0).unwrap();
        assert_eq!(op.width(), width);
        let slot = op.operands().next().unwrap();
        assert_eq!(slot.raw, raw);
        assert_eq!(slot.value, Register(offset));
    }
}

#[test]
fn packed_values_and_signed_fits() {
    let add = |first, second| {
        encode(
            ADD,
            &[
                Register(-6),
                Register(6),
                Register(7),
                Unsigned(0),
                OperandTypes { first, second },
            ],
            Narrow,
        )
        .unwrap()
    };
    assert_eq!(add(3, 126), [ADD, 250, 6, 7, 0, 0x30]);
    assert_eq!(add(16, 3), [WIDE16, ADD, 250, 255, 6, 0, 7, 0, 0, 0, 16, 3]);
    assert_eq!(add(0, 1)[0], WIDE16);
    for (n, width) in [
        (-129, Wide16),
        (-128, Narrow),
        (127, Narrow),
        (128, Wide16),
        (32768, Wide32),
    ] {
        let bytes = encode(25, &[Int(n), Unsigned(0)], Narrow).unwrap();
        assert_eq!(decode_at(&bytes, 0).unwrap().width(), width);
    }
    let bytes = encode(25, &[Int(-1), Unsigned(0)], Wide32).unwrap();
    assert_eq!(
        decode_at(&bytes, 0)
            .unwrap()
            .operands()
            .next()
            .unwrap()
            .value,
        Int(-1)
    );
}

#[test]
fn metadata_ids_are_per_opcode_and_participate_in_width_selection() {
    let mut e = Emitter::new();
    for _ in 0..=65536 {
        e.emit(GET_BY_ID, &GET).unwrap();
    }
    e.emit(34, &[Register(-1), Unsigned(0)]).unwrap();
    let code = e.finish().unwrap();
    assert_eq!(code.metadata_counts[22], 65537);
    assert_eq!(code.metadata_counts[34], 1);
    for (index, item) in instructions(&code.bytes).enumerate() {
        let op = item.unwrap();
        let id = if index == 65537 { 0 } else { index as u32 };
        assert_eq!(op.metadata_id(), Some(id));
        assert_eq!(
            op.width(),
            match id {
                0..=255 => Narrow,
                256..=65535 => Wide16,
                _ => Wide32,
            }
        );
    }
}

#[test]
fn checked_writes_and_patches_are_atomic() {
    let mut e = Emitter::new();
    for id in [195, 255, WIDE16, WIDE32] {
        assert_eq!(e.emit(id, &[]), Err(EmitError::InvalidOpcode(id)));
    }
    assert!(matches!(
        e.emit(GET_BY_ID, &GET[..3]),
        Err(EmitError::OperandCount { .. })
    ));
    let mut bad = GET;
    bad[3] = Register(1);
    assert!(matches!(
        e.emit(GET_BY_ID, &bad),
        Err(EmitError::InvalidOperand {
            field: "valueProfile",
            ..
        })
    ));
    assert!(e.emit(118, &[Unsigned(9), Register(-1)]).is_err());
    assert!(
        e.emit(189, &[Register(-1), Register(6), Unsigned(256)])
            .is_err()
    );
    assert_eq!(e.position(), 0);
    let a = e.emit(GET_BY_ID, &GET).unwrap();
    let b = e.emit_with_min_width(GET_BY_ID, &GET, Wide16).unwrap();
    assert_eq!(b.offset(), 6);
    assert!(e.patch(a, 2, Unsigned(256)).is_err());
    assert!(e.patch(a, 4, Unsigned(77)).is_err());
    assert!(e.patch(a, usize::MAX, Unsigned(0)).is_err());
    assert!(e.patch(b, 1, Unsigned(7)).is_err());
    e.patch(b, 2, Unsigned(0xabcd)).unwrap();
    assert_eq!(
        Emitter::new().patch(a, 0, Register(1)),
        Err(EmitError::ForeignHandle)
    );
    let code = e.finish().unwrap();
    assert_eq!(&code.bytes[..6], &[22, 250, 6, 0, 1, 0]);
    let get = decode_at(&code.bytes, 6).unwrap().as_get_by_id().unwrap();
    assert_eq!((get.property, get.metadata_id), (0xabcd, 1));
}

#[test]
fn every_label_opcode_patches_the_generated_slot() {
    let mut e = Emitter::new();
    let end = e.new_label();
    let mut sites = Vec::new();
    for op in &OPCODES {
        let Some(slot) = op
            .operands
            .iter()
            .position(|s| s.kind == OperandKind::BoundLabel)
        else {
            continue;
        };
        let args = vec![Register(-1); slot];
        sites.push(e.branch(op.id, &args, end).unwrap());
    }
    assert_eq!(sites.len(), 24);
    let target = e.position();
    e.bind(end).unwrap();
    e.emit(NOP, &[]).unwrap();
    let code = e.finish().unwrap();
    for site in sites {
        let ins = decode_at(&code.bytes, site.offset()).unwrap();
        assert_eq!(ins.branch_target(|_| None), Ok(Some(target)));
        assert_eq!(ins.metadata_id(), ins.opcode().has_metadata().then_some(0));
    }
}

#[test]
fn forward_fixups_share_a_label_and_keep_their_original_widths() {
    let mut e = Emitter::new();
    let end = e.new_label();
    let first = e.branch(JMP, &[], end).unwrap();
    let wide = e.branch(JFALSE, &[Register(16)], end).unwrap();
    let widest = e.branch(JFALSE, &[Register(64)], end).unwrap();
    for _ in 0..32768 {
        e.emit(NOP, &[]).unwrap();
    }
    let last = e.branch(50, &[Register(-1), Register(6)], end).unwrap();
    assert!(e.patch(last, 2, BranchOffset(4)).is_err());
    let target = e.position();
    e.bind(end).unwrap();
    e.emit(NOP, &[]).unwrap();
    let code = e.finish().unwrap();
    assert_eq!(code.out_of_line.len(), 2);
    for site in [first, wide, widest, last] {
        let op = decode_at(&code.bytes, site.offset()).unwrap();
        assert_eq!(
            op.branch_target(|at| code.out_of_line.get(&at).copied()),
            Ok(Some(target))
        );
    }
    assert_eq!(&code.bytes[last.offset()..target], &[50, 255, 6, 5, 0]);
}

#[test]
fn backward_labels_widen_and_forward_labels_spill_at_signed_limits() {
    for (distance, width) in [
        (127, Narrow),
        (128, Narrow),
        (129, Wide16),
        (32768, Wide16),
        (32769, Wide32),
    ] {
        let mut e = Emitter::new();
        let start = e.new_label();
        let end = e.new_label();
        e.bind(start).unwrap();
        e.branch(JMP, &[], end).unwrap();
        while e.position() < distance {
            e.emit(NOP, &[]).unwrap();
        }
        e.bind(end).unwrap();
        e.branch(JMP, &[], start).unwrap();
        let code = e.finish().unwrap();
        assert_eq!(code.out_of_line.contains_key(&0), distance > 127);
        let back = decode_at(&code.bytes, distance).unwrap();
        assert_eq!(back.width(), width);
        assert_eq!(back.branch_target(|_| None), Ok(Some(0)));
    }
}

#[test]
fn label_and_target_errors() {
    let mut e = Emitter::new();
    let l = e.new_label();
    assert_eq!(Emitter::new().bind(l), Err(EmitError::ForeignHandle));
    assert_eq!(e.branch(NOP, &[], l), Err(EmitError::NotBranch(NOP)));
    assert_eq!(e.emit(JMP, &[BranchOffset(0)]), Err(EmitError::ZeroJump));
    e.branch(JMP, &[], l).unwrap();
    assert_eq!(e.finish().unwrap_err(), EmitError::Unbound(l));
    let mut e = Emitter::new();
    let l = e.new_label();
    e.branch(JMP, &[], l).unwrap();
    e.bind(l).unwrap();
    assert_eq!(e.bind(l), Err(EmitError::AlreadyBound(l)));
    assert_eq!(e.branch(JMP, &[], l), Err(EmitError::ZeroJump));
    assert!(matches!(
        e.finish(),
        Err(EmitError::InvalidStream(
            DecodeError::TargetOutOfBounds { .. }
        ))
    ));
    let mut e = Emitter::new();
    e.emit(JMP, &[BranchOffset(1)]).unwrap();
    assert!(matches!(
        e.finish(),
        Err(EmitError::InvalidStream(
            DecodeError::NotInstructionBoundary { .. }
        ))
    ));
}

// These are complete function bodies from the pinned JSCOnly shell's disk
// cache, including hidden metadata slots. Set JSC_RS_JSC=/path/to/bin/jsc
// when running cargo test to also compare to a fresh compilation.
#[test]
fn differential_jsc_function_bodies() {
    let mut add = Emitter::new();
    add.emit(ENTER, &[]).unwrap();
    add.emit(
        ADD,
        &[
            Register(-6),
            Register(6),
            Register(7),
            Unsigned(0),
            OperandTypes {
                first: 126,
                second: 126,
            },
        ],
    )
    .unwrap();
    add.emit(RET, &[Register(-6)]).unwrap();
    let add = add.finish().unwrap();
    assert_eq!(add.bytes, [135, 161, 250, 6, 7, 0, 0, 107, 250]);

    let mut choose = Emitter::new();
    let second = choose.new_label();
    choose.emit(ENTER, &[]).unwrap();
    choose.branch(JFALSE, &[Register(7)], second).unwrap();
    choose.emit(GET_BY_ID, &GET).unwrap();
    choose.emit(RET, &[Register(-6)]).unwrap();
    choose.bind(second).unwrap();
    choose
        .emit(
            GET_BY_ID,
            &[Register(-6), Register(6), Unsigned(1), Unsigned(2)],
        )
        .unwrap();
    choose.emit(RET, &[Register(-6)]).unwrap();
    let choose = choose.finish().unwrap();
    assert_eq!(
        choose.bytes,
        [
            135, 74, 7, 11, 22, 250, 6, 0, 1, 0, 107, 250, 22, 250, 6, 1, 2, 1, 107, 250
        ]
    );

    let mut long = Emitter::new();
    let skip = long.new_label();
    long.emit(ENTER, &[]).unwrap();
    long.branch(JFALSE, &[Register(7)], skip).unwrap();
    let mut expected = vec![135, 74, 7, 0];
    for id in 0..25 {
        long.emit(
            11,
            &[
                Register(6),
                Unsigned(0),
                Register(7),
                PutByIdFlags {
                    direct: false,
                    strict: false,
                },
            ],
        )
        .unwrap();
        expected.extend([11, 6, 0, 7, 0, id]);
    }
    long.bind(skip).unwrap();
    long.emit(GET_BY_ID, &GET).unwrap();
    long.emit(RET, &[Register(-6)]).unwrap();
    let long = long.finish().unwrap();
    expected.extend([22, 250, 6, 0, 1, 0, 107, 250]);
    assert_eq!(long.bytes, expected);
    assert_eq!(long.out_of_line, BTreeMap::from([(1, 153)]));

    let return_arg = |offset| {
        let mut e = Emitter::new();
        e.emit(ENTER, &[]).unwrap();
        e.emit(RET, &[Register(offset)]).unwrap();
        e.finish().unwrap()
    };
    let wide16 = return_arg(16);
    let wide32 = return_arg(64);
    assert_eq!(wide16.bytes, [135, 132, 107, 16, 0]);
    assert_eq!(wide32.bytes, [135, 134, 107, 64, 0, 0, 0]);

    if let Some(shell) = std::env::var_os("JSC_RS_JSC") {
        compare_shell(shell, &[add, choose, long, wide16, wide32]);
    }
}

fn compare_shell(shell: std::ffi::OsString, bodies: &[Bytecode]) {
    use std::{fs, process::Command};
    let mut source = String::from(
        "function add(a,b){return a+b} add(1,2);
         function choose(o,b){if(b)return o.x;return o.y} choose({x:1},1);
         function long(o,b){if(b){",
    );
    source.push_str(&"o.x=b;".repeat(25));
    source.push_str("}return o.x} long({},1);");
    for n in [11, 59] {
        let args = (1..=n)
            .map(|i| format!("a{i}"))
            .collect::<Vec<_>>()
            .join(",");
        source.push_str(&format!(
            "function wide{n}({args}){{return a{n}}} wide{n}();"
        ));
    }

    // Never reuse an existing cache. A cache hit would bypass the generator.
    let dir = std::env::current_dir()
        .unwrap()
        .join("target")
        .join(format!("jsc-emitter-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let script = dir.join("streams.js");
    fs::write(&script, source).unwrap();
    let result = Command::new(shell)
        .args(["--useJIT=false", "--dumpGeneratedBytecodes=true"])
        .arg(format!("--diskCachePath={}", dir.display()))
        .arg(&script)
        .output()
        .unwrap();
    let dump = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{dump}");
    let path = fs::read_dir(&dir)
        .unwrap()
        .map(|p| p.unwrap().path())
        .find(|p| p.extension().is_some_and(|s| s == "bytecode-cache"))
        .unwrap();
    let cache = fs::read(&path).unwrap();
    fs::remove_file(path).unwrap();
    fs::remove_file(script).unwrap();
    fs::remove_dir(dir).unwrap();

    for body in bodies {
        assert!(
            cache.windows(body.bytes.len()).any(|w| w == body.bytes),
            "missing {body:?} in {dump}"
        );
    }
    assert!(dump.contains("targetLabel:153(->154)"), "{dump}");
}
