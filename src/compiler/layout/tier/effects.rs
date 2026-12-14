// SPDX-License-Identifier: BSD-3-Clause
//! Reuse the scalar liveness decoder. For VM operations account for the
//! actual reads and writes in Frame::resume_at and its continuations.
use super::{BlockLayout, LinkError, charge};
use crate::bytecode::{FIRST_CONSTANT_REGISTER, Instruction, Value};
use crate::interpreter::{ASYNC_GENERATOR_AWAIT, CALLEE, FIRST_ARGUMENT};
use crate::liveness;

pub(super) struct Action {
    pub uses: Vec<i32>,
    pub defs: Vec<i32>,
    pub may_throw: bool,
}

pub(super) fn decode(
    block: &BlockLayout<'_>,
    ins: Instruction<'_>,
    work: &mut usize,
) -> Result<Action, LinkError> {
    let pc = ins.offset();
    let bad = LinkError::Invalid(pc);
    let name = ins.opcode().name;
    let reg = |n| ins.register(n).ok_or(bad);
    let raw = |n| ins.operands().nth(n).map(|v| v.raw as usize).ok_or(bad);
    let mut uses = Vec::new();
    let mut defs = Vec::new();
    let may_throw = !matches!(
        name,
        "op_enter"
            | "op_nop"
            | "op_debug"
            | "op_mov"
            | "op_loop_hint"
            | "op_ret"
            | "op_jmp"
            | "op_jtrue"
            | "op_jfalse"
            | "op_jstricteq"
            | "op_jnstricteq"
            | "op_stricteq"
            | "op_nstricteq"
            | "op_jundefined_or_null"
            | "op_jnundefined_or_null"
            | "op_is_undefined_or_null"
            | "op_is_object"
            | "op_is_callable"
            | "op_not"
            | "op_typeof"
    );
    if liveness::supports(ins.opcode().id) {
        let count = u32::try_from(block.locals).map_err(|_| bad)?;
        let frame = liveness::Frame {
            num_vars: count,
            num_callee_locals: count,
        };
        let op =
            liveness::decode_operation(ins, frame, &mut |pc| block.out_of_line.get(&pc).copied())
                .map_err(|_| bad)?;
        uses.extend(op.uses.iter().map(|&n| !(n as i32)));
        if name != "op_enter" {
            defs.extend(op.defs.map(|n| !(n as i32)));
        }
        for arg in ins.operands() {
            if let Value::Register(r) = arg.value
                && r >= 0
            {
                uses.push(r);
            }
        }
        if name == "op_ret" {
            uses.extend(block.return_inputs.into_iter().flatten());
        }
    } else {
        match name {
            // The hook records source, depth and resume PC. The encoded
            // scope placeholder is never read by the interpreter.
            "op_debug" => {}
            "op_call"
            | "op_construct"
            | "op_super_construct"
            | "op_call_direct_eval"
            | "op_call_varargs"
            | "op_construct_varargs"
            | "op_super_construct_varargs" => {
                defs.push(reg(0)?);
                if block.register_calls.binary_search(&pc).is_ok() {
                    uses.push(reg(1)?);
                }
                if name.ends_with("_varargs") {
                    uses.extend([reg(2)?, reg(3)?]);
                } else {
                    let argc = raw(2)?;
                    let end = raw(3)?.checked_sub(FIRST_ARGUMENT - 1).ok_or(bad)?;
                    if argc == 0 || end > block.locals {
                        return Err(bad);
                    }
                    charge(work, argc)?;
                    uses.extend((end.checked_sub(argc).ok_or(bad)?..end).map(|n| !(n as i32)));
                }
            }
            "op_yield" => {
                let dst = reg(1)?;
                uses.push(dst);
                defs.push(dst);
                let point = raw(0)? as u32;
                if block.generator
                    && point != 0
                    && !(block.async_generator && point == ASYNC_GENERATOR_AWAIT)
                {
                    defs.push((point as i32).checked_neg().ok_or(bad)?);
                }
            }
            "op_strcat" => {
                defs.push(reg(0)?);
                let base = reg(1)?;
                let n = raw(2)?;
                charge(work, n)?;
                for i in 0..n {
                    uses.push(
                        base.checked_sub(i32::try_from(i).map_err(|_| bad)?)
                            .ok_or(bad)?,
                    );
                }
            }
            "op_create_direct_arguments" | "op_create_cloned_arguments" | "op_create_rest" => {
                defs.push(reg(0)?);
                if name == "op_create_direct_arguments" {
                    uses.push(CALLEE as i32);
                }
                let skip = if name == "op_create_rest" { raw(1)? } else { 0 };
                charge(work, block.parameters.saturating_sub(skip))?;
                uses.extend((skip..block.parameters).map(|n| (FIRST_ARGUMENT + n) as i32));
            }
            "op_to_this" => {
                uses.push(reg(0)?);
                defs.push(reg(0)?);
            }
            "op_iterator_next" => {
                uses.extend([reg(3)?, reg(4)?]);
                defs.extend([reg(0)?, reg(1)?, reg(3)?]);
            }
            "op_iterator_open" => {
                uses.extend([reg(2)?, reg(3)?]);
                defs.extend([reg(0)?, reg(1)?]);
            }
            "op_enumerator_next" => {
                uses.extend([reg(2)?, reg(3)?, reg(4)?]);
                defs.extend([reg(0)?, reg(2)?]);
            }
            "op_enumerator_has_own_property" => {
                uses.extend([reg(1)?, reg(3)?]);
                defs.push(reg(0)?);
            }
            "op_throw" | "op_throw_static_error" => uses.push(reg(0)?),
            "op_create_lexical_environment" | "op_put_to_scope" => uses.push(reg(2)?),
            "op_put_to_arguments" => uses.extend([reg(0)?, reg(2)?]),
            "op_new_func"
            | "op_new_func_exp"
            | "op_new_generator_func"
            | "op_new_generator_func_exp"
            | "op_new_async_func"
            | "op_new_async_func_exp"
            | "op_new_async_generator_func"
            | "op_new_async_generator_func_exp"
            | "op_get_from_scope"
            | "op_new_object" => defs.push(reg(0)?),
            "op_instanceof" => {
                uses.extend([reg(1)?, reg(2)?]);
                defs.push(reg(0)?);
            }
            "op_get_by_val"
            | "op_get_by_val_with_this"
            | "op_in_by_val"
            | "op_del_by_val"
            | "op_get_from_arguments"
            | "op_get_private_name"
            | "op_has_private_name"
            | "op_has_private_brand"
            | "op_get_property_enumerator"
            | "op_get_prototype_of"
            | "op_new_reg_exp"
            | "op_new_array_with_size"
            | "op_to_property_key"
            | "op_to_numeric" => {
                defs.push(reg(0)?);
                uses.extend((1..ins.operands().len()).filter_map(|i| ins.register(i)));
            }
            "op_put_by_val"
            | "op_put_by_val_direct"
            | "op_put_by_val_with_this"
            | "op_define_data_property"
            | "op_put_getter_by_val"
            | "op_put_setter_by_val"
            | "op_set_function_name"
            | "op_put_private_name"
            | "op_set_private_brand"
            | "op_check_private_brand" => {
                uses.extend((0..ins.operands().len()).filter_map(|i| ins.register(i)));
            }
            _ => return Err(LinkError::Unsupported(pc)),
        }
    }
    for &r in &uses {
        let valid = match r {
            ..0 => ((!r) as usize) < block.locals,
            FIRST_CONSTANT_REGISTER.. => ((r - FIRST_CONSTANT_REGISTER) as usize) < block.constants,
            _ => (r as usize) < FIRST_ARGUMENT + block.parameters,
        };
        if !valid {
            return Err(bad);
        }
    }
    if defs
        .iter()
        .any(|&r| r >= 0 || (!r) as usize >= block.locals)
    {
        return Err(bad);
    }
    uses.retain(|&reg| reg < FIRST_CONSTANT_REGISTER);
    uses.sort_unstable();
    uses.dedup();
    defs.sort_unstable();
    defs.dedup();
    Ok(Action {
        uses,
        defs,
        may_throw,
    })
}
