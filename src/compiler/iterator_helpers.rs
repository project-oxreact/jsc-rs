// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Iterator algorithms and diagnostics
// adapted from WebKit under the terms in src/compiler/ITERATOR-LICENSES and WEBKIT-LICENSES.
//! Iterator builtins run in ordinary strict VM frames. Only internal
//! slots are host operations. Property lookups and calls can run script.
use super::*;
use crate::interpreter::{IteratorBuiltin, IteratorOp, ReflectMethod};

mod chunks;
mod concat;
mod consume;
mod windows;
mod zip;
mod zip_keyed;

impl Compiler<'_> {
    pub(super) fn helper_op(&mut self, op: IteratorOp, args: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::IteratorOp(op)), args, (0, 0), false)
    }
    fn raw_step(&mut self, iterator: i32, method: i32) -> Result<i32> {
        self.emit_call_with_receiver(Callee::Register(method), &[], (0, 0), false, Some(iterator))
    }
    fn helper_result(&mut self, item: i32, done: bool) -> Result<i32> {
        let result = self.local()?;
        self.emit("op_new_object", &[Register(result), Unsigned(0)])?;
        let key = self.constant(RuntimeValue::text("value"))?;
        self.set_member((result, key), item, true)?;
        let key = self.constant(RuntimeValue::text("done"))?;
        let flag = self.constant(Word::from_bool(done))?;
        self.set_member((result, key), flag, true)?;
        Ok(result)
    }
    fn flattenable(&mut self, source: i32, reject_strings: bool) -> Result<(i32, i32)> {
        self.helper_op(IteratorOp::Flattenable { reject_strings }, &[source])?;
        let method = self.iterator_method(source, (0, 0))?;
        let iter = self.snapshot(source)?;
        let ready = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(method)], ready)?;
        let result = self.raw_step(source, method)?;
        self.mov(iter, result)?;
        self.out.bind(ready)?;
        let valid = self.conversion_test("op_is_object", iter)?;
        let object = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(valid)], object)?;
        self.iterator_error("Iterator is not an object", (0, 0))?;
        self.out.bind(object)?;
        Ok((iter, self.iterator_member(iter, "next")?))
    }
    // AsyncIteratorPrototype.js (asyncDispose). GetMethod is synchronous.
    // Only a present return method introduces an await boundary.
    pub(super) fn async_iterator_dispose(&mut self, receiver: i32) -> Result<(i32, usize)> {
        let close = self.iterator_member(receiver, "return")?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(close)], done)?;
        let value = self.script_method(close, &[receiver], None, (0, 0))?;
        self.emit_await(value)?;
        self.out.bind(done)?;
        Ok((self.constant(Word::UNDEFINED)?, 0))
    }

    pub(super) fn iterator_frame(&mut self, method: IteratorBuiltin) -> Result<(i32, usize)> {
        use IteratorBuiltin::*;
        use IteratorOp::*;
        let first = FIRST_ARGUMENT as i32;
        let this = first - 1;
        let value = match method {
            ToArray | ForEach | Reduce | SomeMatch | Every | Find => {
                self.terminal(method, this, first)?
            }
            Map | Filter | FlatMap | Take | Drop => self.create_helper(method, this, first)?,
            HelperNext | HelperReturn => self.resume_helper(this, method == HelperReturn)?,
            Dispose => {
                // Read `return` once; an absent value ends disposal. A present
                // method is called with the original receiver and its result
                // is ignored.
                let key = self.constant(RuntimeValue::text("return"))?;
                let return_method = self.get_member((this, key))?;
                let done = self.out.new_label();
                self.out.branch(
                    opcode("op_jundefined_or_null"),
                    &[Register(return_method)],
                    done,
                )?;
                self.script_method(return_method, &[this], None, (0, 0))?;
                self.out.bind(done)?;
                self.constant(Word::UNDEFINED)?
            }
            Getter { tag: true } => self.constant(RuntimeValue::text("Iterator"))?,
            Getter { tag: false } => self.helper_op(Constructor, &[])?,
            Setter { tag } => self.set_iterator_property(this, first, tag)?,
            Construct => {
                let ctor = self.helper_op(Constructor, &[])?;
                let derived = self.out.new_label();
                self.out.branch(
                    opcode("op_jnstricteq"),
                    &[Register(this), Register(ctor)],
                    derived,
                )?;
                self.iterator_error("Iterator cannot be constructed directly", (0, 0))?;
                self.out.bind(derived)?;
                let proto = self.iterator_member(this, "prototype")?;
                self.helper_op(Instance, &[proto, this])?
            }
            Concat => self.iterator_concat_frame()?,
            Zip => self.zip_frame(first)?,
            ZipKeyed => self.zip_keyed_frame(first)?,
            Windows => self.windows_frame(this, first)?,
            Chunks => self.chunks_frame(this, first)?,
            Includes => self.includes_frame(this, first)?,
            Join => self.join_frame(this, first)?,
            From => {
                let (iter, next) = self.flattenable(first, false)?;
                // OrdinaryHasInstance uses the intrinsic prototype even if
                // Iterator or its Symbol.hasInstance method was replaced.
                let proto = self.helper_op(Prototype, &[])?;
                let cursor = self.snapshot(iter)?;
                let walk = self.out.new_label();
                let wrap = self.out.new_label();
                self.out.bind(walk)?;
                let parent = self.emit_call(
                    Callee::Host(Host::Reflect(ReflectMethod::GetPrototypeOf)),
                    &[cursor],
                    (0, 0),
                    false,
                )?;
                self.mov(cursor, parent)?;
                self.out
                    .branch(opcode("op_jundefined_or_null"), &[Register(cursor)], wrap)?;
                self.out.branch(
                    opcode("op_jnstricteq"),
                    &[Register(cursor), Register(proto)],
                    walk,
                )?;
                self.emit("op_ret", &[Register(iter)])?;
                self.out.bind(wrap)?;
                self.helper_op(Wrap, &[iter, next])?
            }
            WrapperNext => {
                let iter = self.helper_op(WrappedIterator, &[this])?;
                let next = self.helper_op(WrappedNext, &[this])?;
                self.raw_step(iter, next)?
            }
            WrapperReturn => {
                let iter = self.helper_op(WrappedIterator, &[this])?;
                let close = self.iterator_member(iter, "return")?;
                let missing = self.out.new_label();
                self.out
                    .branch(opcode("op_jundefined_or_null"), &[Register(close)], missing)?;
                let result = self.raw_step(iter, close)?;
                self.emit("op_ret", &[Register(result)])?;
                self.out.bind(missing)?;
                let undefined = self.constant(Word::UNDEFINED)?;
                self.helper_result(undefined, true)?
            }
        };
        Ok((value, method.length() as usize))
    }
}
impl Compiler<'_> {
    // Emit a handler around just the operation that owns the cleanup.
    // In particular, a failing outer step must never call return.
    fn helper_catch(
        &mut self,
        start: usize,
        cleanup: impl FnOnce(&mut Self, i32) -> Result<()>,
    ) -> Result<()> {
        let end = self.out.position();
        let ok = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], ok)?;
        let error = self.local()?;
        self.handlers.push(interpreter::Handler {
            range: start..end,
            temporaries: 0..0,
            target: self.out.position(),
            binding: error,
        });
        cleanup(self, error)?;
        self.out.bind(ok)?;
        Ok(())
    }

    fn suppress_close(&mut self, iter: i32) -> Result<()> {
        let start = self.out.position();
        self.close_iterator(iter, (0, 0))?;
        self.helper_catch(start, |_, _| Ok(()))
    }

    fn close_on_error(&mut self, start: usize, iter: i32) -> Result<()> {
        self.helper_catch(start, |c, error| {
            c.suppress_close(iter)?;
            c.emit("op_throw", &[Register(error)])
        })
    }

    fn check_helper_args(
        &mut self,
        iter: i32,
        callback: i32,
        method: IteratorBuiltin,
    ) -> Result<()> {
        use IteratorBuiltin::*;
        let name = match method {
            ToArray => "toArray",
            ForEach => "forEach",
            Reduce => "reduce",
            SomeMatch => "some",
            Every => "every",
            Find => "find",
            Map => "map",
            Filter => "filter",
            FlatMap => "flatMap",
            Take => "take",
            Drop => "drop",
            _ => unreachable!(),
        };
        let object = self.conversion_test("op_is_object", iter)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.throw_error(
            "TypeError",
            &format!("Iterator.prototype.{name} requires that |this| be an Object."),
        )?;
        self.out.bind(valid)?;
        if !matches!(method, ToArray | Take | Drop) {
            let callable = self.conversion_test("op_is_callable", callback)?;
            let ok = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(callable)], ok)?;
            self.suppress_close(iter)?;
            let reason = match method {
                ForEach => "requires the callback argument to be callable.",
                Reduce => "reducer argument must be a function.",
                _ => "callback must be a function.",
            };
            self.throw_error("TypeError", &format!("Iterator.prototype.{name} {reason}"))?;
            self.out.bind(ok)?;
        }
        Ok(())
    }

    fn terminal(&mut self, method: IteratorBuiltin, iter: i32, callback: i32) -> Result<i32> {
        use IteratorBuiltin::*;
        self.check_helper_args(iter, callback, method)?;
        let next = self.iterator_member(iter, "next")?;
        // Pinned JSC uses its native iterator protocol for these two
        // consumers, which reports a generic error for non-callable next.
        if matches!(method, ToArray | ForEach) {
            self.require_native_next(next)?;
        }
        let regs = self.direct_iterator(iter, next)?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let loop_head = self.out.new_label();
        let done = self.out.new_label();
        let result = match method {
            ToArray => {
                let array = self.local()?;
                self.emit("op_new_array_with_size", &[Register(array), Register(zero)])?;
                array
            }
            Reduce => {
                // The second argument may be explicitly undefined.
                let tail = self.local()?;
                self.emit("op_create_rest", &[Register(tail), Unsigned(1)])?;
                let count = self.iterator_member(tail, "length")?;
                let empty = self.out.new_label();
                let acc = self.local()?;
                self.out
                    .branch(opcode("op_jfalse"), &[Register(count)], empty)?;
                let initial = self.get_member((tail, zero))?;
                self.mov(acc, initial)?;
                self.out.branch(opcode("op_jmp"), &[], loop_head)?;
                self.out.bind(empty)?;
                self.iterator_next(&regs)?;
                self.mov(acc, regs.item)?;
                self.emit("op_inc", &[Register(index), Unsigned(0)])?;
                self.out
                    .branch(opcode("op_jfalse"), &[Register(regs.done)], loop_head)?;
                self.iterator_error("Iterator.prototype.reduce requires an initial value or an iterator that is not done.",(0,0))?;
                acc
            }
            SomeMatch | Every => self.constant(Word::from_bool(method == Every))?,
            _ => self.constant(Word::UNDEFINED)?,
        };
        self.out.bind(loop_head)?;
        self.iterator_next(&regs)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(regs.done)], done)?;
        if method == ToArray {
            self.set_member((result, index), regs.item, true)?;
        } else {
            let args = if method == Reduce {
                vec![result, regs.item, index]
            } else {
                vec![regs.item, index]
            };
            let start = self.out.position();
            let value = self.emit_call(Callee::Register(callback), &args, (0, 0), false)?;
            self.close_on_error(start, iter)?;
            if method == Reduce {
                self.mov(result, value)?;
            } else if method != ForEach {
                let more = self.out.new_label();
                self.out.branch(
                    opcode(if method == Every {
                        "op_jtrue"
                    } else {
                        "op_jfalse"
                    }),
                    &[Register(value)],
                    more,
                )?;
                self.close_iterator(iter, (0, 0))?;
                let early = if method == Find {
                    regs.item
                } else {
                    self.constant(Word::from_bool(method == SomeMatch))?
                };
                self.emit("op_ret", &[Register(early)])?;
                self.out.bind(more)?;
            }
        }
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], loop_head)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
impl Compiler<'_> {
    fn create_helper(&mut self, kind: IteratorBuiltin, iter: i32, arg: i32) -> Result<i32> {
        self.check_helper_args(iter, arg, kind)?;
        let input = if matches!(kind, IteratorBuiltin::Take | IteratorBuiltin::Drop) {
            let start = self.out.position();
            let number = self.numeric_input(arg)?;
            let limit = self.helper_op(IteratorOp::CheckLimit(kind), &[number])?;
            self.close_on_error(start, iter)?;
            limit
        } else {
            arg
        };
        let next = self.iterator_member(iter, "next")?;
        self.helper_op(IteratorOp::Lazy(kind), &[iter, next, input])
    }

    // No VM stack survives suspension. Keep the iterator record and
    // counters in traced slots, and re-enter with a fresh frame per call.
    fn resume_helper(&mut self, owner: i32, closing: bool) -> Result<i32> {
        use IteratorOp::*;
        let iter = self.helper_op(Enter { closing }, &[owner])?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(iter)], done)?;
        let start = self.out.position();
        let finish = self.out.new_label();
        if closing {
            let single = self.out.new_label();
            let closed = self.out.new_label();
            let zip = self.helper_op(Is(IteratorBuiltin::Zip), &[owner])?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(zip)], single)?;
            self.zip_return(owner)?;
            self.out.branch(opcode("op_jmp"), &[], closed)?;
            self.out.bind(single)?;
            // `concat` suspends only inside an iterable it opened.
            let single = self.out.new_label();
            let concat = self.helper_op(Is(IteratorBuiltin::Concat), &[owner])?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(concat)], single)?;
            let inner = self.helper_op(Inner, &[owner])?;
            self.close_iterator(inner, (0, 0))?;
            self.out.branch(opcode("op_jmp"), &[], closed)?;
            self.out.bind(single)?;
            // Explicit return closes both records, innermost first. A
            // failure closing the inner wins over a secondary failure.
            let inner = self.helper_op(Inner, &[owner])?;
            let outer = self.out.new_label();
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(inner)], outer)?;
            let close = self.out.position();
            self.close_iterator(inner, (0, 0))?;
            self.close_on_error(close, iter)?;
            self.out.bind(outer)?;
            // An undersized window means the iterator already ended.
            let spent = self.helper_op(WindowSpent, &[owner])?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(spent)], closed)?;
            self.close_iterator(iter, (0, 0))?;
            self.out.bind(closed)?;
        } else {
            self.helper_body(owner, iter, finish)?;
        }
        self.helper_catch(start, |c, error| {
            c.helper_op(Complete, &[owner])?;
            c.emit("op_throw", &[Register(error)])
        })?;
        self.out.bind(finish)?;
        self.helper_op(Complete, &[owner])?;
        self.out.bind(done)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.helper_result(undefined, true)
    }

    fn helper_body(&mut self, owner: i32, iter: i32, finish: Label) -> Result<()> {
        use IteratorBuiltin::*;
        use IteratorOp::*;
        let single = self.out.new_label();
        let zip = self.helper_op(Is(IteratorBuiltin::Zip), &[owner])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(zip)], single)?;
        self.zip_step(owner, finish)?;
        self.out.bind(single)?;
        let single = self.out.new_label();
        let concat = self.helper_op(Is(IteratorBuiltin::Concat), &[owner])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(concat)], single)?;
        self.concat_step(owner, finish)?;
        self.out.bind(single)?;
        let single = self.out.new_label();
        let windows = self.helper_op(Is(IteratorBuiltin::Windows), &[owner])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(windows)], single)?;
        self.windows_step(owner, iter, finish)?;
        self.out.bind(single)?;
        let next = self.helper_op(Next, &[owner])?;
        let regs = self.direct_iterator(iter, next)?;
        let take = self.helper_op(Is(Take), &[owner])?;
        let drop = self.helper_op(Is(Drop), &[owner])?;
        let filter = self.helper_op(Is(Filter), &[owner])?;
        let callback = self.helper_op(Callback, &[owner])?;
        let no = self.constant(Word::FALSE)?;
        let skip = self.snapshot(no)?;
        let head = self.out.new_label();
        let step = self.out.new_label();
        let emit_value = self.out.new_label();
        let check_drop = self.out.new_label();
        let resume = self.out.new_label();
        let flat = self.helper_op(Is(FlatMap), &[owner])?;
        let active = self.helper_op(Inner, &[owner])?;
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(active)],
            resume,
        )?;
        self.out.bind(head)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(take)], check_drop)?;
        let more = self.helper_op(Consume, &[owner])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(more)], step)?;
        self.close_iterator(iter, (0, 0))?;
        self.out.branch(opcode("op_jmp"), &[], finish)?;
        self.out.bind(check_drop)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(drop)], step)?;
        let dropping = self.helper_op(Consume, &[owner])?;
        self.mov(skip, dropping)?;
        self.out.bind(step)?;
        self.iterator_step(&regs, Some(skip))?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(regs.done)], finish)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(skip)], head)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(drop)], emit_value)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(take)], emit_value)?;
        let index = self.helper_op(Index, &[owner])?;
        let start = self.out.position();
        let mapped = self.emit_call(
            Callee::Register(callback),
            &[regs.item, index],
            (0, 0),
            false,
        )?;
        let single = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(flat)], single)?;
        let (inner, next) = self.flattenable(mapped, true)?;
        self.helper_op(SetInner, &[owner, inner, next])?;
        self.out.bind(resume)?;
        // A failure advancing an inner iterator closes only the outer.
        // Keep the pair installed while yielding, including across GC.
        let inner = self.helper_op(Inner, &[owner])?;
        let next = self.helper_op(InnerNext, &[owner])?;
        let sub = self.direct_iterator(inner, next)?;
        self.iterator_next(&sub)?;
        self.close_on_error(start, iter)?;
        let exhausted = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(sub.done)], exhausted)?;
        self.mov(regs.item, sub.item)?;
        self.out.branch(opcode("op_jmp"), &[], emit_value)?;
        self.out.bind(exhausted)?;
        self.helper_op(ClearInner, &[owner])?;
        self.out.branch(opcode("op_jmp"), &[], head)?;
        self.out.bind(single)?;
        let map = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(filter)], map)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(mapped)], head)?;
        self.out.branch(opcode("op_jmp"), &[], emit_value)?;
        self.out.bind(map)?;
        self.mov(regs.item, mapped)?;
        self.out.bind(emit_value)?;
        let result = self.helper_result(regs.item, false)?;
        self.helper_op(Suspend, &[owner])?;
        self.emit("op_ret", &[Register(result)])
    }
}
impl Compiler<'_> {
    // The two inherited setters ignore properties above the receiver.
    // Check the own descriptor before choosing Set or CreateDataProperty.
    fn set_iterator_property(&mut self, receiver: i32, value: i32, tag: bool) -> Result<i32> {
        let object = self.conversion_test("op_is_object", receiver)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.iterator_error(
            "SetterThatIgnoresPrototypeProperties expected |this| to be an object.",
            (0, 0),
        )?;
        self.out.bind(valid)?;
        let proto = self.helper_op(IteratorOp::Prototype, &[])?;
        let allowed = self.out.new_label();
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(receiver), Register(proto)],
            allowed,
        )?;
        self.iterator_error(
            "SetterThatIgnoresPrototypeProperties was called on a home object.",
            (0, 0),
        )?;
        self.out.bind(allowed)?;
        let key = if tag {
            self.emit_call(
                Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::ToStringTag)),
                &[],
                (0, 0),
                false,
            )?
        } else {
            self.constant(RuntimeValue::text("constructor"))?
        };
        let own = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::GetOwnPropertyDescriptor)),
            &[receiver, key],
            (0, 0),
            false,
        )?;
        let create = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(own)], create)?;
        self.set_member((receiver, key), value, false)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(create)?;
        let desc = self.local()?;
        self.emit("op_new_object", &[Register(desc), Unsigned(0)])?;
        let yes = self.constant(Word::TRUE)?;
        for (name, v) in [
            ("value", value),
            ("writable", yes),
            ("enumerable", yes),
            ("configurable", yes),
        ] {
            let field = self.constant(RuntimeValue::text(name))?;
            self.set_member((desc, field), v, true)?;
        }
        let defined = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::DefineProperty)),
            &[receiver, key, desc],
            (0, 0),
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(defined)], done)?;
        self.iterator_error(
            "Attempting to define property on object that is not extensible.",
            (0, 0),
        )?;
        self.out.bind(done)?;
        self.constant(Word::UNDEFINED)
    }
}
