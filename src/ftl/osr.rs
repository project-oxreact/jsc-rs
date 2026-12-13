// SPDX-License-Identifier: BSD-3-Clause
//! The VM hands off after observing a loop hint. Only a hint at a
//! verified block head is eligible. Populate live definitions (including
//! phi *results*) and jump past both the phi loads and the consumed hint.
//! Later backedges use the normal parallel copies and block prologue.
use super::*;
use crate::ftl::Safepoint;

struct Entry {
    offset: usize,
    point: Safepoint,
}

pub(super) struct Sites(Vec<Entry>);

impl Sites {
    pub(super) fn compile(
        code: &Lowered,
        a: &mut Asm,
        sites: Vec<(Safepoint, usize)>,
    ) -> Result<Self> {
        let mut entries = Vec::new();
        for (point, target) in sites {
            let offset = a.len();
            prologue(a);
            guards(a, code)?;
            let jump = a.jmp_rel32();
            link(a, jump, target)?;
            if a.len() > MAX_CODE_BYTES {
                return Err(ErrKind::CodeSize);
            }
            entries.push(Entry { offset, point });
        }
        Ok(Self(entries))
    }
    pub(super) fn offsets(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().map(|entry| entry.offset)
    }
    pub(super) fn import(
        &self,
        pc: usize,
        locals: &[RuntimeValue],
        slots: &mut [u64],
    ) -> Result<usize> {
        let entry = self
            .0
            .iter()
            .find(|e| e.point.origin.offset == pc)
            .ok_or(ErrKind::MissingOsr(pc))?;
        if locals.len() != entry.point.locals.len() {
            return Err(ErrKind::Arity);
        }
        for (index, (definition, local)) in entry.point.locals.iter().zip(locals).enumerate() {
            let Some((value, rep)) = *definition else {
                continue;
            };
            let bits = local
                .as_scalar()
                .filter(|v| v.is_well_formed())
                .ok_or(ErrKind::OsrLocal(index))?;
            let raw = match rep {
                Rep::Int32 => bits.as_i32().map(|x| x as u32 as u64),
                Rep::Boolean => bits.as_bool().map(u64::from),
                Rep::Double => bits.as_double().map(f64::to_bits),
                Rep::Void => None,
            }
            .ok_or(ErrKind::OsrLocal(index))?;
            slots[value.index() as usize] = raw;
        }
        Ok(entry.offset)
    }
}
