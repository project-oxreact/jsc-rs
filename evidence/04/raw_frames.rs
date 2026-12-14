// SPDX-License-Identifier: BSD-3-Clause
//! Exercise one opcode followed by ret on scalar locals without linked tables.
//! Unsupported here is specific to this invocation of Frame::execute.
use jsc_rs::{
    bytecode::{OPCODES, OperandKind as K, Value::*, Width, decode_at},
    emitter::{encode, opcode_id},
    interpreter::{Error, Frame},
    values::ValueBits as Word,
};

fn main() {
    let ret = encode(opcode_id("op_ret").unwrap(), &[Register(-1)], Width::Narrow).unwrap();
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
            let mut stream = encode(op.id, &values, width).unwrap();
            let decoded = decode_at(&stream, 0).unwrap();
            assert_eq!(decoded.width(), width);
            assert_eq!(decoded.opcode(), op);
            assert!(decoded.operands().map(|s| s.value).eq(values));
            stream.extend_from_slice(&ret);
            let mut frame = Frame {
                locals: &mut [Word::from_i32(1); 16],
                arguments: &[Word::from_i32(1); 16],
                constants: &[Word::from_i32(1); 16],
                jumps: &Default::default(),
            };
            let result = match frame.execute(&stream, 10) {
                Ok(_) => "returned",
                Err(Error::Unsupported { .. }) => "unsupported",
                Err(Error::Thrown { .. }) => "threw",
                Err(Error::BadRegister(_)) => "register",
                Err(Error::NonScalar) => "non-scalar",
                Err(Error::Heap) => "heap",
                Err(Error::Property) => "property",
                Err(Error::BudgetExceeded(_)) => "budget",
                Err(error) => panic!("{} {width:?}: {error:?}", op.name),
            };
            print!("\t{result}");
        }
        println!();
    }
}
