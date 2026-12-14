// SPDX-License-Identifier: BSD-3-Clause
//! Typing of the `0xfd` instructions. The order of the checks and the wording
//! of the failures follow `FunctionParser::simd` in `WasmFunctionParser.h` of
//! WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.

use crate::wasm::Feature;
use crate::wasm::simd::{Scalar, Shape, shape};

use super::{Res, Ty, Validator};

fn scalar(lane: Scalar) -> Ty {
    match lane {
        Scalar::I32 => Ty::I32,
        Scalar::I64 => Ty::I64,
        Scalar::F32 => Ty::F32,
        Scalar::F64 => Ty::F64,
    }
}

impl Validator<'_, '_, '_> {
    /// Decodes one `0xfd` instruction. Unreachable code gets its immediates
    /// checked and leaves the operand stack alone.
    pub(super) fn simd(&mut self, reachable: bool) -> Res<()> {
        if !crate::wasm::simd_enabled() {
            return Err(self.malformed("wasm-simd is not enabled"));
        }
        let op = self.var_u32("can't parse wasm extended opcode")?;
        let Some(shape) = shape(op) else {
            return Err(self.malformed(format!("invalid extended simd op {op}")));
        };
        if op >= 0x100 && !Feature::RelaxedSimd.enabled() {
            return Err(self.malformed("relaxed simd instructions not supported"));
        }
        match shape {
            Shape::Const => {
                if self.reader.parse_imm_byte_array16().is_none() {
                    return Err(self.malformed("can't parse 128-bit vector constant"));
                }
                if reachable {
                    self.push(Ty::V128);
                }
            }
            Shape::Shuffle => {
                let Some(lanes) = self.reader.parse_imm_byte_array16() else {
                    return Err(self.malformed("can't parse 128-bit shuffle immediate"));
                };
                if lanes.iter().any(|&lane| lane >= 32) {
                    return Err(self.malformed(""));
                }
                if reachable {
                    for _ in 0..2 {
                        let value = self.pop("vector argument")?;
                        self.expect(value, Ty::V128, "shuffle input must be a vector")?;
                    }
                    self.push(Ty::V128);
                }
            }
            Shape::Load { log2 } => {
                self.simd_memarg(log2, reachable)?;
                if reachable {
                    self.push(Ty::V128);
                }
            }
            Shape::Store => {
                if reachable {
                    let value = self.pop("val")?;
                    self.expect(value, Ty::V128, "store vector must be v128")?;
                }
                self.simd_memarg(4, reachable)?;
            }
            Shape::LoadLane { log2 } | Shape::StoreLane { log2 } => {
                let load = matches!(shape, Shape::LoadLane { .. });
                if reachable {
                    let value = self.pop("vector")?;
                    let message = if load {
                        "load_lane input must be a vector"
                    } else {
                        "store_lane input must be a vector"
                    };
                    self.expect(value, Ty::V128, message)?;
                }
                self.simd_memarg(log2, reachable)?;
                self.lane_index(16 >> log2)?;
                if reachable && load {
                    self.push(Ty::V128);
                }
            }
            Shape::Extract { lanes, result } => {
                self.lane_index(lanes)?;
                if reachable {
                    self.vector_operand("type mismatch for argument 0")?;
                    self.push(scalar(result));
                }
            }
            Shape::Replace { lanes, value } => {
                self.lane_index(lanes)?;
                if reachable {
                    let given = self.pop("scalar argument")?;
                    let vector = self.pop("vector argument")?;
                    self.expect(vector, Ty::V128, "type mismatch for argument 1")?;
                    self.expect(given, scalar(value), "type mismatch for argument 0")?;
                    self.push(Ty::V128);
                }
            }
            // What follows has no immediates.
            _ if !reachable => {}
            Shape::Splat(lane) => {
                let given = self.pop("select condition")?;
                self.expect(given, scalar(lane), "Wrong type to SIMD splat")?;
                self.push(Ty::V128);
            }
            Shape::Shift => {
                let count = self.pop("shift i32")?;
                let vector = self.pop("shift vector")?;
                self.expect(vector, Ty::V128, "Shift vector must be v128")?;
                self.expect(count, Ty::I32, "Shift amount must be i32")?;
                self.push(Ty::V128);
            }
            Shape::Test => {
                self.vector_operand("type mismatch for argument 0")?;
                self.push(Ty::I32);
            }
            Shape::Unary => {
                self.vector_operand("type mismatch for argument 0")?;
                self.push(Ty::V128);
            }
            Shape::Binary if matches!(op, 0x9c..=0x9f | 0xbc..=0xbf | 0xdc..=0xdf) => {
                let right = self.pop("rhs")?;
                let left = self.pop("lhs")?;
                self.expect(left, Ty::V128, "extmul lhs vector must be v128")?;
                self.expect(right, Ty::V128, "extmul rhs vector must be v128")?;
                self.push(Ty::V128);
            }
            Shape::Binary => {
                let right = self.pop("vector argument")?;
                let left = self.pop("vector argument")?;
                self.expect(left, Ty::V128, "type mismatch for argument 1")?;
                self.expect(right, Ty::V128, "type mismatch for argument 0")?;
                self.push(Ty::V128);
            }
            Shape::Ternary => {
                let third = self.pop("vector argument")?;
                let second = self.pop("vector argument")?;
                let first = self.pop("vector argument")?;
                // The selects number their arguments from the last one.
                let names: [u8; 3] = if matches!(op, 0x52 | 0x109..=0x10c) {
                    [2, 1, 0]
                } else {
                    [0, 1, 2]
                };
                for (value, name) in [first, second, third].into_iter().zip(names) {
                    if value != Ty::V128 {
                        return Err(self.invalid(format!("type mismatch for argument {name}")));
                    }
                }
                self.push(Ty::V128);
            }
        }
        Ok(())
    }

    fn expect(&mut self, given: Ty, wanted: Ty, message: &str) -> Res<()> {
        if given != wanted {
            return Err(self.invalid(message));
        }
        Ok(())
    }

    fn vector_operand(&mut self, message: &str) -> Res<()> {
        let value = self.pop("vector argument")?;
        self.expect(value, Ty::V128, message)
    }

    fn lane_index(&mut self, lanes: u8) -> Res<()> {
        let Some(index) = self.reader.parse_uint8() else {
            return Err(self.malformed("Could not parse the lane index immediate byte."));
        };
        if index >= lanes {
            return Err(self.malformed(format!(
                "Lane index immediate is too large, saw {lanes}, expected an ImmLaneIdx{lanes}"
            )));
        }
        Ok(())
    }

    /// A vector access's `memarg`, and in reachable code its address operand.
    fn simd_memarg(&mut self, log2: u8, reachable: bool) -> Res<()> {
        if self.module.memories.is_empty() {
            return Err(
                self.invalid("simd memory instructions need a memory defined in the module")
            );
        }
        let mut alignment = self.var_u32("can't get simd memory op alignment")?;
        if alignment >= 1 << 7 {
            return Err(
                self.malformed(format!("byte alignment immediate {alignment} is too large"))
            );
        }
        if alignment & (1 << 6) != 0 {
            self.memory_index()?;
        }
        alignment &= 0b11_1111;
        let Some(offset) = self.reader.parse_var_uint64() else {
            return Err(self.malformed("can't get memory offset"));
        };
        if offset > u64::from(u32::MAX) {
            return Err(self.invalid(format!(
                "memory offset {offset} is out of range for an i32 memory"
            )));
        }
        if alignment > u32::from(log2) {
            return Err(self.invalid(format!(
                "alignment: {alignment} can't be larger than max alignment for simd operation: {log2}"
            )));
        }
        if reachable {
            let pointer = self.pop("simd memory op pointer")?;
            self.expect(pointer, Ty::I32, "pointer type mismatch")?;
        }
        Ok(())
    }
}
