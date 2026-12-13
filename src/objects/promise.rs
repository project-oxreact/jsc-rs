// SPDX-License-Identifier: BSD-3-Clause
//! Promise cells hold only heap handles. In particular a pending handler
//! can capture the promise itself without forming an Rc cycle.

use super::Value;
use crate::interpreter::ResumeMode;
use crate::jobs::PromiseStatus;
use std::{cell::Cell, collections::VecDeque, rc::Rc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Combinator {
    All,
    Race,
    AllSettled,
    Any,
}

// Only heap handles here. A user then method can retain either callback
// beyond iteration, or store one on the promise it eventually settles.
pub(crate) struct Group {
    pub kind: Combinator,
    pub pair: [Value; 2],
    pub list: Value,
    pub remaining: Cell<u32>,
}

#[derive(Clone)]
pub(crate) enum Function {
    AsyncGenerator(ResumeMode),
    Constructor,
    Cleanup {
        constructor: Value,
        callback: Value,
        rejected: bool,
    },
    Restore {
        result: Value,
        rejected: bool,
    },
    CapabilityExecutor(Rc<Cell<[Value; 2]>>),
    Combine(Combinator),
    Element {
        group: Rc<Group>,
        index: u32,
        called: Rc<Cell<bool>>,
        rejected: bool,
    },
    WithResolvers,
    Try,
    Resolve,
    Reject,
    Then,
    Catch,
    Finally,
    Resolver {
        promise: Value,
        called: Rc<Cell<bool>>,
        reject: bool,
    },
    Drain,
    Print,
    /// The shell's `setTimeout`: queues a task of the event loop.
    SetTimeout,
    /// The shell's `quit`: ends the run at once.
    Quit,
}

#[derive(Default)]
pub(crate) struct AsyncGenerator {
    pub busy: bool,
    pub requests: VecDeque<Request>,
}

#[derive(Clone, Copy)]
pub(crate) struct Request {
    pub mode: ResumeMode,
    pub argument: Value,
    pub promise: Value,
}

pub(crate) enum Slot {
    AsyncGenerator(AsyncGenerator),
    Function(Function),
    Promise(State),
}

pub(crate) struct State {
    pub status: PromiseStatus,
    pub unhandled: bool,
    pub result: Value,
    // Jobs retain their source promise. Each dequeues exactly one reaction.
    pub reactions: VecDeque<Reaction>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            status: PromiseStatus::Pending,
            unhandled: false,
            result: Value::UNDEFINED,
            reactions: VecDeque::new(),
        }
    }
}

pub(crate) enum Reaction {
    // The stack's closure tracer follows the suspended activation.
    Await(usize),
    GeneratorReturn(Value),
    // The graph scheduler owns all body handles and the evaluation promise.
    Module(usize),
    Then {
        // The handler pair belongs to a Promise combinator. Follow its
        // existing resolver edges on stack walks without retaining a target.
        combinator: bool,
        target: Value,
        pair: Option<[Value; 2]>,
        fulfilled: Value,
        rejected: Value,
    },
    Finally {
        target: Value,
        callback: Value,
    },
    Restore {
        target: Value,
        result: Value,
        rejected: bool,
    },
    Forward(Value),
}

impl Slot {
    pub(super) fn estimated_size(&self) -> usize {
        size_of::<Self>()
            + match self {
                Slot::AsyncGenerator(g) => g.requests.capacity() * size_of::<Request>(),
                Slot::Promise(p) => p.reactions.capacity() * size_of::<Reaction>(),
                Slot::Function(_) => 0,
            }
    }

    pub(super) fn visit(&self, visit: &mut impl FnMut(Value)) {
        match self {
            Slot::AsyncGenerator(generator) => {
                for request in &generator.requests {
                    visit(request.argument);
                    visit(request.promise);
                }
            }
            Slot::Function(Function::CapabilityExecutor(pair)) => {
                for value in pair.get() {
                    visit(value);
                }
            }
            Slot::Function(Function::Cleanup {
                constructor,
                callback,
                ..
            }) => {
                visit(*constructor);
                visit(*callback);
            }
            Slot::Function(Function::Restore { result, .. }) => visit(*result),
            Slot::Function(Function::Resolver { promise, .. }) => visit(*promise),
            Slot::Function(Function::Element { group, .. }) => {
                group.pair.into_iter().for_each(&mut *visit);
                visit(group.list);
            }
            Slot::Function(_) => {}
            Slot::Promise(state) => {
                visit(state.result);
                for reaction in &state.reactions {
                    match *reaction {
                        Reaction::Then {
                            target,
                            pair,
                            fulfilled,
                            rejected,
                            ..
                        } => {
                            visit(target);
                            if let Some(pair) = pair {
                                pair.into_iter().for_each(&mut *visit);
                            }
                            visit(fulfilled);
                            visit(rejected);
                        }
                        Reaction::Finally { target, callback } => {
                            visit(target);
                            visit(callback);
                        }
                        Reaction::Restore { target, result, .. } => {
                            visit(target);
                            visit(result);
                        }
                        Reaction::Forward(target) | Reaction::GeneratorReturn(target) => {
                            visit(target)
                        }
                        Reaction::Await(_) | Reaction::Module(_) => {}
                    }
                }
            }
        }
    }
}
