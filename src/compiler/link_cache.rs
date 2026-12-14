// SPDX-License-Identifier: BSD-3-Clause
//! Detach the instruction streams for a trusted local cache. Only the
//! compiler's original bindings can publish them back to the VM. Symbols,
//! callbacks, constants, source maps and VM handles never go on disk.

use super::Script;
use crate::emitter::{Bytecode, Emitter, cache::checksum};

// Separate the aggregate format from the emitter's schema/packing version.
const MAGIC: &[u8; 8] = b"JSCRSLK\x01";

/// Immutable binding tables and source for one detached script or module
/// graph. A failed load leaves the bindings available for a retry.
pub struct ScriptBindings {
    script: Option<Script>,
    stamp: u64,
    size: usize,
}

fn append(output: &mut Vec<u8>, bytes: &[u8]) -> Option<()> {
    output.extend(u32::try_from(bytes.len()).ok()?.to_le_bytes());
    output.extend(bytes);
    Some(())
}

fn take<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (size, rest) = input.split_first_chunk::<4>()?;
    let (item, rest) = rest.split_at_checked(u32::from_le_bytes(*size) as usize)?;
    *input = rest;
    Some(item)
}

fn context(script: &Script) -> Option<u64> {
    // Delimit source IDs and regions. Two modules can have identical
    // instruction bytes and different imports, constants or source URLs.
    let mut key = Vec::new();
    append(&mut key, script.source_url.as_bytes())?;
    for unit in script.source.iter() {
        key.extend(unit.to_le_bytes());
    }
    key.extend((script.source.len() as u64).to_le_bytes());
    for (pc, source) in &script.main.module_sources {
        append(&mut key, source.id.as_bytes())?;
        for value in [*pc, source.range.start, source.range.end] {
            key.extend((value as u64).to_le_bytes());
        }
    }
    key.extend([
        u8::from(script.main.strict),
        u8::from(script.main.shell_eval.is_some()),
        u8::from(script.main.module_plan.is_some()),
        u8::from(cfg!(feature = "system-icu")),
        u8::from(cfg!(feature = "wasm-b3")),
        u8::from(cfg!(feature = "baseline-jit")),
        u8::from(cfg!(feature = "dfg-tier")),
    ]);
    Some(checksum(&key))
}

impl Script {
    /// Split this compilation into a portable byte stream and the matching
    /// in-process binding tables. Nested functions keep their stable indices.
    /// The returned bytes contain no source text or runtime addresses.
    pub fn detach_bytecode(mut self) -> Option<(ScriptBindings, Vec<u8>)> {
        let mut bytes = Vec::from(*MAGIC);
        bytes.extend(context(&self)?.to_le_bytes());
        bytes.extend(u32::try_from(self.functions.len()).ok()?.to_le_bytes());
        for block in std::iter::once(&mut self.main).chain(&mut self.functions) {
            append(&mut bytes, &block.code.cache_bytes()?)?;
            block.code = Emitter::new().finish().ok()?;
        }
        let bindings = ScriptBindings {
            script: Some(self),
            stamp: checksum(&bytes),
            size: bytes.len(),
        };
        Some((bindings, bytes))
    }
}

impl ScriptBindings {
    /// Validate the complete image before installing any instruction. A miss
    /// (including a stale source or compile context) never consumes a slot.
    /// Like the raw emitter cache this is for trusted input. The checksum
    /// detects corruption and version skew, not malicious substitution.
    pub fn relink(&mut self, input: &[u8], byte_budget: usize) -> Option<Script> {
        let script = self.script.as_ref()?;
        if input.len() > byte_budget || input.len() != self.size || checksum(input) != self.stamp {
            return None;
        }
        let mut rest = input.strip_prefix(MAGIC)?;
        rest = rest.strip_prefix(&context(script)?.to_le_bytes())?;
        rest = rest.strip_prefix(&u32::try_from(script.functions.len()).ok()?.to_le_bytes())?;
        let mut blocks = Vec::with_capacity(1 + script.functions.len());
        for _ in 0..=script.functions.len() {
            let entry = take(&mut rest)?;
            blocks.push(Bytecode::from_cache(entry, entry.len())?);
        }
        if !rest.is_empty() {
            return None;
        }
        let mut script = self.script.take()?;
        for (block, code) in std::iter::once(&mut script.main)
            .chain(&mut script.functions)
            .zip(blocks)
        {
            block.warm_up = crate::tiering::WarmUp::for_bytecode(&code.bytes);
            for profile in &mut block.arithmetic_profiles {
                *profile = crate::interpreter::BinaryArithProfile::new(profile.offset());
            }
            block.code = code;
        }
        script.tier_id =
            super::NEXT_TIER_SCRIPT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(script)
    }
}
