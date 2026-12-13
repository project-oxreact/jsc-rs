// SPDX-License-Identifier: BSD-3-Clause
//! Constructor diagnostics use positions in the synthesized UTF-16 source.
//! Keep script and direct eval diagnostics independent of this parse goal.

use super::*;

impl Parser<'_> {
    pub(super) fn constructor_error(&self, source: &[u16], mut error: ParseError) -> ParseError {
        let in_parameters = self
            .dynamic_parameters_end
            .is_some_and(|end| error.span.start.offset < end);
        let message = match error.message.as_str() {
            message
                if self.at("{")
                    && (message == "duplicate parameter"
                        || message.starts_with("invalid strict-mode binding")
                        || message == "strict directive with non-simple parameters") =>
            {
                // Strictness is established by the body, after the parameters
                // have already been accepted under sloppy grammar.
                let Some(next) = strict_prologue(self.lexer.clone()) else {
                    return error;
                };
                error.span = next;
                if message == "strict directive with non-simple parameters" {
                    "'use strict' directive not allowed inside a function with a non-simple parameter list."
                } else {
                    "Invalid parameters or function name in strict mode."
                }
            }
            "cannot use await as an identifier in an async function" if in_parameters => {
                "Cannot use 'await' as a parameter name in an async function."
            }
            "cannot use yield as an identifier in a generator" if in_parameters => {
                "Cannot use 'yield' as a parameter name in a generator function."
            }
            "expected import.meta in module code" => "import.meta is only valid inside modules.",
            "expected a function body" if self.at(")") => {
                "Unexpected token ')'. Expected an opening '{' at the start of a function body."
            }
            "expected an identifier"
                if self.at("}")
                    && self.end.offset < self.dynamic_parameters_end.unwrap_or_default() =>
            {
                "Unexpected token '}'. Expected a parameter pattern or a ')' in parameter list."
            }
            "lexical error: UnexpectedCharacter" => {
                error.message = format!(
                    "Invalid character: '{}'",
                    String::from_utf16_lossy(&source[error.span.range()])
                );
                return error;
            }
            "lexical error: UnterminatedComment" => {
                error.span.start = error.span.end;
                "Multiline comment was not closed properly"
            }
            _ => return error,
        };
        error.message = message.into();
        error
    }
}
