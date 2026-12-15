// SPDX-License-Identifier: BSD-3-Clause
//! Import options use ordinary VM property reads. The caller's handler
//! converts abrupt completions after argument evaluation to rejections.
use super::*;
use crate::interpreter::{ObjectMethod, Runtime, Site};

#[derive(Clone, Copy)]
pub(super) enum Check {
    Options,
    With,
    String,
    Unsupported,
    Type,
}
impl Check {
    pub(super) fn run(
        self,
        value: &RuntimeValue,
        runtime: &Runtime<'_>,
        site: Site<'_>,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        let message = match self {
            Self::Options | Self::With if value.is_object_like() => return Ok(value.clone()),
            Self::Options => "dynamic import's options should be an object".into(),
            Self::With => "dynamic import's options.with should be an object".into(),
            Self::String if value.is_string_like() => return Ok(value.clone()),
            Self::String => "dynamic import's options.with includes non string property".into(),
            Self::Unsupported => format!(
                "dynamic import's options.with includes unsupported attribute \"{}\"",
                value.try_display(4096)?
            ),
            Self::Type => match value.try_display(4096)?.as_str() {
                "json" | "text" => return Ok(value.clone()),
                "css" | "webassembly" => "Module type not supported by environment".into(),
                other => format!("Import attribute type \"{other}\" is not valid"),
            },
        };
        Err(runtime.throw_type_error(&message, site))
    }
}
impl Compiler<'_> {
    pub(super) fn import_options(&mut self, options: i32, call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let kind = self.snapshot(undefined)?;
        let unsupported = self.snapshot(undefined)?;
        let done = self.out.new_label();
        let skip = |this: &mut Self, value| {
            this.out.branch(
                opcode("op_jstricteq"),
                &[Register(value), Register(undefined)],
                done,
            )
        };
        skip(self, options)?;
        self.emit_call(
            Callee::Host(Host::ImportCheck(Check::Options)),
            &[options],
            call,
            false,
        )?;
        let with = self.constant(RuntimeValue::text("with"))?;
        let attributes = self.get_member((options, with))?;
        skip(self, attributes)?;
        self.emit_call(
            Callee::Host(Host::ImportCheck(Check::With)),
            &[attributes],
            call,
            false,
        )?;
        let keys = self.object_with_proxy(ObjectMethod::Keys, &[attributes], call, false)?;
        let length = self.constant(RuntimeValue::text("length"))?;
        let count = self.get_member((keys, length))?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let type_key = self.constant(RuntimeValue::text("type"))?;
        let next = self.out.new_label();
        let known = self.out.new_label();
        let resume = self.out.new_label();
        let finish = self.out.new_label();
        let valid = self.out.new_label();
        self.out.bind(next)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(index), Register(count)],
            finish,
        )?;
        let key = self.get_member((keys, index))?;
        let value = self.get_member((attributes, key))?;
        // A non-string aborts immediately. Unknown keys are diagnosed only
        // after every enumerable own string key has been read.
        self.emit_call(
            Callee::Host(Host::ImportCheck(Check::String)),
            &[value],
            call,
            false,
        )?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(key), Register(type_key)],
            known,
        )?;
        self.mov(unsupported, key)?;
        self.out.branch(opcode("op_jmp"), &[], resume)?;
        self.out.bind(known)?;
        self.mov(kind, value)?;
        self.out.bind(resume)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(finish)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(unsupported), Register(undefined)],
            valid,
        )?;
        self.emit_call(
            Callee::Host(Host::ImportCheck(Check::Unsupported)),
            &[unsupported],
            call,
            false,
        )?;
        self.out.bind(valid)?;
        skip(self, kind)?;
        self.emit_call(
            Callee::Host(Host::ImportCheck(Check::Type)),
            &[kind],
            call,
            false,
        )?;
        self.out.bind(done)?;
        Ok(kind)
    }
}
