// SPDX-License-Identifier: BSD-3-Clause
//! Promise cells hold only heap handles. In particular a pending handler
//! can capture the promise itself without forming an Rc cycle.

use super::Value;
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
    pub promise: Value,
    pub list: Value,
    pub remaining: Cell<u32>,
    pub settled: Rc<Cell<bool>>,
}

#[derive(Clone)]
pub(crate) enum Function {
    Constructor,
    AggregateError,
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
}

pub(crate) enum Slot {
    Function(Function),
    Promise(State),
}

pub(crate) struct State {
    pub status: PromiseStatus,
    pub result: Value,
    // Jobs retain their source promise. Each dequeues exactly one reaction.
    pub reactions: VecDeque<Reaction>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            status: PromiseStatus::Pending,
            result: Value::UNDEFINED,
            reactions: VecDeque::new(),
        }
    }
}

pub(crate) enum Reaction {
    // The stack's closure tracer follows the suspended activation.
    Await(usize),
    Then {
        target: Value,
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
    pub(super) fn visit(&self, visit: &mut impl FnMut(Value)) {
        match self {
            Slot::Function(Function::Resolver { promise, .. }) => visit(*promise),
            Slot::Function(Function::Element { group, .. }) => {
                visit(group.promise);
                visit(group.list);
            }
            Slot::Function(_) => {}
            Slot::Promise(state) => {
                visit(state.result);
                for reaction in &state.reactions {
                    match *reaction {
                        Reaction::Then {
                            target,
                            fulfilled,
                            rejected,
                        } => {
                            visit(target);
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
                        Reaction::Forward(target) => visit(target),
                        Reaction::Await(_) => {}
                    }
                }
            }
        }
    }
}
