//! A script tree. Names are as in the source; case does not matter in Papyrus.

/// A source span, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Span {
    pub from: u32,
    pub to: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

impl Name {
    pub fn key(&self) -> String {
        self.text.to_ascii_lowercase()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TypeName {
    pub name: Name,
    pub array: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    pub name: Name,
    pub parent: Option<Name>,
    pub flags: Vec<Name>,
    pub doc: Option<Span>,
    pub imports: Vec<Name>,
    pub variables: Vec<Variable>,
    pub properties: Vec<Property>,
    /// Functions of the default state.
    pub functions: Vec<Function>,
    pub states: Vec<State>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variable {
    pub ty: TypeName,
    pub name: Name,
    pub value: Option<Expr>,
    pub flags: Vec<Name>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auto {
    /// Own `Get`/`Set`.
    No,
    Auto,
    ReadOnly,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub ty: TypeName,
    pub name: Name,
    pub value: Option<Expr>,
    pub auto: Auto,
    pub flags: Vec<Name>,
    pub doc: Option<Span>,
    pub get: Option<Function>,
    pub set: Option<Function>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub name: Name,
    pub auto: bool,
    pub functions: Vec<Function>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub ty: TypeName,
    pub name: Name,
    pub default: Option<Expr>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub name: Name,
    /// `None` means it returns nothing.
    pub ret: Option<TypeName>,
    pub params: Vec<Param>,
    pub event: bool,
    pub global: bool,
    pub native: bool,
    pub flags: Vec<Name>,
    pub doc: Option<Span>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub span: Span,
    pub kind: StmtKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    Local(Variable),
    /// Operator: `=`, `+=`…
    Assign { to: Expr, op: &'static str, value: Expr },
    Return(Option<Expr>),
    /// `If`/`ElseIf` branches (with the keyword's position) and `Else`.
    If { branches: Vec<(Expr, Vec<Stmt>, Span)>, other: Vec<Stmt> },
    While { cond: Expr, body: Vec<Stmt> },
    Expr(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub span: Span,
    pub kind: ExprKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Arg {
    /// `name = value`.
    pub name: Option<Name>,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    None,
    Bool(bool),
    Int(String),
    Float(String),
    Str,
    /// A variable, property, `Self`, `Parent` or a script name before a dot.
    Ident(Name),
    /// `object.name`; for an array, `Length`.
    Member(Box<Expr>, Name),
    /// `object.Name(…)`; without an object, `Name(…)`.
    Call(Option<Box<Expr>>, Name, Vec<Arg>),
    Index(Box<Expr>, Box<Expr>),
    New(Name, Box<Expr>),
    Cast(Box<Expr>, TypeName),
    Unary(&'static str, Box<Expr>),
    /// The last one is the operator's position.
    Binary(&'static str, Box<Expr>, Box<Expr>, Span),
    /// Position of a parse error.
    Bad,
}
