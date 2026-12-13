// SPDX-License-Identifier: BSD-3-Clause
//! ARM64 allocation budgets and the checked allocation entry point.
//!
//! The shared allocator is target independent. This module gives it the
//! Darwin ARM64 palettes and spill widths, validates that every palette and
//! precolored register is one the backend can actually name, and runs the
//! shared spill rewrite so lowering and allocation see the same plan.

use std::collections::BTreeMap;

use super::lower::{Allocated, LowerError, Procedure};
use super::registers::{
    DEFAULT_FP_PALETTE, DEFAULT_GP_PALETTE, is_allocatable_fp, is_allocatable_gpr,
};
use crate::air::{AllocateOptions, Bank, BankBudget, allocate, rewrite_spills};

/// Build the default budgets for `procedure`.
#[must_use]
pub fn options(procedure: &Procedure) -> AllocateOptions {
    let (gp_widths, fp_widths) = procedure.widths();
    AllocateOptions {
        gp: BankBudget {
            palette: DEFAULT_GP_PALETTE.to_vec(),
            precolored: BTreeMap::new(),
            widths: gp_widths,
        },
        fp: BankBudget {
            palette: DEFAULT_FP_PALETTE.to_vec(),
            precolored: BTreeMap::new(),
            widths: fp_widths,
        },
        ..AllocateOptions::default()
    }
}

/// Refuse a palette or precolored register the backend cannot encode.
pub fn validate_options(options: &AllocateOptions) -> Result<(), LowerError> {
    validate_bank(Bank::Gp, &options.gp, is_allocatable_gpr)?;
    validate_bank(Bank::Fp, &options.fp, is_allocatable_fp)
}

fn validate_bank(
    bank: Bank,
    budget: &BankBudget,
    allowed: fn(u32) -> bool,
) -> Result<(), LowerError> {
    for &register in &budget.palette {
        if !allowed(register) {
            return Err(LowerError::Register { bank, register });
        }
    }
    for &register in budget.precolored.values() {
        if !allowed(register) {
            return Err(LowerError::Register { bank, register });
        }
    }
    Ok(())
}

/// Allocate `procedure` with the default ARM64 budgets.
pub fn allocate_procedure(procedure: &Procedure) -> Result<Allocated, LowerError> {
    let options = options(procedure);
    validate_options(&options)?;
    let code = procedure.code();
    let allocation = allocate(&code, &options).map_err(LowerError::Allocate)?;
    let rewrite = rewrite_spills(&code, &options, &allocation).map_err(LowerError::Rewrite)?;
    Ok(Allocated {
        options,
        allocation,
        rewrite,
    })
}
