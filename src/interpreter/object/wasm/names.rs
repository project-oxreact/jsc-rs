// SPDX-License-Identifier: BSD-3-Clause
//! The names of the `name` custom section and the Wasm frames of a stack
//! trace, as the engine writes them.

use super::*;
use std::collections::HashMap;

/// The names a module gives itself and its functions. Without the section a
/// function goes by its index.
#[derive(Default, Debug)]
pub(super) struct Names {
    section: bool,
    module: Option<String>,
    functions: HashMap<u32, String>,
}

impl Names {
    pub(super) fn parse(bytes: &[u8], module: &wasm_module::Module<'_>) -> Names {
        let payload = module
            .custom_sections
            .iter()
            .find(|section| section.name == "name")
            .and_then(|section| bytes.get(section.payload.clone()));
        // A section that does not parse is ignored.
        payload.and_then(Self::read).unwrap_or_default()
    }

    fn read(mut bytes: &[u8]) -> Option<Names> {
        let mut names = Names {
            section: true,
            ..Names::default()
        };
        while let Some((&id, rest)) = bytes.split_first() {
            bytes = rest;
            let size = number(&mut bytes)? as usize;
            let mut part = bytes.get(..size)?;
            bytes = &bytes[size..];
            match id {
                0 => names.module = Some(text(&mut part)?),
                1 => {
                    for _ in 0..number(&mut part)? {
                        let index = number(&mut part)?;
                        names.functions.insert(index, text(&mut part)?);
                    }
                }
                _ => {}
            }
        }
        Some(names)
    }

    /// The stack trace line of function `index`.
    pub(super) fn line(&self, index: u32) -> String {
        if !self.section {
            return format!("{index}@wasm-function[{index}]");
        }
        let function = self.functions.get(&index).map_or("", String::as_str);
        match &self.module {
            Some(module) => format!("{function}@{module}:wasm-function[{index}]"),
            None => format!("{function}@wasm-function[{index}]"),
        }
    }
}

/// An unsigned LEB128.
fn number(bytes: &mut &[u8]) -> Option<u32> {
    let mut value = 0u32;
    for shift in (0..35).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u32::from(byte & 0x7f).checked_shl(shift)?;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

fn text(bytes: &mut &[u8]) -> Option<String> {
    let length = number(bytes)? as usize;
    let part = bytes.get(..length)?;
    *bytes = &bytes[length..];
    String::from_utf8(part.to_vec()).ok()
}
