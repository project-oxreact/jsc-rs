// SPDX-License-Identifier: BSD-3-Clause
//! Exercise one opcode followed by ret on scalar locals without linked tables.
//! Unsupported here is specific to this invocation of Frame::execute.
use jsc_rs::{
    bytecode::{OPCODES, OperandKind as K, Value::*, Width, decode_at},
    emitter::{Emitter, encode, opcode_id},
    interpreter::{Error, Frame},
    values::ValueBits as Word,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ret = encode(
        opcode_id("op_ret").ok_or("missing op_ret")?,
        &[Register(-1)],
        Width::Narrow,
    )?;
    for op in OPCODES.iter().filter(|op| !op.is_prefix()) {
        print!("{}", op.id);
        for width in [Width::Narrow, Width::Wide16, Width::Wide32] {
            let values: Vec<_> = op
                .operands
                .iter()
                .map(|s| match s.kind {
                    K::VirtualRegister => Register(-1),
                    K::Int => Int(0),
                    K::Bool => Bool(false),
                    K::BoundLabel => BranchOffset(op.size(width) as i32),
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
                    _ => Unsigned(0),
                })
                .collect();
            let mut stream = encode(op.id, &values, width)?;
            let decoded = decode_at(&stream, 0)?;
            assert_eq!(decoded.width(), width);
            assert_eq!(decoded.opcode(), op);
            let operands: Vec<_> = decoded.operands().map(|s| s.value).collect();
            assert_eq!(operands, values);
            assert_eq!(
                encode(decoded.opcode().id, &operands, decoded.width())?,
                stream
            );
            stream.extend_from_slice(&ret);
            // The real emitter supplies its own metadata slot. Compare
            // its validated stream with the independent literal encoding.
            let mut emitter = Emitter::new();
            let count = values.len() - usize::from(op.has_metadata());
            emitter.emit_with_min_width(op.id, &values[..count], width)?;
            emitter.emit(
                opcode_id("op_ret").ok_or("missing op_ret")?,
                &[Register(-1)],
            )?;
            let code = emitter.finish()?;
            assert_eq!(stream, code.bytes);
            let mut frame = Frame {
                locals: &mut [Word::from_i32(1); 16],
                arguments: &[Word::from_i32(1); 16],
                constants: &[Word::from_i32(1); 16],
                jumps: &Default::default(),
            };
            let result = match frame.execute(&code.bytes, 10) {
                Ok(_) => "returned",
                Err(Error::Unsupported { .. }) => "unsupported",
                Err(Error::Thrown { .. }) => "threw",
                Err(Error::BadRegister(_)) => "register",
                Err(Error::NonScalar) => "non-scalar",
                Err(Error::Heap) => "heap",
                Err(Error::Property) => "property",
                Err(Error::BudgetExceeded(_)) => "budget",
                Err(error) => return Err(format!("{} {width:?}: {error:?}", op.name).into()),
            };
            print!("\t{result}");
        }
        println!();
    }
    Ok(())
}
