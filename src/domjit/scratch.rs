// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/domjit/DOMJITSignature.h
// See src/domjit/WEBKIT-LICENSES for complete original notices and terms.

//! Argument storage for a direct call, reused across calls.

use super::{Call, MAX_ARGUMENTS};
use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;

/// A receiver and up to [`MAX_ARGUMENTS`] arguments in fixed storage. A call
/// that fits a signature never needs a heap allocation to be described, and
/// [`Scratch::clear`] drops every value it holds, so reuse retains nothing.
#[derive(Debug)]
pub struct Scratch {
    receiver: RuntimeValue,
    arguments: [RuntimeValue; MAX_ARGUMENTS],
    len: usize,
}

fn undefined() -> RuntimeValue {
    RuntimeValue::Scalar(ValueBits::UNDEFINED)
}

impl Default for Scratch {
    fn default() -> Self {
        Self {
            receiver: undefined(),
            arguments: [undefined(), undefined()],
            len: 0,
        }
    }
}

impl Scratch {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Begin a call with this receiver and no arguments.
    pub fn start(&mut self, receiver: RuntimeValue) {
        self.clear();
        self.receiver = receiver;
    }

    /// Append an argument. `false` means more arguments than any signature
    /// holds, which can never satisfy one.
    pub fn push(&mut self, argument: RuntimeValue) -> bool {
        match self.arguments.get_mut(self.len) {
            Some(slot) => {
                *slot = argument;
                self.len += 1;
                true
            }
            None => false,
        }
    }

    /// The call as the entry points see it.
    #[must_use]
    pub fn call(&self) -> Call<'_> {
        Call {
            receiver: &self.receiver,
            arguments: &self.arguments[..self.len],
        }
    }

    /// Drop the values.
    pub fn clear(&mut self) {
        self.receiver = undefined();
        for slot in &mut self.arguments[..self.len] {
            *slot = undefined();
        }
        self.len = 0;
    }
}
