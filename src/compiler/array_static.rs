// SPDX-License-Identifier: BSD-3-Clause
//! Shared VM frames for array and collection builtins. A separate frame keeps the
//! conversion and copy loops out of each caller's register window.

use super::*;
use crate::interpreter::{ArrayBuiltin, Error as VmError, ScriptHost, VmBuiltin};

impl ScriptHost for Builtin {
    fn compile_builtin(method: VmBuiltin) -> std::result::Result<Block<Self>, VmError> {
        compile_builtin(method).map_err(|_| VmError::Unsupported {
            offset: 0,
            opcode: "builtin bytecode limit",
        })
    }
}

fn compile_builtin(method: VmBuiltin) -> Result<Block<Builtin>> {
    let mut scopes = Vec::new();
    let mut functions = FunctionTable::default();
    let program = Program::default();
    let refs = arguments::references(&program);
    let names = block_functions::block_names(&program);
    let mut compiler = Compiler::new(&mut scopes, &mut functions, false, &refs, &names);
    compiler.strict = true;
    compiler.emit("op_enter", &[])?;
    let first = FIRST_ARGUMENT as i32;
    let (value, parameters) = match method {
        VmBuiltin::Collection(kind) => {
            (compiler.collection_from(kind, first - 1, first, (0, 0))?, 1)
        }
        VmBuiltin::Array(method) => match method {
            ArrayBuiltin::Slice => (
                compiler.borrowed_slice(&[first - 1, first, first + 1], (0, 0))?,
                2,
            ),
            ArrayBuiltin::JoinElement => (
                compiler.primitive(first - 1, (0, 0), conversion::Hint::Join)?,
                0,
            ),
            ArrayBuiltin::ToString => (compiler.array_to_string(first - 1)?, 0),
            ArrayBuiltin::Construct => {
                let prototype = compiler.iterator_member(first - 1, "prototype")?;
                let items = compiler.local()?;
                compiler.emit("op_create_rest", &[Register(items), Unsigned(0)])?;
                let value = compiler.emit_call(
                    Callee::Host(Host::ArrayFromRest),
                    &[prototype, items],
                    (0, 0),
                    false,
                )?;
                (value, 0)
            }
            ArrayBuiltin::From => (
                compiler.array_from(&[first, first + 1, first + 2], (0, 0))?,
                3,
            ),
            ArrayBuiltin::Of => (compiler.array_of()?, 0),
        },
    };
    compiler.emit("op_ret", &[Register(value)])?;
    compiler.finish(parameters, FunctionKind::Callable)
}

impl Compiler<'_> {
    // Iterable Array.from calls the constructor without arguments after
    // GetMethod and before invoking the iterator. Array-likes and Array.of
    // instead pass their known length.
    pub(super) fn array_static_result(&mut self, result: i32, length: Option<i32>) -> Result<()> {
        let receiver = FIRST_ARGUMENT as i32 - 1;
        let custom = self.emit_call(
            Callee::Host(Host::CustomArrayConstructor),
            &[receiver],
            (0, 0),
            false,
        )?;
        let plain = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(custom)], plain)?;
        let object = self.emit_call_with_receiver(
            Callee::Register(receiver),
            length.as_slice(),
            (0, 0),
            true,
            Some(receiver),
        )?;
        self.mov(result, object)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(plain)?;
        let size = match length {
            Some(length) => length,
            None => self.constant(Word::from_i32(0))?,
        };
        self.emit(
            "op_new_array_with_size",
            &[Register(result), Register(size)],
        )?;
        self.out.bind(done)?;
        Ok(())
    }

    fn array_of(&mut self) -> Result<i32> {
        let items = self.local()?;
        self.emit("op_create_rest", &[Register(items), Unsigned(0)])?;
        let length = self.iterator_member(items, "length")?;
        let result = self.local()?;
        self.array_static_result(result, Some(length))?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(index), Register(length)],
            done,
        )?;
        let value = self.get_member((items, index))?;
        self.set_member((result, index), value, true)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        self.set_array_result_length(result, length)?;
        Ok(result)
    }
}
