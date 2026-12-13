// SPDX-License-Identifier: BSD-3-Clause
//! Symbolic relocation over inert, non-executable ARM64 byte arrays.
//!
//! Planning validates every patch site against the linked instruction or
//! literal metadata and computes each final word before any byte is written.
//! Applying then edits a clone, so a failed plan or write returns the
//! original image unchanged. Nothing here allocates executable memory or runs
//! the result.

use super::decoder::{Decoded, decode_word};
use super::encoding::{b, bl, ldr_literal};
use super::link::{Linked, RelocationKind};

/// One inert address bound to a symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SymbolBinding {
    pub symbol: u32,
    /// A modeled address, not a live pointer.
    pub address: u64,
}

impl SymbolBinding {
    #[must_use]
    pub fn new(symbol: u32, address: u64) -> Self {
        Self { symbol, address }
    }
}

/// One checked patch, computed before the image is modified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolvedPatch {
    pub word: usize,
    pub symbol: u32,
    pub kind: RelocationKind,
    /// A 32-bit instruction word or a 64-bit absolute address.
    pub value: u64,
}

/// Why symbolic relocation was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelocationError {
    Length(usize),
    Index(usize),
    DuplicateBinding(u32),
    MissingBinding(u32),
    MisalignedAddress(u32),
    MisalignedSite(usize),
    DuplicateSite(usize),
    WrongKind { word: usize, kind: RelocationKind },
    OutOfRange { word: usize, distance: i64 },
    AmbiguousLiteral(u32),
    LiteralNotFound(u32),
}

impl std::fmt::Display for RelocationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Length(bytes) => write!(f, "image length {bytes} is not a whole number of bytes"),
            Self::Index(word) => write!(f, "relocation word {word} is outside the image"),
            Self::DuplicateBinding(symbol) => write!(f, "symbol {symbol} is bound twice"),
            Self::MissingBinding(symbol) => write!(f, "symbol {symbol} has no binding"),
            Self::MisalignedAddress(symbol) => {
                write!(f, "symbol {symbol} has a misaligned address")
            }
            Self::MisalignedSite(word) => write!(f, "relocation word {word} is not aligned"),
            Self::DuplicateSite(word) => write!(f, "word {word} has more than one relocation"),
            Self::WrongKind { word, kind } => {
                write!(f, "word {word} does not hold a {kind:?} relocation site")
            }
            Self::OutOfRange { word, distance } => {
                write!(f, "word {word} displacement {distance} does not fit")
            }
            Self::AmbiguousLiteral(symbol) => {
                write!(f, "symbol {symbol} has more than one literal slot")
            }
            Self::LiteralNotFound(symbol) => write!(f, "symbol {symbol} has no literal slot"),
        }
    }
}

impl std::error::Error for RelocationError {}

fn byte_address(word: usize) -> Result<i64, RelocationError> {
    i64::try_from(word)
        .ok()
        .and_then(|word| word.checked_mul(4))
        .ok_or(RelocationError::Index(word))
}

fn checked_distance(from: usize, to: usize) -> Result<i64, RelocationError> {
    let from_address = byte_address(from)?;
    let to_address = byte_address(to)?;
    to_address
        .checked_sub(from_address)
        .ok_or(RelocationError::OutOfRange {
            word: from,
            distance: 0,
        })
}

fn literal_for_site(
    linked: &Linked,
    symbol: u32,
    load_word: usize,
    offset: i64,
) -> Result<usize, RelocationError> {
    if offset % 4 == 0 {
        let target = i64::try_from(load_word)
            .ok()
            .and_then(|word| word.checked_mul(4))
            .and_then(|address| address.checked_add(offset))
            .and_then(|address| address.checked_div(4))
            .and_then(|word| usize::try_from(word).ok());
        if let Some(target) = target
            && linked
                .literals
                .iter()
                .any(|literal| literal.word == target && literal.symbol == symbol)
        {
            return Ok(target);
        }
    }
    let mut candidates = linked
        .literals
        .iter()
        .filter(|literal| literal.symbol == symbol)
        .map(|literal| literal.word);
    let first = candidates
        .next()
        .ok_or(RelocationError::LiteralNotFound(symbol))?;
    if candidates.next().is_some() {
        return Err(RelocationError::AmbiguousLiteral(symbol));
    }
    Ok(first)
}

fn binding_for(bindings: &[SymbolBinding], symbol: u32) -> Result<u64, RelocationError> {
    bindings
        .iter()
        .find(|binding| binding.symbol == symbol)
        .map(|binding| binding.address)
        .ok_or(RelocationError::MissingBinding(symbol))
}

fn words_at(linked: &Linked, word: usize) -> u32 {
    let start = word * 4;
    u32::from_le_bytes([
        linked.bytes[start],
        linked.bytes[start + 1],
        linked.bytes[start + 2],
        linked.bytes[start + 3],
    ])
}

fn wrong_kind(word: usize, kind: RelocationKind) -> RelocationError {
    RelocationError::WrongKind { word, kind }
}

/// Validate every patch site and compute the exact bytes that would be
/// written, without changing the image.
pub fn plan_symbol_bindings(
    linked: &Linked,
    bindings: &[SymbolBinding],
) -> Result<Vec<ResolvedPatch>, RelocationError> {
    if !linked.bytes.len().is_multiple_of(4) {
        return Err(RelocationError::Length(linked.bytes.len()));
    }
    let words = linked.words();
    for (index, binding) in bindings.iter().enumerate() {
        if binding.address % 4 != 0 {
            return Err(RelocationError::MisalignedAddress(binding.symbol));
        }
        if bindings[..index]
            .iter()
            .any(|earlier| earlier.symbol == binding.symbol)
        {
            return Err(RelocationError::DuplicateBinding(binding.symbol));
        }
    }
    let mut patches = Vec::with_capacity(linked.relocations.len());
    let mut seen = Vec::with_capacity(linked.relocations.len());
    for relocation in &linked.relocations {
        if relocation.word >= words {
            return Err(RelocationError::Index(relocation.word));
        }
        if seen.contains(&relocation.word) {
            return Err(RelocationError::DuplicateSite(relocation.word));
        }
        seen.push(relocation.word);
        let (kind, value) = match relocation.kind {
            RelocationKind::Call26 | RelocationKind::Tail26 => {
                let address = binding_for(bindings, relocation.symbol)?;
                let site = byte_address(relocation.word)?;
                let distance = i64::try_from(address)
                    .map_err(|_| RelocationError::OutOfRange {
                        word: relocation.word,
                        distance: i64::MAX,
                    })?
                    .checked_sub(site)
                    .ok_or(RelocationError::OutOfRange {
                        word: relocation.word,
                        distance: i64::MAX,
                    })?;
                let word = match (
                    relocation.kind,
                    decode_word(words_at(linked, relocation.word)),
                ) {
                    (RelocationKind::Call26, Ok(Decoded::Bl { .. })) => bl(distance),
                    (RelocationKind::Tail26, Ok(Decoded::Branch { .. })) => b(distance),
                    _ => return Err(wrong_kind(relocation.word, relocation.kind)),
                }
                .map_err(|_| RelocationError::OutOfRange {
                    word: relocation.word,
                    distance,
                })?;
                (relocation.kind, u64::from(word))
            }
            RelocationKind::Literal19 => {
                let Decoded::LoadLiteral { dst, offset } =
                    decode_word(words_at(linked, relocation.word))
                        .map_err(|_| wrong_kind(relocation.word, relocation.kind))?
                else {
                    return Err(wrong_kind(relocation.word, relocation.kind));
                };
                let literal = literal_for_site(linked, relocation.symbol, relocation.word, offset)?;
                let distance = checked_distance(relocation.word, literal)?;
                let word = ldr_literal(dst, distance).map_err(|_| RelocationError::OutOfRange {
                    word: relocation.word,
                    distance,
                })?;
                (relocation.kind, u64::from(word))
            }
            RelocationKind::Absolute64 => {
                if relocation.word % 2 != 0 {
                    return Err(RelocationError::MisalignedSite(relocation.word));
                }
                if relocation.word + 1 >= words {
                    return Err(RelocationError::Index(relocation.word));
                }
                (relocation.kind, binding_for(bindings, relocation.symbol)?)
            }
        };
        patches.push(ResolvedPatch {
            word: relocation.word,
            symbol: relocation.symbol,
            kind,
            value,
        });
    }
    Ok(patches)
}

/// Apply planned symbol bindings to a checked linked image.
pub fn apply_symbol_bindings(
    linked: &Linked,
    bindings: &[SymbolBinding],
) -> Result<Linked, RelocationError> {
    let patches = plan_symbol_bindings(linked, bindings)?;
    let mut patched = linked.clone();
    for patch in patches {
        let start = patch.word * 4;
        match patch.kind {
            RelocationKind::Absolute64 => {
                patched.bytes[start..start + 8].copy_from_slice(&patch.value.to_le_bytes());
            }
            _ => {
                let value =
                    u32::try_from(patch.value).map_err(|_| RelocationError::Index(patch.word))?;
                patched.bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    Ok(patched)
}
