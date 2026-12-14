// SPDX-License-Identifier: BSD-3-Clause

use super::*;

const NOP: u8 = 130;
const JMP: u8 = 72;

fn encode(width: Width, id: u8, slots: &[u32]) -> Vec<u8> {
    let mut bytes = match width {
        Width::Narrow => vec![id],
        Width::Wide16 => vec![132, id],
        Width::Wide32 => vec![134, id],
    };
    for slot in slots {
        bytes.extend_from_slice(&slot.to_le_bytes()[..width as usize]);
    }
    bytes
}

#[test]
fn pinned_schema() {
    assert_eq!(OPCODES.len(), 195);
    assert_eq!((WIDE16, WIDE32, GET_BY_ID), (132, 134, 22));
    assert_eq!(OPCODES[132].name, "op_wide16");
    assert_eq!(OPCODES[134].name, "op_wide32");
    assert_eq!(OPCODES[194].name, "op_unsigned");
    let checkpoints = [2, 2, 2, 3, 2, 2, 2, 2, 3];
    for (index, op) in OPCODES.iter().enumerate() {
        assert_eq!(usize::from(op.id), index);
        assert_eq!(op.checkpoints, *checkpoints.get(index).unwrap_or(&1));
        if op.is_prefix() {
            assert!(op.checkpoint_names().is_empty());
        } else {
            let names = op.checkpoint_names();
            assert_eq!(names.len(), usize::from(op.checkpoints));
            for (step, name) in names.iter().enumerate() {
                assert!(!name.is_empty() && !names[..step].contains(name));
            }
        }
        assert_eq!(op.has_metadata(), index < 52);
        assert_eq!(
            op.operands.last().is_some_and(|s| s.name == "metadataID"),
            index < 52
        );
    }
    assert_eq!(
        OPCODES.iter().map(|op| op.operands.len()).sum::<usize>(),
        677
    );
    assert_eq!(
        OPCODES[3].checkpoint_names(),
        ["computeNext", "getDone", "getValue"]
    );
    assert_eq!(
        OPCODES[5].checkpoint_names(),
        ["determiningArgCount", "makeCall"]
    );
    assert_eq!(
        OPCODES[8].checkpoint_names(),
        ["getHasInstance", "getPrototype", "instanceof"]
    );
    assert_eq!(OPCODES[3].size(Width::Wide32), 42);
}

#[test]
fn every_instruction_at_every_width_and_truncation() {
    for op in OPCODES.iter().filter(|op| !op.is_prefix()) {
        for width in [Width::Narrow, Width::Wide16, Width::Wide32] {
            let slots = vec![1; op.operands.len()];
            let encoded = encode(width, op.id, &slots);
            for end in 0..encoded.len() {
                let error = decode_at(&encoded[..end], 0).unwrap_err();
                assert!(
                    matches!(error, DecodeError::Truncated { available, needed, .. }
                    if available == end && needed > end),
                    "{error:?}"
                );
            }
            let mut stream = vec![NOP];
            stream.extend_from_slice(&encoded);
            stream.push(NOP);
            let item = decode_at(&stream, 1).unwrap();
            assert_eq!(item.opcode(), op);
            assert_eq!(item.width(), width);
            assert_eq!(item.bytes(), encoded);
            assert_eq!(item.next_offset(), stream.len() - 1);
            assert_eq!(item.operands().len(), slots.len());
            assert!(item.operands().all(|slot| slot.raw == 1));
            for (i, slot) in item.operands().enumerate() {
                let register = match slot.value {
                    Value::Register(reg) => Some(reg),
                    _ => None,
                };
                assert_eq!(item.register(i), register, "{op:?} {width:?} {i}");
            }
            assert_eq!(item.register(slots.len()), None);
            assert_eq!(item.register(usize::MAX), None);
            assert_eq!(item.metadata_id(), op.has_metadata().then_some(1));
            assert_eq!(item.as_get_by_id().is_some(), op.id == GET_BY_ID);
        }
    }
}

#[test]
fn get_by_id_at_all_widths() {
    for (width, size, base, max) in [
        (Width::Narrow, 6, 17, 0xff),
        (Width::Wide16, 12, 65, 0xffff),
        (Width::Wide32, 22, 0x4000_0001, u32::MAX),
    ] {
        let bytes = encode(width, 22, &[max, base, max - 2, max - 1, max]);
        let op = decode_at(&bytes, 0).unwrap();
        assert_eq!(op.size(), size);
        assert_eq!(op.opcode().name, "op_get_by_id");
        assert_eq!(
            op.operands().map(|o| o.spec.name).collect::<Vec<_>>(),
            ["dst", "base", "property", "valueProfile", "metadataID"]
        );
        assert_eq!(
            op.as_get_by_id(),
            Some(GetById {
                dst: -1,
                base: FIRST_CONSTANT_REGISTER + 1,
                property: max - 2,
                value_profile: max - 1,
                metadata_id: max,
            })
        );
    }
}

#[test]
fn register_boundaries_and_integer_conversion() {
    for (width, first, min, max, integer) in [
        (Width::Narrow, 16, -128, 127, 255),
        (Width::Wide16, 64, -32768, 32767, 65535),
        (Width::Wide32, 0x4000_0000, i32::MIN, i32::MAX, -1),
    ] {
        for (raw, expected) in [
            (min, min),
            (-1, -1),
            (first - 1, first - 1),
            (first, FIRST_CONSTANT_REGISTER),
            (max, FIRST_CONSTANT_REGISTER + (max - first)),
        ] {
            // op_get_argument: VirtualRegister, int, unsigned.
            let bytes = encode(width, 52, &[raw as u32, u32::MAX, 0]);
            let instruction = decode_at(&bytes, 0).unwrap();
            assert_eq!(instruction.register(0), Some(expected));
            assert_eq!(instruction.register(1), None);
            let mut slots = instruction.operands();
            assert_eq!(slots.next().unwrap().value, Value::Register(expected));
            assert_eq!(slots.next().unwrap().value, Value::Int(integer));
        }
    }
}

#[test]
fn packed_fields_normalize_across_widths() {
    for width in [Width::Narrow, Width::Wide16, Width::Wide32] {
        let types = if width == Width::Narrow { 0x03 } else { 0x037e };
        let add = encode(width, 161, &[0, 0, 0, 0, types]);
        assert_eq!(
            decode_at(&add, 0)
                .unwrap()
                .operands()
                .next_back()
                .unwrap()
                .value,
            Value::OperandTypes {
                first: 0x7e,
                second: 3
            }
        );

        let info = if width == Width::Wide32 {
            0x4010_0802
        } else {
            0x95
        };
        let scope = encode(width, 32, &[0, 0, 0, info, 42, 0, 1]);
        assert_eq!(
            decode_at(&scope, 0)
                .unwrap()
                .operands()
                .nth(3)
                .unwrap()
                .value,
            Value::GetPutInfo {
                resolve_type: 2,
                initialization_mode: 2,
                resolve_mode: 1,
                strict: true
            }
        );

        let put = encode(width, 11, &[0, 0, 0, 2, 1]);
        assert_eq!(
            decode_at(&put, 0).unwrap().operands().nth(3).unwrap().value,
            Value::PutByIdFlags {
                direct: false,
                strict: true
            }
        );
    }
}

#[test]
fn all_label_slots_use_the_instruction_start() {
    let mut count = 0;
    for op in &OPCODES {
        let Some(index) = op
            .operands
            .iter()
            .position(|s| s.kind == OperandKind::BoundLabel)
        else {
            continue;
        };
        count += 1;
        for width in [Width::Narrow, Width::Wide16, Width::Wide32] {
            let mut slots = vec![1; op.operands.len()];
            slots[index] = u32::MAX;
            let mut stream = vec![NOP];
            stream.extend(encode(width, op.id, &slots));
            assert_eq!(
                decode_at(&stream, 1).unwrap().branch_target(|_| None),
                Ok(Some(0))
            );
            validate_branches(&stream, |_| None).unwrap();
        }
    }
    assert_eq!(count, 24);
}

#[test]
fn mixed_widths_and_out_of_line_jumps() {
    // jtrue -> jmp -> jneq_ptr -> jtrue. The latter has a trailing metadata ID.
    let stream = [132, 73, 0xff, 0xff, 6, 0, JMP, 0, 50, 1, 2, 248, 99];
    let ops = instructions(&stream)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        ops.iter().map(|op| op.offset()).collect::<Vec<_>>(),
        [0, 6, 8]
    );
    assert_eq!(ops[0].branch_target(|_| None), Ok(Some(6)));
    assert_eq!(
        ops[1].branch_target(|_| None),
        Err(DecodeError::MissingJumpOffset { offset: 6 })
    );
    assert_eq!(ops[2].branch_target(|_| None), Ok(Some(0)));
    assert_eq!(ops[2].metadata_id(), Some(99));
    validate_branches(&stream, |offset| {
        assert_eq!(offset, 6);
        Some(2)
    })
    .unwrap();
    assert_eq!(
        validate_branches(&stream, |_| Some(-5)),
        Err(DecodeError::NotInstructionBoundary {
            offset: 6,
            target: 1
        })
    );
    // op_switch_imm supplies a table index, not an inline label.
    assert_eq!(
        decode_at(&[95, 255, 0], 0).unwrap().branch_target(|_| None),
        Ok(None)
    );
}

#[test]
fn reject_targets_before_start_at_end_or_in_an_operand() {
    for delta in [i32::MIN, -1, 6, i32::MAX] {
        let bytes = encode(Width::Wide32, JMP, &[delta as u32]);
        assert_eq!(
            validate_branches(&bytes, |_| None),
            Err(DecodeError::TargetOutOfBounds {
                offset: 0,
                displacement: delta
            })
        );
    }
    assert_eq!(
        validate_branches(&[JMP, 1], |_| None),
        Err(DecodeError::NotInstructionBoundary {
            offset: 0,
            target: 1
        })
    );
}

#[test]
fn malformed_headers_and_iteration_stop() {
    assert_eq!(instructions(&[]).count(), 0);
    assert_eq!(
        decode_at(&[], usize::MAX).unwrap_err(),
        DecodeError::Truncated {
            offset: usize::MAX,
            needed: 1,
            available: 0
        }
    );
    for prefix in [132, 134] {
        for id in [132, 134] {
            assert_eq!(
                decode_at(&[prefix, id], 0).unwrap_err(),
                DecodeError::NestedPrefix { offset: 0, id }
            );
        }
        for id in 195..=255 {
            for bad in [&[id][..], &[prefix, id][..]] {
                assert_eq!(
                    decode_at(bad, 0).unwrap_err(),
                    DecodeError::UnknownOpcode { offset: 0, id }
                );
            }
        }
    }
    let bytes = [NOP, 134, 22, 1, NOP];
    let mut iter = instructions(&bytes);
    assert_eq!(iter.next().unwrap().unwrap().size(), 1);
    assert_eq!(
        iter.next().unwrap().unwrap_err(),
        DecodeError::Truncated {
            offset: 1,
            needed: 22,
            available: 4
        }
    );
    assert!(iter.next().is_none());
}
