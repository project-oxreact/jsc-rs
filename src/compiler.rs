// SPDX-License-Identifier: BSD-3-Clause
//! Compile scalar scripts to the pinned JSC instruction format.
//!
//! Each expression evaluates into a constant or a fresh local. In particular,
//! a load of a mutable binding must survive side effects in the right operand.
//! The resulting block is for the Rust interpreter, without native VM metadata.

use crate::bytecode::{
    FIRST_CONSTANT_REGISTER, OPCODES,
    Value::{self, Register, Unsigned},
};
use crate::emitter::{Bytecode, EmitError, Emitter, Label};
use crate::interpreter::{self, Frame};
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
    code: Bytecode,
    constants: Vec<Word>,
    locals: usize,
    calls: HashMap<usize, (i32, Builtin)>,
}

impl Script {
    pub fn bytecode(&self) -> &Bytecode {
        &self.code
    }
    pub fn execute(&self, budget: usize) -> std::result::Result<Word, interpreter::Error> {
        self.execute_with_output(budget, |_| {})
    }

    /// Run with a host print callback. Each invocation receives the evaluated arguments.
    pub fn execute_with_output(
        &self,
        budget: usize,
        mut print: impl FnMut(&[Word]),
    ) -> std::result::Result<Word, interpreter::Error> {
        let mut locals = vec![Word::EMPTY; self.locals];
        Frame {
            locals: &mut locals,
            arguments: &[],
            constants: &self.constants,
            jumps: &self.code.out_of_line,
        }
        .execute_with_calls(&self.code.bytes, budget, |pc, reg, args| {
            let &(callee, builtin) = self.calls.get(&pc)?;
            if reg != callee {
                return None;
            }
            Some(builtin.apply(args, &mut print))
        })
    }
}

#[derive(Clone, Copy)]
enum Builtin {
    Print,
    Abs,
    Round,
    Floor,
    Ceil,
    Trunc,
    Sqrt,
    Sign,
    Max,
    Min,
    Imul,
    Clz32,
}

impl Builtin {
    fn apply(self, args: &[Word], print: &mut impl FnMut(&[Word])) -> Word {
        use crate::{interpreter::number, numeric};
        let mut numbers = args.iter().copied().map(number);
        if matches!(self, Self::Print) {
            print(args);
            return Word::UNDEFINED;
        }
        if matches!(self, Self::Max) {
            return Word::from_number_purified(numbers.fold(f64::NEG_INFINITY, numeric::max));
        }
        if matches!(self, Self::Min) {
            return Word::from_number_purified(numbers.fold(f64::INFINITY, numeric::min));
        }
        let x = numbers.next().unwrap_or(f64::NAN);
        Word::from_number_purified(match self {
            Self::Abs => x.abs(),
            Self::Round => numeric::round(x),
            Self::Floor => x.floor(),
            Self::Ceil => x.ceil(),
            Self::Trunc => x.trunc(),
            Self::Sqrt => x.sqrt(),
            Self::Sign => numeric::sign(x),
            Self::Imul => numeric::to_int32(x)
                .wrapping_mul(numeric::to_int32(numbers.next().unwrap_or(f64::NAN)))
                as f64,
            Self::Clz32 => numeric::to_uint32(x).leading_zeros() as f64,
            _ => unreachable!(),
        })
    }
}

struct Compiler {
    out: Emitter,
    constants: Vec<Word>,
    locals: i32,
    calls: HashMap<usize, (i32, Builtin)>,
    scopes: Vec<HashMap<String, (i32, bool)>>,
    loops: Vec<(Label, Label)>,
    completion: i32,
}

fn opcode(name: &str) -> u8 {
    OPCODES
        .iter()
        .find(|op| op.name == name)
        .expect("opcode is part of the pinned schema")
        .id
}

pub fn compile(source: &[u16]) -> Result<Script> {
    let tree = parser::parse(source).map_err(Error::Parse)?;
    let mut c = Compiler {
        out: Emitter::new(),
        constants: vec![],
        locals: 1,
        calls: HashMap::new(),
        scopes: vec![HashMap::new()],
        loops: vec![],
        completion: -1,
    };
    c.emit("op_enter", &[])?;
    for &stmt in &tree.body {
        c.statement(&tree, stmt, 0)?
    }
    c.emit("op_ret", &[Register(c.completion)])?;
    Ok(Script {
        code: c.out.finish()?,
        constants: c.constants,
        locals: c.locals as usize,
        calls: c.calls,
    })
}

impl Compiler {
    fn local(&mut self) -> Result<i32> {
        self.locals = self.locals.checked_add(1).ok_or(Error::Limit)?;
        Ok(-self.locals)
    }

    fn constant(&mut self, value: Word) -> Result<i32> {
        let id = FIRST_CONSTANT_REGISTER
            .checked_add(i32::try_from(self.constants.len()).map_err(|_| Error::Limit)?)
            .ok_or(Error::Limit)?;
        self.constants.push(value);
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

    fn binding(&self, name: &str) -> Option<(i32, bool)> {
        self.scopes.iter().rev().find_map(|s| s.get(name).copied())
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
            Some((reg, true)) => Ok(reg),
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
            ExprKind::Number(n) => self.constant(Word::from_number_purified(*n)),
            ExprKind::Bool(b) => self.constant(Word::from_bool(*b)),
            ExprKind::Null => self.constant(Word::NULL),
            ExprKind::Identifier(name) => {
                if let Some((reg, _)) = self.binding(name) {
                    return self.snapshot(reg);
                }
                match name.as_str() {
                    "undefined" => self.constant(Word::UNDEFINED),
                    "NaN" => self.constant(Word::nan()),
                    "Infinity" => self.constant(Word::from_number_purified(f64::INFINITY)),
                    _ => Err(Error::Binding {
                        offset,
                        name: name.clone(),
                    }),
                }
            }
            ExprKind::Unary { op, argument } => {
                let src = self.expr(p, *argument, next)?;
                let dst = self.local()?;
                let args = [Register(dst), Register(src), Unsigned(0), Unsigned(0x7e)];
                match op {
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
                let dst = self.target(p, *target)?;
                let result = if *op == AssignOp::Assign {
                    self.expr(p, *value, next)?
                } else {
                    let binary = match op {
                        AssignOp::Add => BinaryOp::Add,
                        AssignOp::Sub => BinaryOp::Sub,
                        AssignOp::Mul => BinaryOp::Mul,
                        AssignOp::Div => BinaryOp::Div,
                        AssignOp::Rem => BinaryOp::Rem,
                        AssignOp::BitAnd => BinaryOp::BitAnd,
                        AssignOp::BitXor => BinaryOp::BitXor,
                        AssignOp::BitOr => BinaryOp::BitOr,
                        AssignOp::Shl => BinaryOp::Shl,
                        AssignOp::Shr => BinaryOp::Shr,
                        AssignOp::UShr => BinaryOp::UShr,
                        _ => {
                            return Err(Error::Unsupported {
                                offset,
                                feature: "compound assignment",
                            });
                        }
                    };
                    let left = self.snapshot(dst)?;
                    let right = self.expr(p, *value, next)?;
                    self.binary(binary, left, right, offset)?
                };
                self.mov(dst, result)?;
                Ok(result)
            }
            ExprKind::Call { callee, arguments } => {
                let unsupported = || Error::Unsupported {
                    offset,
                    feature: "call target",
                };
                let builtin = match &p.expr(*callee).kind {
                    ExprKind::Identifier(name)
                        if name == "print" && self.binding(name).is_none() =>
                    {
                        Builtin::Print
                    }
                    ExprKind::Member {
                        object,
                        property: parser::Property::Named(key),
                    } if matches!(&p.expr(*object).kind,ExprKind::Identifier(name) if name=="Math" && self.binding(name).is_none()) => {
                        match key.as_str() {
                            "abs" => Builtin::Abs,
                            "round" => Builtin::Round,
                            "floor" => Builtin::Floor,
                            "ceil" => Builtin::Ceil,
                            "trunc" => Builtin::Trunc,
                            "sqrt" => Builtin::Sqrt,
                            "sign" => Builtin::Sign,
                            "max" => Builtin::Max,
                            "min" => Builtin::Min,
                            "imul" => Builtin::Imul,
                            "clz32" => Builtin::Clz32,
                            _ => return Err(unsupported()),
                        }
                    }
                    _ => return Err(unsupported()),
                };
                let mut inputs = Vec::new();
                for &arg in arguments {
                    inputs.push(self.expr(p, arg, next)?)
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
                        Unsigned(this.unsigned_abs() + 5),
                        Unsigned(0),
                    ],
                )?;
                self.calls.insert(site.offset(), (target, builtin));
                Ok(dst)
            }
            ExprKind::Update {
                op,
                argument,
                prefix,
            } => {
                let dst = self.target(p, *argument)?;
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
                if *prefix { self.snapshot(dst) } else { Ok(old) }
            }
            _ => Err(Error::Unsupported {
                offset,
                feature: "non-scalar expression",
            }),
        }
    }

    fn declaration(&mut self, p: &Program, decl: &Declaration, depth: u16) -> Result<()> {
        for b in &decl.bindings {
            let offset = b.span.start.offset;
            // Do not silently resolve a shadowed name against an outer
            // scope until the compiler emits temporal dead zone checks.
            if self.binding(&b.name).is_some()
                || matches!(b.name.as_str(), "undefined" | "NaN" | "Infinity")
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
            let dst = self.snapshot(val)?;
            let scope = if decl.kind == DeclKind::Var {
                0
            } else {
                self.scopes.len() - 1
            };
            self.scopes[scope].insert(b.name.clone(), (dst, decl.kind != DeclKind::Const));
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
            StmtKind::Empty => {}
            StmtKind::Expression(e) => {
                let value = self.expr(p, *e, next)?;
                self.mov(self.completion, value)?;
            }
            StmtKind::Declaration(decl) => self.declaration(p, decl, next)?,
            StmtKind::Block(body) => {
                self.scopes.push(HashMap::new());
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
                let undefined = self.constant(Word::UNDEFINED)?;
                self.mov(self.completion, undefined)?;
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
            StmtKind::While { body, .. } | StmtKind::For { body, .. } => {
                self.scopes.push(HashMap::new());
                let (test, update) = match &stmt.kind {
                    StmtKind::While { test, .. } => (Some(*test), None),
                    StmtKind::For {
                        init, test, update, ..
                    } => {
                        match init {
                            Some(ForInit::Expression(e)) => {
                                self.expr(p, *e, next)?;
                            }
                            Some(ForInit::Declaration(d)) => self.declaration(p, d, next)?,
                            None => {}
                        }
                        (*test, *update)
                    }
                    _ => unreachable!(),
                };
                let undefined = self.constant(Word::UNDEFINED)?;
                self.mov(self.completion, undefined)?;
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
                self.out.branch(opcode("op_jmp"), &[], start)?;
                self.out.bind(stop)?;
                self.scopes.pop();
            }
            _ => {
                return Err(Error::Unsupported {
                    offset,
                    feature: "function statement",
                });
            }
        }
        Ok(())
    }
}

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

    #[test]
    fn static_failures() {
        assert!(compile_str("let x = ;").is_err());
        assert!(compile_str("const x=1; x++").is_err());
        assert!(compile_str("unknown + 1").is_err());
        assert!(compile_str("({a:1})").is_err());
    }
}
