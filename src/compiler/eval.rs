// SPDX-License-Identifier: BSD-3-Clause
//! Eval sites retain lexical addresses only. Values and TDZ flags are read
//! from the calling activation through the same links as closure variables.

use super::*;
use interpreter::{DynamicCode, Error as VmError, Runtime, Site};

struct Context {
    scopes: Vec<Scope>,
    level: u32,
    strict: bool,
    shell: bool,
    cost: usize,
}

impl Compiler<'_> {
    pub(super) fn direct_eval(
        &mut self,
        p: &Program,
        arguments: &[ExprId],
        call: (usize, usize),
        depth: u16,
    ) -> Result<i32> {
        let mut inputs = Vec::with_capacity(arguments.len());
        for &arg in arguments {
            inputs.push(self.expr(p, arg, depth)?);
        }
        let this = self.argument_window(&inputs, None)?;
        let dst = self.local()?;
        let callee = self.local()?;
        // The register for the intrinsic is symbolic, as on host calls.
        // The site describes the scope and lexical this, so an uninitialized
        // derived receiver is checked only when eval actually reads it.
        let site = self.out.emit(
            opcode("op_call_direct_eval"),
            &[
                Register(dst),
                Register(callee),
                Unsigned(inputs.len() as u32 + 1),
                Unsigned(this.unsigned_abs() + FIRST_ARGUMENT as u32 - 1),
                Register(this),
                Register(0),
                Unsigned(u32::from(self.strict)),
                Unsigned(0),
            ],
        )?;
        self.expression_spans.insert(site.offset(), call);
        let cost = self.scopes.len()
            + self
                .scopes
                .iter()
                .flat_map(|s| s.keys())
                .map(|name| name.len() + 1)
                .sum::<usize>();
        self.functions.scope_cost += cost;
        if cost > 16 * 1024 || self.functions.scope_cost > 128 * 1024 {
            return Err(Error::Limit);
        }
        let context = Context {
            scopes: self.eval_scopes(),
            level: self.level + 1,
            strict: self.strict,
            shell: self.shell,
            cost,
        };
        self.eval_sites.insert(
            site.offset(),
            Box::new(move |source, runtime, offset, budget, base| {
                context.compile(source, runtime, offset, budget, base)
            }),
        );
        Ok(dst)
    }
}

impl Context {
    fn compile(
        &self,
        source: &[u16],
        runtime: Runtime<'_>,
        offset: usize,
        budget: &mut usize,
        base: usize,
    ) -> std::result::Result<DynamicCode<Builtin>, VmError> {
        *budget = budget
            .checked_sub(self.cost)
            .ok_or(VmError::BudgetExceeded(offset))?;
        let new_target = self.scopes.iter().any(|s| s.contains_key("new.target"));
        let tree = parser::parse_script(source, self.strict, new_target).map_err(|err| {
            if err.message.contains("limit exceeded")
                || err.message.contains("unsupported")
                || err.message.contains("super")
            {
                return VmError::Unsupported {
                    offset,
                    opcode: "eval syntax",
                };
            }
            runtime.throw_error(
                "SyntaxError",
                &err.message,
                Site {
                    offset,
                    text: source,
                },
            )
        })?;
        if !tree.strict
            && (!Compiler::var_bindings(&tree, &tree.body).is_empty()
                || tree
                    .body
                    .iter()
                    .any(|&id| matches!(tree.stmt(id).kind, StmtKind::Function(_)))
                || tree.sloppy_hoists.contains_key(&None))
        {
            return Err(VmError::Unsupported {
                offset,
                opcode: "sloppy eval declaration",
            });
        }
        let unit = self
            .lower(&tree, base)
            .map_err(|error| VmError::Unsupported {
                offset,
                opcode: match error {
                    Error::Unsupported { feature, .. } => feature,
                    Error::Limit => "eval compiler limit",
                    _ => "eval binding",
                },
            })?;
        *budget = budget
            .checked_sub(unit.cost)
            .ok_or(VmError::BudgetExceeded(offset))?;
        Ok(unit)
    }

    fn lower(&self, tree: &Program, base: usize) -> Result<DynamicCode<Builtin>> {
        let mut scopes = self.scopes.clone();
        let mut functions = FunctionTable {
            base: Some(base),
            ..Default::default()
        };
        let references = arguments::references(tree);
        let names = block_functions::block_names(tree);
        let mut eval = Compiler::new(&mut scopes, &mut functions, self.shell, &references, &names);
        eval.level = self.level;
        eval.strict = tree.strict;
        eval.eval = true;
        eval.emit("op_enter", &[])?;
        eval.body(tree, &tree.body, None, 0)?;
        let main = eval.finish(0, FunctionKind::Callable)?;
        let scope_cost = functions.scope_cost;
        let functions = functions.finish();
        let cost = scope_cost
            + functions
                .iter()
                .chain([&main])
                .map(|b| b.code.bytes.len())
                .sum::<usize>();
        Ok(DynamicCode {
            main,
            functions,
            cost,
        })
    }
}
