// SPDX-License-Identifier: BSD-3-Clause
//! Constant expressions (`parseInitExpr` and the extended constant expression
//! parser): one instruction that names its value outright, or a sequence of
//! the constant instructions, which the function validator types and which is
//! evaluated at instantiation.

use super::super::types;
use super::{ConstExpr, ConstOp, ParseResult, SectionParser, ValType, coarse_ref};
use crate::wasm::Reader;
use crate::wasm_module::{Error, ErrorKind, error};
use crate::wasm_validate::{self, ConstantError};

const END: u8 = 0x0b;

impl SectionParser<'_, '_> {
    /// Parses a constant expression for a place of type `expected`, returning
    /// it and its type. A lone instruction has its own type, which the caller
    /// checks; a longer one is typed against `expected`.
    pub(super) fn parse_init_expr(
        &mut self,
        expected: ValType,
    ) -> ParseResult<(ConstExpr, ValType)> {
        let start = self.position();
        let bytes = self.reader.remaining();
        let Some(opcode) = self.reader.parse_uint8() else {
            return Err(self.malformed("can't get init_expr's opcode"));
        };
        // The garbage collection instructions are only extended forms.
        if opcode != 0xfb {
            let (op, ty) = self.constant(opcode)?;
            let Some(next) = self.reader.peek_uint8() else {
                return Err(self.malformed("can't get init_expr's end opcode"));
            };
            if next == END {
                let _ = self.reader.parse_uint8();
                if let Some(expr) = single(op) {
                    return Ok((expr, ty));
                }
                return Ok((self.keep(vec![op]), ty));
            }
        }
        wasm_validate::constant_expression(self.module, bytes, expected)
            .map_err(|failure| constant_error(start, failure))?;
        // Typed above: what is left is to decode the operations.
        self.reader = Reader::new(bytes);
        self.window_start = start;
        let mut code = Vec::new();
        let mut allocations = Vec::new();
        loop {
            let Some(opcode) = self.reader.parse_uint8() else {
                return Err(self.malformed("can't get init_expr's end opcode"));
            };
            match opcode {
                END => break,
                0x01 => {}
                0x6a => code.push(ConstOp::I32Add),
                0x6b => code.push(ConstOp::I32Sub),
                0x6c => code.push(ConstOp::I32Mul),
                0x7c => code.push(ConstOp::I64Add),
                0x7d => code.push(ConstOp::I64Sub),
                0x7e => code.push(ConstOp::I64Mul),
                0xfb => {
                    self.gc_constant(&mut code)?;
                    if matches!(
                        code.last(),
                        Some(
                            ConstOp::StructNew(_)
                                | ConstOp::StructNewDefault(_)
                                | ConstOp::ArrayNew(_)
                                | ConstOp::ArrayNewDefault(_)
                                | ConstOp::ArrayNewFixed(..)
                        )
                    ) {
                        allocations.push(start + self.reader.offset());
                    }
                }
                _ => code.push(self.constant(opcode)?.0),
            }
        }
        self.module.const_allocations.push(allocations);
        Ok((self.keep(code), expected))
    }

    fn keep(&mut self, code: Vec<ConstOp>) -> ConstExpr {
        let index = self.module.const_exprs.len() as u32;
        self.module.const_exprs.push(code);
        ConstExpr::Extended(index)
    }

    /// An instruction that pushes one value without operands.
    fn constant(&mut self, opcode: u8) -> ParseResult<(ConstOp, ValType)> {
        Ok(match opcode {
            0x41 => {
                let Some(constant) = self.reader.parse_var_int32() else {
                    return Err(
                        self.malformed("can't get constant value for init_expr's i32.const")
                    );
                };
                (ConstOp::I32(constant), ValType::I32)
            }
            0x42 => {
                let Some(constant) = self.reader.parse_var_int64() else {
                    return Err(
                        self.malformed("can't get constant value for init_expr's i64.const")
                    );
                };
                (ConstOp::I64(constant), ValType::I64)
            }
            0x43 => {
                let Some(constant) = self.reader.parse_uint32() else {
                    return Err(
                        self.malformed("can't get constant value for init_expr's f32.const")
                    );
                };
                (ConstOp::F32(constant), ValType::F32)
            }
            0x44 => {
                let Some(constant) = self.reader.parse_uint64() else {
                    return Err(
                        self.malformed("can't get constant value for init_expr's f64.const")
                    );
                };
                (ConstOp::F64(constant), ValType::F64)
            }
            0xfd if !crate::wasm::simd_enabled() => {
                return Err(self.malformed("SIMD must be enabled"));
            }
            0xfd => {
                let Some(sub) = self.reader.parse_uint8() else {
                    return Err(self.malformed("can't get init_expr's simd opcode"));
                };
                if sub != 0x0c {
                    return Err(self.malformed(format!("unknown init_expr simd opcode {opcode}")));
                }
                let Some(bits) = self.reader.parse_imm_byte_array16() else {
                    return Err(self.malformed("get constant value for init_expr's v128.const"));
                };
                let bits = u128::from_le_bytes(bits);
                (
                    ConstOp::V128(bits as u64, (bits >> 64) as u64),
                    ValType::V128,
                )
            }
            0x23 => {
                let Some(index) = self.reader.parse_var_uint32() else {
                    return Err(self.malformed("can't get get_global's index"));
                };
                let Some(global) = self.module.globals.get(index as usize) else {
                    return Err(self.malformed(format!(
                        "get_global's index {index} exceeds the number of globals {}",
                        self.module.globals.len()
                    )));
                };
                if global.ty.mutable {
                    return Err(
                        self.malformed(format!("get_global import kind index {index} is mutable "))
                    );
                }
                (ConstOp::GlobalGet(index), global.ty.precise)
            }
            0xd0 => {
                let module = &*self.module;
                let heap = types::read_heap_type(&mut self.reader, |index| module.heap_type(index));
                let Some(heap) = heap else {
                    return Err(
                        self.malformed("ref.null heaptype must be funcref, externref or type_idx")
                    );
                };
                let ty = ValType::reference(true, heap);
                (ConstOp::RefNull(coarse_ref(ty)), ty)
            }
            0xd2 => {
                let Some(index) = self.reader.parse_var_uint32() else {
                    return Err(self.malformed("can't get ref.func index"));
                };
                let Some(&raw_type) = self.module.function_types.get(index as usize) else {
                    return Err(self.malformed(format!(
                        "ref.func index {index} exceeds the number of functions {}",
                        self.module.function_types.len()
                    )));
                };
                let canonical = self
                    .module
                    .canonical_types
                    .get(raw_type as usize)
                    .copied()
                    .unwrap_or(0);
                (ConstOp::RefFunc(index), ValType::NonNullFuncRef(canonical))
            }
            _ => return Err(self.malformed(format!("unknown init_expr opcode {opcode}"))),
        })
    }

    /// The operation of a `0xfb` instruction of the constant subset.
    fn gc_constant(&mut self, code: &mut Vec<ConstOp>) -> ParseResult<()> {
        let sub = self.var_u32(|| "can't parse extended GC opcode".into())?;
        match sub {
            // ref.i31
            0x1c => code.push(ConstOp::RefI31),
            // any.convert_extern, extern.convert_any: the same slot.
            0x1a | 0x1b => {}
            // struct.new, struct.new_default, array.new, array.new_default,
            // array.new_fixed
            _ => {
                let index = self.var_u32(|| "can't get type index".into())?;
                let Some(&canonical) = self.module.canonical_types.get(index as usize) else {
                    return Err(self.malformed(format!("type index {index} is out of bound")));
                };
                code.push(match sub {
                    0x00 => ConstOp::StructNew(canonical),
                    0x01 => ConstOp::StructNewDefault(canonical),
                    0x06 => ConstOp::ArrayNew(canonical),
                    0x07 => ConstOp::ArrayNewDefault(canonical),
                    0x08 => {
                        let count =
                            self.var_u32(|| "can't get argument count for array.new_fixed".into())?;
                        ConstOp::ArrayNewFixed(canonical, count)
                    }
                    _ => return Err(self.malformed(format!("unknown init_expr opcode {sub}"))),
                });
            }
        }
        Ok(())
    }
}

/// The module's error for a rejected extended expression starting at `start`.
/// The function parser counts its own offsets from the expression.
fn constant_error(start: usize, failure: ConstantError) -> Error {
    match failure {
        ConstantError::Instruction(at, message) => error(ErrorKind::Malformed, start + at, message),
        ConstantError::Parser(failure) => {
            let kind = match failure.kind {
                wasm_validate::ErrorKind::Parse => ErrorKind::Malformed,
                wasm_validate::ErrorKind::Validation
                | wasm_validate::ErrorKind::Compile
                | wasm_validate::ErrorKind::Module => ErrorKind::Invalid,
                wasm_validate::ErrorKind::Unsupported => ErrorKind::Unsupported,
            };
            error(kind, failure.offset, failure.message)
        }
    }
}

/// The form of a lone instruction that needs no evaluation stack.
fn single(op: ConstOp) -> Option<ConstExpr> {
    Some(match op {
        ConstOp::I32(v) => ConstExpr::I32(v),
        ConstOp::I64(v) => ConstExpr::I64(v),
        ConstOp::F32(v) => ConstExpr::F32(v),
        ConstOp::F64(v) => ConstExpr::F64(v),
        ConstOp::GlobalGet(v) => ConstExpr::GlobalGet(v),
        ConstOp::RefNull(v) => ConstExpr::RefNull(v),
        ConstOp::RefFunc(v) => ConstExpr::RefFunc(v),
        _ => return None,
    })
}
