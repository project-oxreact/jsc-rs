// SPDX-License-Identifier: BSD-2-Clause AND BSD-3-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// all under Source/JavaScriptCore/wasm/:
//   WasmStreamingParser.cpp  (module framing, code section function table)
//   WasmStreamingParser.h    (state names and header constants)
//   WasmSections.h           (section ids, ordering numbers and names)
//   WasmLimits.h             (count and size limits)
//   WasmFormat.h and PageCount.h (memory page limit)
//
// Notice of WasmStreamingParser.cpp:
//
// Copyright (C) 2018 Yusuke Suzuki <yusukesuzuki@slowstart.org>.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// Notice of WasmStreamingParser.h:
//
// Copyright (C) 2018 Yusuke Suzuki <yusukesuzuki@slowstart.org>.
// Copyright (C) 2023-2025 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// Notice of WasmSections.h:
//
// Copyright (C) 2016 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// Notice of WasmLimits.h:
//
// Copyright (C) 2017 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// Rust adaptation: Copyright (c) 2026, jsc-rs contributors. The adaptation is
// offered under the BSD 3-Clause license in the LICENSE file at the root of
// this repository; the upstream terms above continue to apply to the portions
// derived from WebKit.
//! Resumable WebAssembly binary decoding.
//!
//! This is the streaming half of the module parser: it accepts a module in
//! arbitrary chunks, frames the header and sections, and yields each section
//! and each code-section function body as soon as its bytes are complete.
//! Section contents are validated by the ordinary [`wasm_module`] parser on
//! the bytes received so far, and [`StreamingParser::finish`] runs the same
//! whole-module parser and body validator as a one-shot caller, so the verdict
//! and every error are the one-shot ones regardless of where the input was
//! split.
//!
//! The state machine follows `JSC::Wasm::StreamingParser`: the module header,
//! section id, section size, section payload, and the code section's own
//! function count, function sizes and function payloads are separate states.
//! The code section is framed function by function so a caller can act on a
//! body before the rest of the section arrives.
//!
//! # Bounds
//!
//! Nothing is allocated from a declared count. The parser keeps the bytes it
//! has actually received, bounded by [`wasm_module::MAX_MODULE_SIZE`] or the
//! limit given to [`StreamingParser::with_limit`], and a declared section or
//! function size
//! only makes it wait for more bytes. LEB128 sizes are decoded with the same
//! five-byte limit as the engine, though a complete number is used as soon as
//! its last byte arrives rather than waiting for five bytes; the final verdict
//! is the one-shot verdict either way.
//!
//! Events are emitted as soon as their bytes are framed. A stream that fails
//! later can therefore have already yielded events from before the failure;
//! callers should use them only when [`StreamingParser::finish`] succeeds.
//!
//! # Cancellation and reuse
//!
//! [`StreamingParser::cancel`] stops the parser and makes `finish` report
//! cancellation; [`StreamingParser::reset`] returns it to the header state so
//! the same allocation can decode another module. Bytes pushed after `finish`
//! or `cancel` are ignored.

#[cfg(test)]
mod tests;

use core::fmt;
use core::ops::Range;

use crate::wasm::leb_decoder::decode_uint32;
use crate::wasm_module::{self, ErrorKind, Section, SectionInfo};

/// A completed section or function body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A section whose payload has arrived and validated.
    Section(SectionInfo),
    /// A function body in the code section, indexed from zero among the
    /// module's own functions.
    FunctionBody {
        /// Index among the code section's bodies.
        index: u32,
        /// Absolute range of the body (its locals and code, without the size
        /// prefix).
        range: Range<usize>,
    },
}

/// The result of a successful [`StreamingParser::finish`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validated {
    /// Every section, in order.
    pub sections: Vec<SectionInfo>,
    /// Every function body range, in order.
    pub function_bodies: Vec<Range<usize>>,
    /// Size of the module in bytes.
    pub size: usize,
}

/// Why [`StreamingParser::finish`] did not produce a [`Validated`] module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FinishError {
    /// The module's structure or a section is malformed or unsupported.
    Module(wasm_module::Error),
    /// A function body failed validation.
    Function(crate::wasm_validate::Error),
    /// The caller cancelled the stream.
    Cancelled,
}

impl fmt::Display for FinishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FinishError::Module(error) => write!(f, "{error}"),
            FinishError::Function(error) => write!(f, "{error}"),
            FinishError::Cancelled => write!(f, "the WebAssembly stream was cancelled"),
        }
    }
}

impl std::error::Error for FinishError {}

impl From<wasm_module::Error> for FinishError {
    fn from(error: wasm_module::Error) -> Self {
        FinishError::Module(error)
    }
}

/// Where the parser is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Waiting for the eight-byte module header.
    ModuleHeader,
    /// Waiting for a section id byte.
    SectionID,
    /// Waiting for a section's size LEB128.
    SectionSize,
    /// Waiting for a section's payload.
    SectionPayload,
    /// Waiting for the code section's function count.
    CodeSectionSize,
    /// Waiting for a code function's size LEB128.
    FunctionSize,
    /// Waiting for a code function's body.
    FunctionPayload,
    /// `finish` succeeded.
    Finished,
    /// The stream failed; the error is available from
    /// [`StreamingParser::error`].
    FatalError,
    /// The caller cancelled the stream.
    Cancelled,
}

/// The decoded form of an incomplete or complete unsigned LEB128 number.
enum Leb {
    /// More bytes are needed before the number can be decoded.
    NeedMore,
    /// Five bytes arrived without terminating or the terminal byte overflows.
    Malformed,
    /// A complete number and the number of bytes it occupies.
    Value { value: u32, len: usize },
}

/// Decodes a `u32` LEB128 from `bytes` at `offset` with the engine's streaming
/// rules: wait while fewer than five bytes are available, and treat five
/// unterminated or overflowing bytes as malformed.
fn stream_leb_u32(bytes: &[u8], offset: usize) -> Leb {
    let Some(remaining) = bytes.get(offset..) else {
        return Leb::NeedMore;
    };
    if remaining.is_empty() {
        return Leb::NeedMore;
    }
    let mut cursor = 0;
    match decode_uint32(remaining, &mut cursor) {
        Some(value) => Leb::Value { value, len: cursor },
        None if remaining.len() >= 5 => Leb::Malformed,
        None => Leb::NeedMore,
    }
}

/// A resumable module decoder. See the module documentation.
pub struct StreamingParser {
    /// Every byte received so far.
    buffer: Vec<u8>,
    state: State,
    error: Option<wasm_module::Error>,
    events: Vec<Event>,
    finished: Option<Validated>,
    finish_error: Option<FinishError>,
    max_size: usize,
    /// Absolute offset of the next framing byte.
    cursor: usize,
    section: Section,
    /// Offset of the current section's id byte.
    section_offset: usize,
    /// Offset of the current section's payload, after its size.
    payload_start: usize,
    section_length: usize,
    previous_known: Section,
    /// Functions declared by the function and import sections, as of the last
    /// completed section.
    declared_functions: usize,
    function_count: u32,
    function_index: u32,
    function_size: usize,
}

impl StreamingParser {
    /// A parser with the engine's module size limit.
    pub fn new() -> Self {
        Self::with_limit(wasm_module::MAX_MODULE_SIZE)
    }

    /// A parser that refuses more than `max_size` bytes, capped at the
    /// engine's [`wasm_module::MAX_MODULE_SIZE`].
    pub fn with_limit(max_size: usize) -> Self {
        StreamingParser {
            buffer: Vec::new(),
            state: State::ModuleHeader,
            error: None,
            events: Vec::new(),
            finished: None,
            finish_error: None,
            max_size: max_size.min(wasm_module::MAX_MODULE_SIZE),
            cursor: 0,
            section: Section::Begin,
            section_offset: 0,
            payload_start: 0,
            section_length: 0,
            previous_known: Section::Begin,
            declared_functions: 0,
            function_count: 0,
            function_index: 0,
            function_size: 0,
        }
    }

    /// The current state.
    pub fn state(&self) -> State {
        self.state
    }

    /// The failure, if the stream has failed.
    pub fn error(&self) -> Option<&wasm_module::Error> {
        self.error.as_ref()
    }

    /// The events emitted so far, in order.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Takes the events emitted so far.
    pub fn take_events(&mut self) -> Vec<Event> {
        core::mem::take(&mut self.events)
    }

    /// The bytes received so far.
    pub fn bytes(&self) -> &[u8] {
        &self.buffer
    }

    /// Stops the parser. `finish` reports [`FinishError::Cancelled`].
    pub fn cancel(&mut self) {
        if !matches!(self.state, State::Finished | State::FatalError) {
            self.state = State::Cancelled;
        }
    }

    /// Returns the parser to the header state, ready for another module.
    pub fn reset(&mut self) {
        *self = StreamingParser::with_limit(self.max_size);
    }

    fn fail(&mut self, error: wasm_module::Error) -> Result<(), wasm_module::Error> {
        self.error = Some(error.clone());
        self.state = State::FatalError;
        Err(error)
    }

    fn malformed(&mut self, offset: usize, message: String) -> Result<(), wasm_module::Error> {
        self.fail(wasm_module::error(ErrorKind::Malformed, offset, message))
    }

    /// Validates every complete section in `buffer[..end]` and remembers how
    /// many functions are declared.
    fn validate_prefix(&mut self, end: usize) -> Result<(), wasm_module::Error> {
        match wasm_module::parse_prefix(&self.buffer[..end]) {
            Ok(module) => {
                self.declared_functions =
                    module.function_types.len() - module.imported_function_count;
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// Accepts the next chunk. Returns the resulting state, or the first error
    /// the chunk exposed. Bytes after a failure, cancellation or a successful
    /// finish are ignored.
    pub fn push(&mut self, chunk: &[u8]) -> Result<State, wasm_module::Error> {
        match self.state {
            State::FatalError => {
                return Err(self.error.clone().unwrap_or_else(|| {
                    wasm_module::error(ErrorKind::Malformed, 0, "the stream already failed")
                }));
            }
            State::Cancelled | State::Finished => return Ok(self.state),
            _ => {}
        }
        if self.buffer.len().saturating_add(chunk.len()) > self.max_size {
            return self
                .fail(wasm_module::error(
                    ErrorKind::Malformed,
                    0,
                    format!("module size is too large, maximum {}", self.max_size),
                ))
                .map(|()| self.state);
        }
        self.buffer.extend_from_slice(chunk);
        if let Err(error) = self.advance() {
            return Err(error);
        }
        Ok(self.state)
    }

    /// Signals the end of the stream and validates the whole module and its
    /// function bodies.
    pub fn finish(&mut self) -> Result<Validated, FinishError> {
        if let Some(error) = &self.finish_error {
            return Err(error.clone());
        }
        match self.state {
            State::Cancelled => return Err(FinishError::Cancelled),
            State::FatalError => {
                let error = FinishError::Module(self.error.clone().unwrap_or_else(|| {
                    wasm_module::error(ErrorKind::Malformed, 0, "the stream already failed")
                }));
                self.finish_error = Some(error.clone());
                return Err(error);
            }
            State::Finished => {
                if let Some(validated) = &self.finished {
                    return Ok(validated.clone());
                }
            }
            _ => {}
        }

        let module = match wasm_module::parse(&self.buffer) {
            Ok(module) => module,
            Err(error) => {
                self.error = Some(error.clone());
                self.state = State::FatalError;
                let error = FinishError::Module(error);
                self.finish_error = Some(error.clone());
                return Err(error);
            }
        };
        if let Err(error) = crate::wasm_validate::validate_bodies(&module, &self.buffer) {
            self.state = State::FatalError;
            let error = FinishError::Function(error);
            self.finish_error = Some(error.clone());
            return Err(error);
        }
        let validated = Validated {
            sections: module.sections.clone(),
            function_bodies: module.function_bodies.clone(),
            size: self.buffer.len(),
        };
        self.state = State::Finished;
        self.finished = Some(validated.clone());
        Ok(validated)
    }

    /// Advances the framing as far as the buffered bytes allow.
    fn advance(&mut self) -> Result<(), wasm_module::Error> {
        loop {
            match self.state {
                State::ModuleHeader => {
                    if self.buffer.len() < 8 {
                        return Ok(());
                    }
                    if let Err(error) = self.validate_prefix(8) {
                        return self.fail(error);
                    }
                    self.cursor = 8;
                    self.state = State::SectionID;
                }
                State::SectionID => {
                    let Some(&id) = self.buffer.get(self.cursor) else {
                        return Ok(());
                    };
                    let offset = self.cursor;
                    if id >= 0x80 {
                        return self.malformed(offset, "can't get section byte".into());
                    }
                    let Some(section) = Section::from_id(id) else {
                        return self.malformed(offset, "invalid section".into());
                    };
                    if self.previous_known.ordering() >= section.ordering() {
                        return self.malformed(
                            offset,
                            format!(
                                "invalid section order, {} followed by {}",
                                self.previous_known.name(),
                                section.name()
                            ),
                        );
                    }
                    self.section = section;
                    self.section_offset = offset;
                    if section != Section::Custom {
                        self.previous_known = section;
                    }
                    self.cursor = offset + 1;
                    self.state = State::SectionSize;
                }
                State::SectionSize => match stream_leb_u32(&self.buffer, self.cursor) {
                    Leb::NeedMore => return Ok(()),
                    Leb::Malformed => {
                        let offset = self.cursor;
                        let section = self.section.name();
                        return self
                            .malformed(offset, format!("can't get {section} section's length"));
                    }
                    Leb::Value { value, len } => {
                        self.section_length = value as usize;
                        self.payload_start = self.cursor + len;
                        self.cursor = self.payload_start;
                        self.state = if self.section == Section::Code {
                            State::CodeSectionSize
                        } else {
                            State::SectionPayload
                        };
                    }
                },
                State::SectionPayload => {
                    let Some(end) = self.payload_start.checked_add(self.section_length) else {
                        return Ok(());
                    };
                    if self.buffer.len() < end {
                        return Ok(());
                    }
                    if let Err(error) = self.validate_prefix(end) {
                        return self.fail(error);
                    }
                    self.events.push(Event::Section(SectionInfo {
                        section: self.section,
                        offset: self.section_offset,
                        payload: self.payload_start..end,
                    }));
                    self.cursor = end;
                    self.state = State::SectionID;
                }
                State::CodeSectionSize => match stream_leb_u32(&self.buffer, self.cursor) {
                    Leb::NeedMore => return Ok(()),
                    Leb::Malformed => {
                        let offset = self.payload_start;
                        return self.malformed(offset, "can't get Code section's count".into());
                    }
                    Leb::Value { value: count, len } => {
                        let offset = self.payload_start;
                        self.function_count = count;
                        self.function_index = 0;
                        self.cursor = self.payload_start + len;
                        if count == u32::MAX {
                            return self.malformed(
                                offset,
                                format!("Code section's count is too big {count}"),
                            );
                        }
                        if count as usize != self.declared_functions {
                            return self.malformed(
                                    offset,
                                    format!(
                                        "Code section count {count} exceeds the declared number of functions {}",
                                        self.declared_functions
                                    ),
                                );
                        }
                        if count == 0 {
                            let Some(section_end) =
                                self.payload_start.checked_add(self.section_length)
                            else {
                                return Ok(());
                            };
                            if section_end != self.cursor {
                                return self.malformed(
                                    offset,
                                    "parsing ended before the end of Code section".into(),
                                );
                            }
                            if let Err(error) = self.validate_prefix(section_end) {
                                return self.fail(error);
                            }
                            self.events.push(Event::Section(SectionInfo {
                                section: Section::Code,
                                offset: self.section_offset,
                                payload: self.payload_start..section_end,
                            }));
                            self.cursor = section_end;
                            self.state = State::SectionID;
                        } else {
                            self.state = State::FunctionSize;
                        }
                    }
                },
                State::FunctionSize => {
                    let index = self.function_index;
                    match stream_leb_u32(&self.buffer, self.cursor) {
                        Leb::NeedMore => return Ok(()),
                        Leb::Malformed => {
                            let offset = self.cursor;
                            return self.malformed(
                                offset,
                                format!("can't get {index}th Code function's size"),
                            );
                        }
                        Leb::Value { value, len } => {
                            let offset = self.cursor;
                            let size = value as usize;
                            if size > wasm_module::MAX_FUNCTION_SIZE {
                                return self.malformed(
                                    offset,
                                    format!("Code function's size {size} is too big"),
                                );
                            }
                            self.function_size = size;
                            self.cursor = offset + len;
                            self.state = State::FunctionPayload;
                        }
                    }
                }
                State::FunctionPayload => {
                    let body_start = self.cursor;
                    let Some(body_end) = body_start.checked_add(self.function_size) else {
                        return Ok(());
                    };
                    if self.buffer.len() < body_end {
                        return Ok(());
                    }
                    self.events.push(Event::FunctionBody {
                        index: self.function_index,
                        range: body_start..body_end,
                    });
                    self.function_index += 1;
                    if self.function_index == self.function_count {
                        let Some(section_end) = self.payload_start.checked_add(self.section_length)
                        else {
                            return Ok(());
                        };
                        if section_end != body_end {
                            return self.malformed(
                                body_start,
                                "parsing ended before the end of Code section".into(),
                            );
                        }
                        if let Err(error) = self.validate_prefix(section_end) {
                            return self.fail(error);
                        }
                        self.events.push(Event::Section(SectionInfo {
                            section: Section::Code,
                            offset: self.section_offset,
                            payload: self.payload_start..section_end,
                        }));
                        self.cursor = section_end;
                        self.state = State::SectionID;
                    } else {
                        self.cursor = body_end;
                        self.state = State::FunctionSize;
                    }
                }
                State::Finished | State::FatalError | State::Cancelled => return Ok(()),
            }
        }
    }
}

impl Default for StreamingParser {
    fn default() -> Self {
        Self::new()
    }
}
