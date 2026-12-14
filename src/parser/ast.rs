// SPDX-License-Identifier: BSD-3-Clause
//! Owned, flat syntax arenas. IDs are indices local to one Program.
//! All spans are half-open UTF-16 source ranges.

pub use crate::lexer::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ExprId(pub usize);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StmtId(pub usize);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FunctionId(pub usize);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub body: Vec<StmtId>,
    pub labelled_statements: std::collections::HashSet<StmtId>,
    pub expressions: Vec<Expr>,
    /// Additional syntax for import calls. Plain imports require no entry.
    pub import_options: std::collections::HashMap<ExprId, ImportOptions>,
    pub statements: Vec<Stmt>,
    pub functions: Vec<Function>,
    /// Grouping preserves a writable reference but suppresses name
    /// inference for assignments and destructuring defaults.
    pub parenthesized_identifiers: std::collections::HashSet<ExprId>,
    /// Spans before grouping, for quoting only the failing operation.
    pub operation_spans: std::collections::HashMap<ExprId, (usize, usize)>,
    /// Complete parameter lists for functions with patterns, initializers or rest.
    /// Simple parameter lists stay in Function::params.
    pub parameter_patterns: std::collections::HashMap<FunctionId, Vec<BindingElement>>,
    /// Sloppy block declarations that copy into a var binding at their
    /// statement position, grouped by enclosing function (None for script).
    pub sloppy_hoists: std::collections::HashMap<Option<FunctionId>, Vec<FunctionId>>,
    pub strict: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportOptions {
    pub deferred: bool,
    pub options: Option<ExprId>,
}

impl Program {
    pub(crate) fn operation_span(&self, id: ExprId) -> (usize, usize) {
        self.operation_spans.get(&id).copied().unwrap_or_else(|| {
            let span = self.expr(id).span;
            (span.start.offset, span.end.offset)
        })
    }

    pub fn expr(&self, id: ExprId) -> &Expr {
        &self.expressions[id.0]
    }

    pub fn stmt(&self, id: StmtId) -> &Stmt {
        &self.statements[id.0]
    }

    pub fn function(&self, id: FunctionId) -> &Function {
        &self.functions[id.0]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub is_async: bool,
    pub is_generator: bool,
    pub name: Option<String>,
    /// Empty for non-simple lists. See Program::parameter_patterns.
    pub params: Vec<String>,
    pub body: Vec<StmtId>,
    pub strict: bool,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    /// UTF-16 position reported when evaluation of this operation throws.
    pub divot: usize,
    pub kind: ExprKind,
    pub span: Span,
}

/// One segment of a template. The span includes its opening and closing delimiters.
#[derive(Clone, Debug, PartialEq)]
pub struct TemplateChunk {
    pub raw: Vec<u16>,
    /// Absent only for an invalid escape in a tagged template.
    pub cooked: Option<Vec<u16>>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    Number(f64),
    BigInt {
        digits: String,
        radix: u8,
    },
    String(Vec<u16>),
    RegExp {
        pattern: Vec<u16>,
        flags: crate::regexp::Flags,
    },
    Template {
        /// Always one more chunk than substitutions, including empty segments.
        chunks: Vec<TemplateChunk>,
        substitutions: Vec<ExprId>,
    },
    TaggedTemplate {
        tag: ExprId,
        template: ExprId,
    },
    Bool(bool),
    Null,
    This,
    /// Base of a property access, or the callee of a derived constructor's super call.
    Super,
    NewTarget,
    ImportMeta,
    DynamicImport(ExprId),
    Class(Class),
    /// A private brand check, distinct from a normal binary `in`.
    PrivateIn {
        name: String,
        object: ExprId,
    },
    Identifier(String),
    /// An array element or call/constructor argument with a leading ellipsis.
    Spread(ExprId),
    /// None represents an elision.
    Array(Vec<Option<ExprId>>),
    /// Ordered literal data properties, including duplicate keys.
    Object(Vec<(Vec<u16>, ExprId)>),
    /// Used when at least one entry needs more than a static name and value.
    ObjectLiteral(Vec<ObjectProperty>),
    Function(FunctionId),
    Arrow {
        function: FunctionId,
        /// A concise body is stored as one implicit return in the function arena.
        expression_body: bool,
    },
    Yield {
        value: Option<ExprId>,
        delegate: bool,
    },
    Unary {
        op: UnaryOp,
        argument: ExprId,
    },
    Update {
        op: UpdateOp,
        argument: ExprId,
        prefix: bool,
    },
    /// Includes short-circuit And, Or and Nullish, and sequencing via Comma.
    Binary {
        op: BinaryOp,
        left: ExprId,
        right: ExprId,
    },
    Conditional {
        test: ExprId,
        consequent: ExprId,
        alternate: ExprId,
    },
    /// The target is always an Identifier or Member.
    Assignment {
        op: AssignOp,
        target: ExprId,
        value: ExprId,
    },
    /// Encloses the full sequence skipped by any optional step, including
    /// subsequent ordinary members and calls. Parentheses end the sequence.
    OptionalChain(ExprId),
    Member {
        optional: bool,
        object: ExprId,
        property: Property,
    },
    Construct {
        callee: ExprId,
        arguments: Vec<ExprId>,
    },
    Call {
        optional: bool,
        callee: ExprId,
        arguments: Vec<ExprId>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ObjectKey {
    Named(Vec<u16>),
    /// Points to a Number or BigInt literal, before conversion to a property name.
    Numeric(ExprId),
    Computed(ExprId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MethodKind {
    Ordinary,
    Getter,
    Setter,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ObjectProperty {
    Data {
        key: ObjectKey,
        value: ExprId,
    },
    /// Points to the identifier reference supplying both name and value.
    Shorthand(ExprId),
    Method {
        key: ObjectKey,
        kind: MethodKind,
        function: FunctionId,
    },
    /// The expression after the ellipsis.
    Spread(ExprId),
    /// A non-computed `__proto__: value` entry.
    Prototype(ExprId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Property {
    Named(String),
    Computed(ExprId),
    /// Includes the leading '#', as do private class keys and brand checks.
    Private(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Class {
    /// From the class keyword through the closing brace, excluding grouping.
    pub span: Span,
    /// Required on declarations, optional on expressions.
    pub name: Option<String>,
    pub extends: Option<ExprId>,
    /// Source order, omitting empty semicolons and implicit constructors.
    pub elements: Vec<ClassElement>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClassElement {
    pub is_static: bool,
    pub kind: ClassElementKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ClassKey {
    Public(ObjectKey),
    Private(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ClassElementKind {
    Constructor(FunctionId),
    Method {
        key: ClassKey,
        kind: MethodKind,
        function: FunctionId,
    },
    Field {
        key: ClassKey,
        initializer: Option<ExprId>,
    },
    StaticBlock(Vec<StmtId>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Await,
    Plus,
    Minus,
    Not,
    BitNot,
    Typeof,
    Void,
    Delete,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOp {
    Increment,
    Decrement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Comma,
    Or,
    And,
    Nullish,
    BitOr,
    BitXor,
    BitAnd,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    Instanceof,
    Shl,
    Shr,
    UShr,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Shl,
    Shr,
    UShr,
    BitAnd,
    BitOr,
    BitXor,
    And,
    Or,
    Nullish,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

/// One clause in source order. A missing test denotes the default clause.
#[derive(Clone, Debug, PartialEq)]
pub struct SwitchCase {
    pub test: Option<ExprId>,
    pub body: Vec<StmtId>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    Empty,
    Class(Class),
    Expression(ExprId),
    Declaration(Declaration),
    PatternDeclaration(PatternDeclaration),
    Function(FunctionId),
    Block(Vec<StmtId>),
    If {
        test: ExprId,
        consequent: StmtId,
        alternate: Option<StmtId>,
    },
    Switch {
        discriminant: ExprId,
        cases: Vec<SwitchCase>,
    },
    With {
        object: ExprId,
        body: StmtId,
    },
    While {
        test: ExprId,
        body: StmtId,
    },
    For {
        init: Option<ForInit>,
        test: Option<ExprId>,
        update: Option<ExprId>,
        body: StmtId,
    },
    ForIn {
        left: ForInit,
        right: ExprId,
        body: StmtId,
    },
    ForAwaitOf {
        left: ForInit,
        right: ExprId,
        body: StmtId,
    },
    ForOf {
        left: ForInit,
        right: ExprId,
        body: StmtId,
    },
    Break,
    Continue,
    LabelledBreak(usize),
    LoopJump {
        is_break: bool,
        skip: usize,
    },
    Throw(ExprId),
    Try {
        body: StmtId,
        handler: Option<(Option<Box<BindingElement>>, StmtId)>,
        finalizer: Option<StmtId>,
    },
    DoWhile {
        body: StmtId,
        test: ExprId,
    },
    Debugger,
    Return(Option<ExprId>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ForInit {
    Declaration(Declaration),
    PatternDeclaration(PatternDeclaration),
    Expression(ExprId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    pub kind: DeclKind,
    pub bindings: Vec<Binding>,
}

/// A declaration containing at least one pattern. All declarators, including
/// plain identifiers, are retained in evaluation order.
#[derive(Clone, Debug, PartialEq)]
pub struct PatternDeclaration {
    pub kind: DeclKind,
    pub bindings: Vec<BindingElement>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BindingElement {
    pub pattern: BindingPattern,
    /// Declarator initializer at the top level, default value elsewhere.
    pub init: Option<ExprId>,
    pub rest: bool,
    /// Includes a leading ellipsis and any initializer.
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BindingPattern {
    Identifier(String),
    /// None denotes an elision, not a trailing separator.
    Array(Vec<Option<BindingElement>>),
    Object(Vec<ObjectBinding>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ObjectBinding {
    /// Absent for shorthand and rest bindings, both of which bind a name.
    pub key: Option<ObjectKey>,
    pub value: BindingElement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclKind {
    Var,
    Let,
    Const,
    Using,
    AwaitUsing,
}

impl DeclKind {
    pub(crate) fn is_resource(self) -> bool {
        matches!(self, Self::Using | Self::AwaitUsing)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub name: String,
    pub init: Option<ExprId>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub span: Span,
    pub message: String,
}
