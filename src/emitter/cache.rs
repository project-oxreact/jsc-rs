// SPDX-License-Identifier: BSD-3-Clause
//! Local cache of unlinked emitter output. No execution handles, constants
//! or source data. The caller must key these bytes by source, parse goal
//! and compile options and relink against the corresponding tables.
use super::*;

// Increment on incompatible changes to operand packing or the envelope.
// The schema stamp also expires old entries when regenerating opcodes.
const MAGIC: &[u8; 8] = b"JSCRSBC\x02";
const SCHEMA: u64 = checksum(include_bytes!("../bytecode/schema.rs"));

// FNV-1a detects accidental corruption. Cache entries are trusted local
// compiler output, never a mechanism for executing untrusted input.
pub(crate) const fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x100000001b3);
        i += 1;
    }
    hash
}

/// Check one side-table entry per zero displacement and reconstruct
/// metadata sizes from the stream. The emitter numbers each opcode's
/// entries consecutively, including after an instruction widens.
fn counts(bytes: &[u8], jumps: &BTreeMap<usize, i32>) -> Option<[u32; METADATA_COUNT]> {
    let mut used = 0;
    validate_branches(bytes, |pc| {
        used += 1;
        jumps.get(&pc).copied().filter(|&delta| delta != 0)
    })
    .ok()?;
    if used != jumps.len() {
        return None;
    }
    let mut counts = [0; METADATA_COUNT];
    for op in crate::bytecode::instructions(bytes) {
        let inst = op.ok()?;
        if let Some(id) = inst.metadata_id() {
            let next = &mut counts[usize::from(inst.opcode().id)];
            if id != *next {
                return None;
            }
            *next += 1;
        }
    }
    Some(counts)
}

impl Bytecode {
    /// Serialize validated unlinked bytecode and sorted jump displacements.
    /// Returns None for oversized streams and inconsistent public fields.
    pub fn cache_bytes(&self) -> Option<Vec<u8>> {
        let len = u32::try_from(self.bytes.len()).ok()?;
        if counts(&self.bytes, &self.out_of_line)? != self.metadata_counts {
            return None;
        }
        let mut out = Vec::from(*MAGIC);
        out.extend_from_slice(&SCHEMA.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&self.bytes);
        for (&pc, &delta) in &self.out_of_line {
            out.extend_from_slice(&u32::try_from(pc).ok()?.to_le_bytes());
            out.extend_from_slice(&delta.to_le_bytes());
        }
        out.extend_from_slice(&checksum(&out).to_le_bytes());
        Some(out)
    }

    /// Return a cache miss for a stale, corrupt or oversized entry. Check
    /// the caller's byte budget before allocating any stream or table.
    pub fn from_cache(input: &[u8], byte_budget: usize) -> Option<Self> {
        if input.len() > byte_budget {
            return None;
        }
        let (body, tail) = input.split_last_chunk::<8>()?;
        let mut rest = body.strip_prefix(MAGIC)?;
        rest = rest.strip_prefix(&SCHEMA.to_le_bytes())?;
        if checksum(body) != u64::from_le_bytes(*tail) {
            return None;
        }
        let (len, rest) = rest.split_first_chunk::<4>()?;
        let (bytes, table) = rest.split_at_checked(u32::from_le_bytes(*len) as usize)?;
        let (entries, trailing) = table.as_chunks::<8>();
        if !trailing.is_empty() || entries.len() > bytes.len() / 2 {
            return None;
        }
        let mut out_of_line = BTreeMap::new();
        for entry in entries {
            let pc = u32::from_le_bytes(entry[..4].try_into().ok()?) as usize;
            let delta = i32::from_le_bytes(entry[4..].try_into().ok()?);
            if pc >= bytes.len()
                || out_of_line
                    .last_key_value()
                    .is_some_and(|(&last, _)| last >= pc)
            {
                return None;
            }
            out_of_line.insert(pc, delta);
        }
        let metadata_counts = counts(bytes, &out_of_line)?;
        Some(Self {
            bytes: bytes.to_vec(),
            out_of_line,
            metadata_counts,
        })
    }
}
