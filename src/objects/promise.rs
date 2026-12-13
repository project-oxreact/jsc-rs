// SPDX-License-Identifier: BSD-3-Clause
//! Promise cells hold only heap handles. In particular a pending handler
//! can capture the promise itself without forming an Rc cycle.

use super::Value;
use crate::jobs::PromiseStatus;
use std::{cell::Cell, collections::VecDeque, rc::Rc};

#[derive(Clone)]
pub(crate) enum Function {
    Constructor,
    AggregateError,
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
