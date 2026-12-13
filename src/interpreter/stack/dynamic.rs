// SPDX-License-Identifier: BSD-3-Clause
//! Per-execution dynamic code ownership. Only the VM chooses the lexical
//! parent and installs a new frame. The compiler cannot run JavaScript.
use super::*;

pub(crate) struct DynamicCode<B> {
    pub main: Block<B>,
    pub functions: Vec<Block<B>>,
    pub cost: usize,
}

pub(crate) type EvalCompiler<B> =
    Box<dyn Fn(&[u16], Runtime<'_>, usize, &mut usize, usize) -> Result<DynamicCode<B>, Error>>;

pub(super) struct Dynamic {
    remaining_functions: usize,
    remaining_code: usize,
}

pub(super) const MAX_SOURCE: usize = 16 * 1024;

impl Dynamic {
    pub(super) fn new() -> Self {
        // Escaping callbacks keep absolute indices until execution ends.
        // Bound both block count and retained source, bytecode and scope plans.
        Self {
            remaining_functions: 8192,
            remaining_code: 4 * 1024 * 1024,
        }
    }

    pub(super) fn compile<'a, B>(
        &mut self,
        compiler: Option<&EvalCompiler<B>>,
        input: &RuntimeValue,
        functions: &mut Vec<Code<'a, B>>,
        runtime: Runtime<'_>,
        offset: usize,
        budget: &mut usize,
    ) -> Result<Code<'a, B>, Error> {
        let compile = compiler.ok_or(Error::Unsupported {
            offset,
            opcode: "unplanned global compilation",
        })?;
        let len = input.string_len().ok_or(Error::Heap)?;
        if len > MAX_SOURCE {
            return Err(Error::Unsupported {
                offset,
                opcode: "eval source limit",
            });
        }
        // Charge before flattening ropes or entering the parser.
        *budget = budget
            .checked_sub(len)
            .ok_or(Error::BudgetExceeded(offset))?;
        let units = input.try_string_units(MAX_SOURCE)?;
        let unit = compile(&units, runtime, offset, budget, functions.len())?;
        let source: Rc<[u16]> = units.into_owned().into();
        if !unit.functions.is_empty() {
            let limit = Error::Unsupported {
                offset,
                opcode: "dynamic function limit",
            };
            self.remaining_functions = self
                .remaining_functions
                .checked_sub(unit.functions.len())
                .ok_or_else(|| limit.clone())?;
            self.remaining_code = self
                .remaining_code
                .checked_sub(unit.cost + len)
                .ok_or(limit)?;
            functions.extend(
                unit.functions
                    .into_iter()
                    .map(|b| Code::Eval(Rc::new((b, source.clone())))),
            );
        }
        Ok(Code::Eval(Rc::new((unit.main, source))))
    }
}
