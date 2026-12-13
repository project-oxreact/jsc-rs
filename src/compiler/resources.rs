// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Stack method semantics and diagnostics
// adapted from JavaScriptCore. See DISPOSABLE-LICENSES.
//! Explicit resource management. Each completed acquisition protects the
//! rest of its scope, including subsequent acquisitions and their cleanup.

use super::*;

pub(super) struct Resource {
    guard: finally::Region,
    receiver: i32,
    method: Method,
    offset: usize,
    scope: usize,
    state: i32,
}

#[derive(Clone, Copy)]
struct Method {
    function: i32,
    // Present for an async record, true if @@dispose supplied the method.
    fallback: Option<i32>,
}

// Null async records require a single await before the next sync record
// or scope exit, unless an async method has already been awaited.
const IDLE: i32 = 0;
const PENDING: i32 = 1;
const AWAITED: i32 = 2;

impl Compiler<'_> {
    pub(super) fn scoped_statements(
        &mut self,
        p: &Program,
        body: &[StmtId],
        depth: u16,
    ) -> Result<()> {
        let mark = self.resources.len();
        for &id in body {
            self.statement(p, id, depth)?;
        }
        self.dispose_to(mark)
    }

    pub(super) fn register_resource(
        &mut self,
        value: i32,
        offset: usize,
        asynchronous: bool,
    ) -> Result<()> {
        let receiver = self.snapshot(value)?;
        let method = self.disposal_method(receiver, asynchronous, false)?;
        // This register must precede the outermost handler's temporary
        // range so a rethrow won't erase a pending await.
        let scope = self.scopes.len();
        let state = if let Some(prev) = self.resources.last().filter(|r| r.scope == scope) {
            prev.state
        } else {
            let idle = self.constant(Word::from_i32(IDLE))?;
            self.snapshot(idle)?
        };
        let guard = self.protect_region(None)?;
        self.resources.push(Resource {
            guard,
            receiver,
            method,
            offset,
            scope,
            state,
        });
        Ok(())
    }

    fn disposal_method(
        &mut self,
        receiver: i32,
        asynchronous: bool,
        stack: bool,
    ) -> Result<Method> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let method = self.snapshot(undefined)?;
        let fallback = if asynchronous {
            let no = self.constant(Word::FALSE)?;
            Some(self.snapshot(no)?)
        } else {
            None
        };
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(receiver)], done)?;
        let object = self.conversion_test("op_is_object", receiver)?;
        let lookup = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], lookup)?;
        self.throw_error(
            "TypeError",
            if stack {
                "Disposable value must be an object"
            } else {
                "Disposable value must be an object, null, or undefined"
            },
        )?;
        self.out.bind(lookup)?;
        let missing = if let Some(flag) = fallback {
            let key = self.emit_call(
                Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::AsyncDispose)),
                &[],
                (0, 0),
                false,
            )?;
            let value = self.get_member((receiver, key))?;
            self.mov(method, value)?;
            let sync = self.out.new_label();
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(method)], sync)?;
            self.require_iteration_method(method, "@@asyncDispose must be callable")?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(sync)?;
            let yes = self.constant(Word::TRUE)?;
            self.mov(flag, yes)?;
            "@@asyncDispose and @@dispose must not be undefined or null"
        } else {
            "@@dispose must not be undefined or null"
        };
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::Dispose)),
            &[],
            (0, 0),
            false,
        )?;
        let value = self.get_member((receiver, key))?;
        self.mov(method, value)?;
        let check = self.out.new_label();
        self.out
            .branch(opcode("op_jnundefined_or_null"), &[Register(method)], check)?;
        self.throw_error("TypeError", missing)?;
        self.out.bind(check)?;
        self.require_iteration_method(method, "@@dispose must be callable")?;
        self.out.bind(done)?;
        Ok(Method {
            function: method,
            fallback,
        })
    }

    pub(super) fn dispose_to(&mut self, mark: usize) -> Result<()> {
        let mut saw_async = false;
        while self.resources.len() > mark {
            let Resource {
                guard,
                receiver,
                method,
                offset,
                state,
                ..
            } = self.resources.pop().unwrap();
            self.mark_location(offset);
            let asynchronous = method.fallback.is_some();
            let trailing = (asynchronous && self.resources.len() == mark).then_some(state);
            self.finish_resource(guard, trailing, |c| {
                if saw_async && !asynchronous {
                    c.flush_async_disposal(state)?;
                }
                c.dispose_record(method, receiver, state)
            })?;
            saw_async |= asynchronous;
        }
        Ok(())
    }

    fn set_disposal_state(&mut self, state: i32, tag: i32) -> Result<()> {
        let tag = self.constant(Word::from_i32(tag))?;
        self.mov(state, tag)
    }

    fn await_undefined(&mut self) -> Result<()> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let dst = self.snapshot(undefined)?;
        self.emit_await(dst)
    }

    pub(super) fn flush_async_disposal(&mut self, state: i32) -> Result<()> {
        let done = self.out.new_label();
        let pending = self.constant(Word::from_i32(PENDING))?;
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(state), Register(pending)],
            done,
        )?;
        self.await_undefined()?;
        self.set_disposal_state(state, IDLE)?;
        self.out.bind(done)?;
        Ok(())
    }

    fn dispose_record(&mut self, method: Method, receiver: i32, state: i32) -> Result<()> {
        let done = self.out.new_label();
        let call = self.out.new_label();
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(method.function)],
            call,
        )?;
        if method.fallback.is_some() {
            self.out
                .branch(opcode("op_jtrue"), &[Register(state)], done)?;
            self.set_disposal_state(state, PENDING)?;
        }
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(call)?;
        if let Some(fallback) = method.fallback {
            let actual = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(fallback)], actual)?;
            self.await_sync_disposer(method.function, receiver, state)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(actual)?;
        }
        let result = self.emit_call_with_receiver(
            Callee::Register(method.function),
            &[],
            (0, 0),
            false,
            Some(receiver),
        )?;
        if method.fallback.is_some() {
            self.set_disposal_state(state, AWAITED)?;
            self.emit_await(result)?;
        }
        self.out.bind(done)?;
        Ok(())
    }

    // The sync adapter ignores even thenable results. Both a normal return
    // and a synchronous throw cross a job boundary before cleanup continues.
    fn await_sync_disposer(&mut self, method: i32, receiver: i32, state: i32) -> Result<()> {
        self.set_disposal_state(state, AWAITED)?;
        let error = self.local()?;
        let first = self.locals as usize;
        let start = self.out.position();
        self.emit_call_with_receiver(Callee::Register(method), &[], (0, 0), false, Some(receiver))?;
        let end = self.out.position();
        let normal = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], normal)?;
        self.handlers.push(interpreter::Handler {
            range: start..end,
            temporaries: first..self.locals as usize,
            target: self.out.position(),
            binding: error,
        });
        self.await_undefined()?;
        self.emit("op_throw", &[Register(error)])?;
        self.out.bind(normal)?;
        self.await_undefined()
    }
}

use crate::interpreter::{StackMethod, StackOp};

impl Compiler<'_> {
    fn stack_op(&mut self, op: StackOp, args: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::StackOp(op)), args, (0, 0), false)
    }

    pub(super) fn disposable_frame(
        &mut self,
        asynchronous: bool,
        method: StackMethod,
    ) -> Result<(i32, usize)> {
        use StackMethod::*;
        let first = FIRST_ARGUMENT as i32;
        let this = first - 1;
        let access = StackOp::Access(asynchronous, method);
        if method == Construct {
            let prototype = self.iterator_member(this, "prototype")?;
            return Ok((self.stack_op(access, &[this, prototype])?, 0));
        }
        let capability = self.stack_op(access, &[this])?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let no = self.constant(Word::FALSE)?;
        let result = match method {
            Construct => unreachable!(),
            Disposed | Move => capability,
            Dispose => {
                self.drain_stack(capability, asynchronous)?;
                undefined
            }
            Use => {
                let record = self.disposal_method(first, asynchronous, true)?;
                let done = self.out.new_label();
                if !asynchronous {
                    self.out
                        .branch(opcode("op_jundefined_or_null"), &[Register(first)], done)?;
                }
                self.stack_op(
                    StackOp::Push { adopt: false },
                    &[
                        capability,
                        first,
                        record.function,
                        record.fallback.unwrap_or(no),
                    ],
                )?;
                self.out.bind(done)?;
                first
            }
            Adopt | Defer => {
                let adopt = method == Adopt;
                let callback = if adopt { first + 1 } else { first };
                let value = if adopt { first } else { undefined };
                let argument = if asynchronous {
                    "onAsyncDispose"
                } else {
                    "onDispose"
                };
                let name = method.name(asynchronous);
                let class = Construct.name(asynchronous);
                self.require_iteration_method(
                    callback,
                    &format!(
                        "{class}.prototype.{name} requires that {argument} argument be a callable"
                    ),
                )?;
                self.stack_op(StackOp::Push { adopt }, &[capability, value, callback, no])?;
                value
            }
        };
        Ok((result, method.length() as usize))
    }

    // The stack is already marked disposed. Each iteration pops into
    // rooted frame registers before invoking any user code. Reentry sees
    // a disposed owner even while an async call is suspended.
    fn drain_stack(&mut self, capability: i32, asynchronous: bool) -> Result<()> {
        let done = self.out.new_label();
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(capability)],
            done,
        )?;
        let zero = self.constant(Word::from_i32(0))?;
        let kind = self.snapshot(zero)?;
        let state = self.snapshot(zero)?;
        let error = self.local()?;
        let top = self.out.new_label();
        let finish = self.out.new_label();
        self.out.bind(top)?;
        let more = self.stack_op(StackOp::Nonempty, &[capability])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], finish)?;
        self.emit("op_loop_hint", &[])?;
        let value = self.stack_op(StackOp::Receiver, &[capability])?;
        let function = self.stack_op(StackOp::Method, &[capability])?;
        let adopt = self.stack_op(StackOp::Adopt, &[capability])?;
        let fallback = self.stack_op(StackOp::Pop, &[capability])?;
        self.catch_disposal(kind, error, |c| {
            let ordinary = c.out.new_label();
            c.out
                .branch(opcode("op_jfalse"), &[Register(adopt)], ordinary)?;
            let undefined = c.constant(Word::UNDEFINED)?;
            let result = c.emit_call_with_receiver(
                Callee::Register(function),
                &[value],
                (0, 0),
                false,
                Some(undefined),
            )?;
            if asynchronous {
                c.set_disposal_state(state, AWAITED)?;
                c.emit_await(result)?;
            }
            c.out.branch(opcode("op_jmp"), &[], top)?;
            c.out.bind(ordinary)?;
            c.dispose_record(
                Method {
                    function,
                    fallback: asynchronous.then_some(fallback),
                },
                value,
                state,
            )
        })?;
        self.out.branch(opcode("op_jmp"), &[], top)?;
        self.out.bind(finish)?;
        if asynchronous {
            self.flush_async_disposal(state)?;
        }
        self.out
            .branch(opcode("op_jfalse"), &[Register(kind)], done)?;
        self.emit("op_throw", &[Register(error)])?;
        self.out.bind(done)?;
        Ok(())
    }
}
