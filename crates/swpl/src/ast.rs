#[derive(Clone, Debug)]
pub struct Module {
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub enum Item {
    Import(ImportDecl),
    Function(Function),
    Class(Class),
    Statement(Stmt),
}

#[derive(Clone, Debug)]
pub struct ImportDecl {
    pub module: Vec<String>,
    pub names: Vec<(String, Option<String>)>,
    /// Alias used by `import package.module as alias`; None means the top-level package name.
    pub alias: Option<String>,
    /// Number of leading dots in a relative `from` import (`from .sub import x`
    /// has level 1, `from ..pkg import x` has level 2). Zero means absolute.
    pub level: u32,
}

#[derive(Clone, Debug)]
pub struct Decorator {
    /// Dotted decorator path, e.g. `property`, `staticmethod`, `text.setter`.
    pub name: String,
    pub args: Vec<Expr>,
}

#[derive(Clone, Debug)]
pub struct Parameter {
    pub name: String,
    pub ty: Option<TypeExpr>,
    /// Default value expression (`fn f(x: int = 3)`); filled at call sites
    /// that omit the argument (positional omission or missing kwarg).
    pub default: Option<Expr>,
    /// `*args`: collects excess positional arguments into a
    /// `List<ty>` (the annotation names the element type).
    pub is_vararg: bool,
    /// `**kwargs`: collects excess keyword arguments into a
    /// `Map<str, ty>` (the annotation names the value type).
    pub is_kwargs: bool,
    /// Keyword-only parameter (declared after `*args` or a bare `*`).
    pub is_kwonly: bool,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub type_params: Vec<String>,
    pub params: Vec<Parameter>,
    pub return_type: Option<TypeExpr>,
    pub body: Vec<Stmt>,
    /// `async fn`: calling it creates a coroutine; `await` drives it.
    pub is_async: bool,
    /// `@staticmethod` / `static fn`: no receiver; callable via class or instance.
    pub is_static: bool,
    /// `@classmethod`: like static, but a leading `cls` parameter is dropped
    /// (the class is implicit; `cls.X` still resolves to class statics).
    pub is_classmethod: bool,
    /// `@property` getter: accessed as `obj.name`, not `obj.name()`.
    pub is_property: bool,
    /// `@name.setter`: companion setter for the property `name`.
    pub is_property_setter: bool,
    /// `@abstractmethod`: subclasses must override; the class itself is abstract.
    pub is_abstract: bool,
    /// `extern fn`: no SWPL body; the call binds to a native C symbol.
    /// `extern_lib` is the link library (`link "sqlite3"`), `extern_name`
    /// overrides the C symbol (`as "c_name"`), defaulting to `name`.
    pub is_extern: bool,
    pub extern_lib: Option<String>,
    pub extern_name: Option<String>,
    /// Remaining user decorators (built-ins are consumed into the flags above).
    pub decorators: Vec<Decorator>,
}

#[derive(Clone, Debug)]
pub struct Class {
    pub name: String,
    pub type_params: Vec<String>,
    pub base: Option<TypeExpr>,
    pub members: Vec<ClassMember>,
    pub decorators: Vec<Decorator>,
}

#[derive(Clone, Debug)]
pub enum ClassMember {
    Field(VarDecl),
    Method(Function),
}

#[derive(Clone, Debug)]
pub enum TypeExpr {
    Named(String),
    Generic(String, Vec<TypeExpr>),
    Optional(Box<TypeExpr>),
}

#[derive(Clone, Debug)]
pub struct VarDecl {
    pub mutable: bool,
    pub name: String,
    pub ty: Option<TypeExpr>,
    pub value: Option<Expr>,
    /// `static var` class member: one shared slot per class, not per instance.
    pub is_static: bool,
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Var(VarDecl),
    Expr(Expr),
    Return(Option<Expr>),
    If {
        condition: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
    },
    While {
        condition: Expr,
        body: Vec<Stmt>,
    },
    For {
        name: String,
        iterable: Expr,
        body: Vec<Stmt>,
    },
    Break,
    Continue,
    Block(Vec<Stmt>),
    Try {
        body: Vec<Stmt>,
        handlers: Vec<ExceptHandler>,
        else_body: Vec<Stmt>,
        finally_body: Vec<Stmt>,
    },
    Raise(Option<Expr>),
}

#[derive(Clone, Debug)]
pub struct ExceptHandler {
    pub ty: Option<TypeExpr>,
    pub name: Option<String>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub enum Literal {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    None,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Literal(Literal),
    Name(String),
    List(Vec<Expr>),
    /// Tuple literal `(a, b)`: typed and lowered exactly like a list
    /// (SWPL has no tuple type) but the resulting list is flagged
    /// `is_tuple` in the runtime so printers render `(a, b)`.
    Tuple(Vec<Expr>),
    Map(Vec<(Expr, Expr)>),
    Unary {
        op: String,
        expr: Box<Expr>,
    },
    Binary {
        left: Box<Expr>,
        op: String,
        right: Box<Expr>,
    },
    Assign {
        target: Box<Expr>,
        op: String,
        value: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
        /// Keyword arguments in source order (`f(timeout=5)`).
        kwargs: Vec<(String, Expr)>,
        /// Explicit type arguments (`Box<int>(42)`, `id<int>(42)`);
        /// empty for ordinary calls. The parser only fills this when a
        /// `<...>` immediately followed by `(` parses as type arguments.
        type_args: Vec<TypeExpr>,
    },
    Member {
        object: Box<Expr>,
        name: String,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
    },
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
        inclusive: bool,
    },
    Await(Box<Expr>),
    /// Python conditional expression: `then_expr if condition else else_expr`.
    Ternary {
        then_expr: Box<Expr>,
        condition: Box<Expr>,
        else_expr: Box<Expr>,
    },
    /// Python chained comparison: `a < b < c` evaluated once per operand
    /// with full short-circuit semantics (middle operands evaluated at
    /// most once). Lowered to explicit control flow in typed HIR/codegen.
    ChainCompare {
        operands: Vec<Expr>,
        ops: Vec<String>,
    },
}

/// Short human description of a statement for diagnostics, naming the
/// subject (assignment target, callee) when there is one. The quoted name
/// doubles as the search key that lets the diagnostic renderer underline
/// the offending source line, so keep it in single quotes.
pub fn describe_stmt(s: &Stmt) -> String {
    match s {
        Stmt::Var(v) => format!("declaration of '{}'", v.name),
        Stmt::Expr(Expr::Assign { target, .. }) => match target.as_ref() {
            Expr::Name(n) => format!("assignment to '{n}'"),
            Expr::Member { name, .. } => format!("assignment to field '{name}'"),
            Expr::Index { .. } => "indexed assignment".to_string(),
            _ => "assignment".to_string(),
        },
        Stmt::Expr(Expr::Call { callee, .. }) => match callee.as_ref() {
            Expr::Name(n) => format!("call to '{n}'"),
            Expr::Member { name, .. } => format!("call to method '{name}'"),
            _ => "call expression".to_string(),
        },
        Stmt::Expr(Expr::Name(n)) => format!("read of '{n}'"),
        Stmt::Expr(_) => "expression statement".to_string(),
        Stmt::Return(_) => "return statement".to_string(),
        Stmt::If { .. } => "if statement".to_string(),
        Stmt::While { .. } => "while statement".to_string(),
        Stmt::For { name, .. } => format!("for statement over '{name}'"),
        Stmt::Break => "break statement".to_string(),
        Stmt::Continue => "continue statement".to_string(),
        Stmt::Block(_) => "block statement".to_string(),
        Stmt::Try { .. } => "try statement".to_string(),
        Stmt::Raise(_) => "raise statement".to_string(),
    }
}
