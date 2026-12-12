// SPDX-License-Identifier: BSD-3-Clause
// Adapted call emission from WebKit Source/JavaScriptCore/bytecompiler/
// BytecodeGenerator.cpp. See compiler/WEBKIT-LICENSES for the original terms.
//! Compile scripts to the pinned JSC instruction format.
//!
//! Each expression evaluates into a constant or a fresh local. In particular,
//! a load of a mutable binding must survive side effects in the right operand.
//! Each top-level function declaration compiles to a separate code block.
//! Names resolve statically at direct calls, including mutual recursion.
//! Function objects, nested declarations, captured script variables, mutable
//! function bindings, this and arguments are outside the current execution model.
//! Blocks target the Rust interpreter, without native VM metadata.
//!
//! [Script::execute_value] and [Script::execute_value_with_output] expose
//! string and object completions. [Script::execute] and [Script::execute_with_output]
//! retain the scalar interface. Short concatenations stay flat and larger
//! results use a persistent rope bounded by JavaScriptCore's JSString::MaxLength.

mod builtins;
mod properties;
use builtins::{Builtin, Host};

use crate::bytecode::{
    FIRST_CONSTANT_REGISTER, OPCODES,
    Value::{self, Int, Register, Unsigned},
};
use crate::emitter::{Bytecode, EmitError, Emitter, Label};
pub use crate::interpreter::RuntimeValue;
use crate::interpreter::{self, Block, Callee, FIRST_ARGUMENT};
use crate::parser::{
    self, AssignOp, BinaryOp, DeclKind, Declaration, ExprId, ExprKind, ForInit, Program, StmtId,
    StmtKind, UnaryOp, UpdateOp,
};
use crate::values::ValueBits as Word;
use std::collections::HashMap;

#[derive(Debug)]
pub enum Error {
    Parse(parser::ParseError),
    Unsupported {
        offset: usize,
        feature: &'static str,
    },
    Binding {
        offset: usize,
        name: String,
    },
    Limit,
    Emit(EmitError),
}

impl From<EmitError> for Error {
    fn from(e: EmitError) -> Self {
        Self::Emit(e)
    }
}

type Result<T> = std::result::Result<T, Error>;

pub struct Script {
    main: Block<Builtin>,
    functions: Vec<Block<Builtin>>,
}

impl Script {
    /// The script entry stream. Each declared function has its own stream.
    pub fn bytecode(&self) -> &Bytecode {
        &self.main.code
    }
    /// Scalar compatibility API. String completions return Error::NonScalar.
    pub fn execute(&self, budget: usize) -> std::result::Result<Word, interpreter::Error> {
        self.execute_value(budget)?.try_into()
    }

    /// Scalar compatibility API. Reject a string argument before invoking the
    /// callback. Use [Self::execute_value_with_output] to receive strings.
    pub fn execute_with_output(
        &self,
        budget: usize,
        mut print: impl FnMut(&[Word]),
    ) -> std::result::Result<Word, interpreter::Error> {
        self.run(budget, |args| {
            let words = args
                .iter()
                .map(|a| a.as_scalar().ok_or(interpreter::Error::NonScalar))
                .collect::<std::result::Result<Vec<_>, _>>()?;
            print(&words);
            Ok(())
        })?
        .try_into()
    }

    /// Run with an owned primitive completion, including UTF-16 strings.
    pub fn execute_value(
        &self,
        budget: usize,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.execute_value_with_output(budget, |_| {})
    }

    /// The budget counts bytecode instructions across all activations. Execution
    /// allows 256 nested calls and at most 2^20 live frame registers in total.
    /// Clone callback values to retain them after the call.
    pub fn execute_value_with_output(
        &self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]),
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.run(budget, |args| {
            print(args);
            Ok(())
        })
    }

    /// Like [`Self::execute_value_with_output`], but the callback can reject
    /// an argument before execution continues.
    pub fn execute_value_with_output_result(
        &self,
        budget: usize,
        print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        self.run(budget, print)
    }

    fn run(
        &self,
        budget: usize,
        mut print: impl FnMut(&[RuntimeValue]) -> std::result::Result<(), interpreter::Error>,
    ) -> std::result::Result<RuntimeValue, interpreter::Error> {
        interpreter::execute_script(&self.main, &self.functions, budget, |builtin, args| {
            builtin.call(args, &mut print)
        })
    }
}

#[derive(Clone, Copy)]
enum Binding {
    Local { reg: i32, mutable: bool },
    Pending,
    Function(usize),
    Captured,
}

type Scope = HashMap<String, Binding>;

struct Compiler<'a> {
    shell: bool,
    strict: bool,
    globals: Option<&'a Scope>,
    out: Emitter,
    constants: Vec<RuntimeValue>,
    locals: i32,
    calls: HashMap<usize, (i32, Callee<Builtin>)>,
    scopes: Vec<Scope>,
    loops: Vec<(Label, Label)>,
    handlers: Vec<interpreter::Handler>,
    completion: i32,
}

fn opcode(name: &str) -> u8 {
    OPCODES
        .iter()
        .find(|op| op.name == name)
        .expect("opcode is part of the pinned schema")
        .id
}

/// Compile with the standalone shell's print and optimization controls.
pub fn compile(source: &[u16]) -> Result<Script> {
    compile_with_shell(source, true)
}

pub(crate) fn compile_with_shell(source: &[u16], shell: bool) -> Result<Script> {
    let tree = parser::parse(source).map_err(Error::Parse)?;
    let mut script = Compiler::new(None, shell);
    script.strict = tree.strict;
    let mut declarations = Vec::new();
    // Resolve all declarations before emitting any calls. A function handle
    // is meaningful only in the per-block call table, never as a scalar.
    for &stmt in &tree.body {
        if let StmtKind::Function(id) = tree.stmt(stmt).kind {
            let function = tree.function(id);
            let name = function.name.as_ref().expect("declaration has a name");
            if matches!(
                name.as_str(),
                "undefined" | "NaN" | "Infinity" | "arguments"
            ) || script.scopes[0]
                .insert(name.clone(), Binding::Function(declarations.len()))
                .is_some()
            {
                return Err(Error::Binding {
                    offset: function.span.start.offset,
                    name: name.clone(),
                });
            }
            declarations.push(function);
        }
    }
    script.body(&tree, &tree.body, &[])?;
    let mut functions = Vec::with_capacity(declarations.len());
    for function in declarations {
        let mut compiler = Compiler::new(Some(&script.scopes[0]), shell);
        compiler.strict = function.strict;
        compiler.body(&tree, &function.body, &function.params)?;
        functions.push(compiler.finish(function.params.len())?);
    }
    Ok(Script {
        main: script.finish(0)?,
        functions,
    })
}

impl<'a> Compiler<'a> {
    fn new(globals: Option<&'a Scope>, shell: bool) -> Self {
        Self {
            globals,
            shell,
            strict: false,
            out: Emitter::new(),
            constants: vec![],
            locals: 1,
            calls: HashMap::new(),
            scopes: vec![Scope::new()],
            loops: vec![],
            handlers: vec![],
            completion: -1,
        }
    }

    fn finish(self, parameters: usize) -> Result<Block<Builtin>> {
        Ok(Block {
            code: self.out.finish()?,
            constants: self.constants,
            locals: self.locals as usize,
            parameters,
            calls: self.calls,
            handlers: self.handlers,
        })
    }

    fn body(&mut self, p: &Program, body: &[StmtId], params: &[String]) -> Result<()> {
        self.emit("op_enter", &[])?;
        for (index, name) in params.iter().enumerate() {
            let argument = i32::try_from(FIRST_ARGUMENT + index).map_err(|_| Error::Limit)?;
            if argument >= FIRST_CONSTANT_REGISTER {
                return Err(Error::Limit);
            }
            // Formal bindings are writable. For duplicate sloppy formals,
            // the last slot wins even when the caller supplied fewer values.
            let reg = self.snapshot(argument)?;
            self.scopes[0].insert(name.clone(), Binding::Local { reg, mutable: true });
        }
        self.hoist_vars(p, body)?;
        self.reserve_lexicals(p, body);
        // A function has no statement completion value. Its string directives
        // have already been handled by the parser and need no runtime value.
        let mut prologue = self.globals.is_some();
        for &stmt in body {
            if prologue
                && let StmtKind::Expression(id) = p.stmt(stmt).kind
                && matches!(p.expr(id).kind, ExprKind::String(_))
            {
                continue;
            }
            prologue = false;
            self.statement(p, stmt, 0)?;
        }
        let result = if self.globals.is_some() {
            self.constant(Word::UNDEFINED)?
        } else {
            self.completion
        };
        self.emit("op_ret", &[Register(result)])
    }

    fn hoist_vars(&mut self, p: &Program, body: &[StmtId]) -> Result<()> {
        let mut pending = body.to_vec();
        while let Some(id) = pending.pop() {
            let decl = match &p.stmt(id).kind {
                StmtKind::Declaration(decl) => decl,
                StmtKind::Try {
                    body,
                    handler,
                    finalizer,
                } => {
                    pending.push(*body);
                    if let Some((_, block)) = handler {
                        pending.push(*block);
                    }
                    pending.extend(finalizer);
                    continue;
                }
                StmtKind::Block(items) => {
                    pending.extend(items);
                    continue;
                }
                StmtKind::If {
                    consequent,
                    alternate,
                    ..
                } => {
                    pending.push(*consequent);
                    pending.extend(alternate);
                    continue;
                }
                StmtKind::While { body, .. } | StmtKind::DoWhile { body, .. } => {
                    pending.push(*body);
                    continue;
                }
                StmtKind::For { init, body, .. } => {
                    pending.push(*body);
                    let Some(ForInit::Declaration(decl)) = init else {
                        continue;
                    };
                    decl
                }
                _ => continue,
            };
            if decl.kind != DeclKind::Var {
                continue;
            }
            for b in &decl.bindings {
                if matches!(self.scopes[0].get(&b.name), Some(Binding::Local { .. })) {
                    continue;
                }
                if self.scopes[0].contains_key(&b.name)
                    || (self.globals.is_some() && b.name == "arguments")
                    || (self.globals.is_none()
                        && (self.builtin(&b.name).is_some()
                            || matches!(
                                b.name.as_str(),
                                "Math" | "undefined" | "NaN" | "Infinity"
                            )))
                {
                    return Err(Error::Binding {
                        offset: b.span.start.offset,
                        name: b.name.clone(),
                    });
                }
                let reg = self.local()?;
                self.scopes[0].insert(b.name.clone(), Binding::Local { reg, mutable: true });
            }
        }
        Ok(())
    }

    // A local lexical shadows outer functions and builtins throughout its
    // scope. Reject reads during initialization instead of calling through it.
    fn reserve_lexicals(&mut self, p: &Program, body: &[StmtId]) {
        for &id in body {
            if let StmtKind::Declaration(decl) = &p.stmt(id).kind {
                self.reserve(decl);
            }
        }
    }

    fn reserve(&mut self, decl: &Declaration) {
        if decl.kind != DeclKind::Var {
            for b in &decl.bindings {
                self.scopes
                    .last_mut()
                    .unwrap()
                    .insert(b.name.clone(), Binding::Pending);
            }
        }
    }

    fn local(&mut self) -> Result<i32> {
        self.locals = self.locals.checked_add(1).ok_or(Error::Limit)?;
        Ok(-self.locals)
    }

    fn constant(&mut self, value: impl Into<RuntimeValue>) -> Result<i32> {
        let id = FIRST_CONSTANT_REGISTER
            .checked_add(i32::try_from(self.constants.len()).map_err(|_| Error::Limit)?)
            .ok_or(Error::Limit)?;
        self.constants.push(value.into());
        Ok(id)
    }

    fn emit(&mut self, op: &str, args: &[Value]) -> Result<()> {
        self.out.emit(opcode(op), args)?;
        Ok(())
    }

    fn mov(&mut self, dst: i32, src: i32) -> Result<()> {
        self.emit("op_mov", &[Register(dst), Register(src)])
    }

    fn snapshot(&mut self, src: i32) -> Result<i32> {
        let dst = self.local()?;
        self.mov(dst, src)?;
        Ok(dst)
    }

    fn binding(&self, name: &str) -> Option<Binding> {
        if let Some(binding) = self.scopes.iter().rev().find_map(|s| s.get(name)) {
            return Some(*binding);
        }
        self.globals?.get(name).map(|binding| match binding {
            Binding::Function(index) => Binding::Function(*index),
            _ => Binding::Captured,
        })
    }

    fn target(&self, p: &Program, id: ExprId) -> Result<i32> {
        let expr = p.expr(id);
        let offset = expr.span.start.offset;
        let ExprKind::Identifier(name) = &expr.kind else {
            return Err(Error::Unsupported {
                offset,
                feature: "assignment target",
            });
        };
        match self.binding(name) {
            Some(Binding::Local { reg, mutable: true }) => Ok(reg),
            _ => Err(Error::Binding {
                offset,
                name: name.clone(),
            }),
        }
    }

    fn binary(&mut self, op: BinaryOp, l: i32, r: i32, offset: usize) -> Result<i32> {
        use BinaryOp::*;
        let name = match op {
            Add => "op_add",
            Sub => "op_sub",
            Mul => "op_mul",
            Pow => "op_pow",
            Div => "op_div",
            Rem => "op_mod",
            BitOr => "op_bitor",
            BitXor => "op_bitxor",
            BitAnd => "op_bitand",
            Shl => "op_lshift",
            Shr => "op_rshift",
            UShr => "op_urshift",
            Eq => "op_eq",
            Ne => "op_neq",
            StrictEq => "op_stricteq",
            StrictNe => "op_nstricteq",
            Lt => "op_less",
            Le => "op_lesseq",
            Gt => "op_greater",
            Ge => "op_greatereq",
            _ => {
                return Err(Error::Unsupported {
                    offset,
                    feature: "binary operator",
                });
            }
        };
        let dst = self.local()?;
        let args = [
            Register(dst),
            Register(l),
            Register(r),
            Unsigned(0),
            Value::OperandTypes {
                first: 0x7e,
                second: 0x7e,
            },
        ];
        let id = opcode(name);
        self.out
            .emit(id, &args[..OPCODES[id as usize].operands.len()])?;
        if op == UShr {
            self.emit("op_unsigned", &[Register(dst), Register(dst), Unsigned(0)])?
        }
        Ok(dst)
    }

    fn expr(&mut self, p: &Program, id: ExprId, depth: u16) -> Result<i32> {
        if depth > 96 {
            return Err(Error::Limit);
        }
        let next = depth + 1;
        let e = p.expr(id);
        let offset = e.span.start.offset;
        match &e.kind {
            ExprKind::String(units) => self.constant(RuntimeValue::String(units.as_slice().into())),
            ExprKind::Template {
                chunks,
                substitutions,
            } => self.template(p, chunks, substitutions, next, offset),
            ExprKind::TaggedTemplate { .. } => Err(Error::Unsupported {
                offset,
                feature: "tagged template",
            }),
            ExprKind::Object(_) | ExprKind::ObjectLiteral(_) | ExprKind::Array(_) => {
                self.literal(p, e, next)
            }
            ExprKind::Member { object, property } => {
                let pair = self.member(p, *object, property, next)?;
                self.get_member(pair)
            }
            ExprKind::Unary {
                op: UnaryOp::Delete,
                argument,
            } if matches!(p.expr(*argument).kind, ExprKind::Member { .. }) => {
                let ExprKind::Member { object, property } = &p.expr(*argument).kind else {
                    unreachable!()
                };
                let (base, key) = self.member(p, *object, property, next)?;
                let dst = self.local()?;
                self.emit(
                    "op_del_by_val",
                    &[
                        Register(dst),
                        Register(base),
                        Register(key),
                        Unsigned(u32::from(!self.strict)),
                    ],
                )?;
                Ok(dst)
            }
            ExprKind::Number(n) => self.constant(Word::from_number_purified(*n)),
            ExprKind::Bool(b) => self.constant(Word::from_bool(*b)),
            ExprKind::Null => self.constant(Word::NULL),
            ExprKind::Identifier(name) => {
                match self.binding(name) {
                    Some(Binding::Local { reg, .. }) => return self.snapshot(reg),
                    Some(Binding::Captured) => {
                        return Err(Error::Unsupported {
                            offset,
                            feature: "captured variable",
                        });
                    }
                    Some(Binding::Function(_)) => {
                        return Err(Error::Unsupported {
                            offset,
                            feature: "function value",
                        });
                    }
                    Some(Binding::Pending) => {
                        return Err(Error::Binding {
                            offset,
                            name: name.clone(),
                        });
                    }
                    None => {}
                }
                match name.as_str() {
                    "undefined" => self.constant(Word::UNDEFINED),
                    // Value exposed by the pinned release shell with its default options.
                    "testLoopCount" if self.shell => self.constant(Word::from_i32(10_000)),
                    "NaN" => self.constant(Word::nan()),
                    "Infinity" => self.constant(Word::from_number_purified(f64::INFINITY)),
                    _ => Err(Error::Binding {
                        offset,
                        name: name.clone(),
                    }),
                }
            }
            ExprKind::Unary { op, argument } => {
                // A bare unresolvable name is special to typeof. Never bypass
                // lexical initialization checks or evaluate an operand twice.
                if *op == UnaryOp::Typeof
                    && let ExprKind::Identifier(name) = &p.expr(*argument).kind
                {
                    let known = match self.binding(name) {
                        Some(Binding::Function(_)) => Some("function"),
                        Some(_) => None,
                        None if self.builtin(name).is_some() => Some("function"),
                        None => match name.as_str() {
                            "Math" => Some("object"),
                            "testLoopCount" if self.shell => Some("number"),
                            "noInline" | "noDFG" | "noFTL" | "neverInlineFunction"
                                if self.shell =>
                            {
                                Some("function")
                            }
                            "NaN" | "Infinity" => Some("number"),
                            "arguments" if self.globals.is_some() => {
                                return Err(Error::Unsupported {
                                    offset,
                                    feature: "arguments object",
                                });
                            }
                            _ => Some("undefined"),
                        },
                    };
                    if let Some(kind) = known {
                        return self.constant(RuntimeValue::text(kind));
                    }
                }
                let src = self.expr(p, *argument, next)?;
                let dst = self.local()?;
                let args = [Register(dst), Register(src), Unsigned(0), Unsigned(0x7e)];
                match op {
                    UnaryOp::Typeof => self.emit("op_typeof", &args[..2])?,
                    UnaryOp::Plus => self.emit("op_to_number", &args[..3])?,
                    UnaryOp::Minus => self.emit("op_negate", &args)?,
                    UnaryOp::Not => self.emit("op_not", &args[..2])?,
                    UnaryOp::BitNot => self.emit("op_bitnot", &args[..3])?,
                    UnaryOp::Void => return self.constant(Word::UNDEFINED),
                    _ => {
                        return Err(Error::Unsupported {
                            offset,
                            feature: "unary operator",
                        });
                    }
                }
                Ok(dst)
            }
            ExprKind::Binary { op, left, right } => {
                let left = self.expr(p, *left, next)?;
                if *op == BinaryOp::In {
                    let base = self.expr(p, *right, next)?;
                    let dst = self.local()?;
                    self.emit(
                        "op_in_by_val",
                        &[Register(dst), Register(base), Register(left)],
                    )?;
                    return Ok(dst);
                }
                if *op == BinaryOp::Comma {
                    return self.expr(p, *right, next);
                }
                let branch = match op {
                    BinaryOp::And => "op_jfalse",
                    BinaryOp::Or => "op_jtrue",
                    BinaryOp::Nullish => "op_jnundefined_or_null",
                    _ => {
                        let r = self.expr(p, *right, next)?;
                        return self.binary(*op, left, r, offset);
                    }
                };
                let dst = self.snapshot(left)?;
                let end = self.out.new_label();
                self.out.branch(opcode(branch), &[Register(left)], end)?;
                let rhs = self.expr(p, *right, next)?;
                self.mov(dst, rhs)?;
                self.out.bind(end)?;
                Ok(dst)
            }
            ExprKind::Conditional {
                test,
                consequent,
                alternate,
            } => {
                let no = self.out.new_label();
                let end = self.out.new_label();
                let check = self.expr(p, *test, next)?;
                self.out
                    .branch(opcode("op_jfalse"), &[Register(check)], no)?;
                let yes = self.expr(p, *consequent, next)?;
                let dst = self.snapshot(yes)?;
                self.out.branch(opcode("op_jmp"), &[], end)?;
                self.out.bind(no)?;
                let alt = self.expr(p, *alternate, next)?;
                self.mov(dst, alt)?;
                self.out.bind(end)?;
                Ok(dst)
            }
            ExprKind::Assignment { op, target, value } => {
                let member = match &p.expr(*target).kind {
                    ExprKind::Member { object, property } => {
                        Some(self.member(p, *object, property, next)?)
                    }
                    _ => None,
                };
                let dst = match member {
                    Some(pair) if *op == AssignOp::Assign => {
                        let val = self.expr(p, *value, next)?;
                        self.set_member(pair, val, false)?;
                        return Ok(val);
                    }
                    Some(pair) => self.get_member(pair)?,
                    None => self.target(p, *target)?,
                };
                let result = if *op == AssignOp::Assign {
                    self.expr(p, *value, next)?
                } else {
                    let binary = match op {
                        AssignOp::Add => BinaryOp::Add,
                        AssignOp::Sub => BinaryOp::Sub,
                        AssignOp::Pow => BinaryOp::Pow,
                        AssignOp::Mul => BinaryOp::Mul,
                        AssignOp::Div => BinaryOp::Div,
                        AssignOp::Rem => BinaryOp::Rem,
                        AssignOp::BitAnd => BinaryOp::BitAnd,
                        AssignOp::BitXor => BinaryOp::BitXor,
                        AssignOp::BitOr => BinaryOp::BitOr,
                        AssignOp::Shl => BinaryOp::Shl,
                        AssignOp::Shr => BinaryOp::Shr,
                        AssignOp::UShr => BinaryOp::UShr,
                        AssignOp::And | AssignOp::Or | AssignOp::Nullish => {
                            let skip = match op {
                                AssignOp::And => "op_jfalse",
                                AssignOp::Or => "op_jtrue",
                                _ => "op_jnundefined_or_null",
                            };
                            let done = self.out.new_label();
                            self.out.branch(opcode(skip), &[Register(dst)], done)?;
                            let right = self.expr(p, *value, next)?;
                            self.mov(dst, right)?;
                            if let Some(pair) = member {
                                self.set_member(pair, right, false)?;
                            }
                            self.out.bind(done)?;
                            // Later operands can mutate the same binding.
                            return self.snapshot(dst);
                        }
                        AssignOp::Assign => unreachable!(),
                    };
                    let left = self.snapshot(dst)?;
                    let right = self.expr(p, *value, next)?;
                    self.binary(binary, left, right, offset)?
                };
                if let Some(pair) = member {
                    self.set_member(pair, result, false)?;
                } else {
                    self.mov(dst, result)?;
                }
                Ok(result)
            }
            ExprKind::Call { callee, arguments } => {
                let unsupported = || Error::Unsupported {
                    offset,
                    feature: "call target",
                };
                let mut inputs = Vec::new();
                let mut skip_arguments = None;
                let callee = match &p.expr(*callee).kind {
                    ExprKind::Identifier(name) => match self.binding(name) {
                        Some(Binding::Function(index)) => Callee::Function(index),
                        // Shell execution already uses separate interpreted frames.
                        // These hints cannot enable a tier or skip argument effects.
                        None if self.shell
                            && matches!(
                                name.as_str(),
                                "noInline" | "neverInlineFunction" | "noDFG" | "noFTL"
                            )
                            && matches!(arguments.as_slice(), [arg] if matches!(
                                &p.expr(*arg).kind, ExprKind::Identifier(id)
                                    if matches!(self.binding(id), Some(Binding::Function(_)))
                            )) =>
                        {
                            return self.constant(Word::UNDEFINED);
                        }
                        None => Callee::Host(self.builtin(name).ok_or_else(unsupported)?),
                        _ => return Err(unsupported()),
                    },
                    ExprKind::Member { object, property } => {
                        let host = self.method(p, *object, property).ok_or_else(unsupported)?;
                        if matches!(host, Host::StringMethod(_) | Host::ArrayMethod(_)) {
                            // The host ABI omits `this`. Pass the evaluated receiver
                            // as a hidden first argument, before any argument effects.
                            let receiver = self.expr(p, *object, next)?;
                            inputs.push(receiver);
                            if !arguments.is_empty() {
                                // Nullish member access fails before evaluating arguments.
                                let failure = self.out.new_label();
                                self.out.branch(
                                    opcode("op_jundefined_or_null"),
                                    &[Register(receiver)],
                                    failure,
                                )?;
                                skip_arguments = Some(failure);
                            }
                        }
                        Callee::Host(host)
                    }
                    _ => return Err(unsupported()),
                };
                for &arg in arguments {
                    inputs.push(self.expr(p, arg, next)?)
                }
                if let Some(label) = skip_arguments {
                    self.out.bind(label)?;
                }
                let dst = self.local()?;
                // Reserve a symbolic callee in the side table. No VM pointer is embedded.
                let target = self.local()?;
                for src in inputs.iter().rev() {
                    let arg = self.local()?;
                    self.mov(arg, *src)?;
                }
                let this = self.local()?;
                let argc = inputs.len() as u32 + 1;
                let site = self.out.emit(
                    opcode("op_call"),
                    &[
                        Register(dst),
                        Register(target),
                        Unsigned(argc),
                        Unsigned(this.unsigned_abs() + FIRST_ARGUMENT as u32 - 1),
                        Unsigned(0),
                    ],
                )?;
                let callee = match callee {
                    Callee::Host(host) => Callee::Host(Builtin {
                        host,
                        offset: site.offset(),
                    }),
                    Callee::Function(index) => Callee::Function(index),
                };
                self.calls.insert(site.offset(), (target, callee));
                Ok(dst)
            }
            ExprKind::Update {
                op,
                argument,
                prefix,
            } => {
                let member = match &p.expr(*argument).kind {
                    ExprKind::Member { object, property } => {
                        Some(self.member(p, *object, property, next)?)
                    }
                    _ => None,
                };
                let dst = match member {
                    Some(pair) => self.get_member(pair)?,
                    None => self.target(p, *argument)?,
                };
                let old = self.local()?;
                self.emit("op_to_number", &[Register(old), Register(dst), Unsigned(0)])?;
                self.emit(
                    if *op == UpdateOp::Increment {
                        "op_inc"
                    } else {
                        "op_dec"
                    },
                    &[Register(dst), Unsigned(0)],
                )?;
                if let Some(pair) = member {
                    self.set_member(pair, dst, false)?;
                }
                if *prefix { self.snapshot(dst) } else { Ok(old) }
            }
            ExprKind::Function(_) => Err(Error::Unsupported {
                offset,
                feature: "function expression",
            }),
            _ => Err(Error::Unsupported {
                offset,
                feature: "non-scalar expression",
            }),
        }
    }

    fn template(
        &mut self,
        p: &Program,
        chunks: &[parser::TemplateChunk],
        substitutions: &[ExprId],
        depth: u16,
        offset: usize,
    ) -> Result<i32> {
        if substitutions.is_empty() {
            let text = chunks[0].cooked.as_deref().ok_or(Error::Unsupported {
                offset,
                feature: "tagged template escape",
            })?;
            return self.constant(RuntimeValue::String(text.into()));
        }

        // Reserve the op_strcat operand block first. op_strcat reads src,
        // src - 1, ... in allocation order, so every segment must stay
        // contiguous even when an expression allocates its own temporaries.
        let count = substitutions.len()
            + chunks
                .iter()
                .filter(|chunk| chunk.cooked.as_deref().is_some_and(|text| !text.is_empty()))
                .count();
        let mut slots = Vec::with_capacity(count);
        for _ in 0..count {
            slots.push(self.local()?);
        }

        let mut slot = slots.iter();
        for (index, chunk) in chunks.iter().enumerate() {
            let text = chunk.cooked.as_deref().ok_or(Error::Unsupported {
                offset,
                feature: "tagged template escape",
            })?;
            if !text.is_empty() {
                let dst = *slot.next().expect("template string slot");
                let src = self.constant(RuntimeValue::String(text.into()))?;
                self.mov(dst, src)?;
            }
            if let Some(&substitution) = substitutions.get(index) {
                let dst = *slot.next().expect("template substitution slot");
                let src = self.expr(p, substitution, depth)?;
                self.emit("op_to_string", &[Register(dst), Register(src)])?;
            }
        }
        debug_assert!(slot.next().is_none());

        let first = slots[0];
        if count == 1 {
            return Ok(first);
        }
        let count = i32::try_from(count).map_err(|_| Error::Limit)?;
        self.emit("op_strcat", &[Register(first), Register(first), Int(count)])?;
        Ok(first)
    }

    fn declaration(&mut self, p: &Program, decl: &Declaration, depth: u16) -> Result<()> {
        for b in &decl.bindings {
            let offset = b.span.start.offset;
            if decl.kind == DeclKind::Var {
                // op_enter already initialized hoisted vars. A bare var
                // declaration must not erase a parameter or an earlier write.
                if let Some(init) = b.init {
                    // A var initializer inside a catch can assign its shadowing parameter.
                    let Some(Binding::Local { reg, mutable: true }) = self.binding(&b.name) else {
                        return Err(Error::Binding {
                            offset,
                            name: b.name.clone(),
                        });
                    };
                    let value = self.expr(p, init, depth)?;
                    self.mov(reg, value)?;
                }
                continue;
            }
            if self.globals.is_none()
                && self.scopes.len() == 1
                && matches!(b.name.as_str(), "undefined" | "NaN" | "Infinity")
            {
                return Err(Error::Binding {
                    offset,
                    name: b.name.clone(),
                });
            }
            let val = match b.init {
                Some(e) => self.expr(p, e, depth)?,
                None => self.constant(Word::UNDEFINED)?,
            };
            let reg = self.snapshot(val)?;
            self.scopes.last_mut().unwrap().insert(
                b.name.clone(),
                Binding::Local {
                    reg,
                    mutable: decl.kind != DeclKind::Const,
                },
            );
        }
        Ok(())
    }

    fn statement(&mut self, p: &Program, id: StmtId, depth: u16) -> Result<()> {
        if depth > 96 {
            return Err(Error::Limit);
        }
        let next = depth + 1;
        let stmt = p.stmt(id);
        let offset = stmt.span.start.offset;
        match &stmt.kind {
            // Without an attached debugger a debugger statement has no effect.
            StmtKind::Empty | StmtKind::Debugger => {}
            StmtKind::Class(_) => {
                return Err(Error::Unsupported {
                    offset,
                    feature: "class declaration",
                });
            }
            StmtKind::ForIn { .. } | StmtKind::ForOf { .. } => {
                return Err(Error::Unsupported {
                    offset,
                    feature: "enumeration loop",
                });
            }
            StmtKind::Throw(value) => {
                // Only specialize unshadowed constructors with no options or
                // additional arguments. Evaluate the message at the throw site.
                if let ExprKind::Construct { callee, arguments }
                | ExprKind::Call { callee, arguments } = &p.expr(*value).kind
                    && arguments.len() <= 1
                    && let ExprKind::Identifier(name) = &p.expr(*callee).kind
                    && self.binding(name).is_none()
                    && let Some(kind) = interpreter::ERROR_NAMES.iter().position(|n| n == name)
                {
                    let message = match arguments.first() {
                        Some(id) => self.expr(p, *id, next)?,
                        None => self.constant(Word::UNDEFINED)?,
                    };
                    return self.emit(
                        "op_throw_static_error",
                        &[Register(message), Unsigned(kind as u32)],
                    );
                }
                let reg = self.expr(p, *value, next)?;
                self.emit("op_throw", &[Register(reg)])?;
            }
            StmtKind::Try {
                body,
                handler: Some((name, block)),
                finalizer: None,
            } => {
                let reset = |compiler: &mut Self| -> Result<()> {
                    if compiler.globals.is_none() {
                        let undefined = compiler.constant(Word::UNDEFINED)?;
                        compiler.mov(compiler.completion, undefined)?;
                    }
                    Ok(())
                };
                reset(self)?;
                let start = self.out.position();
                self.statement(p, *body, next)?;
                let range = start..self.out.position();
                let done = self.out.new_label();
                self.out.branch(opcode("op_jmp"), &[], done)?;
                let binding = self.local()?;
                self.handlers.push(interpreter::Handler {
                    range,
                    target: self.out.position(),
                    binding,
                });
                reset(self)?;
                let mut scope = Scope::new();
                if let Some(name) = name {
                    scope.insert(
                        name.clone(),
                        Binding::Local {
                            reg: binding,
                            mutable: true,
                        },
                    );
                }
                self.scopes.push(scope);
                self.statement(p, *block, next)?;
                self.scopes.pop();
                self.out.bind(done)?;
            }
            StmtKind::Try { .. } => {
                return Err(Error::Unsupported {
                    offset,
                    feature: "finally",
                });
            }
            StmtKind::Expression(e) => {
                let value = self.expr(p, *e, next)?;
                if self.globals.is_none() {
                    self.mov(self.completion, value)?;
                }
            }
            StmtKind::Declaration(decl) => self.declaration(p, decl, next)?,
            StmtKind::Block(body) => {
                self.scopes.push(HashMap::new());
                self.reserve_lexicals(p, body);
                for &s in body {
                    self.statement(p, s, next)?
                }
                self.scopes.pop();
            }
            StmtKind::If {
                test,
                consequent,
                alternate,
            } => {
                let no = self.out.new_label();
                let end = self.out.new_label();
                let check = self.expr(p, *test, next)?;
                if self.globals.is_none() {
                    let undefined = self.constant(Word::UNDEFINED)?;
                    self.mov(self.completion, undefined)?;
                }
                self.out
                    .branch(opcode("op_jfalse"), &[Register(check)], no)?;
                self.statement(p, *consequent, next)?;
                self.out.branch(opcode("op_jmp"), &[], end)?;
                self.out.bind(no)?;
                if let Some(other) = alternate {
                    self.statement(p, *other, next)?
                }
                self.out.bind(end)?;
            }
            StmtKind::Break | StmtKind::Continue => {
                let &(stop, step) = self.loops.last().ok_or(Error::Unsupported {
                    offset,
                    feature: "loop control",
                })?;
                self.out.branch(
                    opcode("op_jmp"),
                    &[],
                    if matches!(stmt.kind, StmtKind::Break) {
                        stop
                    } else {
                        step
                    },
                )?;
            }
            StmtKind::While { body, .. }
            | StmtKind::DoWhile { body, .. }
            | StmtKind::For { body, .. } => {
                self.scopes.push(HashMap::new());
                let (test, update) = match &stmt.kind {
                    StmtKind::DoWhile { .. } => (None, None),
                    StmtKind::While { test, .. } => (Some(*test), None),
                    StmtKind::For {
                        init, test, update, ..
                    } => {
                        match init {
                            Some(ForInit::Expression(e)) => {
                                self.expr(p, *e, next)?;
                            }
                            Some(ForInit::Declaration(d)) => {
                                self.reserve(d);
                                self.declaration(p, d, next)?;
                            }
                            None => {}
                        }
                        (*test, *update)
                    }
                    _ => unreachable!(),
                };
                if self.globals.is_none() {
                    let undefined = self.constant(Word::UNDEFINED)?;
                    self.mov(self.completion, undefined)?;
                }
                let start = self.out.new_label();
                let step = self.out.new_label();
                let stop = self.out.new_label();
                self.out.bind(start)?;
                if let Some(test) = test {
                    let check = self.expr(p, test, next)?;
                    self.out
                        .branch(opcode("op_jfalse"), &[Register(check)], stop)?;
                }
                self.loops.push((stop, step));
                self.statement(p, *body, next)?;
                self.loops.pop();
                self.out.bind(step)?;
                if let Some(update) = update {
                    self.expr(p, update, next)?;
                }
                if let StmtKind::DoWhile { test, .. } = stmt.kind {
                    let check = self.expr(p, test, next)?;
                    self.out
                        .branch(opcode("op_jtrue"), &[Register(check)], start)?;
                } else {
                    self.out.branch(opcode("op_jmp"), &[], start)?;
                }
                self.out.bind(stop)?;
                self.scopes.pop();
            }
            StmtKind::Return(value) => {
                let reg = match value {
                    Some(e) => self.expr(p, *e, next)?,
                    None => self.constant(Word::UNDEFINED)?,
                };
                self.emit("op_ret", &[Register(reg)])?;
            }
            StmtKind::Function(_) if self.globals.is_none() => {}
            StmtKind::Function(_) => {
                return Err(Error::Unsupported {
                    offset,
                    feature: "nested function declaration",
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod functions;

#[cfg(test)]
mod tests {
    use super::*;
    fn compile_str(text: &str) -> Result<Script> {
        compile(&text.encode_utf16().collect::<Vec<_>>())
    }
    fn eval(text: &str) -> Word {
        compile_str(text).unwrap().execute(10000).unwrap()
    }

    #[test]
    fn order_and_coercions() {
        for (source, expected) in [
            ("let x=4; x + (x=3)", 7.),
            ("let x=1; x++ + ++x", 4.),
            ("let x=1; false && (x=2); x", 1.),
            ("let x=1; true || (x=2); x", 1.),
            ("let x=null; x ?? 3", 3.),
            ("null == undefined ? 2 * (1 + 3) : 0", 8.),
            ("-1 >>> 0", 4294967295.),
            ("~false", -1.),
        ] {
            assert_eq!(eval(source).as_number(), Some(expected), "{source}")
        }
        assert_eq!(eval("false === 0"), Word::FALSE);
    }

    #[test]
    fn loop_control_and_budget() {
        assert_eq!(
            eval("let s=0;for(let i=0;i<20;i++){if(i===3)continue;if(i===6)break;s+=i} s").as_i32(),
            Some(12)
        );
        assert_eq!(eval("var i=5;while(i>0){i--} i").as_i32(), Some(0));
        assert!(matches!(
            compile_str("while(true){}").unwrap().execute(64),
            Err(interpreter::Error::BudgetExceeded(_))
        ));
    }

    #[test]
    fn ordered_host_calls() {
        let code =
            compile_str("let n=1; print(n++,n++,Math.max(3,4),Math.imul(-2,6));Math.round(-0.3)")
                .unwrap();
        let mut collected = Vec::new();
        let end = code
            .execute_with_output(100, |args| {
                collected.extend(args.iter().map(|x| x.as_i32()))
            })
            .unwrap();
        assert_eq!(collected, [Some(1), Some(2), Some(4), Some(-12)]);
        assert_eq!(end.as_number().unwrap().to_bits(), (-0.0f64).to_bits());
    }

    fn eval_value(text: &str) -> RuntimeValue {
        compile_str(text).unwrap().execute_value(10_000).unwrap()
    }

    fn template_units(text: &str) -> Vec<u16> {
        match eval_value(text) {
            RuntimeValue::String(units) => units.to_vec(),
            other => panic!("expected a string, got {other:?}"),
        }
    }

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn template_literals_preserve_utf16_and_order() {
        for (source, expected) in [
            ("``", ""),
            ("`abc`", "abc"),
            ("`a${1}b`", "a1b"),
            ("`${1}${2}${3}`", "123"),
            (
                "`${true}${null}${undefined}${1.5}${-0}${NaN}${Infinity}`",
                "truenullundefined1.50NaNInfinity",
            ),
            ("let x=0; `${x++}${x++}${x}`", "012"),
            ("`a${`b${1}c`}d`", "ab1cd"),
            ("`a${''}b${''}c`", "abc"),
        ] {
            assert_eq!(template_units(source), utf16(expected), "{source}");
        }

        assert_eq!(
            template_units("`\\u{1F600}${'\\uD83D'}\\uDE00`"),
            vec![0xD83D, 0xDE00, 0xD83D, 0xDE00]
        );
    }

    #[test]
    fn templates_reject_tags_and_object_coercion() {
        assert!(matches!(
            compile_str("tag`x`"),
            Err(Error::Unsupported {
                feature: "tagged template",
                ..
            })
        ));
        assert!(matches!(
            compile_str("function tag(x){return x} tag`x`"),
            Err(Error::Unsupported {
                feature: "tagged template",
                ..
            })
        ));
        assert!(matches!(
            compile_str("`${{}}`").unwrap().execute_value(10_000),
            Err(interpreter::Error::Unsupported {
                opcode: "op_to_string",
                ..
            })
        ));
        assert!(matches!(
            compile_str("`${[]}`").unwrap().execute_value(10_000),
            Err(interpreter::Error::Unsupported {
                opcode: "op_to_string",
                ..
            })
        ));
    }

    #[test]
    fn template_uses_a_contiguous_strcat_register_block() {
        let code = compile_str("let x=1,y=2; `a${x}b${y}c`").unwrap();
        let ops = crate::bytecode::instructions(&code.bytecode().bytes)
            .collect::<std::result::Result<Vec<_>, _>>()
            .unwrap();

        let conversions: Vec<i32> = ops
            .iter()
            .filter(|op| op.opcode().name == "op_to_string")
            .map(|op| match op.operands().next().unwrap().value {
                Value::Register(register) => register,
                other => panic!("unexpected op_to_string operand: {other:?}"),
            })
            .collect();

        let strcat = ops
            .iter()
            .find(|op| op.opcode().name == "op_strcat")
            .expect("template concatenation");
        let mut operands = strcat.operands();
        let Value::Register(dst) = operands.next().unwrap().value else {
            panic!("op_strcat destination is not a register")
        };
        let Value::Register(src) = operands.next().unwrap().value else {
            panic!("op_strcat source is not a register")
        };
        let Value::Int(count) = operands.next().unwrap().value else {
            panic!("op_strcat count is not an int")
        };

        assert_eq!(dst, src);
        assert_eq!(count, 5);
        assert_eq!(conversions, [src - 1, src - 3]);
        for index in 0..count {
            assert!(src - index < 0, "op_strcat operand is not a local");
        }
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn native_template_literals() {
        let cases: &[(&str, &str)] = &[
            ("", r"``"),
            ("", r"`abc`"),
            ("", r"`a${1}b`"),
            ("", r"`${1}${2}${3}`"),
            (
                "",
                r"`${true}${null}${undefined}${1.5}${-0}${NaN}${Infinity}`",
            ),
            ("let x=0;", r"`${x++}${x++}${x}`"),
            ("", r"`a${`b${1}c`}d`"),
            ("", r"`\u{1F600}${'\uD83D'}\uDE00`"),
            ("", r"`${'x'}\uD800`"),
        ];

        let mut native = String::from(
            "function hex(s) {\n\
             let out = '';\n\
             for (let i = 0; i < s.length; ++i) {\n\
                 let unit = s.charCodeAt(i).toString(16);\n\
                 while (unit.length < 4) unit = '0' + unit;\n\
                 out += unit;\n\
             }\n\
             return out || '-';\n\
             }\n",
        );
        let mut source = String::new();
        for (prefix, expression) in cases {
            native.push_str(&format!("{{ {prefix} print(hex({expression})); }}\n"));
            source.push_str(&format!("{{ {prefix} print({expression}); }}\n"));
        }

        let output =
            std::process::Command::new(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"))
                .args(["-e", &native])
                .output()
                .expect("launch native JSC");
        assert!(
            output.status.success() && output.stderr.is_empty() && !output.stdout.is_empty(),
            "{output:?}"
        );

        let mut actual = String::new();
        compile_str(&source)
            .unwrap()
            .execute_value_with_output(1_000_000, |args| {
                let units = args
                    .first()
                    .and_then(RuntimeValue::as_utf16)
                    .expect("string");
                actual.push_str(&hex_units(units));
                actual.push('\n');
            })
            .unwrap();
        assert_eq!(actual, String::from_utf8(output.stdout).unwrap());
    }

    fn hex_units(units: &[u16]) -> String {
        if units.is_empty() {
            return "-".to_owned();
        }
        units.iter().map(|unit| format!("{unit:04x}")).collect()
    }

    #[test]
    fn static_failures() {
        assert!(compile_str("let x = ;").is_err());
        assert!(compile_str("const x=1; x++").is_err());
        assert!(compile_str("unknown + 1").is_err());
        assert!(compile_str("({a(){}})").is_err());
    }
}
