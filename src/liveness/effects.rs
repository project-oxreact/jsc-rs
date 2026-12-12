// Adapted from WebKit Source/JavaScriptCore/bytecode/BytecodeUseDef.cpp,
// Opcode.h and VirtualRegister.h. See WEBKIT-LICENSES for the original
// notices, terms and paths. Original contributions are BSD-3-Clause.

use super::{Error, Frame, Operation};
use crate::bytecode::{Instruction, OPCODES, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Control {
    Next,
    Conditional,
    Jump,
    Terminal,
}

#[derive(Clone, Copy)]
enum Role {
    Use,
    Def,
    Both,
}

/// Whether this JS opcode has explicit use/def and control-flow rules.
pub fn supports(id: u8) -> bool {
    OPCODES
        .get(usize::from(id))
        .is_some_and(|op| rules(op.name).is_some())
}

// Roles apply to register operands in generated order, skipping profile,
// metadata and immediate slots. There are no implicit fallback effects.
fn rules(name: &str) -> Option<(Control, &'static [Role])> {
    use Control::*;
    use Role::*;
    Some(match name {
        "op_enter" | "op_loop_hint" | "op_check_traps" | "op_nop" => (Next, &[]),
        "op_unreachable" => (Terminal, &[]),
        "op_ret" => (Terminal, &[Use]),
        "op_jmp" => (Jump, &[]),
        "op_jtrue"
        | "op_jfalse"
        | "op_jeq_null"
        | "op_jneq_null"
        | "op_jundefined_or_null"
        | "op_jnundefined_or_null" => (Conditional, &[Use]),
        "op_jeq_ptr" | "op_jneq_ptr" | "op_jeq" | "op_jneq" | "op_jstricteq" | "op_jnstricteq"
        | "op_jless" | "op_jlesseq" | "op_jgreater" | "op_jgreatereq" | "op_jnless"
        | "op_jnlesseq" | "op_jngreater" | "op_jngreatereq" | "op_jbelow" | "op_jbeloweq" => {
            (Conditional, &[Use, Use])
        }
        "op_iterator_close_check" => (Conditional, &[Both, Use, Use]),
        "op_get_argument" | "op_argument_count" | "op_get_scope" => (Next, &[Def]),
        "op_check_tdz" => (Next, &[Use]),
        "op_put_by_id" => (Next, &[Use, Use]),
        "op_inc" | "op_dec" | "op_identity_with_profile" => (Next, &[Both]),
        "op_mov"
        | "op_get_by_id"
        | "op_get_by_id_direct"
        | "op_get_length"
        | "op_negate"
        | "op_bitnot"
        | "op_not"
        | "op_unsigned"
        | "op_typeof"
        | "op_eq_null"
        | "op_neq_null"
        | "op_to_number"
        | "op_to_numeric"
        | "op_to_string"
        | "op_to_primitive"
        | "op_is_empty"
        | "op_typeof_is_undefined"
        | "op_typeof_is_object"
        | "op_typeof_is_function"
        | "op_is_undefined_or_null"
        | "op_is_boolean"
        | "op_is_number"
        | "op_is_object"
        | "op_is_callable"
        | "op_is_constructor"
        | "op_is_cell_with_type"
        | "op_has_structure_with_flags" => (Next, &[Def, Use]),
        "op_add" | "op_sub" | "op_mul" | "op_div" | "op_mod" | "op_pow" | "op_lshift"
        | "op_rshift" | "op_urshift" | "op_bitand" | "op_bitor" | "op_bitxor" | "op_eq"
        | "op_neq" | "op_stricteq" | "op_nstricteq" | "op_less" | "op_lesseq" | "op_greater"
        | "op_greatereq" | "op_below" | "op_beloweq" => (Next, &[Def, Use, Use]),
        _ => return None,
    })
}

pub(super) fn decode(
    ins: Instruction<'_>,
    frame: Frame,
    out_of_line: &mut impl FnMut(usize) -> Option<i32>,
) -> Result<Operation, Error> {
    let opcode = ins.opcode();
    let offset = ins.offset();
    let (control, roles) = rules(opcode.name).ok_or(Error::Unsupported { offset, opcode })?;
    let mismatch = Error::SchemaMismatch { offset, opcode };
    let mut roles = roles.iter();
    let mut uses = Vec::new();
    let mut defs = if opcode.name == "op_enter" {
        0..frame.num_vars
    } else {
        0..0
    };
    for slot in ins.operands() {
        let Value::Register(reg) = slot.value else {
            continue;
        };
        let Some(role) = roles.next() else {
            return Err(mismatch);
        };
        if reg >= 0 {
            continue;
        }
        let local = reg.unsigned_abs() - 1;
        if local >= frame.num_callee_locals {
            return Err(Error::LocalOutOfRange { offset, local });
        }
        if matches!(role, Role::Use | Role::Both) {
            uses.push(local);
        }
        if matches!(role, Role::Def | Role::Both) {
            defs = local..local + 1;
        }
    }
    if roles.len() != 0 || opcode.checkpoints != 1 {
        return Err(mismatch);
    }
    uses.sort_unstable();
    uses.dedup();
    let target = if matches!(control, Control::Jump | Control::Conditional) {
        let target = ins.branch_target(|at| out_of_line(at).filter(|&n| n != 0))?;
        Some(target.ok_or(mismatch)?)
    } else {
        None
    };
    Ok(Operation {
        offset,
        opcode,
        uses,
        defs,
        target,
        control,
    })
}
