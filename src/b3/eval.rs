// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! Bounded, deterministic B3 SSA reference evaluator for differential testing
//! of optimization passes before and after [`super::optimize::optimize_procedure`].
//!
//! Executes any validated multi-block [`Procedure`] iteratively under an
//! explicit step budget, modeling B3's `Upsilon`/`Phi` shadow slots,
//! `ArgumentReg` inputs, `Check*` side-exits, trapping vs chilled integer
//! division, IEEE-754 floating-point bit semantics, and `Patchpoint` effect
//! traces.

use super::common::{
    chill_div, chill_mod, count_leading_zeros_i32, count_leading_zeros_i64,
    count_trailing_zeros_i32, count_trailing_zeros_i64, popcount_i32, popcount_i64, rotate_left,
    rotate_right,
};
use super::float_common::{f_max, f_min, purify_nan, purify_nan_f32};
use super::procedure::Procedure;
use super::validate::validate_procedure;
use super::value::{BlockId, HeapRange, Opcode, Payload, Type, ValueError, ValueId};

/// A concrete scalar or flat tuple value produced during B3 evaluation.
#[derive(Clone, Debug)]
pub enum EvalValue {
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
    Tuple(Vec<EvalValue>),
}

impl EvalValue {
    /// Bit-exact equality (distinguishes `+0.0` from `-0.0` and distinct NaN payloads).
    pub fn bit_eq(&self, other: &EvalValue) -> bool {
        match (self, other) {
            (EvalValue::I32(a), EvalValue::I32(b)) => a == b,
            (EvalValue::I64(a), EvalValue::I64(b)) => a == b,
            (EvalValue::F32(a), EvalValue::F32(b)) => a.to_bits() == b.to_bits(),
            (EvalValue::F64(a), EvalValue::F64(b)) => a.to_bits() == b.to_bits(),
            (EvalValue::Tuple(a), EvalValue::Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.bit_eq(y))
            }
            _ => false,
        }
    }

    pub fn is_nonzero_int(&self) -> Option<bool> {
        match *self {
            EvalValue::I32(v) => Some(v != 0),
            EvalValue::I64(v) => Some(v != 0),
            _ => None,
        }
    }

    fn as_u64_bits(&self) -> u64 {
        match self {
            EvalValue::I32(v) => u64::from(*v as u32),
            EvalValue::I64(v) => *v as u64,
            EvalValue::F32(v) => u64::from(v.to_bits()),
            EvalValue::F64(v) => v.to_bits(),
            EvalValue::Tuple(elems) => {
                let mut acc = 0x517c_c1b7_2722_0a95u64;
                for e in elems {
                    acc = acc.wrapping_mul(31).wrapping_add(e.as_u64_bits());
                }
                acc
            }
        }
    }

    fn zero_for_type(proc: &Procedure, ty: Type) -> EvalValue {
        match ty {
            Type::Int32 => EvalValue::I32(0),
            Type::Int64 => EvalValue::I64(0),
            Type::Float => EvalValue::F32(0.0),
            Type::Double => EvalValue::F64(0.0),
            Type::Tuple(_) => {
                let elems = proc
                    .tuple_for_type(ty)
                    .unwrap_or(&[])
                    .iter()
                    .map(|&t| EvalValue::zero_for_type(proc, t))
                    .collect();
                EvalValue::Tuple(elems)
            }
            Type::Void => unreachable!("zero_for_type called on Void"),
        }
    }
}

/// Trap or side-exit classification observed during evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapKind {
    CheckFailed,
    CheckAddOverflow,
    CheckSubOverflow,
    CheckMulOverflow,
    IntDivByZero,
    IntDivOverflow,
    MemoryOutOfBounds { address: i64, size: usize },
}

/// Recorded execution of an effectful `Patchpoint` (tag + evaluated live args).
#[derive(Clone, Debug)]
pub struct PatchpointEvent {
    pub tag: u32,
    pub args: Vec<EvalValue>,
}

impl PatchpointEvent {
    pub fn bit_eq(&self, other: &PatchpointEvent) -> bool {
        self.tag == other.tag
            && self.args.len() == other.args.len()
            && self.args.iter().zip(&other.args).all(|(a, b)| a.bit_eq(b))
    }
}

/// How evaluation of a B3 [`Procedure`] ended.
#[derive(Clone, Debug)]
pub enum EvalTermination {
    Returned(Option<EvalValue>),
    SideExit { value: ValueId, kind: TrapKind },
    Trapped { value: ValueId, kind: TrapKind },
    Oops { block: BlockId },
    StepBudgetExceeded { steps: usize },
}

/// Complete observable result of evaluating a B3 [`Procedure`].
#[derive(Clone, Debug)]
pub struct EvalOutcome {
    pub termination: EvalTermination,
    pub patchpoints: Vec<PatchpointEvent>,
    pub fences: Vec<(HeapRange, HeapRange)>,
    pub final_memory: Vec<u8>,
    pub steps: usize,
}

impl EvalOutcome {
    /// Semantic bit-exact equivalence across optimization boundaries: compares
    /// return value bits / trap kind, ordered patchpoint and fence traces, and
    /// final memory bytes, independent of internal block/value indices or step
    /// counts.
    pub fn semantically_eq(&self, other: &EvalOutcome) -> bool {
        let term_ok = match (&self.termination, &other.termination) {
            (EvalTermination::Returned(Some(a)), EvalTermination::Returned(Some(b))) => a.bit_eq(b),
            (EvalTermination::Returned(None), EvalTermination::Returned(None)) => true,
            (
                EvalTermination::SideExit { kind: a, .. },
                EvalTermination::SideExit { kind: b, .. },
            ) => a == b,
            (
                EvalTermination::Trapped { kind: a, .. },
                EvalTermination::Trapped { kind: b, .. },
            ) => a == b,
            (EvalTermination::Oops { .. }, EvalTermination::Oops { .. }) => true,
            (
                EvalTermination::StepBudgetExceeded { .. },
                EvalTermination::StepBudgetExceeded { .. },
            ) => true,
            _ => false,
        };
        term_ok
            && self.fences == other.fences
            && self.final_memory == other.final_memory
            && self.patchpoints.len() == other.patchpoints.len()
            && self
                .patchpoints
                .iter()
                .zip(&other.patchpoints)
                .all(|(a, b)| a.bit_eq(b))
    }
}

/// Deterministic symbolic frame pointer used by the pure evaluator.
const SYMBOLIC_FRAME_POINTER: i64 = 0x1000_0000;

/// Maximum byte size accepted for the bounded evaluator's linear memory buffer.
pub const MAX_EVAL_MEMORY_BYTES: usize = 1 << 20;

fn check_memory_range(base: i64, offset: i32, size: usize, mem_len: usize) -> Result<usize, i64> {
    match base.checked_add(i64::from(offset)) {
        Some(a) if a >= 0 => {
            let start = a as usize;
            if start.checked_add(size).is_some_and(|end| end <= mem_len) {
                Ok(start)
            } else {
                Err(a)
            }
        }
        _ => Err(base.wrapping_add(i64::from(offset))),
    }
}

/// Evaluate a validated B3 [`Procedure`] iteratively from entry block 0 with
/// `args` bound to GPR `ArgumentReg(0..args.len())`, empty linear memory, and
/// an explicit `step_budget` on executed B3 values.
pub fn eval_procedure(
    proc: &Procedure,
    args: &[i64],
    step_budget: usize,
) -> Result<EvalOutcome, ValueError> {
    eval_procedure_with_memory(proc, args, &[], step_budget)
}

/// Evaluate a validated B3 [`Procedure`] iteratively from entry block 0 with
/// `args` bound to GPR `ArgumentReg(0..args.len())`, a bounded linear byte
/// buffer `initial_memory` for `Load`/`Store`, and an explicit `step_budget`.
pub fn eval_procedure_with_memory(
    proc: &Procedure,
    args: &[i64],
    initial_memory: &[u8],
    step_budget: usize,
) -> Result<EvalOutcome, ValueError> {
    eval_procedure_at_entrypoint(proc, 0, args, initial_memory, step_budget)
}

/// Evaluate a validated B3 [`Procedure`] iteratively starting at block 0 with
/// `entrypoint` selecting the outgoing arm of any `EntrySwitch` terminal,
/// `args` bound to GPR `ArgumentReg(0..args.len())`, `initial_memory` for
/// `Load`/`Store`, and an explicit `step_budget`.
pub fn eval_procedure_at_entrypoint(
    proc: &Procedure,
    entrypoint: usize,
    args: &[i64],
    initial_memory: &[u8],
    step_budget: usize,
) -> Result<EvalOutcome, ValueError> {
    if initial_memory.len() > MAX_EVAL_MEMORY_BYTES {
        return Err(ValueError::BudgetExceeded {
            pass: "eval_memory",
            limit: MAX_EVAL_MEMORY_BYTES,
        });
    }
    validate_procedure(proc)?;
    if entrypoint >= proc.num_entrypoints() {
        return Err(ValueError::BadEdge {
            block: proc.block_id(0),
            detail: "entrypoint index out of range for Procedure::num_entrypoints",
        });
    }
    let mut memory = initial_memory.to_vec();
    if proc.block_len() == 0 || !proc.is_block_live(proc.block_id(0)) {
        return Ok(EvalOutcome {
            termination: EvalTermination::Returned(None),
            patchpoints: Vec::new(),
            fences: Vec::new(),
            final_memory: memory,
            steps: 0,
        });
    }

    let mut slots: Vec<Option<EvalValue>> = vec![None; proc.len()];
    let mut phi_shadow: Vec<Option<EvalValue>> = vec![None; proc.len()];
    let mut var_slots: Vec<Option<EvalValue>> = vec![None; proc.variable_len()];
    let mut patchpoints: Vec<PatchpointEvent> = Vec::new();
    let mut fences: Vec<(HeapRange, HeapRange)> = Vec::new();
    let mut cur_block = proc.block_id(0);
    let mut steps = 0usize;

    loop {
        let values = proc.get_block_values(cur_block).unwrap_or(&[]);
        for &vid in values {
            if steps >= step_budget {
                return Ok(EvalOutcome {
                    termination: EvalTermination::StepBudgetExceeded { steps },
                    patchpoints,
                    fences,
                    final_memory: memory,
                    steps,
                });
            }
            steps += 1;

            let val = proc.value(vid);
            let get =
                |cid: ValueId, slots: &[Option<EvalValue>]| -> Result<EvalValue, ValueError> {
                    slots[cid.index() as usize]
                        .clone()
                        .ok_or(ValueError::Validation {
                            block: Some(cur_block),
                            value: Some(vid),
                            detail: "evaluator read uninitialized SSA value",
                        })
                };

            let produced: Option<EvalValue> = match val.opcode() {
                Opcode::Const32 => Some(EvalValue::I32(val.as_const32().unwrap_or(0))),
                Opcode::Const64 => Some(EvalValue::I64(val.as_const64().unwrap_or(0))),
                Opcode::ConstFloat => Some(EvalValue::F32(val.as_const_float().unwrap_or(0.0))),
                Opcode::ConstDouble => Some(EvalValue::F64(val.as_const_double().unwrap_or(0.0))),
                Opcode::ArgumentReg => {
                    let r = val.as_argument_reg().map_or(0, |reg| reg.index() as usize);
                    Some(EvalValue::I64(args.get(r).copied().unwrap_or(0)))
                }
                Opcode::FramePointer => Some(EvalValue::I64(SYMBOLIC_FRAME_POINTER)),
                Opcode::Nop => None,
                Opcode::Identity | Opcode::Opaque => Some(get(val.child(0), &slots)?),
                Opcode::Depend => {
                    let _ = get(val.child(0), &slots)?;
                    match val.ty() {
                        Type::Int32 => Some(EvalValue::I32(0)),
                        Type::Int64 => Some(EvalValue::I64(0)),
                        _ => None,
                    }
                }
                Opcode::Phi => {
                    let v =
                        phi_shadow[vid.index() as usize]
                            .clone()
                            .ok_or(ValueError::Validation {
                                block: Some(cur_block),
                                value: Some(vid),
                                detail: "evaluator read Phi without prior Upsilon",
                            })?;
                    Some(v)
                }
                Opcode::Upsilon => {
                    let v = get(val.child(0), &slots)?;
                    let phi_id = val.as_upsilon_phi().ok_or(ValueError::Validation {
                        block: Some(cur_block),
                        value: Some(vid),
                        detail: "Upsilon missing target Phi",
                    })?;
                    phi_shadow[phi_id.index() as usize] = Some(v);
                    None
                }
                Opcode::Get => {
                    let var = val.as_variable().ok_or(ValueError::Validation {
                        block: Some(cur_block),
                        value: Some(vid),
                        detail: "Get missing VariableId",
                    })?;
                    let v = var_slots[var.index() as usize]
                        .clone()
                        .unwrap_or_else(|| EvalValue::zero_for_type(proc, val.ty()));
                    Some(v)
                }
                Opcode::Set => {
                    let var = val.as_variable().ok_or(ValueError::Validation {
                        block: Some(cur_block),
                        value: Some(vid),
                        detail: "Set missing VariableId",
                    })?;
                    let v = get(val.child(0), &slots)?;
                    var_slots[var.index() as usize] = Some(v);
                    None
                }
                Opcode::Load => {
                    let meta = val.as_memory().ok_or(ValueError::Validation {
                        block: Some(cur_block),
                        value: Some(vid),
                        detail: "Load missing MemoryMeta",
                    })?;
                    let base = match get(val.child(0), &slots)? {
                        EvalValue::I64(p) => p,
                        _ => {
                            return Err(ValueError::Validation {
                                block: Some(cur_block),
                                value: Some(vid),
                                detail: "Load pointer did not evaluate to Int64",
                            });
                        }
                    };
                    let size = meta.access_byte_size();
                    let start = match check_memory_range(base, meta.offset, size, memory.len()) {
                        Ok(s) => s,
                        Err(address) => {
                            return Ok(EvalOutcome {
                                termination: EvalTermination::Trapped {
                                    value: vid,
                                    kind: TrapKind::MemoryOutOfBounds { address, size },
                                },
                                patchpoints,
                                fences,
                                final_memory: memory,
                                steps,
                            });
                        }
                    };
                    if meta.has_fence() {
                        fences.push((meta.range, meta.fence_range));
                    }
                    let slice = &memory[start..start + size];
                    let loaded = match meta.access_type {
                        Type::Int32 => {
                            EvalValue::I32(i32::from_le_bytes(slice.try_into().expect("4 bytes")))
                        }
                        Type::Int64 => {
                            EvalValue::I64(i64::from_le_bytes(slice.try_into().expect("8 bytes")))
                        }
                        Type::Float => {
                            EvalValue::F32(f32::from_le_bytes(slice.try_into().expect("4 bytes")))
                        }
                        Type::Double => {
                            EvalValue::F64(f64::from_le_bytes(slice.try_into().expect("8 bytes")))
                        }
                        Type::Void | Type::Tuple(_) => unreachable!("validated scalar Load"),
                    };
                    Some(loaded)
                }
                Opcode::Store => {
                    let meta = val.as_memory().ok_or(ValueError::Validation {
                        block: Some(cur_block),
                        value: Some(vid),
                        detail: "Store missing MemoryMeta",
                    })?;
                    let stored = get(val.child(0), &slots)?;
                    let base = match get(val.child(1), &slots)? {
                        EvalValue::I64(p) => p,
                        _ => {
                            return Err(ValueError::Validation {
                                block: Some(cur_block),
                                value: Some(vid),
                                detail: "Store pointer did not evaluate to Int64",
                            });
                        }
                    };
                    let size = meta.access_byte_size();
                    let start = match check_memory_range(base, meta.offset, size, memory.len()) {
                        Ok(s) => s,
                        Err(address) => {
                            return Ok(EvalOutcome {
                                termination: EvalTermination::Trapped {
                                    value: vid,
                                    kind: TrapKind::MemoryOutOfBounds { address, size },
                                },
                                patchpoints,
                                fences,
                                final_memory: memory,
                                steps,
                            });
                        }
                    };
                    if meta.has_fence() {
                        fences.push((meta.fence_range, meta.range));
                    }
                    match (meta.access_type, stored) {
                        (Type::Int32, EvalValue::I32(v)) => {
                            memory[start..start + 4].copy_from_slice(&v.to_le_bytes());
                        }
                        (Type::Int64, EvalValue::I64(v)) => {
                            memory[start..start + 8].copy_from_slice(&v.to_le_bytes());
                        }
                        (Type::Float, EvalValue::F32(v)) => {
                            memory[start..start + 4].copy_from_slice(&v.to_le_bytes());
                        }
                        (Type::Double, EvalValue::F64(v)) => {
                            memory[start..start + 8].copy_from_slice(&v.to_le_bytes());
                        }
                        _ => {
                            return Err(ValueError::Validation {
                                block: Some(cur_block),
                                value: Some(vid),
                                detail: "Store value did not match MemoryMeta access_type",
                            });
                        }
                    }
                    None
                }
                Opcode::Fence => {
                    let (read, write) = val.as_fence().ok_or(ValueError::Validation {
                        block: Some(cur_block),
                        value: Some(vid),
                        detail: "Fence missing Fence payload",
                    })?;
                    fences.push((read, write));
                    None
                }
                Opcode::BottomTuple => Some(EvalValue::zero_for_type(proc, val.ty())),
                Opcode::Extract => {
                    let idx = val.as_extract_index().ok_or(ValueError::Validation {
                        block: Some(cur_block),
                        value: Some(vid),
                        detail: "Extract missing element index",
                    })? as usize;
                    match get(val.child(0), &slots)? {
                        EvalValue::Tuple(elems) => {
                            let elem = elems.get(idx).cloned().ok_or(ValueError::Validation {
                                block: Some(cur_block),
                                value: Some(vid),
                                detail: "Extract index out of bounds",
                            })?;
                            Some(elem)
                        }
                        _ => {
                            return Err(ValueError::Validation {
                                block: Some(cur_block),
                                value: Some(vid),
                                detail: "Extract child did not evaluate to a Tuple",
                            });
                        }
                    }
                }
                Opcode::Patchpoint => {
                    let meta = val.as_patchpoint().expect("Patchpoint metadata");
                    let mut pp_args = Vec::with_capacity(val.num_children());
                    for &cid in val.children() {
                        pp_args.push(get(cid, &slots)?);
                    }
                    if val.must_execute() {
                        patchpoints.push(PatchpointEvent {
                            tag: meta.tag,
                            args: pp_args.clone(),
                        });
                    }
                    // Deterministic result derived from tag and argument bits.
                    let mut acc: u64 = u64::from(meta.tag).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                    for a in &pp_args {
                        acc = acc.wrapping_mul(31).wrapping_add(a.as_u64_bits());
                    }
                    match val.ty() {
                        Type::Void => None,
                        Type::Int32 => Some(EvalValue::I32(acc as i32)),
                        Type::Int64 => Some(EvalValue::I64(acc as i64)),
                        Type::Float => Some(EvalValue::F32((acc as i32) as f32)),
                        Type::Double => Some(EvalValue::F64((acc as i64) as f64)),
                        Type::Tuple(_) => {
                            let elem_tys = proc.tuple_for_type(val.ty()).unwrap_or(&[]);
                            let mut elems = Vec::with_capacity(elem_tys.len());
                            for (ei, &ety) in elem_tys.iter().enumerate() {
                                let e_acc = acc
                                    .wrapping_add(ei as u64)
                                    .wrapping_mul(0x9e37_79b9_7f4a_7c15);
                                let ev = match ety {
                                    Type::Int32 => EvalValue::I32(e_acc as i32),
                                    Type::Int64 => EvalValue::I64(e_acc as i64),
                                    Type::Float => EvalValue::F32((e_acc as i32) as f32),
                                    Type::Double => EvalValue::F64((e_acc as i64) as f64),
                                    Type::Void | Type::Tuple(_) => {
                                        unreachable!("validated flat numeric tuple")
                                    }
                                };
                                elems.push(ev);
                            }
                            Some(EvalValue::Tuple(elems))
                        }
                    }
                }
                Opcode::Check => {
                    let pred = get(val.child(0), &slots)?;
                    if pred.is_nonzero_int() == Some(true) {
                        return Ok(EvalOutcome {
                            termination: EvalTermination::SideExit {
                                value: vid,
                                kind: TrapKind::CheckFailed,
                            },
                            patchpoints,
                            fences,
                            final_memory: memory,
                            steps,
                        });
                    }
                    None
                }
                Opcode::CheckAdd | Opcode::CheckSub | Opcode::CheckMul => {
                    let l = get(val.child(0), &slots)?;
                    let r = get(val.child(1), &slots)?;
                    let kind = match val.opcode() {
                        Opcode::CheckAdd => TrapKind::CheckAddOverflow,
                        Opcode::CheckSub => TrapKind::CheckSubOverflow,
                        Opcode::CheckMul => TrapKind::CheckMulOverflow,
                        _ => unreachable!(),
                    };
                    let res = match (val.opcode(), l, r) {
                        (Opcode::CheckAdd, EvalValue::I32(a), EvalValue::I32(b)) => {
                            a.checked_add(b).map(EvalValue::I32)
                        }
                        (Opcode::CheckSub, EvalValue::I32(a), EvalValue::I32(b)) => {
                            a.checked_sub(b).map(EvalValue::I32)
                        }
                        (Opcode::CheckMul, EvalValue::I32(a), EvalValue::I32(b)) => {
                            a.checked_mul(b).map(EvalValue::I32)
                        }
                        (Opcode::CheckAdd, EvalValue::I64(a), EvalValue::I64(b)) => {
                            a.checked_add(b).map(EvalValue::I64)
                        }
                        (Opcode::CheckSub, EvalValue::I64(a), EvalValue::I64(b)) => {
                            a.checked_sub(b).map(EvalValue::I64)
                        }
                        (Opcode::CheckMul, EvalValue::I64(a), EvalValue::I64(b)) => {
                            a.checked_mul(b).map(EvalValue::I64)
                        }
                        _ => None,
                    };
                    match res {
                        Some(v) => Some(v),
                        None => {
                            return Ok(EvalOutcome {
                                termination: EvalTermination::SideExit { value: vid, kind },
                                patchpoints,
                                fences,
                                final_memory: memory,
                                steps,
                            });
                        }
                    }
                }
                Opcode::Add => match (get(val.child(0), &slots)?, get(val.child(1), &slots)?) {
                    (EvalValue::I32(a), EvalValue::I32(b)) => {
                        Some(EvalValue::I32(a.wrapping_add(b)))
                    }
                    (EvalValue::I64(a), EvalValue::I64(b)) => {
                        Some(EvalValue::I64(a.wrapping_add(b)))
                    }
                    (EvalValue::F32(a), EvalValue::F32(b)) => Some(EvalValue::F32(a + b)),
                    (EvalValue::F64(a), EvalValue::F64(b)) => Some(EvalValue::F64(a + b)),
                    _ => None,
                },
                Opcode::Sub => match (get(val.child(0), &slots)?, get(val.child(1), &slots)?) {
                    (EvalValue::I32(a), EvalValue::I32(b)) => {
                        Some(EvalValue::I32(a.wrapping_sub(b)))
                    }
                    (EvalValue::I64(a), EvalValue::I64(b)) => {
                        Some(EvalValue::I64(a.wrapping_sub(b)))
                    }
                    (EvalValue::F32(a), EvalValue::F32(b)) => Some(EvalValue::F32(a - b)),
                    (EvalValue::F64(a), EvalValue::F64(b)) => Some(EvalValue::F64(a - b)),
                    _ => None,
                },
                Opcode::Mul => match (get(val.child(0), &slots)?, get(val.child(1), &slots)?) {
                    (EvalValue::I32(a), EvalValue::I32(b)) => {
                        Some(EvalValue::I32(a.wrapping_mul(b)))
                    }
                    (EvalValue::I64(a), EvalValue::I64(b)) => {
                        Some(EvalValue::I64(a.wrapping_mul(b)))
                    }
                    (EvalValue::F32(a), EvalValue::F32(b)) => Some(EvalValue::F32(a * b)),
                    (EvalValue::F64(a), EvalValue::F64(b)) => Some(EvalValue::F64(a * b)),
                    _ => None,
                },
                Opcode::Div => {
                    let l = get(val.child(0), &slots)?;
                    let r = get(val.child(1), &slots)?;
                    let chill = val.kind().is_chill();
                    match (l, r) {
                        (EvalValue::I32(a), EvalValue::I32(b)) => {
                            if chill {
                                Some(EvalValue::I32(chill_div(a, b)))
                            } else if b == 0 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivByZero,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            } else if a == i32::MIN && b == -1 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivOverflow,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            } else {
                                Some(EvalValue::I32(a / b))
                            }
                        }
                        (EvalValue::I64(a), EvalValue::I64(b)) => {
                            if chill {
                                Some(EvalValue::I64(chill_div(a, b)))
                            } else if b == 0 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivByZero,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            } else if a == i64::MIN && b == -1 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivOverflow,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            } else {
                                Some(EvalValue::I64(a / b))
                            }
                        }
                        (EvalValue::F32(a), EvalValue::F32(b)) => Some(EvalValue::F32(a / b)),
                        (EvalValue::F64(a), EvalValue::F64(b)) => Some(EvalValue::F64(a / b)),
                        _ => None,
                    }
                }
                Opcode::Mod => {
                    let l = get(val.child(0), &slots)?;
                    let r = get(val.child(1), &slots)?;
                    let chill = val.kind().is_chill();
                    match (l, r) {
                        (EvalValue::I32(a), EvalValue::I32(b)) => {
                            if chill {
                                Some(EvalValue::I32(chill_mod(a, b)))
                            } else if b == 0 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivByZero,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            } else if a == i32::MIN && b == -1 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivOverflow,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            } else {
                                Some(EvalValue::I32(a % b))
                            }
                        }
                        (EvalValue::I64(a), EvalValue::I64(b)) => {
                            if chill {
                                Some(EvalValue::I64(chill_mod(a, b)))
                            } else if b == 0 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivByZero,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            } else if a == i64::MIN && b == -1 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivOverflow,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            } else {
                                Some(EvalValue::I64(a % b))
                            }
                        }
                        (EvalValue::F32(a), EvalValue::F32(b)) => Some(EvalValue::F32(a % b)),
                        (EvalValue::F64(a), EvalValue::F64(b)) => Some(EvalValue::F64(a % b)),
                        _ => None,
                    }
                }
                Opcode::UDiv | Opcode::UMod => {
                    let l = get(val.child(0), &slots)?;
                    let r = get(val.child(1), &slots)?;
                    match (val.opcode(), l, r) {
                        (Opcode::UDiv, EvalValue::I32(a), EvalValue::I32(b)) => {
                            if b == 0 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivByZero,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            }
                            Some(EvalValue::I32(((a as u32) / (b as u32)) as i32))
                        }
                        (Opcode::UMod, EvalValue::I32(a), EvalValue::I32(b)) => {
                            if b == 0 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivByZero,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            }
                            Some(EvalValue::I32(((a as u32) % (b as u32)) as i32))
                        }
                        (Opcode::UDiv, EvalValue::I64(a), EvalValue::I64(b)) => {
                            if b == 0 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivByZero,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            }
                            Some(EvalValue::I64(((a as u64) / (b as u64)) as i64))
                        }
                        (Opcode::UMod, EvalValue::I64(a), EvalValue::I64(b)) => {
                            if b == 0 {
                                return Ok(EvalOutcome {
                                    termination: EvalTermination::Trapped {
                                        value: vid,
                                        kind: TrapKind::IntDivByZero,
                                    },
                                    patchpoints,
                                    fences,
                                    final_memory: memory,
                                    steps,
                                });
                            }
                            Some(EvalValue::I64(((a as u64) % (b as u64)) as i64))
                        }
                        _ => None,
                    }
                }
                Opcode::MulHigh | Opcode::UMulHigh => {
                    match (
                        val.opcode(),
                        get(val.child(0), &slots)?,
                        get(val.child(1), &slots)?,
                    ) {
                        (Opcode::MulHigh, EvalValue::I32(a), EvalValue::I32(b)) => {
                            Some(EvalValue::I32(((i64::from(a) * i64::from(b)) >> 32) as i32))
                        }
                        (Opcode::UMulHigh, EvalValue::I32(a), EvalValue::I32(b)) => {
                            Some(EvalValue::I32(
                                ((u64::from(a as u32) * u64::from(b as u32)) >> 32) as i32,
                            ))
                        }
                        (Opcode::MulHigh, EvalValue::I64(a), EvalValue::I64(b)) => Some(
                            EvalValue::I64(((i128::from(a) * i128::from(b)) >> 64) as i64),
                        ),
                        (Opcode::UMulHigh, EvalValue::I64(a), EvalValue::I64(b)) => {
                            Some(EvalValue::I64(
                                ((u128::from(a as u64) * u128::from(b as u64)) >> 64) as i64,
                            ))
                        }
                        _ => None,
                    }
                }
                Opcode::Shl | Opcode::SShr | Opcode::ZShr | Opcode::RotL | Opcode::RotR => {
                    let l = get(val.child(0), &slots)?;
                    let EvalValue::I32(cnt) = get(val.child(1), &slots)? else {
                        unreachable!("validated Int32 shift count");
                    };
                    match (val.opcode(), l) {
                        (Opcode::Shl, EvalValue::I32(a)) => {
                            Some(EvalValue::I32(a.wrapping_shl(cnt as u32)))
                        }
                        (Opcode::SShr, EvalValue::I32(a)) => {
                            Some(EvalValue::I32(a.wrapping_shr(cnt as u32)))
                        }
                        (Opcode::ZShr, EvalValue::I32(a)) => {
                            Some(EvalValue::I32((a as u32).wrapping_shr(cnt as u32) as i32))
                        }
                        (Opcode::RotL, EvalValue::I32(a)) => {
                            Some(EvalValue::I32(rotate_left(a, cnt)))
                        }
                        (Opcode::RotR, EvalValue::I32(a)) => {
                            Some(EvalValue::I32(rotate_right(a, cnt)))
                        }
                        (Opcode::Shl, EvalValue::I64(a)) => {
                            Some(EvalValue::I64(a.wrapping_shl(cnt as u32)))
                        }
                        (Opcode::SShr, EvalValue::I64(a)) => {
                            Some(EvalValue::I64(a.wrapping_shr(cnt as u32)))
                        }
                        (Opcode::ZShr, EvalValue::I64(a)) => {
                            Some(EvalValue::I64((a as u64).wrapping_shr(cnt as u32) as i64))
                        }
                        (Opcode::RotL, EvalValue::I64(a)) => {
                            Some(EvalValue::I64(rotate_left(a, cnt)))
                        }
                        (Opcode::RotR, EvalValue::I64(a)) => {
                            Some(EvalValue::I64(rotate_right(a, cnt)))
                        }
                        _ => None,
                    }
                }
                Opcode::BitAnd | Opcode::BitOr | Opcode::BitXor => {
                    match (
                        val.opcode(),
                        get(val.child(0), &slots)?,
                        get(val.child(1), &slots)?,
                    ) {
                        (Opcode::BitAnd, EvalValue::I32(a), EvalValue::I32(b)) => {
                            Some(EvalValue::I32(a & b))
                        }
                        (Opcode::BitOr, EvalValue::I32(a), EvalValue::I32(b)) => {
                            Some(EvalValue::I32(a | b))
                        }
                        (Opcode::BitXor, EvalValue::I32(a), EvalValue::I32(b)) => {
                            Some(EvalValue::I32(a ^ b))
                        }
                        (Opcode::BitAnd, EvalValue::I64(a), EvalValue::I64(b)) => {
                            Some(EvalValue::I64(a & b))
                        }
                        (Opcode::BitOr, EvalValue::I64(a), EvalValue::I64(b)) => {
                            Some(EvalValue::I64(a | b))
                        }
                        (Opcode::BitXor, EvalValue::I64(a), EvalValue::I64(b)) => {
                            Some(EvalValue::I64(a ^ b))
                        }
                        _ => None,
                    }
                }
                Opcode::Equal
                | Opcode::NotEqual
                | Opcode::LessThan
                | Opcode::GreaterThan
                | Opcode::LessEqual
                | Opcode::GreaterEqual
                | Opcode::Above
                | Opcode::Below
                | Opcode::AboveEqual
                | Opcode::BelowEqual => {
                    let l = get(val.child(0), &slots)?;
                    let r = get(val.child(1), &slots)?;
                    let b = match (val.opcode(), l, r) {
                        (Opcode::Equal, EvalValue::I32(a), EvalValue::I32(b)) => a == b,
                        (Opcode::NotEqual, EvalValue::I32(a), EvalValue::I32(b)) => a != b,
                        (Opcode::LessThan, EvalValue::I32(a), EvalValue::I32(b)) => a < b,
                        (Opcode::GreaterThan, EvalValue::I32(a), EvalValue::I32(b)) => a > b,
                        (Opcode::LessEqual, EvalValue::I32(a), EvalValue::I32(b)) => a <= b,
                        (Opcode::GreaterEqual, EvalValue::I32(a), EvalValue::I32(b)) => a >= b,
                        (Opcode::Above, EvalValue::I32(a), EvalValue::I32(b)) => {
                            (a as u32) > (b as u32)
                        }
                        (Opcode::Below, EvalValue::I32(a), EvalValue::I32(b)) => {
                            (a as u32) < (b as u32)
                        }
                        (Opcode::AboveEqual, EvalValue::I32(a), EvalValue::I32(b)) => {
                            (a as u32) >= (b as u32)
                        }
                        (Opcode::BelowEqual, EvalValue::I32(a), EvalValue::I32(b)) => {
                            (a as u32) <= (b as u32)
                        }
                        (Opcode::Equal, EvalValue::I64(a), EvalValue::I64(b)) => a == b,
                        (Opcode::NotEqual, EvalValue::I64(a), EvalValue::I64(b)) => a != b,
                        (Opcode::LessThan, EvalValue::I64(a), EvalValue::I64(b)) => a < b,
                        (Opcode::GreaterThan, EvalValue::I64(a), EvalValue::I64(b)) => a > b,
                        (Opcode::LessEqual, EvalValue::I64(a), EvalValue::I64(b)) => a <= b,
                        (Opcode::GreaterEqual, EvalValue::I64(a), EvalValue::I64(b)) => a >= b,
                        (Opcode::Above, EvalValue::I64(a), EvalValue::I64(b)) => {
                            (a as u64) > (b as u64)
                        }
                        (Opcode::Below, EvalValue::I64(a), EvalValue::I64(b)) => {
                            (a as u64) < (b as u64)
                        }
                        (Opcode::AboveEqual, EvalValue::I64(a), EvalValue::I64(b)) => {
                            (a as u64) >= (b as u64)
                        }
                        (Opcode::BelowEqual, EvalValue::I64(a), EvalValue::I64(b)) => {
                            (a as u64) <= (b as u64)
                        }
                        (Opcode::Equal, EvalValue::F32(a), EvalValue::F32(b)) => a == b,
                        (Opcode::NotEqual, EvalValue::F32(a), EvalValue::F32(b)) => a != b,
                        (Opcode::LessThan, EvalValue::F32(a), EvalValue::F32(b)) => a < b,
                        (Opcode::GreaterThan, EvalValue::F32(a), EvalValue::F32(b)) => a > b,
                        (Opcode::LessEqual, EvalValue::F32(a), EvalValue::F32(b)) => a <= b,
                        (Opcode::GreaterEqual, EvalValue::F32(a), EvalValue::F32(b)) => a >= b,
                        (Opcode::Equal, EvalValue::F64(a), EvalValue::F64(b)) => a == b,
                        (Opcode::NotEqual, EvalValue::F64(a), EvalValue::F64(b)) => a != b,
                        (Opcode::LessThan, EvalValue::F64(a), EvalValue::F64(b)) => a < b,
                        (Opcode::GreaterThan, EvalValue::F64(a), EvalValue::F64(b)) => a > b,
                        (Opcode::LessEqual, EvalValue::F64(a), EvalValue::F64(b)) => a <= b,
                        (Opcode::GreaterEqual, EvalValue::F64(a), EvalValue::F64(b)) => a >= b,
                        _ => false,
                    };
                    Some(EvalValue::I32(i32::from(b)))
                }
                Opcode::EqualOrUnordered => {
                    let b = match (get(val.child(0), &slots)?, get(val.child(1), &slots)?) {
                        (EvalValue::F32(a), EvalValue::F32(b)) => {
                            a == b || a.is_nan() || b.is_nan()
                        }
                        (EvalValue::F64(a), EvalValue::F64(b)) => {
                            a == b || a.is_nan() || b.is_nan()
                        }
                        _ => false,
                    };
                    Some(EvalValue::I32(i32::from(b)))
                }
                Opcode::Select => {
                    let cond = get(val.child(0), &slots)?;
                    let t = get(val.child(1), &slots)?;
                    let f = get(val.child(2), &slots)?;
                    Some(if cond.is_nonzero_int() == Some(true) {
                        t
                    } else {
                        f
                    })
                }
                Opcode::Trunc => match get(val.child(0), &slots)? {
                    EvalValue::I64(a) => Some(EvalValue::I32(a as i32)),
                    _ => None,
                },
                Opcode::ZExt32 => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::I64(i64::from(a as u32))),
                    _ => None,
                },
                Opcode::SExt32 => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::I64(i64::from(a))),
                    _ => None,
                },
                Opcode::SExt8 => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::I32(i32::from(a as i8))),
                    _ => None,
                },
                Opcode::SExt16 => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::I32(i32::from(a as i16))),
                    _ => None,
                },
                Opcode::SExt8To64 => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::I64(i64::from(a as i8))),
                    _ => None,
                },
                Opcode::SExt16To64 => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::I64(i64::from(a as i16))),
                    _ => None,
                },
                Opcode::Clz => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::I32(count_leading_zeros_i32(a))),
                    EvalValue::I64(a) => Some(EvalValue::I64(count_leading_zeros_i64(a))),
                    _ => None,
                },
                Opcode::Ctz => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::I32(count_trailing_zeros_i32(a))),
                    EvalValue::I64(a) => Some(EvalValue::I64(count_trailing_zeros_i64(a))),
                    _ => None,
                },
                Opcode::Popcount => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::I32(popcount_i32(a))),
                    EvalValue::I64(a) => Some(EvalValue::I64(popcount_i64(a))),
                    _ => None,
                },
                Opcode::Neg => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::I32(a.wrapping_neg())),
                    EvalValue::I64(a) => Some(EvalValue::I64(a.wrapping_neg())),
                    EvalValue::F32(a) => Some(EvalValue::F32(-a)),
                    EvalValue::F64(a) => Some(EvalValue::F64(-a)),
                    EvalValue::Tuple(_) => None,
                },
                Opcode::Abs => match get(val.child(0), &slots)? {
                    EvalValue::F32(a) => Some(EvalValue::F32(a.abs())),
                    EvalValue::F64(a) => Some(EvalValue::F64(a.abs())),
                    _ => None,
                },
                Opcode::Sqrt => match get(val.child(0), &slots)? {
                    EvalValue::F32(a) => Some(EvalValue::F32(a.sqrt())),
                    EvalValue::F64(a) => Some(EvalValue::F64(a.sqrt())),
                    _ => None,
                },
                Opcode::Ceil => match get(val.child(0), &slots)? {
                    EvalValue::F32(a) => Some(EvalValue::F32(a.ceil())),
                    EvalValue::F64(a) => Some(EvalValue::F64(a.ceil())),
                    _ => None,
                },
                Opcode::Floor => match get(val.child(0), &slots)? {
                    EvalValue::F32(a) => Some(EvalValue::F32(a.floor())),
                    EvalValue::F64(a) => Some(EvalValue::F64(a.floor())),
                    _ => None,
                },
                Opcode::FTrunc => match get(val.child(0), &slots)? {
                    EvalValue::F32(a) => Some(EvalValue::F32(a.trunc())),
                    EvalValue::F64(a) => Some(EvalValue::F64(a.trunc())),
                    _ => None,
                },
                Opcode::FMin => match (get(val.child(0), &slots)?, get(val.child(1), &slots)?) {
                    (EvalValue::F32(a), EvalValue::F32(b)) => Some(EvalValue::F32(f_min(a, b))),
                    (EvalValue::F64(a), EvalValue::F64(b)) => Some(EvalValue::F64(f_min(a, b))),
                    _ => None,
                },
                Opcode::FMax => match (get(val.child(0), &slots)?, get(val.child(1), &slots)?) {
                    (EvalValue::F32(a), EvalValue::F32(b)) => Some(EvalValue::F32(f_max(a, b))),
                    (EvalValue::F64(a), EvalValue::F64(b)) => Some(EvalValue::F64(f_max(a, b))),
                    _ => None,
                },
                Opcode::FloatToDouble => match get(val.child(0), &slots)? {
                    EvalValue::F32(a) => Some(EvalValue::F64(f64::from(a))),
                    _ => None,
                },
                Opcode::DoubleToFloat => match get(val.child(0), &slots)? {
                    EvalValue::F64(a) => Some(EvalValue::F32(a as f32)),
                    _ => None,
                },
                Opcode::IToD => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::F64(f64::from(a))),
                    EvalValue::I64(a) => Some(EvalValue::F64(a as f64)),
                    _ => None,
                },
                Opcode::IToF => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::F32(a as f32)),
                    EvalValue::I64(a) => Some(EvalValue::F32(a as f32)),
                    _ => None,
                },
                Opcode::BitwiseCast => match get(val.child(0), &slots)? {
                    EvalValue::I32(a) => Some(EvalValue::F32(f32::from_bits(a as u32))),
                    EvalValue::F32(a) => Some(EvalValue::I32(a.to_bits() as i32)),
                    EvalValue::I64(a) => Some(EvalValue::F64(f64::from_bits(a as u64))),
                    EvalValue::F64(a) => Some(EvalValue::I64(a.to_bits() as i64)),
                    EvalValue::Tuple(_) => None,
                },
                Opcode::PurifyNaN => match get(val.child(0), &slots)? {
                    EvalValue::F32(a) => Some(EvalValue::F32(purify_nan_f32(a))),
                    EvalValue::F64(a) => Some(EvalValue::F64(purify_nan(a))),
                    _ => None,
                },
                Opcode::Jump => {
                    cur_block = proc.successors_of(cur_block).expect("validated Jump")[0];
                    break;
                }
                Opcode::Branch => {
                    let pred = get(val.child(0), &slots)?;
                    let succs = proc.successors_of(cur_block).expect("validated Branch");
                    cur_block = if pred.is_nonzero_int() == Some(true) {
                        succs[0]
                    } else {
                        succs[1]
                    };
                    break;
                }
                Opcode::Switch => {
                    let disc = match get(val.child(0), &slots)? {
                        EvalValue::I32(v) => i64::from(v),
                        EvalValue::I64(v) => v,
                        _ => {
                            return Err(ValueError::Validation {
                                block: Some(cur_block),
                                value: Some(vid),
                                detail: "Switch discriminant did not evaluate to Int32/Int64",
                            });
                        }
                    };
                    let cases = proc.switch_case_values(vid).expect("validated Switch");
                    let succs = proc.successors_of(cur_block).expect("validated Switch");
                    let matched = cases.iter().position(|&c| c == disc);
                    cur_block = match matched {
                        Some(idx) => succs[idx],
                        None => *succs.last().expect("validated Switch fall-through"),
                    };
                    break;
                }
                Opcode::EntrySwitch => {
                    let succs = proc
                        .successors_of(cur_block)
                        .expect("validated EntrySwitch");
                    cur_block = succs[entrypoint];
                    break;
                }
                Opcode::Return => {
                    let ret = if val.num_children() == 1 {
                        Some(get(val.child(0), &slots)?)
                    } else {
                        None
                    };
                    return Ok(EvalOutcome {
                        termination: EvalTermination::Returned(ret),
                        patchpoints,
                        fences,
                        final_memory: memory,
                        steps,
                    });
                }
                Opcode::Oops => {
                    return Ok(EvalOutcome {
                        termination: EvalTermination::Oops { block: cur_block },
                        patchpoints,
                        fences,
                        final_memory: memory,
                        steps,
                    });
                }
            };
            if let Some(v) = produced {
                let _ = Payload::None; // keep Payload in scope if needed
                slots[vid.index() as usize] = Some(v);
            }
        }
    }
}
