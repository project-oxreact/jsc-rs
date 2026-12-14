// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust under BSD-3-Clause. Adapted from JavaScriptCore/runtime/AtomicsObject.cpp.
/*
 * Copyright (C) 2016-2021 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

use super::*;
use crate::interpreter::bigint;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum AtomicMethod {
    Add,
    And,
    CompareExchange,
    Exchange,
    IsLockFree,
    Load,
    Notify,
    Or,
    Store,
    Sub,
    Wait,
    Xor,
    Pause,
    WaitAsync,
    WaiterListSize,
}

impl AtomicMethod {
    pub(crate) fn name(self) -> &'static str {
        use AtomicMethod::*;
        match self {
            Add => "add",
            And => "and",
            CompareExchange => "compareExchange",
            Exchange => "exchange",
            IsLockFree => "isLockFree",
            Load => "load",
            Notify => "notify",
            Or => "or",
            Store => "store",
            Sub => "sub",
            Wait => "wait",
            Xor => "xor",
            Pause => "pause",
            WaitAsync => "waitAsync",
            WaiterListSize => "waiterListSize",
        }
    }
    pub(crate) fn length(self) -> u32 {
        use AtomicMethod::*;
        match self {
            Pause => 0,
            IsLockFree => 1,
            Load | WaiterListSize => 2,
            CompareExchange | Wait | WaitAsync => 4,
            _ => 3,
        }
    }
}

impl Realm {
    pub(in crate::interpreter::object) fn install_atomics(
        self: &Rc<Self>,
        roots: &super::super::prototypes::Prototypes,
    ) -> Result<(), ObjError> {
        use AtomicMethod::*;
        let holder = self.space.new_object(Some(roots.object))?;
        let define = |object, key: &str, value| {
            self.space.define_own_property(
                object,
                &key.into(),
                &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
            )
        };
        for method in [
            Add,
            And,
            CompareExchange,
            Exchange,
            IsLockFree,
            Load,
            Notify,
            Or,
            Store,
            Sub,
            Wait,
            Xor,
            Pause,
            WaitAsync,
        ] {
            let name = method.name();
            let function = self.dynamic_intrinsic(
                roots.function_prototype,
                name,
                HostConstructor::Builtin(BuiltinFrame::Atomic(method)),
            )?;
            define(holder, name, function)?;
        }
        let size = self.dynamic_intrinsic(
            roots.function_prototype,
            WaiterListSize.name(),
            HostConstructor::Builtin(BuiltinFrame::Atomic(WaiterListSize)),
        )?;
        define(roots.global, WaiterListSize.name(), size)?;
        self.define_tag(holder, "Atomics")?;
        define(roots.global, "Atomics", holder)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum AtomicOp {
    Validate(AtomicMethod),
    Index,
    Operand,
    Apply(AtomicMethod),
}

impl Runtime<'_> {
    fn async_wait_result(&self, asynchronous: bool, value: R) -> Result<R, Error> {
        let pair = self.realm.create(None)?;
        pair.object()?.put(
            "async".into(),
            Word::from_bool(asynchronous).into(),
            true,
            true,
        )?;
        pair.object()?.put("value".into(), value, true, true)?;
        Ok(pair)
    }

    pub(in crate::interpreter) fn blocking_wait(
        &self,
        ticket: buffers::WaitTicket,
        ms: f64,
        offset: usize,
    ) -> Result<&'static str, Error> {
        use std::time::{Duration, Instant};
        // An omitted or NaN timeout is infinite in JS. Never turn a host
        // limit into a successful JS timeout, or overflow an Instant.
        let limited = ms.is_nan() || ms > 1000.0;
        let timeout = if limited {
            Duration::from_secs(1)
        } else {
            Duration::from_secs_f64(ms / 1000.0)
        };
        let start = Instant::now();
        loop {
            self.realm.agent.check_wait(offset)?;
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                if !ticket.cancel() {
                    return Ok("ok");
                }
                if limited {
                    return Err(Error::Unsupported {
                        offset,
                        opcode: "Atomics wait limit",
                    });
                }
                return Ok("timed-out");
            }
            // Bound cancellation latency even if no notifier survives.
            if ticket.wait_for(remaining.min(Duration::from_millis(5))) {
                return Ok("ok");
            }
        }
    }

    /// The result of `memory.atomic.wait`, whose timeout is in nanoseconds
    /// and infinite when negative.
    pub(in crate::interpreter) fn wasm_wait(
        &self,
        registration: buffers::Registration,
        timeout: i64,
        site: Site<'_>,
    ) -> Result<i32, Error> {
        let ms = if timeout < 0 {
            f64::NAN
        } else {
            timeout as f64 / 1e6
        };
        Ok(match registration {
            buffers::Registration::NotEqual => 1,
            buffers::Registration::TimedOut => 2,
            buffers::Registration::Full => {
                return Err(Error::Unsupported {
                    offset: site.offset,
                    opcode: "Atomics waiter limit",
                });
            }
            buffers::Registration::Queued(ticket) => {
                if self.blocking_wait(ticket, ms, site.offset)? == "ok" {
                    0
                } else {
                    2
                }
            }
        })
    }

    pub(super) fn atomic_op(&self, op: AtomicOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        use AtomicMethod::*;
        use buffers::AtomicAction as Action;
        let view = || {
            args[0]
                .object()
                .ok()
                .and_then(ObjectRef::typed_array_view)
                .ok_or_else(|| self.throw_type_error("Argument needs to be a typed array.", site))
        };
        let method = match op {
            AtomicOp::Validate(method) => {
                let a = view()?;
                self.validate_view(&a, site)?;
                let kind = a.element_type();
                if matches!(method, Wait | WaitAsync | Notify | WaiterListSize)
                    && !matches!(kind, ElementType::Int32 | ElementType::BigInt64)
                {
                    return Err(self.throw_type_error(
                        "Typed array argument must be an Int32Array or BigInt64Array.",
                        site,
                    ));
                }
                if matches!(method, Wait | WaitAsync | WaiterListSize) && !a.buffer().is_shared() {
                    let message = if method == WaiterListSize {
                        "Typed array for waiterListSize must wrap a SharedArrayBuffer."
                    } else {
                        "Typed array for wait/waitAsync/notify must wrap a SharedArrayBuffer."
                    };
                    return Err(self.throw_type_error(message, site));
                }
                if kind.is_float() || kind == ElementType::Uint8Clamped {
                    return Err(self.throw_type_error("Typed array argument must be an Int8Array, Int16Array, Int32Array, Uint8Array, Uint16Array, Uint32Array, BigInt64Array, or BigUint64Array.",site));
                }
                return Ok(number(a.length()));
            }
            AtomicOp::Index => {
                let index = to_index(self, "accessIndex", &args[1], site)?;
                if index >= args[0].try_to_number()? as u64 {
                    return Err(self
                        .throw_range_error("Access index out of bounds for atomic access.", site));
                }
                return Ok(number(index as usize));
            }
            AtomicOp::Operand => {
                // Keep the unwrapped integer for store. BigInt conversion
                // must finish before even looking up the next valueOf.
                if view()?.element_type().is_bigint() {
                    return Ok(bigint::make(bigint::to_bigint(&args[1])?));
                }
                let n = args[1].try_to_number()?;
                let integer = if n.is_nan() || n.trunc() == 0.0 {
                    0.0
                } else {
                    n.trunc()
                };
                return Ok(Word::from_number_purified(integer).into());
            }
            AtomicOp::Apply(method) => method,
        };
        match method {
            Pause => {
                let arg = args[0].as_scalar();
                if !arg.is_some_and(Word::is_undefined)
                    && !arg
                        .and_then(Word::as_number)
                        .is_some_and(|n| n.fract() == 0.0)
                {
                    return Err(self.throw_type_error(
                        "Atomics.pause argument needs to be either undefined or integer number",
                        site,
                    ));
                }
                std::hint::spin_loop();
                return Ok(UNDEFINED);
            }
            IsLockFree => {
                let size = args[0].try_to_number()?.trunc();
                return Ok(Word::from_bool(matches!(size, 1.0 | 2.0 | 4.0 | 8.0)).into());
            }
            Notify | WaiterListSize => {
                let index = args[1].try_to_number()? as usize;
                let Some((list, address)) = view()?.wait_location(index) else {
                    return Ok(number(0));
                };
                return Ok(number(if method == Notify {
                    list.notify(address, args[2].try_to_number()? as u32 as usize)
                } else {
                    list.size(address)
                }));
            }
            _ => {}
        }
        let a = view()?;
        let kind = a.element_type();
        let index = args[1].try_to_number()? as usize;
        let bits = |i: usize| -> Result<u64, Error> {
            if kind.is_bigint() {
                Ok(match element_bigint(kind, &args[i])? {
                    buffers::Value::BigInt64(n) => n as u64,
                    buffers::Value::BigUint64(n) => n,
                    _ => return Err(Error::Heap),
                })
            } else {
                Ok(u64::from(buffers::to_uint32(args[i].try_to_number()?)))
            }
        };
        if matches!(method, Wait | WaitAsync) {
            let expected = bits(2)?;
            let ms = args[3].try_to_number()?;
            let signal = (method == WaitAsync).then(|| self.realm.wait_signal.clone());
            let registration = a
                .register_wait(index, expected, ms <= 0.0, signal)
                .ok_or(Error::Heap)?;
            let result = match registration {
                buffers::Registration::NotEqual => "not-equal",
                buffers::Registration::TimedOut => "timed-out",
                buffers::Registration::Full => {
                    return Err(Error::Unsupported {
                        offset: site.offset,
                        opcode: "Atomics waiter limit",
                    });
                }
                buffers::Registration::Queued(ticket) if method == WaitAsync => {
                    let deadline = super::super::wait_deadline(ms);
                    let promise = self.realm.new_promise()?;
                    let pair = self.async_wait_result(true, promise.clone())?;
                    *self.realm.pending_wait.borrow_mut() = Some(super::super::AsyncWait {
                        promise,
                        ticket,
                        deadline,
                    });
                    return Ok(pair);
                }
                buffers::Registration::Queued(ticket) => {
                    self.blocking_wait(ticket, ms, site.offset)?
                }
            };
            return if method == WaitAsync {
                self.async_wait_result(false, R::text(result))
            } else {
                Ok(R::text(result))
            };
        }
        let action = match method {
            Load => Action::Load,
            Store | Exchange => Action::Exchange(bits(2)?),
            CompareExchange => Action::CompareExchange(bits(2)?, bits(3)?),
            Add => Action::Add(bits(2)?),
            Sub => Action::Sub(bits(2)?),
            And => Action::And(bits(2)?),
            Or => Action::Or(bits(2)?),
            Xor => Action::Xor(bits(2)?),
            _ => return Err(Error::Heap),
        };
        let access = a
            .atomic_access(index, action)
            .ok_or_else(|| self.throw_type_error(OUT_OF_BOUNDS_VIEW, site))?;
        let old = access.previous;
        // A failed compare-exchange can poll a lock while another agent sleeps.
        // Back off only after the storage guard has been released. Never delay
        // the successful exchange that acquired the lock.
        if !access.wrote && a.buffer().is_shared() {
            self.realm
                .agent
                .shared_load(args[0].object()?.identity(), index, old);
        }
        Ok(if method == Store {
            args[2].clone()
        } else {
            element_result(Some(old))
        })
    }
}
