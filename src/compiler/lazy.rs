// SPDX-License-Identifier: BSD-3-Clause
//! Opt-in function eviction and lazy reparse. A script owns its source
//! and entry block. Its function headers keep slots stable while bodies are
//! evicted. Recompile the same source goal as a unit to recover all lexical
//! parents, parameter modes and private environments without a disk cache.
use super::*;
use interpreter::Error as VmError;
use std::rc::{Rc, Weak};

pub(crate) struct DeferredFunctions<B> {
    linked: std::cell::OnceCell<Vec<Block<B>>>,
    cost: usize,
    rebuild: Box<dyn Fn() -> std::result::Result<Vec<Block<B>>, VmError>>,
}

impl<B> DeferredFunctions<B> {
    pub(crate) fn resolve(
        &self,
        index: usize,
        budget: &mut usize,
        charged: &mut bool,
    ) -> std::result::Result<&Block<B>, VmError> {
        if !*charged {
            *budget = budget
                .checked_sub(self.cost)
                .ok_or(VmError::BudgetExceeded(0))?;
            *charged = true;
        }
        if self.linked.get().is_none() {
            let linked = (self.rebuild)()?;
            self.linked.set(linked).map_err(|_| VmError::Heap)?;
        }
        self.linked
            .get()
            .and_then(|blocks| blocks.get(index))
            .ok_or(VmError::Heap)
    }
}

/// A slot in one immutable compilation. A weak reference prevents a stale
/// key from keeping the old source, constants or executable alive.
#[derive(Clone)]
pub struct FunctionKey {
    owner: Weak<DeferredFunctions<Builtin>>,
    index: usize,
}

/// Reusable standalone shell script. The first actual function activation
/// reparses the enclosing script, including nested functions. Creation of
/// a function object and Function.prototype.toString only need its header.
/// There is no loader or module resolution capability.
pub struct ReparsableScript {
    script: Script,
    functions: Rc<DeferredFunctions<Builtin>>,
}

#[derive(PartialEq, Eq)]
struct Header {
    level: u32,
    strict: bool,
    parameters: usize,
    locals: usize,
    kind: FunctionKind,
    info: Option<interpreter::FunctionInfo>,
    captured: Vec<usize>,
    environments: Vec<Vec<i32>>,
}

impl Header {
    fn read(block: &Block<Builtin>) -> Self {
        Self {
            level: block.level,
            strict: block.strict,
            parameters: block.parameters,
            locals: block.locals,
            kind: block.kind.clone(),
            info: block.function_info.clone(),
            captured: block.captured.clone(),
            environments: block.environments.clone(),
        }
    }
}

impl ReparsableScript {
    /// Check and emit the entry using ordinary compilation, then discard
    /// nested bodies. Reject large inputs before parsing or copying them.
    pub fn new(source: &[u16]) -> Result<Self> {
        if source.len() > interpreter::MAX_DYNAMIC_SOURCE {
            return Err(Error::Limit);
        }
        let mut script = compile(source)?;
        let source = script.source.clone();
        let blocks = std::iter::once(&script.main).chain(&script.functions);
        let cost = source.len() + blocks.clone().map(|b| b.code.bytes.len()).sum::<usize>();
        if cost > 4 * 1024 * 1024 || script.functions.len() > 8192 {
            return Err(Error::Limit);
        }
        let expected: Vec<_> = blocks.map(Header::read).collect();
        let functions = Rc::new(DeferredFunctions {
            linked: Default::default(),
            cost,
            rebuild: Box::new(move || {
                let failure = VmError::Unsupported {
                    offset: 0,
                    opcode: "function reparse mismatch",
                };
                let cold = compile(&source).map_err(|_| failure.clone())?;
                let emitted = std::iter::once(&cold.main).chain(&cold.functions);
                if expected.len() != 1 + cold.functions.len()
                    || emitted
                        .zip(&expected)
                        .any(|(block, header)| Header::read(block) != *header)
                {
                    return Err(failure);
                }
                Ok(cold.functions)
            }),
        });
        for (index, b) in script.functions.iter_mut().enumerate() {
            b.deferred = Some((functions.clone(), index));
            b.code = Emitter::new().finish()?;
            b.constants = Vec::new();
            b.templates = Vec::new();
            b.captured = Vec::new();
            b.dead_temporaries = Vec::new();
            b.handlers = Vec::new();
            b.environments = Vec::new();
            b.calls = HashMap::new();
            b.eval_sites = HashMap::new();
            b.ranges = Vec::new();
            b.expression_spans = HashMap::new();
            b.locations = Vec::new();
            b.native_frames = Vec::new();
            b.spread_sites = Vec::new();
            b.arithmetic_profiles = Vec::new();
        }
        Ok(Self { script, functions })
    }

    pub fn set_source_url(&mut self, url: &str) {
        self.script.set_source_url(url)
    }

    /// An unsuccessful replacement leaves the previous program usable.
    pub fn replace(&mut self, source: &[u16]) -> Result<()> {
        let mut next = Self::new(source)?;
        next.set_source_url(&self.script.source_url);
        *self = next;
        Ok(())
    }

    pub fn function_key(&self, index: usize) -> Option<FunctionKey> {
        self.script.functions.get(index)?.function_info.as_ref()?;
        Some(FunctionKey {
            owner: Rc::downgrade(&self.functions),
            index,
        })
    }

    pub fn function_source(&self, key: &FunctionKey) -> Option<&[u16]> {
        if !Weak::ptr_eq(&key.owner, &Rc::downgrade(&self.functions)) {
            return None;
        }
        let info = self
            .script
            .functions
            .get(key.index)?
            .function_info
            .as_ref()?;
        self.script.source.get(info.span.clone())
    }

    /// Inspect the linked result without forcing a reparse.
    pub fn linked_layout(&self) -> Option<Vec<BlockLayout<'_>>> {
        Some(self.script.layout_with(self.functions.linked.get()?))
    }

    /// The first activation in each execution pays the same compilation
    /// budget, including cache hits. All heap values and jobs start fresh.
    pub fn execute_value(&self, budget: usize) -> std::result::Result<RuntimeValue, VmError> {
        self.script.execute_value(budget)
    }
    pub fn execute_value_with_output(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]),
    ) -> std::result::Result<RuntimeValue, VmError> {
        self.script.execute_value_with_output(budget, print)
    }
}
