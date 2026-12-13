// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. The receiver conversion and the error text follow
// WebKit Source/JavaScriptCore/runtime/ArrayPrototype.cpp at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b (arrayProtoFuncReverse and
// arrayProtoFuncToReversed). See ../array.rs, WEBKIT-LICENSES and the repository's
// COPYING.LIB for upstream terms.

//! The host steps of the `Array.prototype.reverse` and `toReversed` frames
//! (`compiler::array_reverse`): the receiver conversion with the errors of the pinned engine,
//! and the test of whether the host may do the whole method itself.

use super::*;

impl Runtime<'_> {
    /// `ToObject` of the receiver. `args` are the receiver and whether the method is
    /// `toReversed`, which names itself when the receiver is `null` or `undefined`; `reverse`
    /// quotes the call, as the engine does for `ToObject` of a receiver.
    pub(in crate::interpreter::object) fn array_reverse_receiver(
        &self,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let (Some(receiver), Some(copies)) = (args.first(), args.get(1)) else {
            return Err(self.unsupported(site));
        };
        if receiver.as_scalar().is_some_and(Word::is_undefined_or_null) {
            let message = if matches!(copies, R::Scalar(word) if *word == Word::TRUE) {
                "Array.prototype.toReversed requires that |this| not be null or undefined"
                    .to_string()
            } else if let R::String(name) = copies {
                // A method that names itself: `with` and `toSpliced`.
                let name = String::from_utf16_lossy(name);
                format!("Array.prototype.{name} requires that |this| not be null or undefined")
            } else {
                let text = String::from_utf16_lossy(site.text);
                format!("{receiver} is not an object (evaluating '{text}')")
            };
            return Err(self.throw_type_error(&message, site));
        }
        self.construct_object(Some(receiver), site.offset)
    }

    /// Whether the host can run an array method on `object` without running script: an array
    /// of data elements, with no indexed property on its prototype chain for a hole to reach,
    /// and, when `args` has a length, one that the method read and nothing has changed since.
    pub(in crate::interpreter::object) fn array_plain(
        &self,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(R::Object(object)) = args.first() else {
            return Err(self.unsupported(site));
        };
        let mut plain = !object.is_proxy() && object.is_array()? && object.plain_search(None)?;
        if plain && let Some(length) = args.get(1) {
            plain = length.as_scalar().and_then(Word::as_number)
                == Some(f64::from(object.array_length()?));
        }
        Ok(Word::from_bool(plain).into())
    }
}
