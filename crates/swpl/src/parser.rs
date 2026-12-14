use crate::{
    ast::*,
    diagnostic::Diagnostic,
    lexer::Lexer,
    token::{FStrPart, Token, TokenKind as K},
};

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    with_counter: usize,
    /// Synthetic top-level functions produced by lambda / fn-expression /
    /// nested-fn / comprehension lifting; appended to the module items by
    /// `parse_module` so semantic checking and typed-HIR lowering see them
    /// as ordinary module functions.
    lifted: Vec<Function>,
    /// Capture names per lifted function name (parallel to `lifted`), in
    /// environment-index order; the first parameter of every lifted
    /// function is the capture environment `List<any>`.
    lift_captures: std::collections::HashMap<String, Vec<String>>,
    /// Lexical scopes of local names currently being parsed (function
    /// parameters, `var`/`let` declarations, loop targets). Used only to
    /// compute closure captures: a name is captured iff it is free in the
    /// lambda/nested body and present in one of these scopes. Module-level
    /// names (globals, functions, classes, imports) are never in scope
    /// sets, so lifted bodies keep referring to them directly.
    scopes: Vec<std::collections::HashSet<String>>,
    /// Token mutations made by `eat_gt` (Shr -> Gt splits) while a
    /// speculative parse is in flight, so a failed speculation can be
    /// rolled back token-for-token.
    gt_mutation_log: Vec<(usize, Token)>,
    speculative_gt: bool,
    /// Nesting depth of the generic type currently being parsed
    /// (0 = outside any `<...>`). Used by `eat_gt`/`parse_type` to
    /// split merged tokens (`>=`, outermost `>>=`) correctly.
    generic_depth: usize,
}
/// One `match` arm pattern alternative (see `parse_match_stmt`).
#[derive(Clone)]
enum MatchPat {
    Test(Expr),
    Wildcard,
    Bind(String),
    Seq(Vec<String>),
}
/// One clause of a comprehension (`for` target/iterable or `if` filter).
enum CompClause {
    For(Vec<String>, Expr),
    If(Expr),
}
#[derive(Clone, Copy, PartialEq)]
enum CompKind {
    List,
    Set,
    Dict,
}
/// One assignment target in a tuple assignment (`a, obj.x = ...`):
/// a leaf target expression, or a parenthesized/bare group of targets
/// unpacked element-wise from one source value.
#[derive(Clone)]
enum AssignTarget {
    One(Expr),
    Many(Vec<AssignTarget>),
    Starred(Box<AssignTarget>),
}

#[allow(clippy::result_large_err)]
impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            pos: 0,
            with_counter: 0,
            lifted: Vec::new(),
            lift_captures: std::collections::HashMap::new(),
            scopes: Vec::new(),
            gt_mutation_log: Vec::new(),
            speculative_gt: false,
            generic_depth: 0,
        }
    }
    fn current(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }
    fn kind(&self) -> &K {
        &self.current().kind
    }
    fn advance(&mut self) -> Token {
        let t = self.current().clone();
        if !matches!(t.kind, K::Eof) {
            self.pos += 1;
        }
        t
    }
    fn check(&self, k: &K) -> bool {
        std::mem::discriminant(self.kind()) == std::mem::discriminant(k)
    }
    fn eat(&mut self, k: &K) -> bool {
        if self.check(k) {
            self.advance();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, k: &K, msg: &str) -> Result<Token, Diagnostic> {
        if self.check(k) {
            Ok(self.advance())
        } else {
            Err(Diagnostic::at(
                msg,
                self.current().line,
                self.current().column,
            ))
        }
    }
    /// Human-readable token description for diagnostics ("'}'", "identifier
    /// 'foo'", "end of file") instead of raw Debug names like `RBrace`.
    fn describe_kind(k: &K) -> String {
        match k {
            K::Ident(s) => format!("identifier '{s}'"),
            K::Int(_) => "integer literal".into(),
            K::Float(_) => "float literal".into(),
            K::Str(_) => "string literal".into(),
            K::FStr(_) => "f-string literal".into(),
            K::Eof => "end of file".into(),
            K::Fn => "'fn'".into(),
            K::Lambda => "'lambda'".into(),
            K::Class => "'class'".into(),
            K::Let => "'let'".into(),
            K::Var => "'var'".into(),
            K::If => "'if'".into(),
            K::Else => "'else'".into(),
            K::While => "'while'".into(),
            K::For => "'for'".into(),
            K::In => "'in'".into(),
            K::Return => "'return'".into(),
            K::Break => "'break'".into(),
            K::Continue => "'continue'".into(),
            K::Try => "'try'".into(),
            K::Except => "'except'".into(),
            K::Finally => "'finally'".into(),
            K::Raise => "'raise'".into(),
            K::True => "'true'".into(),
            K::False => "'false'".into(),
            K::None => "'none'".into(),
            K::And => "'and'".into(),
            K::Or => "'or'".into(),
            K::Not => "'not'".into(),
            K::Import => "'import'".into(),
            K::From => "'from'".into(),
            K::As => "'as'".into(),
            K::With => "'with'".into(),
            K::Extern => "'extern'".into(),
            K::Async => "'async'".into(),
            K::Await => "'await'".into(),
            K::Static => "'static'".into(),
            K::LParen => "'('".into(),
            K::RParen => "')'".into(),
            K::LBrace => "'{'".into(),
            K::RBrace => "'}'".into(),
            K::LBracket => "'['".into(),
            K::RBracket => "']'".into(),
            K::Comma => "','".into(),
            K::Dot => "'.'".into(),
            K::Colon => "':'".into(),
            K::Semicolon => "';'".into(),
            K::Arrow => "'->'".into(),
            K::FatArrow => "'=>'".into(),
            K::At => "'@'".into(),
            K::Question => "'?'".into(),
            K::Plus => "'+'".into(),
            K::Minus => "'-'".into(),
            K::Star => "'*'".into(),
            K::Slash => "'/'".into(),
            K::FloorSlash => "'//'".into(),
            K::Percent => "'%'".into(),
            K::Power => "'**'".into(),
            K::Eq => "'='".into(),
            K::EqEq => "'=='".into(),
            K::NotEq => "'!='".into(),
            K::Lt => "'<'".into(),
            K::Lte => "'<='".into(),
            K::Gt => "'>'".into(),
            K::Gte => "'>='".into(),
            K::PlusEq => "'+='".into(),
            K::MinusEq => "'-='".into(),
            K::StarEq => "'*='".into(),
            K::StarStarEq => "'**='".into(),
            K::SlashEq => "'/='".into(),
            K::PercentEq => "'%='".into(),
            K::Amp => "'&'".into(),
            K::Pipe => "'|'".into(),
            K::Caret => "'^'".into(),
            K::Tilde => "'~'".into(),
            K::Shl => "'<<'".into(),
            K::Shr => "'>>'".into(),
            K::AmpAmp => "'&&'".into(),
            K::PipePipe => "'||'".into(),
            K::Bang => "'!'".into(),
            K::DotDot => "'..'".into(),
            K::DotDotEq => "'..='".into(),
            K::ColonEq => "':='".into(),
        }
    }
    /// Whether the current token can begin an expression (mirrors the
    /// `prefix()` starter set). Used to anchor "missing expression"
    /// errors at the construct that needs the expression instead of at
    /// a later token on a following line.
    fn starts_expression(&self) -> bool {
        matches!(
            self.kind(),
            K::Int(_)
                | K::Float(_)
                | K::Str(_)
                | K::FStr(_)
                | K::True
                | K::False
                | K::None
                | K::Ident(_)
                | K::Await
                | K::Minus
                | K::Plus
                | K::Bang
                | K::Not
                | K::Tilde
                | K::LParen
                | K::LBracket
                | K::LBrace
                | K::Fn
                | K::Lambda
                | K::Async
        )
    }
    /// Build a "missing expression" diagnostic anchored at
    /// (`anchor_line`, `anchor_col`) — typically the `=`/`return`/operator
    /// token — naming what the current token was found instead.
    fn anchored_missing(
        &self,
        anchor_line: usize,
        anchor_col: usize,
        message: String,
        help: &str,
    ) -> Diagnostic {
        let found = self.current();
        let mut d = Diagnostic::at(message, anchor_line, anchor_col).with_help(help.to_string());
        d.span_len = 1;
        if found.line != anchor_line {
            d.notes.push(format!(
                "found {} on line {} instead",
                Self::describe_kind(&found.kind),
                found.line
            ));
        } else {
            d.notes.push(format!(
                "found {} instead",
                Self::describe_kind(&found.kind)
            ));
        }
        d
    }
    /// Parse an expression that must follow `anchor`; when the next
    /// token cannot start an expression, the error points at the
    /// anchor (the construct missing its expression), not at the
    /// unrelated token that happens to come next.
    fn expression_after(
        &mut self,
        anchor_line: usize,
        anchor_col: usize,
        message: String,
        help: &str,
    ) -> Result<Expr, Diagnostic> {
        if self.starts_expression() {
            self.expression(0)
        } else {
            Err(self.anchored_missing(anchor_line, anchor_col, message, help))
        }
    }
    /// Parse a comma-separated expression list in a bare-tuple position
    /// (assignment/declaration RHS, `return`, for-iterable): `1, x`
    /// means the tuple `(1, x)` exactly like the parenthesized form.
    /// A trailing comma (`1,`) yields a one-element list. Commas inside
    /// nested calls/literals are consumed by those parsers, not here.
    fn expression_list_after(
        &mut self,
        anchor_line: usize,
        anchor_col: usize,
        message: String,
        help: &str,
    ) -> Result<Vec<Expr>, Diagnostic> {
        let mut xs = vec![self.expression_after(anchor_line, anchor_col, message, help)?];
        while self.eat(&K::Comma) {
            if !self.starts_expression() {
                break;
            }
            xs.push(self.expression(0)?);
        }
        Ok(xs)
    }
    /// `1` stays `1`; `1, 2` becomes the tuple `(1, 2)`; `1,` becomes `(1,)`.
    fn tuple_or_single(xs: Vec<Expr>) -> Expr {
        if xs.len() == 1 {
            xs.into_iter().next().unwrap()
        } else {
            Expr::Tuple(xs)
        }
    }
    fn ident(&mut self) -> Result<String, Diagnostic> {
        let token = self.advance();
        match token.kind {
            K::Ident(s) => Ok(s),
            _ => Err(Diagnostic::at(
                "expected identifier",
                token.line,
                token.column,
            )),
        }
    }
    fn terminator(&mut self) {
        self.eat(&K::Semicolon);
    }
    fn push_scope(&mut self, names: impl IntoIterator<Item = String>) {
        self.scopes.push(names.into_iter().collect());
    }
    fn pop_scope(&mut self) {
        self.scopes.pop();
    }
    fn declare_name(&mut self, name: &str) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string());
        }
    }
    fn in_local_scope(&self, name: &str) -> bool {
        self.scopes.iter().any(|scope| scope.contains(name))
    }

    pub fn parse_module(mut self) -> Result<Module, Vec<Diagnostic>> {
        let mut items = Vec::new();
        while !self.check(&K::Eof) {
            if self.check(&K::Import) || self.check(&K::From) {
                // `import a, b.c as ab` yields one ImportDecl per entry.
                match self.parse_import() {
                    Ok(decls) => items.extend(decls.into_iter().map(Item::Import)),
                    Err(e) => return Err(vec![e]),
                }
                continue;
            }
            let result: Result<Vec<Item>, Diagnostic> = if self.check(&K::Extern) {
                self.parse_extern_decl().map(|i| vec![i])
            } else if self.check(&K::At)
                || self.check(&K::Async)
                || self.check(&K::Fn)
                || self.check(&K::Class)
            {
                self.parse_decorated_item().map(|i| vec![i])
            } else {
                self.parse_stmt_multi()
                    .map(|ss| ss.into_iter().map(Item::Statement).collect())
            };
            match result {
                Ok(new_items) => items.extend(new_items),
                Err(e) => return Err(vec![e]),
            }
        }
        // Lifted lambda / nested-fn / comprehension bodies are ordinary
        // top-level functions from here on (semantic checks, typed-HIR
        // lowering, and codegen all treat them like user functions).
        items.extend(self.lifted.into_iter().map(Item::Function));
        Ok(Module { items })
    }

    /// Parse `@name` / `@name(args)` / `@name.attr` prefixes.
    fn parse_decorators(&mut self) -> Result<Vec<Decorator>, Diagnostic> {
        let mut out = Vec::new();
        while self.eat(&K::At) {
            let mut name = self.ident()?;
            while self.eat(&K::Dot) {
                name.push('.');
                name.push_str(&self.ident()?);
            }
            let mut args = Vec::new();
            if self.eat(&K::LParen) {
                if !self.check(&K::RParen) {
                    loop {
                        args.push(self.expression(0)?);
                        if !self.eat(&K::Comma) {
                            break;
                        }
                    }
                }
                self.expect(&K::RParen, "expected ')' after decorator arguments")?;
            }
            out.push(Decorator { name, args });
        }
        Ok(out)
    }

    /// Fold built-in decorators into flags; return the remaining user decorators.
    fn apply_function_decorators(f: &mut Function, decorators: Vec<Decorator>) -> Vec<Decorator> {
        let mut user = Vec::new();
        for d in decorators {
            match d.name.as_str() {
                "property" => f.is_property = true,
                "staticmethod" => f.is_static = true,
                "classmethod" => f.is_classmethod = true,
                "abstractmethod" => f.is_abstract = true,
                _ if d.name.ends_with(".setter") => {
                    f.is_property_setter = true;
                    // The decorated method keeps its own name as the property
                    // name (`@text.setter fn text(...)`); a helper spelling
                    // `@text.setter fn set_text(...)` adopts the property name
                    // only when the body uses the setter convention (name is
                    // kept as-is otherwise we would lose the method). Python
                    // semantics: the function name becomes the property name.
                    let prop = d.name.trim_end_matches(".setter");
                    if !prop.is_empty() {
                        f.name = prop.to_string();
                    }
                }
                _ if d.name.ends_with(".getter") => {
                    f.is_property = true;
                    let prop = d.name.trim_end_matches(".getter");
                    if !prop.is_empty() {
                        f.name = prop.to_string();
                    }
                }
                _ => user.push(d),
            }
        }
        user
    }

    fn parse_decorated_item(&mut self) -> Result<Item, Diagnostic> {
        let decorators = self.parse_decorators()?;
        if self.eat(&K::Class) {
            let mut class = self.parse_class()?;
            class.decorators = decorators;
            return Ok(Item::Class(class));
        }
        let is_async = if self.check(&K::Async) {
            self.advance();
            true
        } else {
            false
        };
        self.expect(
            &K::Fn,
            "expected 'fn', 'async fn', or 'class' after decorators",
        )?;
        let mut f = self.parse_function(is_async)?;
        f.decorators = Self::apply_function_decorators(&mut f, decorators);
        Ok(Item::Function(f))
    }

    fn string_literal(&mut self, what: &str) -> Result<String, Diagnostic> {
        let token = self.advance();
        match token.kind {
            K::Str(s) => Ok(s),
            _ => Err(Diagnostic::at(
                format!("expected string literal for {what}"),
                token.line,
                token.column,
            )),
        }
    }

    /// `extern fn name(p: ty, ...) [-> ty] [link "lib"] [as "c_name"]`
    /// Generic FFI declaration: no body is parsed (or allowed); semantic
    /// analysis validates the scalar signature and codegen emits a C
    /// wrapper. `link`/`as` are contextual identifiers, not keywords.
    fn parse_extern_decl(&mut self) -> Result<Item, Diagnostic> {
        self.advance(); // `extern`
        self.expect(&K::Fn, "expected 'fn' after 'extern'")?;
        let name = self.ident()?;
        self.expect(&K::LParen, "expected '(' after extern function name")?;
        let mut params = Vec::new();
        if !self.check(&K::RParen) {
            loop {
                let (is_vararg, is_kwargs) = self.parse_param_stars()?;
                let pname = self.ident()?;
                let ty = if self.eat(&K::Colon) {
                    Some(self.parse_type()?)
                } else {
                    None
                };
                if self.check(&K::Eq) {
                    return Err(Diagnostic::at(
                        "extern parameters cannot have default values",
                        self.current().line,
                        self.current().column,
                    ));
                }
                params.push(Parameter {
                    name: pname,
                    ty,
                    default: None,
                    is_vararg,
                    is_kwargs,
                    is_kwonly: false,
                });
                if !self.eat(&K::Comma) {
                    break;
                }
            }
        }
        self.expect(&K::RParen, "expected ')' after extern parameters")?;
        let return_type = if self.eat(&K::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        let mut extern_lib = None;
        let mut extern_name = None;
        loop {
            if matches!(self.kind(), K::Ident(s) if s.as_str() == "link") {
                self.advance();
                extern_lib = Some(self.string_literal("extern link library")?);
            } else if self.eat(&K::As) {
                extern_name = Some(self.string_literal("extern C symbol name")?);
            } else {
                break;
            }
        }
        self.terminator();
        Ok(Item::Function(Function {
            name,
            type_params: Vec::new(),
            params,
            return_type,
            body: Vec::new(),
            is_async: false,
            is_static: false,
            is_classmethod: false,
            is_property: false,
            is_property_setter: false,
            is_abstract: false,
            is_extern: true,
            extern_lib,
            extern_name,
            decorators: Vec::new(),
        }))
    }

    fn parse_import(&mut self) -> Result<Vec<ImportDecl>, Diagnostic> {
        if self.eat(&K::Import) {
            let mut decls = Vec::new();
            loop {
                let mut level: u32 = 0;
                loop {
                    if self.eat(&K::DotDot) {
                        level += 2;
                    } else if self.eat(&K::Dot) {
                        level += 1;
                    } else {
                        break;
                    }
                }
                let module = self.parse_path()?;
                let alias = if self.eat(&K::As) {
                    Some(self.ident()?)
                } else {
                    None
                };
                decls.push(ImportDecl {
                    module,
                    names: vec![],
                    alias,
                    level,
                });
                if !self.eat(&K::Comma) {
                    break;
                }
            }
            self.terminator();
            Ok(decls)
        } else {
            self.expect(&K::From, "expected 'from'")?;
            let mut level: u32 = 0;
            loop {
                if self.eat(&K::DotDot) {
                    level += 2;
                } else if self.eat(&K::Dot) {
                    level += 1;
                } else {
                    break;
                }
            }
            let module = if level > 0 && self.check(&K::Import) {
                Vec::new()
            } else {
                self.parse_path()?
            };
            self.expect(&K::Import, "expected 'import'")?;
            let parenthesized = self.eat(&K::LParen);
            let mut names = Vec::new();
            loop {
                if self.eat(&K::Star) {
                    names.push(("*".to_string(), None));
                } else {
                    let n = self.ident()?;
                    let alias = if self.eat(&K::As) {
                        Some(self.ident()?)
                    } else {
                        None
                    };
                    names.push((n, alias));
                }
                if !self.eat(&K::Comma) {
                    break;
                }
                if parenthesized && self.check(&K::RParen) {
                    break;
                }
            }
            if parenthesized {
                self.expect(&K::RParen, "expected ')' after imported names")?;
            }
            self.terminator();
            Ok(vec![ImportDecl {
                module,
                names,
                alias: None,
                level,
            }])
        }
    }
    fn parse_path(&mut self) -> Result<Vec<String>, Diagnostic> {
        let mut p = vec![self.ident()?];
        while self.eat(&K::Dot) {
            p.push(self.ident()?);
        }
        Ok(p)
    }
    /// Consume a leading `*`/`**` parameter marker (`*args`, `**kwargs`).
    /// Returns `(is_vararg, is_kwargs)`.
    fn parse_param_stars(&mut self) -> Result<(bool, bool), Diagnostic> {
        if self.eat(&K::Power) {
            return Ok((false, true));
        }
        if self.eat(&K::Star) {
            if self.eat(&K::Star) {
                return Ok((false, true));
            }
            return Ok((true, false));
        }
        Ok((false, false))
    }

    fn parse_function(&mut self, is_async: bool) -> Result<Function, Diagnostic> {
        let name = self.ident()?;
        let type_params = self.parse_type_params()?;
        self.expect(&K::LParen, "expected '(' after function name")?;
        let mut params = Vec::new();
        let mut kwonly = false;
        if !self.check(&K::RParen) {
            loop {
                // Bare `*` separator: following parameters are keyword-only.
                if self.check(&K::Star)
                    && matches!(
                        self.tokens.get(self.pos + 1).map(|t| &t.kind),
                        Some(K::Comma) | Some(K::RParen)
                    )
                {
                    self.advance();
                    kwonly = true;
                    if !self.eat(&K::Comma) {
                        break;
                    }
                    continue;
                }
                let (is_vararg, is_kwargs) = self.parse_param_stars()?;
                if is_vararg {
                    kwonly = true;
                }
                let pname = self.ident()?;
                let ty = if self.eat(&K::Colon) {
                    Some(self.parse_type()?)
                } else {
                    None
                };
                let default = if self.eat(&K::Eq) {
                    Some(self.expression(0)?)
                } else {
                    None
                };
                params.push(Parameter {
                    name: pname,
                    ty,
                    default,
                    is_vararg,
                    is_kwargs,
                    is_kwonly: kwonly && !is_vararg && !is_kwargs,
                });
                if !self.eat(&K::Comma) {
                    break;
                }
            }
        }
        self.expect(&K::RParen, "expected ')' after parameters")?;
        let return_type = if self.eat(&K::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.push_scope(params.iter().map(|p| p.name.clone()));
        let body = self.parse_block()?;
        self.pop_scope();
        Ok(Function {
            name,
            type_params,
            params,
            return_type,
            body,
            is_async,
            is_static: false,
            is_classmethod: false,
            is_property: false,
            is_property_setter: false,
            is_abstract: false,
            is_extern: false,
            extern_lib: None,
            extern_name: None,
            decorators: Vec::new(),
        })
    }
    fn parse_class(&mut self) -> Result<Class, Diagnostic> {
        let name_tok = self.current().clone();
        let name = self.ident()?;
        if name == "Any" {
            let mut d = Diagnostic::at(
                "'Any' is reserved for the dynamic type (alias of 'any')",
                name_tok.line,
                name_tok.column,
            )
            .with_help("rename this class (for example to 'Anything')");
            d.span_len = 3;
            return Err(d);
        }
        let type_params = self.parse_type_params()?;
        let base = if self.eat(&K::LParen) {
            let t = self.parse_type()?;
            self.expect(&K::RParen, "expected ')' after base class")?;
            Some(t)
        } else {
            None
        };
        self.expect(&K::LBrace, "expected '{' after class declaration")?;
        let mut members = Vec::new();
        while !self.check(&K::RBrace) && !self.check(&K::Eof) {
            let decorators = self.parse_decorators()?;
            let is_static_kw = self.eat(&K::Static);
            if self.check(&K::Async) {
                self.advance();
                self.expect(&K::Fn, "expected 'fn' after 'async'")?;
                let mut f = self.parse_function(true)?;
                f.is_static |= is_static_kw;
                f.decorators = Self::apply_function_decorators(&mut f, decorators);
                members.push(ClassMember::Method(f));
            } else if self.eat(&K::Fn) {
                let mut f = self.parse_function(false)?;
                f.is_static |= is_static_kw;
                f.decorators = Self::apply_function_decorators(&mut f, decorators);
                members.push(ClassMember::Method(f));
            } else if self.eat(&K::Let) || self.eat(&K::Var) {
                let mutable = matches!(self.tokens[self.pos - 1].kind, K::Var);
                let name = self.ident()?;
                let ty = if self.eat(&K::Colon) {
                    Some(self.parse_type()?)
                } else {
                    None
                };
                let value = if self.check(&K::Eq) {
                    let eq = self.advance();
                    Some(self.expression_after(
                        eq.line,
                        eq.column,
                        format!("missing initializer for field '{name}'"),
                        "add an expression after '=' (for example a literal or a variable), or remove the initializer",
                    )?)
                } else {
                    None
                };
                self.terminator();
                members.push(ClassMember::Field(VarDecl {
                    mutable,
                    name,
                    ty,
                    value,
                    is_static: is_static_kw,
                }));
            } else if self.check(&K::Extern) {
                return Err(Diagnostic::at(
                    "extern fn is top-level only; declare it outside the class and wrap it in a method",
                    self.current().line,
                    self.current().column,
                ));
            } else {
                return Err(Diagnostic::at(
                    "expected class field or method",
                    self.current().line,
                    self.current().column,
                ));
            }
        }
        self.expect(&K::RBrace, "expected '}' after class body")?;
        Ok(Class {
            name,
            type_params,
            base,
            members,
            decorators: Vec::new(),
        })
    }
    fn parse_type_params(&mut self) -> Result<Vec<String>, Diagnostic> {
        // Generic declarations accept either spelling: `Box<T>` (legacy
        // SWPL) or `Box[T]` (Python-style).
        let close = if self.eat(&K::Lt) {
            K::Gt
        } else if self.eat(&K::LBracket) {
            K::RBracket
        } else {
            return Ok(Vec::new());
        };
        let first_tok = self.current().clone();
        let mut params = vec![self.ident()?];
        if params[0] == "Any" {
            let mut d = Diagnostic::at(
                "generic parameter 'Any' is reserved for the dynamic type (alias of 'any')",
                first_tok.line,
                first_tok.column,
            )
            .with_help("rename the type parameter (for example to 'T')");
            d.span_len = 3;
            return Err(d);
        }
        while self.eat(&K::Comma) {
            let tok = self.current().clone();
            let p = self.ident()?;
            if p == "Any" {
                let mut d = Diagnostic::at(
                    "generic parameter 'Any' is reserved for the dynamic type (alias of 'any')",
                    tok.line,
                    tok.column,
                )
                .with_help("rename the type parameter (for example to 'T')");
                d.span_len = 3;
                return Err(d);
            }
            params.push(p);
        }
        self.expect(
            &close,
            if close == K::Gt {
                "expected '>' after generic parameters"
            } else {
                "expected ']' after generic parameters"
            },
        )?;
        if params
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            != params.len()
        {
            return Err(Diagnostic::at(
                "duplicate generic parameter",
                self.current().line,
                self.current().column,
            ));
        }
        Ok(params)
    }

    /// Consume one `>` closing a generic type. The lexer merges `>>` into a
    /// single `Shr` token (right-shift in expressions), so inside nested
    /// generic types (`List<List<int>>`) the first `>` must split that token:
    /// consume one `>` and leave a `Gt` behind for the outer type.
    fn eat_gt(&mut self) -> bool {
        if self.eat(&K::Gt) {
            return true;
        }
        // `List<int>=value`: the lexer merges `>=` into one token, but
        // in type position it must split into `>` (closing the type)
        // plus `=` (the initializer). Mutate the token in place to
        // `=` and leave it for the caller to consume.
        if self.check(&K::Gte) {
            if self.speculative_gt {
                self.gt_mutation_log
                    .push((self.pos, self.tokens[self.pos].clone()));
            }
            let tok = &mut self.tokens[self.pos];
            tok.kind = K::Eq;
            tok.column += 1;
            return true;
        }
        if self.check(&K::Shr) {
            // Outermost single-level `List<int>>=value`: `>>=` lexes as
            // Shr + Eq. At depth 1 there is no outer type to claim the
            // second `>`, so split into Eq directly instead of leaving
            // a synthetic Gt behind.
            let outermost_eq = self.generic_depth <= 1
                && matches!(self.tokens.get(self.pos + 1).map(|t| &t.kind), Some(K::Eq));
            if self.speculative_gt {
                self.gt_mutation_log
                    .push((self.pos, self.tokens[self.pos].clone()));
            }
            let tok = &mut self.tokens[self.pos];
            if outermost_eq {
                tok.kind = K::Eq;
                tok.column += 1;
                self.pos += 1;
            } else {
                tok.kind = K::Gt;
                tok.column += 1;
            }
            return true;
        }
        false
    }

    /// Speculatively parse explicit call type arguments: `<T, ...>` only
    /// counts when a `(` follows the closing `>`, so ordinary comparisons
    /// (`a < b`, `a < b > c`) are untouched. On failure the token stream
    /// (including any `Shr`->`Gt` splits from `eat_gt`) is restored.
    fn try_parse_call_type_args(&mut self) -> Option<Vec<TypeExpr>> {
        if !self.check(&K::Lt) {
            return None;
        }
        let saved_pos = self.pos;
        let saved_log_len = self.gt_mutation_log.len();
        let saved_depth = self.generic_depth;
        self.speculative_gt = true;
        let attempt = (|| {
            self.advance(); // '<'
            let mut args = vec![self.parse_type().ok()?];
            while self.eat(&K::Comma) {
                args.push(self.parse_type().ok()?);
            }
            if !self.eat_gt() {
                return None;
            }
            if !self.check(&K::LParen) {
                return None;
            }
            Some(args)
        })();
        self.speculative_gt = false;
        match attempt {
            Some(args) => {
                self.gt_mutation_log.truncate(saved_log_len);
                Some(args)
            }
            None => {
                for (idx, tok) in self.gt_mutation_log.drain(saved_log_len..).rev() {
                    self.tokens[idx] = tok;
                }
                self.pos = saved_pos;
                self.generic_depth = saved_depth;
                None
            }
        }
    }

    fn same_type_expr(a: &TypeExpr, b: &TypeExpr) -> bool {
        match (a, b) {
            (TypeExpr::Named(x), TypeExpr::Named(y)) => x == y,
            (TypeExpr::Generic(x, xa), TypeExpr::Generic(y, ya)) => {
                x == y
                    && xa.len() == ya.len()
                    && xa
                        .iter()
                        .zip(ya.iter())
                        .all(|(p, q)| Self::same_type_expr(p, q))
            }
            (TypeExpr::Optional(x), TypeExpr::Optional(y)) => Self::same_type_expr(x, y),
            _ => false,
        }
    }
    /// Element type for a tuple type `(A, B, ...)`: SWPL tuples are
    /// flagged lists typed `List<join>`, so homogeneous components keep
    /// their type, int/float widen to float, and anything else is `any`.
    fn join_type_exprs(types: Vec<TypeExpr>) -> TypeExpr {
        let first = match types.first() {
            Some(t) => t.clone(),
            None => return TypeExpr::Named("any".to_string()),
        };
        if types.iter().all(|t| Self::same_type_expr(t, &first)) {
            return first;
        }
        let numeric = |t: &TypeExpr| match t {
            TypeExpr::Named(n) => matches!(n.as_str(), "int" | "float"),
            _ => false,
        };
        if types.iter().all(numeric) {
            let has_float = types
                .iter()
                .any(|t| matches!(t, TypeExpr::Named(n) if n == "float"));
            return TypeExpr::Named(if has_float { "float" } else { "int" }.to_string());
        }
        TypeExpr::Named("any".to_string())
    }

    fn parse_type(&mut self) -> Result<TypeExpr, Diagnostic> {
        // Parenthesized type `(T)` is just `T`; `(A, B)` / `(A,)` / `()`
        // is the tuple type: sugar for `List<join>` (the runtime tuple
        // representation), so `-> (int, str)` accepts `(1, "a")`.
        let mut ty = if self.eat(&K::LParen) {
            if self.eat(&K::RParen) {
                TypeExpr::Generic("List".to_string(), vec![TypeExpr::Named("any".to_string())])
            } else {
                let first = self.parse_type()?;
                if self.eat(&K::RParen) {
                    first
                } else {
                    let mut comps = vec![first];
                    while self.eat(&K::Comma) {
                        if self.check(&K::RParen) {
                            break;
                        }
                        comps.push(self.parse_type()?);
                    }
                    self.expect(&K::RParen, "expected ')' after tuple type")?;
                    TypeExpr::Generic("List".to_string(), vec![Self::join_type_exprs(comps)])
                }
            }
        } else {
            let mut name = self.ident()?;
            // Qualified type names (`mod.Class`, `pkg.sub.Class`): the linker
            // rewrites the dotted spelling to the flat class symbol per module.
            while self.eat(&K::Dot) {
                let segment = self.ident()?;
                name.push('.');
                name.push_str(&segment);
            }
            if self.eat(&K::Lt) {
                self.generic_depth += 1;
                let mut args = vec![self.parse_type()?];
                while self.eat(&K::Comma) {
                    args.push(self.parse_type()?);
                }
                let closed = self.eat_gt();
                self.generic_depth -= 1;
                if !closed {
                    self.expect(&K::Gt, "expected '>' after generic type")?;
                }
                // Outermost close followed by `>=` (`List<List<int>>>=v`):
                // split the leftover Gte into Eq for the caller.
                if self.generic_depth == 0 && self.check(&K::Gte) {
                    if self.speculative_gt {
                        self.gt_mutation_log
                            .push((self.pos, self.tokens[self.pos].clone()));
                    }
                    let tok = &mut self.tokens[self.pos];
                    tok.kind = K::Eq;
                    tok.column += 1;
                }
                TypeExpr::Generic(name, args)
            } else if self.eat(&K::LBracket) {
                // Python-style generic type: `list[int]`, `dict[str, int]`.
                // This is unambiguous here because parse_type only runs in
                // type position; it lowers to the same Generic AST node as
                // the legacy angle-bracket spelling.
                let mut args = vec![self.parse_type()?];
                while self.eat(&K::Comma) {
                    args.push(self.parse_type()?);
                }
                self.expect(&K::RBracket, "expected ']' after generic type")?;
                TypeExpr::Generic(name, args)
            } else {
                TypeExpr::Named(name)
            }
        };
        if self.eat(&K::Question) {
            ty = TypeExpr::Optional(Box::new(ty));
        }
        Ok(ty)
    }
    /// Collect name references (in first-use order, deduplicated) and
    /// locally bound names in a statement list, for closure capture
    /// analysis. Binding is deliberately conservative: any name bound
    /// anywhere in the body (declaration, loop target, handler name,
    /// walrus) counts as local, matching Python's function-scope rule.
    fn collect_refs_stmts(
        stmts: &[Stmt],
        refs: &mut Vec<String>,
        bound: &mut std::collections::HashSet<String>,
    ) {
        for stmt in stmts {
            match stmt {
                Stmt::Var(v) => {
                    bound.insert(v.name.clone());
                    if let Some(value) = &v.value {
                        Self::collect_refs_expr(value, refs, bound);
                    }
                }
                Stmt::Expr(e) => Self::collect_refs_expr(e, refs, bound),
                Stmt::Return(Some(e)) => Self::collect_refs_expr(e, refs, bound),
                Stmt::Return(None) => {}
                Stmt::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    Self::collect_refs_expr(condition, refs, bound);
                    Self::collect_refs_stmts(then_body, refs, bound);
                    Self::collect_refs_stmts(else_body, refs, bound);
                }
                Stmt::While { condition, body } => {
                    Self::collect_refs_expr(condition, refs, bound);
                    Self::collect_refs_stmts(body, refs, bound);
                }
                Stmt::For {
                    name,
                    iterable,
                    body,
                } => {
                    bound.insert(name.clone());
                    Self::collect_refs_expr(iterable, refs, bound);
                    Self::collect_refs_stmts(body, refs, bound);
                }
                Stmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                } => {
                    Self::collect_refs_stmts(body, refs, bound);
                    for handler in handlers {
                        if let Some(name) = &handler.name {
                            bound.insert(name.clone());
                        }
                        Self::collect_refs_stmts(&handler.body, refs, bound);
                    }
                    Self::collect_refs_stmts(else_body, refs, bound);
                    Self::collect_refs_stmts(finally_body, refs, bound);
                }
                Stmt::Raise(Some(e)) => Self::collect_refs_expr(e, refs, bound),
                Stmt::Raise(None) | Stmt::Break | Stmt::Continue => {}
                Stmt::Block(body) => Self::collect_refs_stmts(body, refs, bound),
            }
        }
    }
    fn collect_refs_expr(
        e: &Expr,
        refs: &mut Vec<String>,
        bound: &mut std::collections::HashSet<String>,
    ) {
        fn push_ref(refs: &mut Vec<String>, name: &str) {
            if !refs.iter().any(|r| r == name) {
                refs.push(name.to_string());
            }
        }
        match e {
            Expr::Name(n) => push_ref(refs, n),
            Expr::Literal(_) => {}
            Expr::List(xs) | Expr::Tuple(xs) => {
                for x in xs {
                    Self::collect_refs_expr(x, refs, bound);
                }
            }
            Expr::Map(entries) => {
                for (k, v) in entries {
                    Self::collect_refs_expr(k, refs, bound);
                    Self::collect_refs_expr(v, refs, bound);
                }
            }
            Expr::Unary { expr, .. } => Self::collect_refs_expr(expr, refs, bound),
            Expr::Binary { left, right, .. } => {
                Self::collect_refs_expr(left, refs, bound);
                Self::collect_refs_expr(right, refs, bound);
            }
            Expr::Assign { target, op, value } => {
                if op == ":=" {
                    if let Expr::Name(n) = target.as_ref() {
                        bound.insert(n.clone());
                    }
                }
                Self::collect_refs_expr(target, refs, bound);
                Self::collect_refs_expr(value, refs, bound);
            }
            Expr::Call {
                callee,
                args,
                kwargs,
                ..
            } => {
                Self::collect_refs_expr(callee, refs, bound);
                for arg in args {
                    Self::collect_refs_expr(arg, refs, bound);
                }
                for (_, arg) in kwargs {
                    Self::collect_refs_expr(arg, refs, bound);
                }
            }
            Expr::Member { object, .. } => Self::collect_refs_expr(object, refs, bound),
            Expr::Index { object, index } => {
                Self::collect_refs_expr(object, refs, bound);
                Self::collect_refs_expr(index, refs, bound);
            }
            Expr::Range { start, end, .. } => {
                Self::collect_refs_expr(start, refs, bound);
                Self::collect_refs_expr(end, refs, bound);
            }
            Expr::Await(inner) => Self::collect_refs_expr(inner, refs, bound),
            Expr::Ternary {
                then_expr,
                condition,
                else_expr,
            } => {
                Self::collect_refs_expr(then_expr, refs, bound);
                Self::collect_refs_expr(condition, refs, bound);
                Self::collect_refs_expr(else_expr, refs, bound);
            }
            Expr::ChainCompare { operands, .. } => {
                for op in operands {
                    Self::collect_refs_expr(op, refs, bound);
                }
            }
        }
    }
    /// Rewrite captured-name reads/writes in an expression to
    /// `env[index]` accesses on the capture environment list.
    fn rewrite_captures_expr(e: &mut Expr, env: &str, captures: &[String]) {
        if captures.is_empty() {
            return;
        }
        match e {
            Expr::Name(n) => {
                if let Some(idx) = captures.iter().position(|c| c == n) {
                    *e = Expr::Index {
                        object: Box::new(Expr::Name(env.to_string())),
                        index: Box::new(Expr::Literal(Literal::Int(idx as i64))),
                    };
                }
            }
            Expr::Literal(_) => {}
            Expr::List(xs) | Expr::Tuple(xs) => {
                for x in xs {
                    Self::rewrite_captures_expr(x, env, captures);
                }
            }
            Expr::Map(entries) => {
                for (k, v) in entries {
                    Self::rewrite_captures_expr(k, env, captures);
                    Self::rewrite_captures_expr(v, env, captures);
                }
            }
            Expr::Unary { expr, .. } => Self::rewrite_captures_expr(expr, env, captures),
            Expr::Binary { left, right, .. } => {
                Self::rewrite_captures_expr(left, env, captures);
                Self::rewrite_captures_expr(right, env, captures);
            }
            Expr::Assign { target, value, .. } => {
                Self::rewrite_captures_expr(target, env, captures);
                Self::rewrite_captures_expr(value, env, captures);
            }
            Expr::Call {
                callee,
                args,
                kwargs,
                ..
            } => {
                Self::rewrite_captures_expr(callee, env, captures);
                for arg in args {
                    Self::rewrite_captures_expr(arg, env, captures);
                }
                for (_, arg) in kwargs {
                    Self::rewrite_captures_expr(arg, env, captures);
                }
            }
            Expr::Member { object, .. } => Self::rewrite_captures_expr(object, env, captures),
            Expr::Index { object, index } => {
                Self::rewrite_captures_expr(object, env, captures);
                Self::rewrite_captures_expr(index, env, captures);
            }
            Expr::Range { start, end, .. } => {
                Self::rewrite_captures_expr(start, env, captures);
                Self::rewrite_captures_expr(end, env, captures);
            }
            Expr::Await(inner) => Self::rewrite_captures_expr(inner, env, captures),
            Expr::Ternary {
                then_expr,
                condition,
                else_expr,
            } => {
                Self::rewrite_captures_expr(then_expr, env, captures);
                Self::rewrite_captures_expr(condition, env, captures);
                Self::rewrite_captures_expr(else_expr, env, captures);
            }
            Expr::ChainCompare { operands, .. } => {
                for op in operands {
                    Self::rewrite_captures_expr(op, env, captures);
                }
            }
        }
    }
    fn rewrite_captures_stmts(stmts: &mut [Stmt], env: &str, captures: &[String]) {
        for stmt in stmts.iter_mut() {
            match stmt {
                Stmt::Var(v) => {
                    if let Some(value) = &mut v.value {
                        Self::rewrite_captures_expr(value, env, captures);
                    }
                }
                Stmt::Expr(e) => Self::rewrite_captures_expr(e, env, captures),
                Stmt::Return(Some(e)) => Self::rewrite_captures_expr(e, env, captures),
                Stmt::Return(None) | Stmt::Break | Stmt::Continue => {}
                Stmt::If {
                    condition,
                    then_body,
                    else_body,
                } => {
                    Self::rewrite_captures_expr(condition, env, captures);
                    Self::rewrite_captures_stmts(then_body, env, captures);
                    Self::rewrite_captures_stmts(else_body, env, captures);
                }
                Stmt::While { condition, body } => {
                    Self::rewrite_captures_expr(condition, env, captures);
                    Self::rewrite_captures_stmts(body, env, captures);
                }
                Stmt::For { iterable, body, .. } => {
                    Self::rewrite_captures_expr(iterable, env, captures);
                    Self::rewrite_captures_stmts(body, env, captures);
                }
                Stmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                } => {
                    Self::rewrite_captures_stmts(body, env, captures);
                    for handler in handlers.iter_mut() {
                        Self::rewrite_captures_stmts(&mut handler.body, env, captures);
                    }
                    Self::rewrite_captures_stmts(else_body, env, captures);
                    Self::rewrite_captures_stmts(finally_body, env, captures);
                }
                Stmt::Raise(Some(e)) => Self::rewrite_captures_expr(e, env, captures),
                Stmt::Raise(None) => {}
                Stmt::Block(body) => Self::rewrite_captures_stmts(body, env, captures),
            }
        }
    }
    /// Lift a lambda / fn-expression / nested-fn body into a synthetic
    /// top-level function whose first parameter is the capture
    /// environment. Returns the synthetic name and capture names in
    /// environment order. Must be called with the body's own parameter
    /// scope already popped (enclosing scopes still active).
    fn lift_closure(
        &mut self,
        mut params: Vec<Parameter>,
        return_type: Option<TypeExpr>,
        mut body: Vec<Stmt>,
    ) -> (String, Vec<String>) {
        let n = self.with_counter;
        self.with_counter += 1;
        let mut refs: Vec<String> = Vec::new();
        let mut bound: std::collections::HashSet<String> = std::collections::HashSet::new();
        for p in &params {
            bound.insert(p.name.clone());
            if let Some(default) = &p.default {
                Self::collect_refs_expr(default, &mut refs, &mut bound);
            }
        }
        Self::collect_refs_stmts(&body, &mut refs, &mut bound);
        let captures: Vec<String> = refs
            .into_iter()
            .filter(|name| !bound.contains(name) && self.in_local_scope(name))
            .collect();
        let env_name = format!("__swpl_env_{n}");
        Self::rewrite_captures_stmts(&mut body, &env_name, &captures);
        for p in params.iter_mut() {
            if let Some(default) = &mut p.default {
                Self::rewrite_captures_expr(default, &env_name, &captures);
            }
        }
        let mut lifted_params = vec![Parameter {
            name: env_name,
            ty: Some(TypeExpr::Generic(
                "List".to_string(),
                vec![TypeExpr::Named("any".to_string())],
            )),
            default: None,
            is_vararg: false,
            is_kwargs: false,
            is_kwonly: false,
        }];
        lifted_params.extend(params);
        let synth = format!("__swpl_lambda_{n}");
        self.lift_captures.insert(synth.clone(), captures.clone());
        self.lifted.push(Function {
            name: synth.clone(),
            type_params: Vec::new(),
            params: lifted_params,
            return_type,
            body,
            is_async: false,
            is_static: false,
            is_classmethod: false,
            is_property: false,
            is_property_setter: false,
            is_abstract: false,
            is_extern: false,
            extern_lib: None,
            extern_name: None,
            decorators: Vec::new(),
        });
        (synth, captures)
    }
    /// `__swpl_callable_of__(synth_fn, [capture, ...])` creation call;
    /// codegen turns it into a runtime callable object with method_code 0
    /// (closure dispatch passes the environment as the first argument).
    fn closure_creation(synth: &str, env_list: Expr) -> Expr {
        Expr::Call {
            callee: Box::new(Expr::Name("__swpl_callable_of__".to_string())),
            args: vec![Expr::Name(synth.to_string()), env_list],
            kwargs: Vec::new(),
            type_args: Vec::new(),
        }
    }
    fn capture_list_expr(captures: &[String]) -> Expr {
        Expr::List(
            captures
                .iter()
                .map(|name| Expr::Name(name.clone()))
                .collect(),
        )
    }
    /// Find the synthetic function name when `value` is a direct
    /// `__swpl_callable_of__(synth, env_list)` creation call.
    fn closure_creation_synth(value: &Expr) -> Option<String> {
        if let Expr::Call { callee, args, .. } = value {
            if matches!(callee.as_ref(), Expr::Name(n) if n == "__swpl_callable_of__")
                && args.len() == 2
            {
                if let Expr::Name(synth) = &args[0] {
                    return Some(synth.clone());
                }
            }
        }
        None
    }
    /// If `value` is a closure creation whose lifted body references
    /// `var_name` without capturing it (self-recursion through the
    /// variable being declared), emit three statements in the
    /// enclosing scope: a named environment list `[None, captures...]`,
    /// the closure variable bound to that list, then a patch of slot 0
    /// with the closure itself. Existing capture indices shift by one.
    /// Returning the statements unwrapped (rather than in a `Block`)
    /// keeps the declared name visible to following statements in the
    /// enclosing scope.
    fn closure_var_stmt(
        &mut self,
        mutable: bool,
        name: String,
        ty: Option<TypeExpr>,
        value: Expr,
    ) -> Vec<Stmt> {
        let plain = |name: String, ty: Option<TypeExpr>, value: Expr| {
            vec![Stmt::Var(VarDecl {
                mutable,
                name,
                ty,
                value: Some(value),
                is_static: false,
            })]
        };
        let Some(synth) = Self::closure_creation_synth(&value) else {
            return plain(name, ty, value);
        };
        let Some(captures) = self.lift_captures.get(&synth).cloned() else {
            return plain(name, ty, value);
        };
        if captures.iter().any(|c| c == &name) {
            return plain(name, ty, value);
        }
        let Some(lifted_idx) = self.lifted.iter().position(|f| f.name == synth) else {
            return plain(name, ty, value);
        };
        // Free (unrewritten) references in the lifted body that are not
        // bound inside it: param names and locals are bound; capture
        // reads already became env indexes. A remaining read of `name`
        // can only be the self-reference.
        let mut refs: Vec<String> = Vec::new();
        let mut bound: std::collections::HashSet<String> = std::collections::HashSet::new();
        for p in &self.lifted[lifted_idx].params {
            bound.insert(p.name.clone());
        }
        Self::collect_refs_stmts(&self.lifted[lifted_idx].body, &mut refs, &mut bound);
        if !refs.iter().any(|r| r == &name) || bound.contains(&name) {
            return plain(name, ty, value);
        }
        let env_param = self.lifted[lifted_idx].params[0].name.clone();
        // Shift existing env indexes up by one in the lifted body...
        fn shift_env_indexes(stmts: &mut [Stmt], env_param: &str, self_name: &str) {
            fn shift_expr(e: &mut Expr, env_param: &str, self_name: &str) {
                match e {
                    Expr::Index { object, index } if matches!(object.as_ref(), Expr::Name(n) if n == env_param) => {
                        if let Expr::Literal(Literal::Int(k)) = index.as_mut() {
                            *k += 1;
                        }
                    }
                    Expr::Name(n) if n == self_name => {
                        *e = Expr::Index {
                            object: Box::new(Expr::Name(env_param.to_string())),
                            index: Box::new(Expr::Literal(Literal::Int(0))),
                        };
                    }
                    Expr::Name(_) => {}
                    Expr::Literal(_) => {}
                    Expr::List(xs) | Expr::Tuple(xs) => xs
                        .iter_mut()
                        .for_each(|x| shift_expr(x, env_param, self_name)),
                    Expr::Map(entries) => {
                        for (k, v) in entries.iter_mut() {
                            shift_expr(k, env_param, self_name);
                            shift_expr(v, env_param, self_name);
                        }
                    }
                    Expr::Unary { expr, .. } => shift_expr(expr, env_param, self_name),
                    Expr::Binary { left, right, .. } => {
                        shift_expr(left, env_param, self_name);
                        shift_expr(right, env_param, self_name);
                    }
                    Expr::Assign { target, value, .. } => {
                        shift_expr(target, env_param, self_name);
                        shift_expr(value, env_param, self_name);
                    }
                    Expr::Call {
                        callee,
                        args,
                        kwargs,
                        ..
                    } => {
                        shift_expr(callee, env_param, self_name);
                        args.iter_mut()
                            .for_each(|x| shift_expr(x, env_param, self_name));
                        kwargs
                            .iter_mut()
                            .for_each(|(_, x)| shift_expr(x, env_param, self_name));
                    }
                    Expr::Member { object, .. } => shift_expr(object, env_param, self_name),
                    Expr::Index { object, index } => {
                        shift_expr(object, env_param, self_name);
                        shift_expr(index, env_param, self_name);
                    }
                    Expr::Range { start, end, .. } => {
                        shift_expr(start, env_param, self_name);
                        shift_expr(end, env_param, self_name);
                    }
                    Expr::Await(inner) => shift_expr(inner, env_param, self_name),
                    Expr::Ternary {
                        then_expr,
                        condition,
                        else_expr,
                    } => {
                        shift_expr(then_expr, env_param, self_name);
                        shift_expr(condition, env_param, self_name);
                        shift_expr(else_expr, env_param, self_name);
                    }
                    Expr::ChainCompare { operands, .. } => {
                        for op in operands {
                            shift_expr(op, env_param, self_name);
                        }
                    }
                }
            }
            fn shift_stmts(stmts: &mut [Stmt], env_param: &str, self_name: &str) {
                for stmt in stmts.iter_mut() {
                    match stmt {
                        Stmt::Var(v) => {
                            if let Some(value) = &mut v.value {
                                shift_expr(value, env_param, self_name);
                            }
                        }
                        Stmt::Expr(e) => shift_expr(e, env_param, self_name),
                        Stmt::Return(Some(e)) => shift_expr(e, env_param, self_name),
                        Stmt::Return(None) | Stmt::Break | Stmt::Continue => {}
                        Stmt::If {
                            condition,
                            then_body,
                            else_body,
                        } => {
                            shift_expr(condition, env_param, self_name);
                            shift_stmts(then_body, env_param, self_name);
                            shift_stmts(else_body, env_param, self_name);
                        }
                        Stmt::While { condition, body } => {
                            shift_expr(condition, env_param, self_name);
                            shift_stmts(body, env_param, self_name);
                        }
                        Stmt::For { iterable, body, .. } => {
                            shift_expr(iterable, env_param, self_name);
                            shift_stmts(body, env_param, self_name);
                        }
                        Stmt::Try {
                            body,
                            handlers,
                            else_body,
                            finally_body,
                        } => {
                            shift_stmts(body, env_param, self_name);
                            for handler in handlers.iter_mut() {
                                shift_stmts(&mut handler.body, env_param, self_name);
                            }
                            shift_stmts(else_body, env_param, self_name);
                            shift_stmts(finally_body, env_param, self_name);
                        }
                        Stmt::Raise(Some(e)) => shift_expr(e, env_param, self_name),
                        Stmt::Raise(None) => {}
                        Stmt::Block(body) => shift_stmts(body, env_param, self_name),
                    }
                }
            }
            shift_stmts(stmts, env_param, self_name);
        }
        shift_env_indexes(&mut self.lifted[lifted_idx].body, &env_param, &name.clone());
        let mut new_captures = vec![name.clone()];
        new_captures.extend(captures);
        self.lift_captures.insert(synth.clone(), new_captures);
        // Rebuild the declaration as env-list + binding + patch.
        let n = self.with_counter;
        self.with_counter += 1;
        let env_var = format!("__swpl_closure_env_{n}");
        let Expr::Call { args, .. } = value else {
            unreachable!()
        };
        let mut env_exprs = vec![Expr::Literal(Literal::None)];
        if let Expr::List(xs) = &args[1] {
            env_exprs.extend(xs.iter().cloned());
        }
        vec![
            Stmt::Var(VarDecl {
                mutable: false,
                name: env_var.clone(),
                ty: Some(TypeExpr::Generic(
                    "List".to_string(),
                    vec![TypeExpr::Named("any".to_string())],
                )),
                value: Some(Expr::List(env_exprs)),
                is_static: false,
            }),
            Stmt::Var(VarDecl {
                mutable,
                name: name.clone(),
                ty,
                value: Some(Self::closure_creation(&synth, Expr::Name(env_var.clone()))),
                is_static: false,
            }),
            Stmt::Expr(Expr::Assign {
                target: Box::new(Expr::Index {
                    object: Box::new(Expr::Name(env_var)),
                    index: Box::new(Expr::Literal(Literal::Int(0))),
                }),
                op: "=".to_string(),
                value: Box::new(Expr::Name(name)),
            }),
        ]
    }
    /// Parse the `for`-target list and iterable of a comprehension
    /// clause, or an `if` filter, repeating until neither follows.
    /// Iterables/filters parse at precedence 2 so a following `if`
    /// starts the next clause instead of a ternary (parenthesise a
    /// ternary iterable/filter, exactly as in Python).
    fn parse_comp_clauses(&mut self) -> Result<Vec<CompClause>, Diagnostic> {
        let mut clauses = Vec::new();
        loop {
            if self.eat(&K::For) {
                let parenthesized = self.eat(&K::LParen);
                let mut targets = vec![self.ident()?];
                while self.eat(&K::Comma) {
                    targets.push(self.ident()?);
                }
                if parenthesized {
                    self.expect(&K::RParen, "expected ')' in comprehension target")?;
                }
                self.expect(&K::In, "expected 'in' in comprehension")?;
                let iterable = self.expression(2)?;
                clauses.push(CompClause::For(targets, iterable));
            } else if self.eat(&K::If) {
                let condition = self.expression(2)?;
                clauses.push(CompClause::If(condition));
            } else {
                break;
            }
        }
        Ok(clauses)
    }
    /// Desugar a comprehension into an immediately-invoked lifted
    /// closure whose body builds the collection with ordinary loops:
    /// `[elt for x in xs if c]` becomes a synthetic function returning
    /// a fresh list appended to inside the clause nest. The enclosing
    /// expression is `__swpl_callable_of__(synth, captures)()`.
    fn lift_comprehension(
        &mut self,
        kind: CompKind,
        elt: Expr,
        key: Option<Expr>,
        clauses: Vec<CompClause>,
    ) -> Expr {
        let n = self.with_counter;
        self.with_counter += 1;
        let result = format!("__swpl_comp_result_{n}");
        let append: Vec<Stmt> = match kind {
            CompKind::List => vec![Stmt::Expr(Expr::Call {
                callee: Box::new(Expr::Name("list_append".to_string())),
                args: vec![Expr::Name(result.clone()), elt],
                kwargs: Vec::new(),
                type_args: Vec::new(),
            })],
            CompKind::Dict => vec![Stmt::Expr(Expr::Assign {
                target: Box::new(Expr::Index {
                    object: Box::new(Expr::Name(result.clone())),
                    index: Box::new(key.expect("dict comprehension key")),
                }),
                op: "=".to_string(),
                value: Box::new(elt),
            })],
            CompKind::Set => {
                let tmp = format!("__swpl_comp_elt_{n}");
                let flag = format!("__swpl_comp_seen_{n}");
                let existing = format!("__swpl_comp_existing_{n}");
                vec![
                    Stmt::Var(VarDecl {
                        mutable: false,
                        name: tmp.clone(),
                        // Explicit `any`: the element may be a dynamic
                        // (boxed) value from a captured iterable, and it
                        // must stay boxed for the equality scan below.
                        ty: Some(TypeExpr::Named("any".to_string())),
                        value: Some(elt),
                        is_static: false,
                    }),
                    Stmt::Var(VarDecl {
                        mutable: true,
                        name: flag.clone(),
                        ty: None,
                        value: Some(Expr::Literal(Literal::Bool(false))),
                        is_static: false,
                    }),
                    Stmt::For {
                        name: existing.clone(),
                        iterable: Expr::Name(result.clone()),
                        body: vec![Stmt::If {
                            condition: Expr::Binary {
                                left: Box::new(Expr::Name(existing)),
                                op: "==".to_string(),
                                right: Box::new(Expr::Name(tmp.clone())),
                            },
                            then_body: vec![Stmt::Expr(Expr::Assign {
                                target: Box::new(Expr::Name(flag.clone())),
                                op: "=".to_string(),
                                value: Box::new(Expr::Literal(Literal::Bool(true))),
                            })],
                            else_body: Vec::new(),
                        }],
                    },
                    Stmt::If {
                        condition: Expr::Unary {
                            op: "not".to_string(),
                            expr: Box::new(Expr::Name(flag)),
                        },
                        then_body: vec![Stmt::Expr(Expr::Call {
                            callee: Box::new(Expr::Name("list_append".to_string())),
                            args: vec![Expr::Name(result.clone()), Expr::Name(tmp)],
                            kwargs: Vec::new(),
                            type_args: Vec::new(),
                        })],
                        else_body: Vec::new(),
                    },
                ]
            }
        };
        let mut stmts = append;
        for clause in clauses.into_iter().rev() {
            stmts = match clause {
                CompClause::If(condition) => vec![Stmt::If {
                    condition,
                    then_body: stmts,
                    else_body: Vec::new(),
                }],
                CompClause::For(targets, iterable) => {
                    // Native lowering iterates named/call expressions;
                    // bind literal/computed iterables to a hidden
                    // temporary first (mirrors the `for` statement
                    // desugar in `parse_stmt`).
                    let (iterable, iter_decl) = if matches!(
                        iterable,
                        Expr::List(_) | Expr::Map(_) | Expr::Binary { .. } | Expr::Ternary { .. }
                    ) {
                        let m = self.with_counter;
                        self.with_counter += 1;
                        let tmp = format!("__for_iter_{m}");
                        let decl = Stmt::Var(VarDecl {
                            mutable: false,
                            name: tmp.clone(),
                            ty: None,
                            value: Some(iterable),
                            is_static: false,
                        });
                        (Expr::Name(tmp), Some(decl))
                    } else {
                        (iterable, None)
                    };
                    let wrap = |stmt: Stmt| match iter_decl {
                        Some(decl) => vec![Stmt::Block(vec![decl, stmt])],
                        None => vec![stmt],
                    };
                    if targets.len() == 1 {
                        wrap(Stmt::For {
                            name: targets.into_iter().next().unwrap(),
                            iterable,
                            body: stmts,
                        })
                    } else {
                        let tmp = format!("__swpl_comp_unpack_{n}");
                        let mut body: Vec<Stmt> = targets
                            .iter()
                            .enumerate()
                            .map(|(i, t)| {
                                Stmt::Var(VarDecl {
                                    mutable: false,
                                    name: t.clone(),
                                    ty: None,
                                    value: Some(Expr::Index {
                                        object: Box::new(Expr::Name(tmp.clone())),
                                        index: Box::new(Expr::Literal(Literal::Int(i as i64))),
                                    }),
                                    is_static: false,
                                })
                            })
                            .collect();
                        body.extend(stmts);
                        wrap(Stmt::For {
                            name: tmp,
                            iterable,
                            body,
                        })
                    }
                }
            };
        }
        let (init, result_ty) = match kind {
            // The dict accumulator is `any`-typed so key assignment
            // (`result[k] = v`) takes the dynamic index path: captured
            // iterables are `any`, so the loop variable (and thus the
            // key) is statically `any` even for `List<int>` sources.
            CompKind::Dict => (
                Expr::Map(Vec::new()),
                Some(TypeExpr::Named("any".to_string())),
            ),
            CompKind::List | CompKind::Set => (
                Expr::List(Vec::new()),
                Some(TypeExpr::Generic(
                    "List".to_string(),
                    vec![TypeExpr::Named("any".to_string())],
                )),
            ),
        };
        let mut body = vec![Stmt::Var(VarDecl {
            mutable: false,
            name: result.clone(),
            ty: result_ty,
            value: Some(init),
            is_static: false,
        })];
        body.extend(stmts);
        body.push(Stmt::Return(Some(Expr::Name(result))));
        let (synth, captures) = self.lift_closure(Vec::new(), None, body);
        Expr::Call {
            callee: Box::new(Self::closure_creation(
                &synth,
                Self::capture_list_expr(&captures),
            )),
            args: Vec::new(),
            kwargs: Vec::new(),
            type_args: Vec::new(),
        }
    }
    /// Parse a `fn(params) [-> T] { body }` / `fn(params) expr` function
    /// expression (the `fn` token is already consumed) and lift it.
    fn parse_fn_expr(&mut self) -> Result<Expr, Diagnostic> {
        self.expect(&K::LParen, "expected '(' after 'fn' in function expression")?;
        let mut params = Vec::new();
        let mut kwonly = false;
        if !self.check(&K::RParen) {
            loop {
                if self.check(&K::Star)
                    && matches!(
                        self.tokens.get(self.pos + 1).map(|t| &t.kind),
                        Some(K::Comma) | Some(K::RParen)
                    )
                {
                    self.advance();
                    kwonly = true;
                    if !self.eat(&K::Comma) {
                        break;
                    }
                    continue;
                }
                let (is_vararg, is_kwargs) = self.parse_param_stars()?;
                if is_vararg {
                    kwonly = true;
                }
                let pname = self.ident()?;
                let ty = if self.eat(&K::Colon) {
                    Some(self.parse_type()?)
                } else {
                    None
                };
                let default = if self.eat(&K::Eq) {
                    Some(self.expression(0)?)
                } else {
                    None
                };
                params.push(Parameter {
                    name: pname,
                    ty,
                    default,
                    is_vararg,
                    is_kwargs,
                    is_kwonly: kwonly && !is_vararg && !is_kwargs,
                });
                if !self.eat(&K::Comma) {
                    break;
                }
            }
        }
        self.expect(&K::RParen, "expected ')' after parameters")?;
        let return_type = if self.eat(&K::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.push_scope(params.iter().map(|p| p.name.clone()));
        let body = if self.check(&K::LBrace) {
            self.parse_block()?
        } else {
            vec![Stmt::Return(Some(self.expression(0)?))]
        };
        self.pop_scope();
        let (synth, captures) = self.lift_closure(params, return_type, body);
        Ok(Self::closure_creation(
            &synth,
            Self::capture_list_expr(&captures),
        ))
    }
    /// Parse a Python `lambda params: expr` function expression (the
    /// `lambda` token is already consumed) and lift it. Parameters are
    /// bare names with optional defaults / `*args` / `**kwargs`; the
    /// body is a single expression, returned implicitly.
    fn parse_python_lambda(&mut self) -> Result<Expr, Diagnostic> {
        let mut params = Vec::new();
        let mut kwonly = false;
        if !self.check(&K::Colon) {
            loop {
                let (is_vararg, is_kwargs) = self.parse_param_stars()?;
                if is_vararg && (self.check(&K::Comma) || self.check(&K::Colon)) {
                    // Bare `*` separator: the rest are keyword-only.
                    kwonly = true;
                    if !self.eat(&K::Comma) {
                        break;
                    }
                    continue;
                }
                if is_vararg {
                    kwonly = true;
                }
                let pname = self.ident()?;
                let default = if self.eat(&K::Eq) {
                    Some(self.expression(0)?)
                } else {
                    None
                };
                params.push(Parameter {
                    name: pname,
                    ty: None,
                    default,
                    is_vararg,
                    is_kwargs,
                    is_kwonly: kwonly && !is_vararg && !is_kwargs,
                });
                if !self.eat(&K::Comma) {
                    break;
                }
            }
        }
        self.expect(&K::Colon, "expected ':' after lambda parameters")?;
        self.push_scope(params.iter().map(|p| p.name.clone()));
        let body_expr = self.expression(0)?;
        self.pop_scope();
        let (synth, captures) =
            self.lift_closure(params, None, vec![Stmt::Return(Some(body_expr))]);
        Ok(Self::closure_creation(
            &synth,
            Self::capture_list_expr(&captures),
        ))
    }
    /// Parse a named nested function statement `fn name(params) [-> T]
    /// { body }` (the `fn` token is already consumed) and lower it to
    /// a mutable local binding holding the lifted closure.
    fn parse_nested_fn_stmt(&mut self) -> Result<Vec<Stmt>, Diagnostic> {
        let name = self.ident()?;
        self.expect(&K::LParen, "expected '(' after function name")?;
        let mut params = Vec::new();
        let mut kwonly = false;
        if !self.check(&K::RParen) {
            loop {
                if self.check(&K::Star)
                    && matches!(
                        self.tokens.get(self.pos + 1).map(|t| &t.kind),
                        Some(K::Comma) | Some(K::RParen)
                    )
                {
                    self.advance();
                    kwonly = true;
                    if !self.eat(&K::Comma) {
                        break;
                    }
                    continue;
                }
                let (is_vararg, is_kwargs) = self.parse_param_stars()?;
                if is_vararg {
                    kwonly = true;
                }
                let pname = self.ident()?;
                let ty = if self.eat(&K::Colon) {
                    Some(self.parse_type()?)
                } else {
                    None
                };
                let default = if self.eat(&K::Eq) {
                    Some(self.expression(0)?)
                } else {
                    None
                };
                params.push(Parameter {
                    name: pname,
                    ty,
                    default,
                    is_vararg,
                    is_kwargs,
                    is_kwonly: kwonly && !is_vararg && !is_kwargs,
                });
                if !self.eat(&K::Comma) {
                    break;
                }
            }
        }
        self.expect(&K::RParen, "expected ')' after parameters")?;
        let return_type = if self.eat(&K::Arrow) {
            Some(self.parse_type()?)
        } else {
            None
        };
        self.push_scope(params.iter().map(|p| p.name.clone()));
        let body = if self.check(&K::LBrace) {
            self.parse_block()?
        } else {
            vec![Stmt::Return(Some(self.expression(0)?))]
        };
        self.pop_scope();
        self.terminator();
        let (synth, captures) = self.lift_closure(params, return_type, body);
        let creation = Self::closure_creation(&synth, Self::capture_list_expr(&captures));
        let stmts = self.closure_var_stmt(true, name.clone(), None, creation);
        self.declare_name(&name);
        Ok(stmts)
    }
    /// Collapse a multi-statement desugaring into the single statement
    /// `parse_stmt` must return: the statement itself when there is
    /// exactly one, otherwise a `Block` (single-statement contexts
    /// such as an `else if` chain keep the declaration scoped to the
    /// branch, matching ordinary block scoping).
    fn single_or_block(stmts: Vec<Stmt>) -> Stmt {
        if stmts.len() == 1 {
            stmts.into_iter().next().unwrap()
        } else {
            Stmt::Block(stmts)
        }
    }
    /// Parse one statement that may desugar to several (nested fn,
    /// self-recursive closure variable). Statement-list contexts
    /// splice the result so declared names stay in scope.
    fn parse_stmt_multi(&mut self) -> Result<Vec<Stmt>, Diagnostic> {
        if self.check(&K::Fn) {
            self.advance();
            return self.parse_nested_fn_stmt();
        }
        if self.check(&K::Async)
            && matches!(self.tokens.get(self.pos + 1).map(|t| &t.kind), Some(K::Fn))
        {
            self.advance();
            self.advance();
            return self.parse_nested_fn_stmt();
        }
        if self.check(&K::Let) || self.check(&K::Var) {
            return self.parse_var_stmt_multi();
        }
        Ok(vec![self.parse_stmt()?])
    }
    /// Parse one declaration annotation. A parenthesized tuple
    /// annotation `(A, B)` additionally returns its components so a
    /// multi-target declaration (`var a, b: (int, str) = ...`) can
    /// distribute one component type per target; otherwise the sugar
    /// `List<join>` from `parse_type` stands.
    fn parse_var_type_annotation(
        &mut self,
    ) -> Result<(TypeExpr, Option<Vec<TypeExpr>>), Diagnostic> {
        if !self.check(&K::LParen) {
            return Ok((self.parse_type()?, None));
        }
        self.advance(); // '('
        if self.eat(&K::RParen) {
            let mut ty =
                TypeExpr::Generic("List".to_string(), vec![TypeExpr::Named("any".to_string())]);
            if self.eat(&K::Question) {
                ty = TypeExpr::Optional(Box::new(ty));
            }
            return Ok((ty, Some(Vec::new())));
        }
        let first = self.parse_type()?;
        if self.eat(&K::RParen) {
            let mut ty = first;
            if self.eat(&K::Question) {
                ty = TypeExpr::Optional(Box::new(ty));
            }
            return Ok((ty, None));
        }
        let mut comps = vec![first];
        while self.eat(&K::Comma) {
            if self.check(&K::RParen) {
                break;
            }
            comps.push(self.parse_type()?);
        }
        self.expect(&K::RParen, "expected ')' after tuple type")?;
        let mut ty = TypeExpr::Generic(
            "List".to_string(),
            vec![Self::join_type_exprs(comps.clone())],
        );
        if self.eat(&K::Question) {
            ty = TypeExpr::Optional(Box::new(ty));
        }
        Ok((ty, Some(comps)))
    }
    /// Parse a `var`/`let` declaration (the token is current).
    /// A self-recursive closure initializer desugars to the
    /// env-list + binding + patch triple via `closure_var_stmt`.
    fn parse_var_stmt_multi(&mut self) -> Result<Vec<Stmt>, Diagnostic> {
        let is_var_kw = self.check(&K::Var);
        let _ = self.eat(&K::Let) || self.eat(&K::Var);
        let mutable = is_var_kw;
        // One or more targets: `let a, b = "juan", "oke"`. Each target
        // may carry its own `: Type`; a single tuple annotation on the
        // last target (`var a, b: (int, str) = ...`) distributes its
        // components across the targets below.
        let mut specs: Vec<(String, Option<TypeExpr>, Option<Vec<TypeExpr>>)> = Vec::new();
        loop {
            let name = self.ident()?;
            let (ty, comps) = if self.eat(&K::Colon) {
                let (t, c) = self.parse_var_type_annotation()?;
                (Some(t), c)
            } else {
                (None, None)
            };
            specs.push((name, ty, comps));
            let next_is_name = matches!(
                self.tokens.get(self.pos + 1).map(|t| &t.kind),
                Some(K::Ident(_))
            );
            if self.check(&K::Comma) && next_is_name {
                self.advance();
                continue;
            }
            break;
        }
        if specs.len() > 1 {
            let distribute = {
                let last = &specs[specs.len() - 1];
                specs[..specs.len() - 1].iter().all(|s| s.1.is_none())
                    && matches!(&last.2, Some(c) if c.len() == specs.len())
            };
            if distribute {
                let comps = specs.last_mut().unwrap().2.take().unwrap();
                for (spec, comp) in specs.iter_mut().zip(comps) {
                    spec.1 = Some(comp);
                    spec.2 = None;
                }
            }
        }
        let eq_tok = if self.check(&K::Eq) {
            Some(self.advance())
        } else {
            None
        };
        let Some(eq) = eq_tok else {
            if specs.len() == 1 {
                let (name, ty, _) = specs.into_iter().next().unwrap();
                if ty.is_none() {
                    return Err(Diagnostic::at(
                        "variable needs a type or initializer",
                        self.current().line,
                        self.current().column,
                    ));
                }
                self.terminator();
                self.declare_name(&name);
                return Ok(vec![Stmt::Var(VarDecl {
                    mutable,
                    name,
                    ty,
                    value: None,
                    is_static: false,
                })]);
            }
            if specs.iter().all(|s| s.1.is_some()) {
                self.terminator();
                let mut stmts = Vec::new();
                for (name, ty, _) in specs {
                    self.declare_name(&name);
                    stmts.push(Stmt::Var(VarDecl {
                        mutable,
                        name,
                        ty,
                        value: None,
                        is_static: false,
                    }));
                }
                return Ok(stmts);
            }
            return Err(Diagnostic::at(
                "variable needs a type or initializer",
                self.current().line,
                self.current().column,
            ));
        };
        let declared = specs
            .iter()
            .map(|s| s.0.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let mut values = self.expression_list_after(
            eq.line,
            eq.column,
            format!("missing initializer for variable '{declared}'"),
            "add an expression after '=' (for example a literal, a variable, or a call that returns a value), or remove the declaration entirely",
        )?;
        self.terminator();
        if specs.len() == 1 {
            let (name, ty, _) = specs.into_iter().next().unwrap();
            self.declare_name(&name);
            let value = Self::tuple_or_single(std::mem::take(&mut values));
            return Ok(self.closure_var_stmt(mutable, name, ty, value));
        }
        if values.len() != 1 && values.len() != specs.len() {
            return Err(Diagnostic::at(
                format!(
                    "tuple declaration expects {} values, found {}",
                    specs.len(),
                    values.len()
                ),
                eq.line,
                eq.column,
            )
            .with_help("give one value per declared name, or one tuple/list value to unpack"));
        }
        let source = if values.len() == 1 {
            values.into_iter().next().unwrap()
        } else {
            Expr::Tuple(values)
        };
        let n = self.with_counter;
        self.with_counter += 1;
        let tmp = format!("__tuple_unpack_{n}");
        let mut stmts = vec![Stmt::Var(VarDecl {
            mutable: false,
            name: tmp.clone(),
            ty: None,
            value: Some(source),
            is_static: false,
        })];
        for (name, _, _) in &specs {
            self.declare_name(name);
        }
        for (i, (name, ty, _)) in specs.into_iter().enumerate() {
            stmts.push(Stmt::Var(VarDecl {
                mutable,
                name,
                ty,
                value: Some(Expr::Index {
                    object: Box::new(Expr::Name(tmp.clone())),
                    index: Box::new(Expr::Literal(Literal::Int(i as i64))),
                }),
                is_static: false,
            }));
        }
        Ok(stmts)
    }
    fn parse_block(&mut self) -> Result<Vec<Stmt>, Diagnostic> {
        self.expect(&K::LBrace, "expected '{' to start block")?;
        self.push_scope(std::iter::empty());
        let mut body = Vec::new();
        while !self.check(&K::RBrace) && !self.check(&K::Eof) {
            body.extend(self.parse_stmt_multi()?);
        }
        self.expect(&K::RBrace, "expected '}' to close block")?;
        self.pop_scope();
        Ok(body)
    }
    /// Loop-else helper: rewrite this loop's own `break`s to set the
    /// "broke" flag first. Nested loops keep their own breaks; try/if/
    /// block bodies are descended into.
    fn rewrite_loop_breaks(stmts: &mut [Stmt], flag: &str) {
        for stmt in stmts.iter_mut() {
            match stmt {
                Stmt::Break => {
                    *stmt = Stmt::Block(vec![
                        Stmt::Expr(Expr::Assign {
                            target: Box::new(Expr::Name(flag.to_string())),
                            op: "=".into(),
                            value: Box::new(Expr::Literal(Literal::Bool(true))),
                        }),
                        Stmt::Break,
                    ]);
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    Self::rewrite_loop_breaks(then_body, flag);
                    Self::rewrite_loop_breaks(else_body, flag);
                }
                Stmt::Block(body) => Self::rewrite_loop_breaks(body, flag),
                Stmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                } => {
                    Self::rewrite_loop_breaks(body, flag);
                    for handler in handlers.iter_mut() {
                        Self::rewrite_loop_breaks(&mut handler.body, flag);
                    }
                    Self::rewrite_loop_breaks(else_body, flag);
                    Self::rewrite_loop_breaks(finally_body, flag);
                }
                _ => {}
            }
        }
    }

    /// Wrap a loop statement with its `else` clause (Python loop-else:
    /// runs when the loop finishes without `break`). `flag` must already
    /// be declared — by the caller — before the loop.
    fn loop_else_wrap(stmt: Stmt, flag: &str, else_body: Vec<Stmt>) -> Stmt {
        Stmt::Block(vec![
            Stmt::Var(VarDecl {
                mutable: true,
                name: flag.to_string(),
                ty: None,
                value: Some(Expr::Literal(Literal::Bool(false))),
                is_static: false,
            }),
            stmt,
            Stmt::If {
                condition: Expr::Unary {
                    op: "not".into(),
                    expr: Box::new(Expr::Name(flag.to_string())),
                },
                then_body: else_body,
                else_body: Vec::new(),
            },
        ])
    }

    #[allow(clippy::match_like_matches_macro)]
    fn starts_expression_at(&self, idx: usize) -> bool {
        match self.tokens.get(idx).map(|t| &t.kind) {
            Some(
                K::Int(_)
                | K::Float(_)
                | K::Str(_)
                | K::FStr(_)
                | K::True
                | K::False
                | K::None
                | K::Ident(_)
                | K::Await
                | K::Minus
                | K::Plus
                | K::Bang
                | K::Not
                | K::Tilde
                | K::LParen
                | K::LBracket
                | K::LBrace
                | K::Fn
                | K::Async,
            ) => true,
            _ => false,
        }
    }

    /// Token-scan (no consumption): does the token stream at the cursor
    /// start a match arm (`pattern [if guard] =>`)? Used to find arm
    /// body boundaries without a backtracking parser.
    fn looks_like_match_arm(&self) -> bool {
        let mut i = self.pos;
        let scan_alt = |i: &mut usize| -> bool {
            let Some(tok) = self.tokens.get(*i) else {
                return false;
            };
            match &tok.kind {
                K::Minus => {
                    *i += 1;
                    matches!(
                        self.tokens.get(*i).map(|t| &t.kind),
                        Some(K::Int(_) | K::Float(_))
                    )
                }
                K::Int(_) | K::Float(_) | K::Str(_) | K::True | K::False | K::None => {
                    *i += 1;
                    true
                }
                K::Ident(_) => {
                    *i += 1;
                    while matches!(self.tokens.get(*i).map(|t| &t.kind), Some(K::Dot))
                        && matches!(self.tokens.get(*i + 1).map(|t| &t.kind), Some(K::Ident(_)))
                    {
                        *i += 2;
                    }
                    true
                }
                K::LBracket => {
                    let mut depth = 0i32;
                    while let Some(t) = self.tokens.get(*i) {
                        match t.kind {
                            K::LBracket | K::LParen | K::LBrace => depth += 1,
                            K::RBracket | K::RParen | K::RBrace => {
                                depth -= 1;
                                *i += 1;
                                if depth == 0 {
                                    return true;
                                }
                                continue;
                            }
                            K::Eof => return false,
                            _ => {}
                        }
                        *i += 1;
                    }
                    false
                }
                K::LParen => {
                    let mut depth = 0i32;
                    while let Some(t) = self.tokens.get(*i) {
                        match t.kind {
                            K::LBracket | K::LParen | K::LBrace => depth += 1,
                            K::RBracket | K::RParen | K::RBrace => {
                                depth -= 1;
                                *i += 1;
                                if depth == 0 {
                                    return true;
                                }
                                continue;
                            }
                            K::Eof => return false,
                            _ => {}
                        }
                        *i += 1;
                    }
                    false
                }
                _ => false,
            }
        };
        if matches!(self.tokens.get(i).map(|t| &t.kind), Some(K::Ident(n)) if n == "case") {
            i += 1;
        }
        if !scan_alt(&mut i) {
            return false;
        }
        while matches!(
            self.tokens.get(i).map(|t| &t.kind),
            Some(K::Pipe | K::PipePipe)
        ) {
            i += 1;
            if !scan_alt(&mut i) {
                return false;
            }
        }
        if matches!(self.tokens.get(i).map(|t| &t.kind), Some(K::If)) {
            // Skip the guard expression up to the arm's `=>`.
            let mut depth = 0i32;
            while let Some(t) = self.tokens.get(i) {
                match t.kind {
                    K::LBracket | K::LParen | K::LBrace => depth += 1,
                    K::RBracket | K::RParen | K::RBrace => {
                        if depth == 0 {
                            return false;
                        }
                        depth -= 1;
                    }
                    K::FatArrow if depth == 0 => return true,
                    K::Eof => return false,
                    _ => {}
                }
                i += 1;
            }
            return false;
        }
        matches!(self.tokens.get(i).map(|t| &t.kind), Some(K::FatArrow))
    }

    fn parse_match_alt(&mut self) -> Result<MatchPat, Diagnostic> {
        match self.kind().clone() {
            K::Minus => {
                self.advance();
                match self.kind().clone() {
                    K::Int(v) => {
                        self.advance();
                        Ok(MatchPat::Test(Expr::Literal(Literal::Int(-v))))
                    }
                    K::Float(v) => {
                        self.advance();
                        Ok(MatchPat::Test(Expr::Literal(Literal::Float(-v))))
                    }
                    _ => Err(Diagnostic::at(
                        "expected a number after '-' in match pattern",
                        self.current().line,
                        self.current().column,
                    )),
                }
            }
            K::Int(v) => {
                self.advance();
                Ok(MatchPat::Test(Expr::Literal(Literal::Int(v))))
            }
            K::Float(v) => {
                self.advance();
                Ok(MatchPat::Test(Expr::Literal(Literal::Float(v))))
            }
            K::Str(v) => {
                self.advance();
                Ok(MatchPat::Test(Expr::Literal(Literal::Str(v))))
            }
            K::True => {
                self.advance();
                Ok(MatchPat::Test(Expr::Literal(Literal::Bool(true))))
            }
            K::False => {
                self.advance();
                Ok(MatchPat::Test(Expr::Literal(Literal::Bool(false))))
            }
            K::None => {
                self.advance();
                Ok(MatchPat::Test(Expr::Literal(Literal::None)))
            }
            K::LBracket => {
                self.advance();
                let mut names = Vec::new();
                while !self.check(&K::RBracket) {
                    let name = self.ident()?;
                    names.push(name);
                    if !self.eat(&K::Comma) {
                        break;
                    }
                }
                self.expect(&K::RBracket, "expected ']' in match sequence pattern")?;
                Ok(MatchPat::Seq(names))
            }
            K::LParen => {
                self.advance();
                let inner = self.parse_match_alt()?;
                self.expect(&K::RParen, "expected ')' in match pattern")?;
                Ok(inner)
            }
            K::Ident(name) => {
                self.advance();
                if name == "_" {
                    return Ok(MatchPat::Wildcard);
                }
                if self.check(&K::Dot) || name.chars().next().is_some_and(|c| c.is_uppercase()) {
                    let mut e = Expr::Name(name);
                    while self.eat(&K::Dot) {
                        let m = self.ident()?;
                        e = Expr::Member {
                            object: Box::new(e),
                            name: m,
                        };
                    }
                    return Ok(MatchPat::Test(e));
                }
                Ok(MatchPat::Bind(name))
            }
            _ => Err(Diagnostic::at(
                "expected a match pattern (a literal, '_', a name, or '[...]')",
                self.current().line,
                self.current().column,
            )),
        }
    }

    fn parse_match_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        // `match` keyword (contextual identifier).
        self.advance();
        let subject = self.expression(0)?;
        self.expect(&K::LBrace, "expected '{' after match subject")?;
        let n = self.with_counter;
        self.with_counter += 1;
        let subj = format!("__match_subj_{n}");
        let mut arms: Vec<(Vec<MatchPat>, Option<Expr>, Vec<Stmt>)> = Vec::new();
        while !self.check(&K::RBrace) && !self.check(&K::Eof) {
            if matches!(self.kind(), K::Ident(n) if n == "case") {
                self.advance();
            }
            let mut alts = vec![self.parse_match_alt()?];
            while self.eat(&K::Pipe) || self.eat(&K::PipePipe) {
                alts.push(self.parse_match_alt()?);
            }
            let guard = if self.eat(&K::If) {
                Some(self.expression(0)?)
            } else {
                None
            };
            self.expect(&K::FatArrow, "expected '=>' after match pattern")?;
            let body: Vec<Stmt> = if self.check(&K::LBrace) {
                self.parse_block()?
            } else {
                let mut b = Vec::new();
                while !self.check(&K::RBrace)
                    && !self.check(&K::Eof)
                    && !self.looks_like_match_arm()
                {
                    b.extend(self.parse_stmt_multi()?);
                }
                b
            };
            arms.push((alts, guard, body));
        }
        self.expect(&K::RBrace, "expected '}' to close match")?;
        let _ = self.eat(&K::Semicolon);
        // Build the if/else chain from the last arm backwards.
        let mut chain: Vec<Stmt> = Vec::new();
        for (alts, guard, body) in arms.into_iter().rev() {
            // Expand alternatives right-to-left so the first written
            // alternative is tested first.
            for alt in alts.into_iter().rev() {
                let subj_e = || Expr::Name(subj.clone());
                let (cond, binds): (Option<Expr>, Vec<Stmt>) = match &alt {
                    MatchPat::Wildcard => (None, Vec::new()),
                    MatchPat::Bind(name) => (
                        None,
                        vec![Stmt::Var(VarDecl {
                            mutable: false,
                            name: name.clone(),
                            ty: None,
                            value: Some(subj_e()),
                            is_static: false,
                        })],
                    ),
                    MatchPat::Seq(names) => {
                        let mut binds = Vec::new();
                        for (i, name) in names.iter().enumerate() {
                            if name != "_" {
                                binds.push(Stmt::Var(VarDecl {
                                    mutable: false,
                                    name: name.clone(),
                                    ty: None,
                                    value: Some(Expr::Index {
                                        object: Box::new(subj_e()),
                                        index: Box::new(Expr::Literal(Literal::Int(i as i64))),
                                    }),
                                    is_static: false,
                                }));
                            }
                        }
                        (
                            Some(Expr::Binary {
                                op: "==".into(),
                                left: Box::new(Expr::Call {
                                    callee: Box::new(Expr::Name("len".into())),
                                    args: vec![subj_e()],
                                    kwargs: Vec::new(),
                                    type_args: Vec::new(),
                                }),
                                right: Box::new(Expr::Literal(Literal::Int(names.len() as i64))),
                            }),
                            binds,
                        )
                    }
                    MatchPat::Test(e) => (
                        Some(Expr::Binary {
                            op: "==".into(),
                            left: Box::new(subj_e()),
                            right: Box::new(e.clone()),
                        }),
                        Vec::new(),
                    ),
                };
                let mut then_body = binds;
                then_body.extend(body.clone());
                chain = match (cond, &guard) {
                    (None, None) => {
                        let mut b = then_body;
                        b.extend(chain);
                        b
                    }
                    (None, Some(g)) => vec![Stmt::If {
                        condition: g.clone(),
                        then_body,
                        else_body: chain,
                    }],
                    (Some(c), None) => vec![Stmt::If {
                        condition: c,
                        then_body,
                        else_body: chain,
                    }],
                    (Some(c), Some(g)) => vec![Stmt::If {
                        condition: Expr::Binary {
                            op: "and".into(),
                            left: Box::new(c),
                            right: Box::new(g.clone()),
                        },
                        then_body,
                        else_body: chain,
                    }],
                };
            }
        }
        Ok(Stmt::Block({
            let mut v = vec![Stmt::Var(VarDecl {
                mutable: false,
                name: subj,
                ty: None,
                value: Some(subject),
                is_static: false,
            })];
            v.extend(chain);
            v
        }))
    }

    /// Index of the bracket matching the opener at `i` (token scan).
    #[allow(clippy::needless_range_loop)]
    fn scan_matching_at(&self, i: usize) -> Option<usize> {
        let (open, close) = match &self.tokens.get(i)?.kind {
            K::LParen => (K::LParen, K::RParen),
            K::LBracket => (K::LBracket, K::RBracket),
            K::LBrace => (K::LBrace, K::RBrace),
            _ => return None,
        };
        let mut depth = 0usize;
        for idx in i..self.tokens.len() {
            let k = &self.tokens[idx].kind;
            if *k == open {
                depth += 1;
            } else if *k == close {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
        }
        None
    }
    /// Token-scan one assignment target starting at `i`; returns the
    /// index just past it. Targets: name/member/index chains, call
    /// results (rejected later by the real parse), parenthesized
    /// groups, and a leading `*`. Anything else yields `None` so the
    /// statement falls through to ordinary expression parsing.
    fn scan_one_assign_target(&self, i: usize) -> Option<usize> {
        let mut j = i;
        if matches!(self.tokens.get(j).map(|t| &t.kind), Some(K::Star)) {
            j += 1;
        }
        match self.tokens.get(j).map(|t| &t.kind) {
            Some(K::Ident(_)) => j += 1,
            Some(K::LParen) => {
                j += 1;
                if matches!(self.tokens.get(j).map(|t| &t.kind), Some(K::RParen)) {
                    j += 1;
                } else {
                    loop {
                        j = self.scan_one_assign_target(j)?;
                        match self.tokens.get(j).map(|t| &t.kind) {
                            Some(K::Comma) => {
                                j += 1;
                                if matches!(self.tokens.get(j).map(|t| &t.kind), Some(K::RParen)) {
                                    j += 1;
                                    break;
                                }
                            }
                            Some(K::RParen) => {
                                j += 1;
                                break;
                            }
                            _ => return None,
                        }
                    }
                }
            }
            _ => return None,
        }
        loop {
            match self.tokens.get(j).map(|t| &t.kind) {
                Some(K::Dot)
                    if matches!(self.tokens.get(j + 1).map(|t| &t.kind), Some(K::Ident(_))) =>
                {
                    j += 2;
                }
                Some(K::LBracket) | Some(K::LParen) => {
                    j = self.scan_matching_at(j)? + 1;
                }
                _ => break,
            }
        }
        Some(j)
    }
    /// Assignment operator at token `i`: `(op, is_augmented)`.
    fn assign_op_at(&self, i: usize) -> Option<(&'static str, bool)> {
        Some(match self.tokens.get(i).map(|t| &t.kind) {
            Some(K::Eq) => ("=", false),
            Some(K::PlusEq) => ("+=", true),
            Some(K::MinusEq) => ("-=", true),
            Some(K::StarEq) => ("*=", true),
            Some(K::StarStarEq) => ("**=", true),
            Some(K::SlashEq) => ("/=", true),
            Some(K::PercentEq) => ("%=", true),
            _ => return None,
        })
    }
    /// If the statement at the cursor is `<targets> <assign-op>`, return
    /// `(op_token_index, op, is_augmented)`. Covers bare (`a, b =`),
    /// parenthesized (`(a, b) =`), single (`a =`, `a[0] =`, `o.x +=`),
    /// trailing-comma (`a, =`) and starred (`a, *b =`) shapes.
    fn scan_assign_stmt(&self) -> Option<(usize, &'static str, bool)> {
        let start = self.pos;
        if !matches!(
            self.tokens.get(start).map(|t| &t.kind),
            Some(K::Ident(_)) | Some(K::LParen) | Some(K::Star)
        ) {
            return None;
        }
        let mut idx = self.scan_one_assign_target(start)?;
        loop {
            if matches!(self.tokens.get(idx).map(|t| &t.kind), Some(K::Comma)) {
                idx += 1;
                if self.assign_op_at(idx).is_some() {
                    break;
                }
                idx = self.scan_one_assign_target(idx)?;
                continue;
            }
            break;
        }
        let (op, aug) = self.assign_op_at(idx)?;
        Some((idx, op, aug))
    }
    /// Parse one assignment target: `name`, `obj.member`, `arr[i]`,
    /// a parenthesized group, each optionally `*`-starred. Slices and
    /// call results are rejected with a clear diagnostic.
    fn parse_assign_target(&mut self) -> Result<AssignTarget, Diagnostic> {
        let starred = self.eat(&K::Star);
        let mut target = if self.check(&K::LParen) {
            self.advance();
            if self.check(&K::RParen) {
                let t = self.current().clone();
                return Err(Diagnostic::at(
                    "cannot assign to an empty tuple target",
                    t.line,
                    t.column,
                ));
            }
            let mut list = vec![self.parse_assign_target()?];
            let mut saw_comma = false;
            while self.eat(&K::Comma) {
                saw_comma = true;
                if self.check(&K::RParen) {
                    break;
                }
                list.push(self.parse_assign_target()?);
            }
            self.expect(&K::RParen, "expected ')' in assignment target")?;
            if list.len() == 1 && !saw_comma {
                list.into_iter().next().unwrap()
            } else {
                AssignTarget::Many(list)
            }
        } else if matches!(self.kind(), K::Ident(_)) {
            AssignTarget::One(Expr::Name(self.ident()?))
        } else {
            let t = self.current().clone();
            return Err(
                Diagnostic::at("invalid assignment target", t.line, t.column).with_help(
                    "use a name, member (obj.x), or index (arr[0]) as an assignment target",
                ),
            );
        };
        loop {
            if self.check(&K::Dot) {
                self.advance();
                let name = self.ident()?;
                target = match target {
                    AssignTarget::One(obj) => AssignTarget::One(Expr::Member {
                        object: Box::new(obj),
                        name,
                    }),
                    _ => {
                        let t = self.current().clone();
                        return Err(Diagnostic::at(
                            "invalid assignment target",
                            t.line,
                            t.column,
                        ));
                    }
                };
                continue;
            }
            if self.eat(&K::LBracket) {
                if self.check(&K::Colon) {
                    let t = self.current().clone();
                    return Err(Diagnostic::at("cannot assign to a slice", t.line, t.column));
                }
                let index = self.expression(0)?;
                if self.check(&K::Colon) {
                    let t = self.current().clone();
                    return Err(Diagnostic::at("cannot assign to a slice", t.line, t.column));
                }
                self.expect(
                    &K::RBracket,
                    "expected ']' after index in assignment target",
                )?;
                target = match target {
                    AssignTarget::One(obj) => AssignTarget::One(Expr::Index {
                        object: Box::new(obj),
                        index: Box::new(index),
                    }),
                    _ => {
                        let t = self.current().clone();
                        return Err(Diagnostic::at(
                            "invalid assignment target",
                            t.line,
                            t.column,
                        ));
                    }
                };
                continue;
            }
            // A call trailer is allowed in the middle of a target chain
            // (`b.get()[0] = 9`, `make().field = 1`): the assignment
            // mutates the container/field reached through the call
            // result, it does not assign to the call result itself.
            // A chain that *ends* in a call is rejected after the loop.
            let call_type_args = if matches!(
                target,
                AssignTarget::One(Expr::Name(_) | Expr::Member { .. })
            ) {
                self.try_parse_call_type_args().unwrap_or_default()
            } else {
                Vec::new()
            };
            if self.eat(&K::LParen) {
                let mut args: Vec<Expr> = Vec::new();
                let mut kwargs: Vec<(String, Expr)> = Vec::new();
                if !self.check(&K::RParen) {
                    loop {
                        let is_kw = matches!(self.kind(), K::Ident(_))
                            && matches!(
                                self.tokens.get(self.pos + 1).map(|t| &t.kind),
                                Some(K::Eq)
                            );
                        if is_kw {
                            let kw_name = self.ident()?;
                            self.expect(&K::Eq, "expected '=' in keyword argument")?;
                            kwargs.push((kw_name, self.expression(0)?));
                        } else if self.check(&K::Power)
                            || (self.check(&K::Star)
                                && matches!(
                                    self.tokens.get(self.pos + 1).map(|t| &t.kind),
                                    Some(K::Star)
                                ))
                        {
                            if self.eat(&K::Power) {
                                // `**kwargs` (single lexer token).
                            } else {
                                self.advance();
                                self.advance();
                            }
                            let inner = self.expression(0)?;
                            kwargs.push(("__swpl_kwargs_unpack__".to_string(), inner));
                        } else if self.eat(&K::Star) {
                            let inner = self.expression(0)?;
                            args.push(Expr::Call {
                                callee: Box::new(Expr::Name("__swpl_unpack__".into())),
                                args: vec![inner],
                                kwargs: Vec::new(),
                                type_args: Vec::new(),
                            });
                        } else {
                            args.push(self.expression(0)?);
                        }
                        if !self.eat(&K::Comma) {
                            break;
                        }
                        if self.check(&K::RParen) {
                            break;
                        }
                    }
                }
                self.expect(&K::RParen, "expected ')' after call arguments")?;
                target = match target {
                    AssignTarget::One(callee) => {
                        // Mirror the expression parser's one-argument
                        // `range(n)` desugar for a constructor-style base.
                        let mut args = args;
                        if args.len() == 1
                            && kwargs.is_empty()
                            && matches!(&callee, Expr::Name(n) if n == "range")
                        {
                            args.insert(0, Expr::Literal(Literal::Int(0)));
                        }
                        AssignTarget::One(Expr::Call {
                            callee: Box::new(callee),
                            args,
                            kwargs,
                            type_args: call_type_args,
                        })
                    }
                    _ => {
                        let t = self.current().clone();
                        return Err(Diagnostic::at(
                            "invalid assignment target",
                            t.line,
                            t.column,
                        ));
                    }
                };
                continue;
            }
            break;
        }
        if matches!(&target, AssignTarget::One(Expr::Call { .. })) {
            let t = self.current().clone();
            return Err(Diagnostic::at(
                "cannot assign to a call result",
                t.line,
                t.column,
            ));
        }
        Ok(if starred {
            AssignTarget::Starred(Box::new(target))
        } else {
            target
        })
    }
    /// Parse a bare or parenthesized target list: `a, b`, `(a, b)`,
    /// `a,`, `(a,)`. A lone target returns `One`.
    fn parse_assign_target_list(&mut self) -> Result<AssignTarget, Diagnostic> {
        let first = self.parse_assign_target()?;
        if !self.check(&K::Comma) {
            return Ok(first);
        }
        let mut list = vec![first];
        while self.eat(&K::Comma) {
            if self.assign_op_at(self.pos).is_some() {
                break;
            }
            list.push(self.parse_assign_target()?);
        }
        Ok(AssignTarget::Many(list))
    }
    /// `a = b = v` → chain targets `[b]` (outer `a` handled by the
    /// caller), innermost value `v`.
    fn flatten_assign_chain(mut e: Expr, out: &mut Vec<Expr>) -> Expr {
        loop {
            match e {
                Expr::Assign { target, op, value } if op == "=" => {
                    out.push(*target);
                    e = *value;
                }
                other => return other,
            }
        }
    }
    /// `if len(tmp) != N { raise ValueError(...) }` (or `< N` when a
    /// starred target absorbs the surplus). Tuple unpacking must
    /// never silently truncate or pad.
    fn unpack_length_guard(&self, tmp: &str, expected: usize, min_only: bool) -> Stmt {
        let len_call = Expr::Call {
            callee: Box::new(Expr::Name("len".to_string())),
            args: vec![Expr::Name(tmp.to_string())],
            kwargs: Vec::new(),
            type_args: Vec::new(),
        };
        let msg = if min_only {
            format!("not enough values to unpack (expected at least {expected})")
        } else {
            format!("too many or not enough values to unpack (expected {expected})")
        };
        Stmt::If {
            condition: Expr::Binary {
                left: Box::new(len_call),
                op: if min_only {
                    "<".to_string()
                } else {
                    "!=".to_string()
                },
                right: Box::new(Expr::Literal(Literal::Int(expected as i64))),
            },
            then_body: vec![Stmt::Raise(Some(Expr::Call {
                callee: Box::new(Expr::Name("ValueError".to_string())),
                args: vec![Expr::Literal(Literal::Str(msg))],
                kwargs: Vec::new(),
                type_args: Vec::new(),
            }))],
            else_body: Vec::new(),
        }
    }
    /// Emit assigns unpacking `source` into `target`: groups bind a
    /// hidden temp once (RHS evaluated exactly once, so
    /// `a, b = b, a` swaps correctly), starred targets take a slice.
    fn emit_unpack_assign(
        &mut self,
        source: Expr,
        target: AssignTarget,
        stmts: &mut Vec<Stmt>,
        line: usize,
        col: usize,
    ) -> Result<(), Diagnostic> {
        match target {
            AssignTarget::One(leaf) => {
                stmts.push(Stmt::Expr(Expr::Assign {
                    target: Box::new(leaf),
                    op: "=".to_string(),
                    value: Box::new(source),
                }));
                Ok(())
            }
            AssignTarget::Starred(inner) => {
                self.emit_unpack_assign(source, *inner, stmts, line, col)
            }
            AssignTarget::Many(list) => {
                let starred_count = list
                    .iter()
                    .filter(|t| matches!(t, AssignTarget::Starred(_)))
                    .count();
                if starred_count > 1 {
                    return Err(Diagnostic::at(
                        "multiple starred expressions in assignment",
                        line,
                        col,
                    ));
                }
                let n = self.with_counter;
                self.with_counter += 1;
                let tmp = format!("__unpack_{n}");
                stmts.push(Stmt::Var(VarDecl {
                    mutable: false,
                    name: tmp.clone(),
                    ty: None,
                    value: Some(source),
                    is_static: false,
                }));
                let total = list.len();
                for (i, t) in list.into_iter().enumerate() {
                    match t {
                        AssignTarget::Starred(inner) => {
                            let tail = total - i - 1;
                            let stop = if tail == 0 {
                                Expr::Literal(Literal::None)
                            } else {
                                Expr::Binary {
                                    left: Box::new(Self::builtin_call(
                                        "len",
                                        vec![Expr::Name(tmp.clone())],
                                    )),
                                    op: "-".to_string(),
                                    right: Box::new(Expr::Literal(Literal::Int(tail as i64))),
                                }
                            };
                            let slice = Expr::Call {
                                callee: Box::new(Expr::Name("__swpl_slice__".to_string())),
                                args: vec![
                                    Expr::Name(tmp.clone()),
                                    Expr::Literal(Literal::Int(i as i64)),
                                    stop,
                                    Expr::Literal(Literal::None),
                                    // 5th arg: slice as plain list (starred targets)
                                    Expr::Literal(Literal::Bool(true)),
                                ],
                                kwargs: Vec::new(),
                                type_args: Vec::new(),
                            };
                            // Python starred targets always receive a
                            // list, even when unpacking a tuple/string.
                            let slice = Self::builtin_call("list", vec![slice]);
                            self.emit_unpack_assign(slice, *inner, stmts, line, col)?;
                        }
                        other => {
                            let elem = Expr::Index {
                                object: Box::new(Expr::Name(tmp.clone())),
                                index: Box::new(Expr::Literal(Literal::Int(i as i64))),
                            };
                            self.emit_unpack_assign(elem, other, stmts, line, col)?;
                        }
                    }
                }
                Ok(())
            }
        }
    }

    fn parse_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        // `do { body } while (cond);` — contextual `do` (only when a
        // block follows, so a variable/call named `do` is unaffected).
        // Desugars to a flag-guarded while: the flag is set false as the
        // body's first statement, so break exits and continue re-tests
        // the real condition, exactly like a native do-while.
        if matches!(self.kind(), K::Ident(n) if n == "do")
            && matches!(
                self.tokens.get(self.pos + 1).map(|t| &t.kind),
                Some(K::LBrace)
            )
        {
            self.advance();
            let mut body = self.parse_block()?;
            let n = self.with_counter;
            self.with_counter += 1;
            let flag = format!("__do_once_{n}");
            let kw = self.expect(&K::While, "expected 'while' after do block")?;
            let condition = self.expression_after(
                kw.line,
                kw.column,
                "missing condition after 'while' in do-while".to_string(),
                "add a condition expression after 'while' (for example a comparison)",
            )?;
            let _ = self.eat(&K::Semicolon);
            let mut guarded: Vec<Stmt> = vec![Stmt::Expr(Expr::Assign {
                target: Box::new(Expr::Name(flag.clone())),
                op: "=".into(),
                value: Box::new(Expr::Literal(Literal::Bool(false))),
            })];
            guarded.append(&mut body);
            return Ok(Stmt::Block(vec![
                Stmt::Var(VarDecl {
                    mutable: true,
                    name: flag.clone(),
                    ty: None,
                    value: Some(Expr::Literal(Literal::Bool(true))),
                    is_static: false,
                }),
                Stmt::While {
                    condition: Expr::Binary {
                        op: "or".into(),
                        left: Box::new(Expr::Name(flag)),
                        right: Box::new(condition),
                    },
                    body: guarded,
                },
            ]));
        }
        // `global name[, name...];` / `nonlocal name[, name...];`:
        // Python spelling. SWPL assignments already resolve module
        // globals by name (locals shadow), and a lifted nested fn
        // writes captures through its environment object, so the
        // declaration itself is a no-op marker — accepted so ported
        // code parses instead of dying on an "unresolved name".
        if matches!(self.kind(), K::Ident(n) if n == "global" || n == "nonlocal")
            && matches!(
                self.tokens.get(self.pos + 1).map(|t| &t.kind),
                Some(K::Ident(_))
            )
        {
            self.advance();
            loop {
                self.ident()?;
                if !self.eat(&K::Comma) {
                    break;
                }
            }
            self.terminator();
            return Ok(Stmt::Block(Vec::new()));
        }
        // Nested function statement `fn name(...) { ... }` (also
        // `async fn name(...)`): lifted to a synthetic top-level
        // function plus a closure-creation binding, so it captures
        // enclosing locals through the environment list.
        if self.check(&K::Fn) {
            self.advance();
            let stmts = self.parse_nested_fn_stmt()?;
            return Ok(Self::single_or_block(stmts));
        }
        if self.check(&K::Async)
            && matches!(self.tokens.get(self.pos + 1).map(|t| &t.kind), Some(K::Fn))
        {
            self.advance();
            self.advance();
            let stmts = self.parse_nested_fn_stmt()?;
            return Ok(Self::single_or_block(stmts));
        }
        // `match subject { pattern => body, ... }`: desugars to an
        // if/else chain over a hidden subject temporary (evaluated
        // exactly once). Patterns: literals, `_`, a bare name (binds
        // the subject), dotted/constant names (equality test),
        // `[a, b]` sequences, `p1 | p2` alternatives, and an optional
        // `if guard` after the pattern.
        if matches!(self.kind(), K::Ident(n) if n == "match")
            && self
                .tokens
                .get(self.pos + 1)
                .is_some_and(|_t| self.starts_expression_at(self.pos + 1))
        {
            return self.parse_match_stmt();
        }
        if self.check(&K::Let) || self.check(&K::Var) {
            let stmts = self.parse_var_stmt_multi()?;
            return Ok(Self::single_or_block(stmts));
        }
        if self.check(&K::Return) {
            let kw = self.advance();
            let v = if self.check(&K::RBrace) || self.check(&K::Semicolon) || self.check(&K::Eof) {
                None
            } else if self.starts_expression() {
                // `return a, b` is `return (a, b)`.
                Some(Self::tuple_or_single(self.expression_list_after(
                    kw.line,
                    kw.column,
                    "missing return value after 'return'".to_string(),
                    "add an expression after 'return', or remove it for a bare return",
                )?))
            } else {
                return Err(self.anchored_missing(
                    kw.line,
                    kw.column,
                    "missing return value after 'return'".to_string(),
                    "add an expression after 'return', or remove it for a bare return",
                ));
            };
            self.terminator();
            return Ok(Stmt::Return(v));
        }
        if self.check(&K::If) {
            let kw = self.advance();
            let condition = self.expression_after(
                kw.line,
                kw.column,
                "missing condition after 'if'".to_string(),
                "add a condition expression after 'if' (for example a comparison)",
            )?;
            let then_body = self.parse_block()?;
            // `else if` ladder: collect (condition, then_body) rungs
            // iteratively and fold them into nested If statements, so a
            // long dispatch ladder costs no parse_stmt recursion depth
            // per rung (the resulting tree is unchanged).
            let mut chain: Vec<(Expr, Vec<Stmt>)> = vec![(condition, then_body)];
            let mut tail_else: Vec<Stmt> = Vec::new();
            while self.eat(&K::Else) {
                if self.check(&K::If) {
                    let kw = self.advance();
                    let condition = self.expression_after(
                        kw.line,
                        kw.column,
                        "missing condition after 'if'".to_string(),
                        "add a condition expression after 'if' (for example a comparison)",
                    )?;
                    let body = self.parse_block()?;
                    chain.push((condition, body));
                } else {
                    tail_else = self.parse_block()?;
                    break;
                }
            }
            let mut rungs = chain.into_iter().rev();
            let (condition, then_body) = rungs.next().expect("if chain has a first rung");
            let mut stmt = Stmt::If {
                condition,
                then_body,
                else_body: tail_else,
            };
            for (condition, then_body) in rungs {
                stmt = Stmt::If {
                    condition,
                    then_body,
                    else_body: vec![stmt],
                };
            }
            return Ok(stmt);
        }
        if self.check(&K::While) {
            let kw = self.advance();
            let condition = self.expression_after(
                kw.line,
                kw.column,
                "missing condition after 'while'".to_string(),
                "add a condition expression after 'while' (for example a comparison)",
            )?;
            let mut body = self.parse_block()?;
            if self.eat(&K::Else) {
                // while-else: else runs when the condition goes false
                // without a break.
                let else_body = self.parse_block()?;
                let n = self.with_counter;
                self.with_counter += 1;
                let flag = format!("__loop_broke_{n}");
                Self::rewrite_loop_breaks(&mut body, &flag);
                return Ok(Self::loop_else_wrap(
                    Stmt::While { condition, body },
                    &flag,
                    else_body,
                ));
            }
            return Ok(Stmt::While { condition, body });
        }
        if self.eat(&K::For) {
            // `for a, b in xs` / `for (a, b) in xs`: desugar tuples
            // (lists) via a temporary loop variable + index assigns.
            let mut targets: Vec<String> = Vec::new();
            let parenthesized = self.eat(&K::LParen);
            targets.push(self.ident()?);
            while self.eat(&K::Comma) {
                targets.push(self.ident()?);
            }
            if parenthesized {
                self.expect(&K::RParen, "expected ')' in for target")?;
            }
            let in_tok = self.expect(&K::In, "expected 'in' in for loop")?;
            let mut iterable = Self::tuple_or_single(self.expression_list_after(
                in_tok.line,
                in_tok.column,
                "missing iterable after 'in' in for loop".to_string(),
                "add the collection expression after 'in' (for example a list or range)",
            )?);
            self.push_scope(targets.iter().cloned());
            let mut body = self.parse_block()?;
            // for-else: else runs when the iterable is exhausted without
            // a break (Python semantics).
            let mut loop_else: Option<Vec<Stmt>> = None;
            let mut loop_flag: Option<String> = None;
            if self.eat(&K::Else) {
                loop_else = Some(self.parse_block()?);
                let n = self.with_counter;
                self.with_counter += 1;
                let flag = format!("__loop_broke_{n}");
                Self::rewrite_loop_breaks(&mut body, &flag);
                loop_flag = Some(flag);
            }
            self.pop_scope();
            // Native lowering iterates named/call expressions; a bare
            // list/map/tuple literal (`for x in [1, 2]`, `for x in 1, 2`)
            // or a computed collection (`for c in "ab" + "cd"`) is bound
            // to a hidden temporary first, exactly like the unpack
            // desugar below. The temporary is a real local, so it is
            // GC-rooted for the whole loop just like a user-bound variable.
            let mut iter_decl: Option<Stmt> = None;
            if matches!(
                iterable,
                Expr::List(_)
                    | Expr::Tuple(_)
                    | Expr::Map(_)
                    | Expr::Binary { .. }
                    | Expr::Ternary { .. }
            ) {
                let n = self.with_counter;
                self.with_counter += 1;
                let tmp = format!("__for_iter_{n}");
                iter_decl = Some(Stmt::Var(VarDecl {
                    mutable: false,
                    name: tmp.clone(),
                    ty: None,
                    value: Some(iterable),
                    is_static: false,
                }));
                iterable = Expr::Name(tmp);
            }
            if targets.len() == 1 {
                let stmt = Stmt::For {
                    name: targets.into_iter().next().unwrap(),
                    iterable,
                    body,
                };
                let wrapped = match iter_decl {
                    Some(decl) => Stmt::Block(vec![decl, stmt]),
                    None => stmt,
                };
                return Ok(match (&loop_flag, &loop_else) {
                    (Some(flag), Some(else_body)) => {
                        Self::loop_else_wrap(wrapped, flag, else_body.clone())
                    }
                    _ => wrapped,
                });
            }
            let n = self.with_counter;
            self.with_counter += 1;
            let tmp = format!("__for_unpack_{n}");
            let mut prefix: Vec<Stmt> = targets
                .into_iter()
                .enumerate()
                .map(|(i, t)| {
                    // Declare (not assign) each target: the loop variable
                    // is the hidden unpack temporary, so the targets have
                    // no prior declaration for an assignment to resolve to.
                    Stmt::Var(VarDecl {
                        mutable: false,
                        name: t,
                        ty: None,
                        value: Some(Expr::Index {
                            object: Box::new(Expr::Name(tmp.clone())),
                            index: Box::new(Expr::Literal(Literal::Int(i as i64))),
                        }),
                        is_static: false,
                    })
                })
                .collect();
            prefix.append(&mut body);
            let stmt = Stmt::For {
                name: tmp,
                iterable,
                body: prefix,
            };
            let wrapped = match iter_decl {
                Some(decl) => Stmt::Block(vec![decl, stmt]),
                None => stmt,
            };
            return Ok(match (&loop_flag, &loop_else) {
                (Some(flag), Some(else_body)) => {
                    Self::loop_else_wrap(wrapped, flag, else_body.clone())
                }
                _ => wrapped,
            });
        }
        if self.check(&K::With) {
            let kw = self.advance();
            // `with EXPR [as name] (, EXPR [as name])* { body }`,
            // desugared to __enter__/__exit__ try/except/finally below.
            let mut items: Vec<(Expr, Option<String>)> = Vec::new();
            let mut anchor = (kw.line, kw.column);
            loop {
                let e = self.expression_after(
                    anchor.0,
                    anchor.1,
                    "missing context expression after 'with'".to_string(),
                    "add a context-manager expression after 'with'",
                )?;
                let item_name = if self.eat(&K::As) {
                    Some(self.ident()?)
                } else {
                    None
                };
                items.push((e, item_name));
                if self.check(&K::Comma) {
                    let comma = self.advance();
                    anchor = (comma.line, comma.column);
                } else {
                    break;
                }
            }
            self.push_scope(items.iter().filter_map(|(_, n)| n.clone()));
            let body = self.parse_block()?;
            self.pop_scope();
            return Ok(self.desugar_with(items, body));
        }
        if self.eat(&K::Try) {
            let body = self.parse_block()?;
            let mut handlers = Vec::new();
            while self.eat(&K::Except) {
                let ty = if self.check(&K::LBrace) {
                    None
                } else {
                    Some(self.parse_type()?)
                };
                let name = if self.eat(&K::As) {
                    Some(self.ident()?)
                } else {
                    None
                };
                self.push_scope(name.iter().cloned());
                let handler_body = self.parse_block()?;
                self.pop_scope();
                handlers.push(ExceptHandler {
                    ty,
                    name,
                    body: handler_body,
                });
            }
            let else_body = if self.eat(&K::Else) {
                self.parse_block()?
            } else {
                Vec::new()
            };
            let finally_body = if self.eat(&K::Finally) {
                self.parse_block()?
            } else {
                Vec::new()
            };
            if handlers.is_empty() && finally_body.is_empty() {
                return Err(Diagnostic::at(
                    "try requires at least one except or finally clause",
                    self.current().line,
                    self.current().column,
                ));
            }
            return Ok(Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            });
        }
        if self.check(&K::Raise) {
            let kw = self.advance();
            let value =
                if self.check(&K::Semicolon) || self.check(&K::RBrace) || self.check(&K::Eof) {
                    None
                } else if self.starts_expression() {
                    Some(self.expression(0)?)
                } else {
                    return Err(self.anchored_missing(
                        kw.line,
                        kw.column,
                        "missing exception value after 'raise'".to_string(),
                        "add the exception expression after 'raise', or remove it to re-raise",
                    ));
                };
            self.terminator();
            return Ok(Stmt::Raise(value));
        }
        if self.eat(&K::Break) {
            self.terminator();
            return Ok(Stmt::Break);
        }
        if self.eat(&K::Continue) {
            self.terminator();
            return Ok(Stmt::Continue);
        }
        if self.check(&K::LBrace) {
            return Ok(Stmt::Block(self.parse_block()?));
        }
        // Tuple assignment (bare or parenthesized): `a, b = rhs`,
        // `(a, b) = rhs`, `a, *mid, b = rhs`, plus single-target
        // `a = 1, 2` / `a += 1, 2`. Detected by token scan so
        // ordinary statements backtrack untouched. The RHS is a
        // bare-tuple expression list evaluated once through a
        // hidden temp (see emit_unpack_assign), so swaps work.
        if let Some((op_idx, op, is_aug)) = self.scan_assign_stmt() {
            let target = self.parse_assign_target_list()?;
            if self.pos != op_idx {
                let t = self.current().clone();
                return Err(Diagnostic::at(
                    "invalid assignment target",
                    t.line,
                    t.column,
                ));
            }
            let op_tok = self.advance();
            if matches!(target, AssignTarget::Starred(_)) {
                return Err(Diagnostic::at(
                    "starred assignment target must be in a tuple target",
                    op_tok.line,
                    op_tok.column,
                ));
            }
            if is_aug && matches!(target, AssignTarget::Many(_)) {
                return Err(Diagnostic::at(
                    "cannot use augmented assignment with a tuple target",
                    op_tok.line,
                    op_tok.column,
                ));
            }
            let mut values = self.expression_list_after(
                op_tok.line,
                op_tok.column,
                format!("missing value after '{op}' in assignment"),
                "add an expression after '=' (for example a literal, a variable, or a call that returns a value)",
            )?;
            let mut chain_targets: Vec<Expr> = Vec::new();
            if values.len() > 1 {
                let first = values.remove(0);
                let inner = Self::flatten_assign_chain(first, &mut chain_targets);
                values.insert(0, inner);
            }
            self.terminator();
            match target {
                AssignTarget::One(leaf) => {
                    let value = Self::tuple_or_single(values);
                    let mut stmts = vec![Stmt::Expr(Expr::Assign {
                        target: Box::new(leaf),
                        op: op.to_string(),
                        value: Box::new(value.clone()),
                    })];
                    for ct in chain_targets {
                        stmts.push(Stmt::Expr(Expr::Assign {
                            target: Box::new(ct),
                            op: "=".to_string(),
                            value: Box::new(value.clone()),
                        }));
                    }
                    return Ok(Self::single_or_block(stmts));
                }
                AssignTarget::Many(list) => {
                    let top_count = list.len();
                    let has_star = list.iter().any(|t| matches!(t, AssignTarget::Starred(_)));
                    let min_count = if has_star { top_count - 1 } else { top_count };
                    let expect_desc = if has_star {
                        format!("at least {min_count}")
                    } else {
                        top_count.to_string()
                    };
                    let source = if values.len() == 1 {
                        values.into_iter().next().unwrap()
                    } else {
                        if values.len() < min_count || (!has_star && values.len() != top_count) {
                            return Err(Diagnostic::at(
                                format!(
                                    "tuple assignment expects {expect_desc} values, found {}",
                                    values.len()
                                ),
                                op_tok.line,
                                op_tok.column,
                            ));
                        }
                        Expr::Tuple(values)
                    };
                    let static_len = match &source {
                        Expr::List(xs) | Expr::Tuple(xs) => Some(xs.len()),
                        Expr::Literal(Literal::Str(s)) => Some(s.chars().count()),
                        _ => None,
                    };
                    if let Some(n) = static_len {
                        if n < min_count || (!has_star && n != top_count) {
                            return Err(Diagnostic::at(
                                format!("tuple assignment expects {expect_desc} values, found {n}"),
                                op_tok.line,
                                op_tok.column,
                            ));
                        }
                    }
                    let n = self.with_counter;
                    self.with_counter += 1;
                    let tmp = format!("__unpack_{n}");
                    let mut stmts = vec![Stmt::Var(VarDecl {
                        mutable: false,
                        name: tmp.clone(),
                        ty: None,
                        value: Some(source),
                        is_static: false,
                    })];
                    if static_len.is_none() {
                        // Length-check through an `any` temp so a
                        // non-iterable RHS (e.g. `a, b = 1`) raises the
                        // runtime TypeError from `len` instead of a
                        // compile-time typed-`len` rejection.
                        let ln = self.with_counter;
                        self.with_counter += 1;
                        let len_tmp = format!("__unpack_len_{ln}");
                        stmts.push(Stmt::Var(VarDecl {
                            mutable: false,
                            name: len_tmp.clone(),
                            ty: Some(TypeExpr::Named("any".to_string())),
                            value: Some(Expr::Name(tmp.clone())),
                            is_static: false,
                        }));
                        stmts.push(self.unpack_length_guard(&len_tmp, min_count, has_star));
                    }
                    for ct in chain_targets {
                        stmts.push(Stmt::Expr(Expr::Assign {
                            target: Box::new(ct),
                            op: "=".to_string(),
                            value: Box::new(Expr::Name(tmp.clone())),
                        }));
                    }
                    self.emit_unpack_assign(
                        Expr::Name(tmp.clone()),
                        AssignTarget::Many(list),
                        &mut stmts,
                        op_tok.line,
                        op_tok.column,
                    )?;
                    return Ok(Self::single_or_block(stmts));
                }
                AssignTarget::Starred(_) => {
                    return Err(Diagnostic::at(
                        "starred assignment target must be in a tuple target",
                        op_tok.line,
                        op_tok.column,
                    ));
                }
            }
        }
        let e = self.expression(0)?;
        if self.check(&K::Comma) {
            // Bare tuple expression statement: `a, b;` evaluates both.
            let mut xs = vec![e];
            while self.eat(&K::Comma) {
                if !self.starts_expression() {
                    break;
                }
                // min=2: `=` (prec 1) must not be swallowed into a
                // tuple element (`a, 1 = ...` stays a parse error).
                xs.push(self.expression(2)?);
            }
            self.terminator();
            return Ok(Stmt::Expr(Expr::Tuple(xs)));
        }

        self.terminator();
        Ok(Stmt::Expr(e))
    }

    /// Desugar `with EXPR as name { body }` (possibly several items)
    /// into nested try/except/finally statements implementing the
    /// Python context-manager protocol:
    ///   var __with_tmp_N = EXPR;
    ///   var __with_entered_N = false; var __with_exited_N = false;
    ///   try {
    ///       var name = __with_tmp_N.__enter__();   // or bare call
    ///       __with_entered_N = true;
    ///       body
    ///   } except as __with_exc_N {
    ///       if __with_entered_N == true {
    ///           __with_exited_N = true;
    ///           if __with_tmp_N.__exit__(__with_exc_N) != true {
    ///               raise __with_exc_N;
    ///           }
    ///       } else {
    ///           raise __with_exc_N;
    ///       }
    ///   } finally {
    ///       if __with_entered_N == true && __with_exited_N == false {
    ///           __with_tmp_N.__exit__(None);
    ///       }
    ///   }
    /// `__exit__` therefore runs exactly once on every path (normal,
    /// break/continue/return, suppressed or re-raised exception) and
    /// never when `__enter__` itself raised; only an explicit `true`
    /// return suppresses an exception, exactly like Python. The
    /// single-argument SWPL convention passes the caught exception
    /// (or None) instead of Python's 3-tuple.
    fn desugar_with(&mut self, items: Vec<(Expr, Option<String>)>, body: Vec<Stmt>) -> Stmt {
        fn call_exit(tmp: &str, arg: Expr) -> Expr {
            Expr::Call {
                callee: Box::new(Expr::Member {
                    object: Box::new(Expr::Name(tmp.to_string())),
                    name: "__exit__".to_string(),
                }),
                args: vec![arg],
                kwargs: Vec::new(),
                type_args: Vec::new(),
            }
        }
        fn assign_flag(name: &str, value: bool) -> Stmt {
            Stmt::Expr(Expr::Assign {
                target: Box::new(Expr::Name(name.to_string())),
                op: "=".to_string(),
                value: Box::new(Expr::Literal(Literal::Bool(value))),
            })
        }
        fn flag_is(name: &str, value: bool) -> Expr {
            Expr::Binary {
                left: Box::new(Expr::Name(name.to_string())),
                op: "==".to_string(),
                right: Box::new(Expr::Literal(Literal::Bool(value))),
            }
        }
        let mut stmts = body;
        for (expr, name) in items.into_iter().rev() {
            let n = self.with_counter;
            self.with_counter += 1;
            let tmp = format!("__with_tmp_{n}");
            let entered = format!("__with_entered_{n}");
            let exited = format!("__with_exited_{n}");
            let exc = format!("__with_exc_{n}");
            let enter_call = Expr::Call {
                callee: Box::new(Expr::Member {
                    object: Box::new(Expr::Name(tmp.clone())),
                    name: "__enter__".to_string(),
                }),
                args: Vec::new(),
                kwargs: Vec::new(),
                type_args: Vec::new(),
            };
            let mut inner: Vec<Stmt> = Vec::new();
            match name {
                Some(name) => inner.push(Stmt::Var(VarDecl {
                    mutable: false,
                    name,
                    ty: None,
                    value: Some(enter_call),
                    is_static: false,
                })),
                None => inner.push(Stmt::Expr(enter_call)),
            }
            inner.push(assign_flag(&entered, true));
            inner.extend(stmts);
            let handler = ExceptHandler {
                ty: None,
                name: Some(exc.clone()),
                body: vec![Stmt::If {
                    condition: flag_is(&entered, true),
                    then_body: vec![
                        assign_flag(&exited, true),
                        Stmt::If {
                            condition: Expr::Binary {
                                left: Box::new(call_exit(&tmp, Expr::Name(exc.clone()))),
                                op: "!=".to_string(),
                                right: Box::new(Expr::Literal(Literal::Bool(true))),
                            },
                            // Bare raise re-raises the pending exception
                            // with its original type; `raise exc_var`
                            // would lose it (generic Exception box).
                            then_body: vec![Stmt::Raise(None)],
                            else_body: Vec::new(),
                        },
                    ],
                    else_body: vec![Stmt::Raise(None)],
                }],
            };
            let finally_body = vec![Stmt::If {
                condition: Expr::Binary {
                    left: Box::new(flag_is(&entered, true)),
                    op: "and".to_string(),
                    right: Box::new(flag_is(&exited, false)),
                },
                then_body: vec![Stmt::Expr(call_exit(&tmp, Expr::Literal(Literal::None)))],
                else_body: Vec::new(),
            }];
            stmts = vec![
                Stmt::Var(VarDecl {
                    mutable: false,
                    name: tmp.clone(),
                    ty: None,
                    value: Some(expr),
                    is_static: false,
                }),
                Stmt::Var(VarDecl {
                    mutable: true,
                    name: entered.clone(),
                    ty: None,
                    value: Some(Expr::Literal(Literal::Bool(false))),
                    is_static: false,
                }),
                Stmt::Var(VarDecl {
                    mutable: true,
                    name: exited,
                    ty: None,
                    value: Some(Expr::Literal(Literal::Bool(false))),
                    is_static: false,
                }),
                Stmt::Try {
                    body: inner,
                    handlers: vec![handler],
                    else_body: Vec::new(),
                    finally_body,
                },
            ];
        }
        Stmt::Block(stmts)
    }
    fn precedence(k: &K) -> Option<(u8, bool, &'static str)> {
        Some(match k {
            K::Eq => (1, true, "="),
            K::ColonEq => (1, true, ":="),
            K::PlusEq => (1, true, "+="),
            K::MinusEq => (1, true, "-="),
            K::StarEq => (1, true, "*="),
            K::StarStarEq => (1, true, "**="),
            K::SlashEq => (1, true, "/="),
            K::PercentEq => (1, true, "%="),
            K::Or | K::PipePipe => (2, false, "or"),
            K::And | K::AmpAmp => (3, false, "and"),
            K::Pipe => (4, false, "|"),
            K::Caret => (5, false, "^"),
            K::Amp => (6, false, "&"),
            K::EqEq => (7, false, "=="),
            K::NotEq => (7, false, "!="),
            K::Lt => (8, false, "<"),
            K::Lte => (8, false, "<="),
            K::Gt => (8, false, ">"),
            K::Gte => (8, false, ">="),
            K::Shl => (9, false, "<<"),
            K::Shr => (9, false, ">>"),
            K::DotDot => (10, false, ".."),
            K::DotDotEq => (10, false, "..="),
            K::Plus => (11, false, "+"),
            K::Minus => (11, false, "-"),
            K::Star => (12, false, "*"),
            K::Slash => (12, false, "/"),
            K::FloorSlash => (12, false, "//"),
            K::Percent => (12, false, "%"),
            K::Power => (13, true, "**"),
            _ => return None,
        })
    }
    #[allow(clippy::redundant_locals)]
    #[allow(clippy::collapsible_match)]
    fn expression(&mut self, min: u8) -> Result<Expr, Diagnostic> {
        let mut left = self.prefix()?;
        loop {
            // Explicit generic call `Box<int>(42)` / `obj.m<T>(...)`: only
            // a `<...>` shape immediately followed by `(` counts (see
            // `try_parse_call_type_args`); anything else stays a comparison.
            let call_type_args = if matches!(left, Expr::Name(_) | Expr::Member { .. }) {
                self.try_parse_call_type_args().unwrap_or_default()
            } else {
                Vec::new()
            };
            if self.eat(&K::LParen) {
                let mut args = Vec::new();
                let mut kwargs: Vec<(String, Expr)> = Vec::new();
                if !self.check(&K::RParen) {
                    loop {
                        // Keyword argument `name=value` (not `==`): lookahead
                        // of an identifier immediately followed by `=`.
                        let is_kw = matches!(self.kind(), K::Ident(_))
                            && matches!(
                                self.tokens.get(self.pos + 1).map(|t| &t.kind),
                                Some(K::Eq)
                            );
                        if is_kw {
                            let kw_name = self.ident()?;
                            self.expect(&K::Eq, "expected '=' in keyword argument")?;
                            let kw_value = self.expression(0)?;
                            kwargs.push((kw_name, kw_value));
                        } else if self.check(&K::Power) {
                            // `**kwargs` unpacking (lexer emits one Power token)
                            self.advance();
                            let inner = self.expression(0)?;
                            kwargs.push(("__swpl_kwargs_unpack__".to_string(), inner));
                        } else if self.check(&K::Star)
                            && matches!(
                                self.tokens.get(self.pos + 1).map(|t| &t.kind),
                                Some(K::Star)
                            )
                        {
                            // `**kwargs` unpacking: kept as a marker
                            // kwarg (`__swpl_kwargs_unpack__`) expanded
                            // by typed-HIR, mirroring `*args` below.
                            self.advance();
                            self.advance();
                            let inner = self.expression(0)?;
                            kwargs.push(("__swpl_kwargs_unpack__".to_string(), inner));
                        } else if self.eat(&K::Star) {
                            // `*args` unpacking: desugar to the base expression
                            // plus each element access is not representable
                            // here; store elements via synthetic index access
                            // at the typed-HIR layer instead. We expand
                            // `f(*xs)` to `f(xs[0], xs[1], ...)` lazily in
                            // typed_hir only when the callee arity is known,
                            // so keep it as a positional marker expression:
                            // `__swpl_unpack__(xs)`.
                            let inner = self.expression(0)?;
                            args.push(Expr::Call {
                                callee: Box::new(Expr::Name("__swpl_unpack__".into())),
                                args: vec![inner],
                                kwargs: Vec::new(),
                                type_args: Vec::new(),
                            });
                        } else {
                            args.push(self.expression(0)?);
                        }
                        if !self.eat(&K::Comma) {
                            break;
                        }
                        if self.check(&K::RParen) {
                            break;
                        }
                    }
                }
                self.expect(&K::RParen, "expected ')' after call arguments")?;
                // Python-style one-argument range: range(n) == range(0, n).
                let mut args = args;
                if args.len() == 1 && kwargs.is_empty() {
                    if let Expr::Name(callee_name) = &left {
                        if callee_name == "range" {
                            args.insert(0, Expr::Literal(Literal::Int(0)));
                        }
                    }
                }
                left = Expr::Call {
                    callee: Box::new(left),
                    args,
                    kwargs,
                    type_args: call_type_args,
                };
                continue;
            }
            if self.eat(&K::Dot) {
                let name = self.ident()?;
                left = Expr::Member {
                    object: Box::new(left),
                    name,
                };
                continue;
            }
            if self.eat(&K::LBracket) {
                // Slice `obj[start:stop:step]` (any part optional) desugars
                // to the internal `__swpl_slice__` builtin call; omitted
                // parts become `None`, which CPython also treats as
                // "use the default". A plain `obj[expr]` stays an Index.
                let start = if self.eat(&K::Colon) {
                    None
                } else {
                    let first = self.expression(0)?;
                    if !self.eat(&K::Colon) {
                        self.expect(&K::RBracket, "expected ']' after index")?;
                        left = Expr::Index {
                            object: Box::new(left),
                            index: Box::new(first),
                        };
                        continue;
                    }
                    Some(first)
                };
                let stop = if matches!(self.kind(), K::Colon | K::RBracket) {
                    None
                } else {
                    Some(self.expression(0)?)
                };
                let step = if self.eat(&K::Colon) {
                    if self.check(&K::RBracket) {
                        None
                    } else {
                        Some(self.expression(0)?)
                    }
                } else {
                    None
                };
                self.expect(&K::RBracket, "expected ']' after slice")?;
                let none = || Expr::Literal(Literal::None);
                left = Expr::Call {
                    callee: Box::new(Expr::Name("__swpl_slice__".into())),
                    args: vec![
                        left,
                        start.unwrap_or_else(none),
                        stop.unwrap_or_else(none),
                        step.unwrap_or_else(none),
                    ],
                    kwargs: Vec::new(),
                    type_args: Vec::new(),
                };
                continue;
            }
            // Python ternary `then if cond else otherwise` (lowest
            // precedence, below assignment). The `if` must sit on the
            // same line as the preceding expression so a following
            // `if` statement is never misread as a ternary.
            if min <= 1
                && matches!(self.kind(), K::If)
                && self.pos > 0
                && self.tokens[self.pos - 1].line == self.current().line
            {
                self.advance();
                let condition = self.expression(2)?;
                self.expect(&K::Else, "expected 'else' in conditional expression")?;
                let else_expr = self.expression(0)?;
                left = Expr::Ternary {
                    then_expr: Box::new(left),
                    condition: Box::new(condition),
                    else_expr: Box::new(else_expr),
                };
                continue;
            }
            let Some((prec, right_assoc, op)) = Self::precedence(self.kind()) else {
                break;
            };
            if prec < min {
                break;
            }
            let op_tok = self.current().clone();
            self.advance();
            if !self.starts_expression() {
                return Err(self.anchored_missing(
                    op_tok.line,
                    op_tok.column,
                    format!("missing operand after '{op}'"),
                    "add an expression after the operator",
                ));
            }
            let rhs = self.expression(if right_assoc { prec } else { prec + 1 })?;
            if prec == 1 {
                left = Expr::Assign {
                    target: Box::new(left),
                    op: op.into(),
                    value: Box::new(rhs),
                };
            } else if op == ".." || op == "..=" {
                left = Expr::Range {
                    start: Box::new(left),
                    end: Box::new(rhs),
                    inclusive: op == "..=",
                };
            } else if matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=") {
                // Chained comparison (Python): `a < b < c` means
                // `a < b and b < c` with the middle operand `b`
                // evaluated exactly ONCE and full short-circuit
                // semantics. We collect the full chain here and emit
                // a dedicated ChainCompare AST node; downstream stages
                // (semantic, typed_hir, codegen) handle it without
                // desugaring to `and` at parse time.
                let mut operands = vec![left.clone()];
                let mut ops = vec![];
                let mut _current_left = left;
                let mut current_op = op.into();
                let mut current_right = rhs;

                loop {
                    operands.push(current_right.clone());
                    ops.push(current_op);

                    let Some((p2, _, op2)) = Self::precedence(self.kind()) else {
                        break;
                    };
                    if !(p2 == 7 || p2 == 8) {
                        break;
                    }
                    let op2_tok = self.current().clone();
                    self.advance();
                    if !self.starts_expression() {
                        return Err(self.anchored_missing(
                            op2_tok.line,
                            op2_tok.column,
                            format!("missing operand after '{op2}'"),
                            "add an expression after the operator",
                        ));
                    }
                    let operand = self.expression(9)?;
                    _current_left = current_right;
                    current_op = op2.into();
                    current_right = operand;
                }

                left = Expr::ChainCompare { operands, ops };
            } else {
                left = Expr::Binary {
                    left: Box::new(left),
                    op: op.into(),
                    right: Box::new(rhs),
                };
            }
        }
        Ok(left)
    }
    // --- Python f-strings -------------------------------------------------
    // An f-string is desugared at parse time into the existing native
    // builtins (`str`/`repr`/`ascii`/`format`) joined with `+`, exactly
    // the calls a Python programmer would write by hand:
    //   f"n={x!r:>5}"  ==  "n=" + format(repr(x), ">5")
    //   f"{x:.2f}"     ==  format(x, ".2f")
    //   f"{x=}"        ==  "x=" + repr(x)
    // No new AST node and no interpreter path: every downstream stage
    // (semantic check, typed HIR, native codegen) sees ordinary calls.
    fn builtin_call(name: &str, args: Vec<Expr>) -> Expr {
        Expr::Call {
            callee: Box::new(Expr::Name(name.to_string())),
            args,
            kwargs: Vec::new(),
            type_args: Vec::new(),
        }
    }
    fn str_literal(text: String) -> Expr {
        Expr::Literal(Literal::Str(text))
    }
    fn concat2(left: Expr, right: Expr) -> Expr {
        Expr::Binary {
            left: Box::new(left),
            op: "+".to_string(),
            right: Box::new(right),
        }
    }
    fn combine_string_parts(parts: Vec<Expr>) -> Expr {
        let mut iter = parts.into_iter();
        match iter.next() {
            None => Self::str_literal(String::new()),
            Some(first) => iter.fold(first, Self::concat2),
        }
    }
    fn parse_subexpr(src: &str, line: usize, col: usize) -> Result<Expr, Diagnostic> {
        let tokens = Lexer::new(src).tokenize().map_err(|diags| {
            let d = diags
                .into_iter()
                .next()
                .unwrap_or_else(|| Diagnostic::at("invalid expression in f-string", line, col));
            Diagnostic::at(format!("in f-string: {}", d.message), line, col)
        })?;
        let mut sub = Parser::new(tokens);
        let expr = sub
            .expression(0)
            .map_err(|d| Diagnostic::at(format!("in f-string: {}", d.message), line, col))?;
        if !sub.check(&K::Eof) {
            return Err(Diagnostic::at(
                format!(
                    "in f-string: unexpected token after expression: {:?}",
                    sub.kind()
                ),
                line,
                col,
            ));
        }
        Ok(expr)
    }
    fn parse_fstring_parts(
        parts: Vec<FStrPart>,
        line: usize,
        col: usize,
    ) -> Result<Expr, Diagnostic> {
        let mut comps = Vec::new();
        for part in parts {
            match part {
                FStrPart::Text(text) => {
                    if !text.is_empty() {
                        comps.push(Self::str_literal(text));
                    }
                }
                FStrPart::Field(raw) => {
                    comps.push(Self::parse_fstring_field(&raw, line, col)?);
                }
            }
        }
        Ok(Self::combine_string_parts(comps))
    }
    /// Build the format-spec expression for the `:...` part. Nested
    /// replacement fields (`{width}`) are parsed recursively and spliced
    /// in as string expressions; `{{`/`}}` are literal braces.
    fn parse_format_spec(spec: &str, line: usize, col: usize) -> Result<Expr, Diagnostic> {
        let chars: Vec<char> = spec.chars().collect();
        let mut comps = Vec::new();
        let mut text = String::new();
        let mut i = 0usize;
        while i < chars.len() {
            match chars[i] {
                '{' => {
                    if chars.get(i + 1) == Some(&'{') {
                        text.push('{');
                        i += 2;
                        continue;
                    }
                    if !text.is_empty() {
                        comps.push(Self::str_literal(std::mem::take(&mut text)));
                    }
                    // Capture one balanced replacement field.
                    let mut depth: i64 = 1;
                    let mut j = i + 1;
                    let mut field = String::new();
                    let mut in_str: Option<char> = None;
                    let mut esc = false;
                    let mut closed = false;
                    while j < chars.len() {
                        let fc = chars[j];
                        j += 1;
                        if let Some(q) = in_str {
                            field.push(fc);
                            if esc {
                                esc = false;
                            } else if fc == '\\' {
                                esc = true;
                            } else if fc == q {
                                in_str = None;
                            }
                            continue;
                        }
                        match fc {
                            '\'' | '"' => {
                                in_str = Some(fc);
                                field.push(fc);
                            }
                            '{' => {
                                depth += 1;
                                field.push(fc);
                            }
                            '}' => {
                                depth -= 1;
                                if depth == 0 {
                                    closed = true;
                                    break;
                                }
                                field.push(fc);
                            }
                            _ => field.push(fc),
                        }
                    }
                    if !closed {
                        return Err(Diagnostic::at(
                            "unterminated replacement field in f-string format spec",
                            line,
                            col,
                        ));
                    }
                    comps.push(Self::parse_fstring_field(&field, line, col)?);
                    i = j;
                }
                '}' => {
                    if chars.get(i + 1) == Some(&'}') {
                        text.push('}');
                        i += 2;
                        continue;
                    }
                    return Err(Diagnostic::at(
                        "single '}' encountered in f-string format spec",
                        line,
                        col,
                    ));
                }
                c => {
                    text.push(c);
                    i += 1;
                }
            }
        }
        if !text.is_empty() {
            comps.push(Self::str_literal(text));
        }
        Ok(Self::combine_string_parts(comps))
    }
    /// Parse one replacement field's raw contents (`expr`, optional `=`
    /// debug marker, optional `!conversion`, optional `:spec`) into a
    /// string expression.
    fn parse_fstring_field(raw: &str, line: usize, col: usize) -> Result<Expr, Diagnostic> {
        let chars: Vec<char> = raw.chars().collect();
        let len = chars.len();
        let prev_significant = |chars: &[char], idx: usize| -> Option<char> {
            let mut k = idx;
            while k > 0 {
                k -= 1;
                if !chars[k].is_whitespace() {
                    return Some(chars[k]);
                }
            }
            None
        };
        let operand_end = |chars: &[char], idx: usize| -> bool {
            matches!(
                prev_significant(chars, idx),
                Some(p) if p.is_ascii_alphanumeric()
                    || p == '_'
                    || p == ']'
                    || p == ')'
                    || p == '}'
                    || p == '"'
                    || p == '\''
            )
        };
        let mut debug_eq: Option<usize> = None;
        let mut conv_pos: Option<usize> = None;
        let mut spec_pos: Option<usize> = None;
        let mut after_conv = false;
        let mut depth_paren: i64 = 0;
        let mut depth_bracket: i64 = 0;
        let mut depth_brace: i64 = 0;
        let mut in_str: Option<char> = None;
        let mut in_triple = false;
        let mut esc = false;
        let mut i = 0usize;
        while i < len {
            let c = chars[i];
            if let Some(q) = in_str {
                if esc {
                    esc = false;
                } else if c == '\\' {
                    esc = true;
                } else if in_triple {
                    if c == q && chars.get(i + 1) == Some(&q) && chars.get(i + 2) == Some(&q) {
                        in_str = None;
                        in_triple = false;
                        i += 3;
                        continue;
                    }
                } else if c == q {
                    in_str = None;
                }
                i += 1;
                continue;
            }
            match c {
                '"' | '\'' => {
                    if chars.get(i + 1) == Some(&c) && chars.get(i + 2) == Some(&c) {
                        in_str = Some(c);
                        in_triple = true;
                        i += 3;
                        continue;
                    }
                    in_str = Some(c);
                }
                '(' => depth_paren += 1,
                ')' => {
                    if depth_paren > 0 {
                        depth_paren -= 1;
                    }
                }
                '[' => depth_bracket += 1,
                ']' => {
                    if depth_bracket > 0 {
                        depth_bracket -= 1;
                    }
                }
                '{' => depth_brace += 1,
                '}' => {
                    if depth_brace > 0 {
                        depth_brace -= 1;
                    }
                }
                _ => {}
            }
            if depth_paren == 0 && depth_bracket == 0 && depth_brace == 0 {
                if after_conv {
                    if c == ':' {
                        spec_pos = Some(i);
                        break;
                    }
                } else if conv_pos.is_none()
                    && c == '!'
                    && chars.get(i + 1) != Some(&'=')
                    && operand_end(&chars, i)
                {
                    conv_pos = Some(i);
                    after_conv = true;
                    i += 2; // skip '!' and the conversion character
                    continue;
                } else if debug_eq.is_none()
                    && conv_pos.is_none()
                    && c == '='
                    && chars.get(i + 1) != Some(&'=')
                    && operand_end(&chars, i)
                {
                    debug_eq = Some(i);
                } else if c == ':' {
                    spec_pos = Some(i);
                    break;
                }
            }
            i += 1;
        }
        // Conversion validation: only !s / !r / !a, nothing but spaces
        // between the conversion character and ':' or the end.
        let conversion: Option<char> = match conv_pos {
            Some(cp) => {
                let conv = match chars.get(cp + 1) {
                    Some(&ch @ ('s' | 'r' | 'a')) => ch,
                    Some(&other) => {
                        return Err(Diagnostic::at(
                            format!(
                                "f-string: invalid conversion character '{}': expected 's', 'r', or 'a'",
                                other
                            ),
                            line,
                            col,
                        ));
                    }
                    None => {
                        return Err(Diagnostic::at(
                            "f-string: invalid conversion character: expected 's', 'r', or 'a' after '!'",
                            line,
                            col,
                        ));
                    }
                };
                let after_end = spec_pos.unwrap_or(len);
                let between: String = chars[(cp + 2).min(len)..after_end].iter().collect();
                if !between.trim().is_empty() {
                    return Err(Diagnostic::at(
                        "f-string: expected ':' or '}' after conversion character",
                        line,
                        col,
                    ));
                }
                Some(conv)
            }
            None => None,
        };
        let expr_end = debug_eq.or(conv_pos).or(spec_pos).unwrap_or(len);
        let expr_src: String = chars[..expr_end]
            .iter()
            .collect::<String>()
            .trim()
            .to_string();
        if expr_src.is_empty() {
            return Err(Diagnostic::at(
                "f-string: valid expression required before '}'",
                line,
                col,
            ));
        }
        let expr = Self::parse_subexpr(&expr_src, line, col)?;
        let converted: Option<Expr> = match conversion {
            Some('r') => Some(Self::builtin_call("repr", vec![expr.clone()])),
            Some('a') => Some(Self::builtin_call("ascii", vec![expr.clone()])),
            Some('s') => Some(Self::builtin_call("str", vec![expr.clone()])),
            _ => None,
        };
        let formatted = match spec_pos {
            Some(sp) => {
                let spec_src: String = chars[(sp + 1)..].iter().collect();
                let spec_expr = Self::parse_format_spec(&spec_src, line, col)?;
                let base = converted.unwrap_or(expr);
                Self::builtin_call("format", vec![base, spec_expr])
            }
            None => match converted {
                Some(e) => e,
                None => {
                    if debug_eq.is_some() {
                        Self::builtin_call("repr", vec![expr])
                    } else {
                        Self::builtin_call("str", vec![expr])
                    }
                }
            },
        };
        match debug_eq {
            Some(_) => {
                let prefix_end = spec_pos.or(conv_pos).unwrap_or(len);
                let prefix: String = chars[..prefix_end].iter().collect();
                Ok(Self::concat2(Self::str_literal(prefix), formatted))
            }
            None => Ok(formatted),
        }
    }
    /// Python implicit concatenation: adjacent string / f-string literals
    /// on the same line (`"a" f"{x}" "b"`) fold into one with `+`.
    fn concat_adjacent_strings(
        &mut self,
        mut acc: Expr,
        mut line: usize,
    ) -> Result<Expr, Diagnostic> {
        loop {
            if self.current().line != line {
                break;
            }
            let tok = match self.kind() {
                K::Str(_) | K::FStr(_) => self.advance(),
                _ => break,
            };
            line = tok.line;
            let right = match tok.kind {
                K::Str(v) => Self::str_literal(v),
                K::FStr(parts) => Self::parse_fstring_parts(parts, tok.line, tok.column)?,
                _ => unreachable!(),
            };
            acc = Self::concat2(acc, right);
        }
        Ok(acc)
    }

    fn prefix(&mut self) -> Result<Expr, Diagnostic> {
        let t = self.advance();
        let tok_line = t.line;
        let tok_col = t.column;
        match t.kind {
            K::Int(v) => Ok(Expr::Literal(Literal::Int(v))),
            K::Float(v) => Ok(Expr::Literal(Literal::Float(v))),
            K::Str(v) => {
                let first = Self::str_literal(v);
                self.concat_adjacent_strings(first, tok_line)
            }
            K::FStr(parts) => {
                let first = Self::parse_fstring_parts(parts, tok_line, tok_col)?;
                self.concat_adjacent_strings(first, tok_line)
            }
            K::True => Ok(Expr::Literal(Literal::Bool(true))),
            K::False => Ok(Expr::Literal(Literal::Bool(false))),
            K::None => Ok(Expr::Literal(Literal::None)),
            K::Ident(s) => Ok(Expr::Name(s)),
            K::Fn => self.parse_fn_expr(),
            K::Lambda => self.parse_python_lambda(),
            K::Async => {
                // `async fn(params) ...` function expression.
                if self.eat(&K::Fn) {
                    self.parse_fn_expr()
                } else {
                    Err(Diagnostic::at(
                        "expected 'fn' after 'async' in function expression",
                        t.line,
                        t.column,
                    ))
                }
            }
            K::Await => {
                if !self.starts_expression() {
                    return Err(self.anchored_missing(
                        tok_line,
                        tok_col,
                        "missing expression after 'await'".to_string(),
                        "add the expression to await after 'await'",
                    ));
                }
                Ok(Expr::Await(Box::new(self.expression(14)?)))
            }
            K::Minus | K::Plus | K::Bang | K::Not | K::Tilde => {
                let op = match t.kind {
                    K::Minus => "-",
                    K::Plus => "+",
                    K::Bang | K::Not => "not",
                    _ => "~",
                };
                if !self.starts_expression() {
                    return Err(self.anchored_missing(
                        tok_line,
                        tok_col,
                        format!("missing operand after '{op}'"),
                        "add an expression after the unary operator",
                    ));
                }
                Ok(Expr::Unary {
                    op: op.into(),
                    expr: Box::new(self.expression(14)?),
                })
            }
            K::LParen => {
                if self.eat(&K::RParen) {
                    return Ok(Expr::Tuple(Vec::new()));
                }
                let first = self.expression(0)?;
                if !self.eat(&K::Comma) {
                    self.expect(&K::RParen, "expected ')'")?;
                    return Ok(first);
                }
                // Tuple literal: (1, "a"), (1,), (). Typed/lowered like
                // a list, flagged is_tuple at runtime for `(a, b)` form.
                let mut xs = vec![first];
                if !self.check(&K::RParen) {
                    loop {
                        xs.push(self.expression(0)?);
                        if !self.eat(&K::Comma) {
                            break;
                        }
                        if self.check(&K::RParen) {
                            break;
                        }
                    }
                }
                self.expect(&K::RParen, "expected ')' after tuple")?;
                Ok(Expr::Tuple(xs))
            }
            K::LBracket => {
                if self.check(&K::RBracket) {
                    self.advance();
                    return Ok(Expr::List(Vec::new()));
                }
                let first = self.expression(0)?;
                if self.check(&K::For) {
                    let clauses = self.parse_comp_clauses()?;
                    self.expect(&K::RBracket, "expected ']' after comprehension")?;
                    return Ok(self.lift_comprehension(CompKind::List, first, None, clauses));
                }
                let mut xs = vec![first];
                while self.eat(&K::Comma) {
                    if self.check(&K::RBracket) {
                        break;
                    }
                    xs.push(self.expression(0)?);
                    if self.check(&K::For) {
                        return Err(Diagnostic::at(
                            "comprehension 'for' must follow the first element",
                            self.current().line,
                            self.current().column,
                        ));
                    }
                }
                self.expect(&K::RBracket, "expected ']'")?;
                Ok(Expr::List(xs))
            }
            K::LBrace => {
                if self.check(&K::RBrace) {
                    self.advance();
                    return Ok(Expr::Map(Vec::new()));
                }
                let first = self.expression(0)?;
                if self.check(&K::For) {
                    // Set comprehension `{elt for ...}`.
                    let clauses = self.parse_comp_clauses()?;
                    self.expect(&K::RBrace, "expected '}' after comprehension")?;
                    return Ok(self.lift_comprehension(CompKind::Set, first, None, clauses));
                }
                if self.check(&K::Comma) {
                    // Plain set literal `{a, b, c}` (no colon): deduped list.
                    let mut elems = vec![first];
                    while self.eat(&K::Comma) {
                        if self.check(&K::RBrace) {
                            break;
                        }
                        elems.push(self.expression(0)?);
                    }
                    self.expect(&K::RBrace, "expected '}' after set literal")?;
                    // SWPL has no Set type; a plain list literal is the
                    // closest existing collection.
                    return Ok(Expr::List(elems));
                }
                self.expect(&K::Colon, "expected ':' between map key and value")?;
                let value = self.expression(0)?;
                if self.check(&K::For) {
                    // Dict comprehension `{k: v for ...}`.
                    let clauses = self.parse_comp_clauses()?;
                    self.expect(&K::RBrace, "expected '}' after comprehension")?;
                    return Ok(self.lift_comprehension(
                        CompKind::Dict,
                        value,
                        Some(first),
                        clauses,
                    ));
                }
                let mut entries = vec![(first, value)];
                while self.eat(&K::Comma) {
                    if self.check(&K::RBrace) {
                        break;
                    }
                    let key = self.expression(0)?;
                    self.expect(&K::Colon, "expected ':' between map key and value")?;
                    let value = self.expression(0)?;
                    entries.push((key, value));
                }
                self.expect(&K::RBrace, "expected '}' after map literal")?;
                Ok(Expr::Map(entries))
            }
            other => {
                let mut d = Diagnostic::at(
                    format!("expected expression, found {}", Self::describe_kind(&other)),
                    t.line,
                    t.column,
                )
                .with_help("add an expression here (a literal, a name, or a call)");
                d.span_len = 1;
                Err(d)
            }
        }
    }
}
