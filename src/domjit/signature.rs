// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/domjit/{DOMJITSignature.h,DOMJITGetterSetter.h,
//     DOMJITCallDOMGetterSnippet.h}
// See src/domjit/WEBKIT-LICENSES for complete original notices and terms.

use super::{Effect, spec};
use crate::dfg::SpeculatedType;
use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;
use std::fmt;

/// Arguments a signature can describe, not counting the receiver
/// (`JSC_DOMJIT_SIGNATURE_MAX_ARGUMENTS`).
pub const MAX_ARGUMENTS: usize = 2;

/// An embedder's class of receiver (`ClassInfo` in the original). The embedder
/// assigns a tag to each object of the class; a guard compares tags, so a
/// subclass needs its own signature or the same tag.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ClassId(pub u32);

/// What `this` must be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Receiver {
    /// Any value, as a plain function (not a method) takes.
    Any,
    /// An object the embedder tagged with this class.
    Class(ClassId),
}

/// Why a signature could not be described.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SignatureError {
    /// More than [`MAX_ARGUMENTS`] arguments.
    TooManyArguments(usize),
    /// An argument or result that no value satisfies.
    EmptyType,
}

impl fmt::Display for SignatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyArguments(count) => {
                write!(
                    f,
                    "{count} arguments exceed the {MAX_ARGUMENTS} a signature allows"
                )
            }
            Self::EmptyType => f.write_str("a signature type admits no value"),
        }
    }
}

impl std::error::Error for SignatureError {}

/// The check that failed, recorded as the exit reason of a direct call.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuardFailure {
    /// The receiver is not an object of the signature's class.
    Receiver,
    /// The call passes a different number of arguments than the signature has.
    Arity { expected: usize, actual: usize },
    /// The argument at this index is outside its speculated type.
    Argument(usize),
    /// The entry point returned a value outside the result type.
    Result,
}

/// Typed description of one host function (`DOMJIT::Signature`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Signature {
    receiver: Receiver,
    arguments: [SpeculatedType; MAX_ARGUMENTS],
    argument_count: usize,
    result: SpeculatedType,
    effect: Effect,
}

impl Signature {
    /// Describe a function of `receiver` and `arguments` returning `result`.
    ///
    /// # Errors
    /// More than two arguments, or a type that admits nothing.
    pub fn new(
        receiver: Receiver,
        arguments: &[SpeculatedType],
        result: SpeculatedType,
        effect: Effect,
    ) -> Result<Self, SignatureError> {
        if arguments.len() > MAX_ARGUMENTS {
            return Err(SignatureError::TooManyArguments(arguments.len()));
        }
        if result.is_none() || arguments.iter().any(|a| a.is_none()) {
            return Err(SignatureError::EmptyType);
        }
        let mut stored = [SpeculatedType::none(); MAX_ARGUMENTS];
        stored[..arguments.len()].copy_from_slice(arguments);
        Ok(Self {
            receiver,
            arguments: stored,
            argument_count: arguments.len(),
            result,
            effect,
        })
    }

    /// A getter of `class` with no arguments: the shape of a DOM attribute
    /// (`DOMJIT::GetterSetter`, which only has a getter).
    pub fn getter(
        class: ClassId,
        result: SpeculatedType,
        effect: Effect,
    ) -> Result<Self, SignatureError> {
        Self::new(Receiver::Class(class), &[], result, effect)
    }

    #[must_use]
    pub const fn receiver(&self) -> Receiver {
        self.receiver
    }

    #[must_use]
    pub fn arguments(&self) -> &[SpeculatedType] {
        &self.arguments[..self.argument_count]
    }

    #[must_use]
    pub const fn result(&self) -> SpeculatedType {
        self.result
    }

    #[must_use]
    pub const fn effect(&self) -> Effect {
        self.effect
    }

    /// Whether the call can run in place: a function whose effects are
    /// unknown may do anything, so it needs the generic path.
    #[must_use]
    pub const fn is_direct_eligible(&self) -> bool {
        !self.effect.is_unknown()
    }

    /// Whether the call involves only scalars (numbers, booleans, null and
    /// undefined) and no class receiver, so that it can pass as bare words
    /// to a [`ScalarFunction`](super::ScalarFunction).
    #[must_use]
    pub fn is_scalar(&self) -> bool {
        let scalar = |ty: SpeculatedType| ty.bits() & !SCALAR == 0;
        self.receiver == Receiver::Any
            && scalar(self.result)
            && self.arguments().iter().all(|argument| scalar(*argument))
    }

    /// The guard of a scalar call. The arguments are words, so no value is
    /// cloned or classified beyond a mask test.
    ///
    /// # Errors
    /// The first failing check, as [`Self::check`] reports it.
    pub fn check_scalars(&self, arguments: &[ValueBits]) -> Result<(), GuardFailure> {
        if arguments.len() != self.argument_count {
            return Err(GuardFailure::Arity {
                expected: self.argument_count,
                actual: arguments.len(),
            });
        }
        for (index, (word, allowed)) in arguments.iter().zip(&self.arguments).enumerate() {
            if !allowed.contains(scalar_bits(*word)) {
                return Err(GuardFailure::Argument(index));
            }
        }
        Ok(())
    }

    /// Whether a scalar result stays inside the declared type.
    ///
    /// # Errors
    /// [`GuardFailure::Result`] when it does not.
    pub fn check_scalar_result(&self, word: ValueBits) -> Result<(), GuardFailure> {
        if self.result.contains(scalar_bits(word)) {
            Ok(())
        } else {
            Err(GuardFailure::Result)
        }
    }

    /// The guard before a direct call. `class` is the embedder's tag on the
    /// receiver, if it is an object that has one.
    ///
    /// # Errors
    /// The first check that fails, receiver first.
    pub fn check(
        &self,
        class: Option<ClassId>,
        receiver: &RuntimeValue,
        arguments: &[RuntimeValue],
    ) -> Result<(), GuardFailure> {
        if let Receiver::Class(expected) = self.receiver
            && (class != Some(expected) || !matches!(receiver, RuntimeValue::Object(_)))
        {
            return Err(GuardFailure::Receiver);
        }
        if arguments.len() != self.argument_count {
            return Err(GuardFailure::Arity {
                expected: self.argument_count,
                actual: arguments.len(),
            });
        }
        for (index, (argument, allowed)) in arguments.iter().zip(&self.arguments).enumerate() {
            if !admits(*allowed, argument) {
                return Err(GuardFailure::Argument(index));
            }
        }
        Ok(())
    }

    /// Whether a result stays inside the declared type.
    ///
    /// # Errors
    /// [`GuardFailure::Result`] when it does not.
    pub fn check_result(&self, value: &RuntimeValue) -> Result<(), GuardFailure> {
        if admits(self.result, value) {
            Ok(())
        } else {
            Err(GuardFailure::Result)
        }
    }
}

/// Whether `value` is inside `allowed`, without classifying more than the
/// answer needs: a scalar or string is a mask test, and an object is only
/// told apart (function, array, other) when `allowed` does not take every
/// object.
#[must_use]
pub fn admits(allowed: SpeculatedType, value: &RuntimeValue) -> bool {
    match value {
        RuntimeValue::Scalar(word) => allowed.contains(scalar_bits(*word)),
        RuntimeValue::String(_) => allowed.contains(spec::STRING_FLAT),
        RuntimeValue::Object(object) => {
            allowed.contains(spec::OBJECT) || allowed.contains(object_bits(object))
        }
        other => allowed.contains(speculate(other).bits()),
    }
}

/// What a scalar value can be: a number, a boolean, null or undefined.
const SCALAR: u64 =
    SpeculatedType::BYTECODE_NUMBER | SpeculatedType::BOOLEAN | SpeculatedType::OTHER;

fn scalar_bits(word: ValueBits) -> u64 {
    if let Some(int) = word.as_i32() {
        if int == 0 || int == 1 {
            spec::BOOL_INT32
        } else {
            spec::NON_BOOL_INT32
        }
    } else if let Some(double) = word.as_double() {
        if double.is_nan() {
            SpeculatedType::DOUBLE_PURE_NAN
        } else if crate::values::is_int52(double) {
            SpeculatedType::ANY_INT_AS_DOUBLE
        } else {
            SpeculatedType::NON_INT_AS_DOUBLE
        }
    } else if word.is_boolean() {
        SpeculatedType::BOOLEAN
    } else {
        // Null and undefined; the empty and deleted markers never reach a call.
        SpeculatedType::OTHER
    }
}

fn object_bits(object: &crate::interpreter::ObjectRef) -> u64 {
    if object.is_callable().unwrap_or(false) {
        spec::FUNCTION
    } else if object.is_array().unwrap_or(false) {
        spec::ARRAY
    } else {
        spec::FINAL_OBJECT
    }
}

/// The most specific speculated type of a value. Objects are classified by
/// what is cheap to see: function, array or other.
#[must_use]
pub fn speculate(value: &RuntimeValue) -> SpeculatedType {
    let bits = match value {
        RuntimeValue::Scalar(word) => scalar_bits(*word),
        RuntimeValue::String(_) => spec::STRING_FLAT,
        RuntimeValue::Rope(_) => spec::STRING_ROPE,
        RuntimeValue::BigInt(_) => SpeculatedType::HEAP_BIGINT,
        RuntimeValue::Symbol(_) => SpeculatedType::SYMBOL,
        RuntimeValue::Object(object) => object_bits(object),
        // Compiler metadata is not a script value and matches nothing.
        RuntimeValue::RegExp { .. } => SpeculatedType::NONE,
    };
    SpeculatedType::from_bits(bits)
}
