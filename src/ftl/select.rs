// SPDX-License-Identifier: BSD-3-Clause
//! Cache specializations by function and exact scalar signature. A
//! refusal for one representation must not poison the other signatures.
use super::*;
use crate::compiler::Script;

const MAX_PLANS: usize = 32;
const MAX_PER_FUNCTION: usize = 4;
const MAX_BYTES: usize = 4 << 20;

struct Variant {
    signature: Box<[Rep]>,
    result: Result<NativeFunction, NativeError>,
}
#[derive(Default)]
pub(super) struct Cache {
    entries: HashMap<usize, Vec<Variant>>,
}
impl Cache {
    pub(super) fn compiled(&self, index: usize) -> Option<&NativeFunction> {
        self.entries
            .get(&index)?
            .iter()
            .find_map(|v| v.result.as_ref().ok())
    }
    pub(super) fn refusal(&self, index: usize) -> Option<&NativeError> {
        self.entries
            .get(&index)?
            .iter()
            .find_map(|v| v.result.as_ref().err())
    }
    pub(super) fn select(
        &mut self,
        script: &Script,
        index: usize,
        args: &[RuntimeValue],
        stats: &mut Stats,
    ) -> Option<&NativeFunction> {
        let mut types = [Rep::Int32; b3::GPR_COUNT as usize];
        let signature = types.get_mut(..args.len())?;
        for (r, v) in signature.iter_mut().zip(args) {
            *r = match v.as_scalar() {
                Some(w) if w.is_boolean() => Rep::Boolean,
                Some(w) if w.is_double() => Rep::Double,
                Some(w) if w.is_int32() && w.is_well_formed() => Rep::Int32,
                // No coercion. A cached image checks the mismatched tag and
                // exits before committing any bytecode.
                _ => return self.compiled(index),
            };
        }
        let cases = self.entries.get(&index).map_or(&[][..], Vec::as_slice);
        if let Some(pos) = cases.iter().position(|v| v.signature.as_ref() == signature) {
            return self.entries[&index][pos].result.as_ref().ok();
        }
        if cases.len() >= MAX_PER_FUNCTION
            || stats.compiled + stats.refused >= MAX_PLANS
            || stats.code_bytes >= MAX_BYTES
        {
            return None;
        }
        let result = compile_function(script, index, signature, &ACTIVE).and_then(|f| {
            if f.code_size() > MAX_BYTES - stats.code_bytes {
                return Err(NativeError::CodeSize);
            }
            Ok(f)
        });
        match &result {
            Ok(f) => {
                stats.compiled += 1;
                stats.code_bytes += f.code_size();
            }
            Err(_) => stats.refused += 1,
        }
        let variants = self.entries.entry(index).or_default();
        variants.push(Variant {
            signature: signature.to_vec().into_boxed_slice(),
            result,
        });
        variants.last()?.result.as_ref().ok()
    }
}
