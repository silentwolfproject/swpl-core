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
}
impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            pos: 0,
            with_counter: 0,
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
            let result = if self.check(&K::Extern) {
                self.parse_extern_decl()
            } else if self.check(&K::At)
                || self.check(&K::Async)
                || self.check(&K::Fn)
                || self.check(&K::Class)
            {
                self.parse_decorated_item()
            } else {
                self.parse_stmt().map(Item::Statement)
            };
            match result {
                Ok(i) => items.push(i),
                Err(e) => return Err(vec![e]),
            }
        }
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
                &format!("expected string literal for {what}"),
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
    fn parse_function(&mut self, is_async: bool) -> Result<Function, Diagnostic> {
        let name = self.ident()?;
        let type_params = self.parse_type_params()?;
        self.expect(&K::LParen, "expected '(' after function name")?;
        let mut params = Vec::new();
        if !self.check(&K::RParen) {
            loop {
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
        let body = self.parse_block()?;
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
        let name = self.ident()?;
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
                let value = if self.eat(&K::Eq) {
                    Some(self.expression(0)?)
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
        if !self.eat(&K::Lt) {
            return Ok(Vec::new());
        }
        let mut params = vec![self.ident()?];
        while self.eat(&K::Comma) {
            params.push(self.ident()?);
        }
        self.expect(&K::Gt, "expected '>' after generic parameters")?;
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

    fn parse_type(&mut self) -> Result<TypeExpr, Diagnostic> {
        let name = self.ident()?;
        let mut ty = if self.eat(&K::Lt) {
            let mut args = vec![self.parse_type()?];
            while self.eat(&K::Comma) {
                args.push(self.parse_type()?);
            }
            self.expect(&K::Gt, "expected '>' after generic type")?;
            TypeExpr::Generic(name, args)
        } else {
            TypeExpr::Named(name)
        };
        if self.eat(&K::Question) {
            ty = TypeExpr::Optional(Box::new(ty));
        }
        Ok(ty)
    }
    fn parse_block(&mut self) -> Result<Vec<Stmt>, Diagnostic> {
        self.expect(&K::LBrace, "expected '{' to start block")?;
        let mut body = Vec::new();
        while !self.check(&K::RBrace) && !self.check(&K::Eof) {
            body.push(self.parse_stmt()?);
        }
        self.expect(&K::RBrace, "expected '}' to close block")?;
        Ok(body)
    }
    fn parse_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        if self.eat(&K::Let) || self.eat(&K::Var) {
            let mutable = matches!(self.tokens[self.pos - 1].kind, K::Var);
            let name = self.ident()?;
            let ty = if self.eat(&K::Colon) {
                Some(self.parse_type()?)
            } else {
                None
            };
            let value = if self.eat(&K::Eq) {
                Some(self.expression(0)?)
            } else {
                None
            };
            if value.is_none() && ty.is_none() {
                return Err(Diagnostic::at(
                    "variable needs a type or initializer",
                    self.current().line,
                    self.current().column,
                ));
            }
            self.terminator();
            return Ok(Stmt::Var(VarDecl {
                mutable,
                name,
                ty,
                value,
                is_static: false,
            }));
        }
        if self.eat(&K::Return) {
            let v = if self.check(&K::RBrace) || self.check(&K::Semicolon) {
                None
            } else {
                Some(self.expression(0)?)
            };
            self.terminator();
            return Ok(Stmt::Return(v));
        }
        if self.eat(&K::If) {
            let condition = self.expression(0)?;
            let then_body = self.parse_block()?;
            let else_body = if self.eat(&K::Else) {
                if self.check(&K::If) {
                    let nested = self.parse_stmt()?;
                    vec![nested]
                } else {
                    self.parse_block()?
                }
            } else {
                vec![]
            };
            return Ok(Stmt::If {
                condition,
                then_body,
                else_body,
            });
        }
        if self.eat(&K::While) {
            let condition = self.expression(0)?;
            let body = self.parse_block()?;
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
            self.expect(&K::In, "expected 'in' in for loop")?;
            let iterable = self.expression(0)?;
            let mut body = self.parse_block()?;
            if targets.len() == 1 {
                return Ok(Stmt::For {
                    name: targets.into_iter().next().unwrap(),
                    iterable,
                    body,
                });
            }
            let n = self.with_counter;
            self.with_counter += 1;
            let tmp = format!("__for_unpack_{n}");
            let mut prefix: Vec<Stmt> = targets
                .into_iter()
                .enumerate()
                .map(|(i, t)| {
                    Stmt::Expr(Expr::Assign {
                        target: Box::new(Expr::Name(t)),
                        op: "=".to_string(),
                        value: Box::new(Expr::Index {
                            object: Box::new(Expr::Name(tmp.clone())),
                            index: Box::new(Expr::Literal(Literal::Int(i as i64))),
                        }),
                    })
                })
                .collect();
            prefix.append(&mut body);
            return Ok(Stmt::For {
                name: tmp,
                iterable,
                body: prefix,
            });
        }
        if self.eat(&K::With) {
            // `with EXPR [as name] (, EXPR [as name])* { body }`,
            // desugared to __enter__/__exit__ try/except/finally below.
            let mut items: Vec<(Expr, Option<String>)> = Vec::new();
            loop {
                let e = self.expression(0)?;
                let item_name = if self.eat(&K::As) {
                    Some(self.ident()?)
                } else {
                    None
                };
                items.push((e, item_name));
                if !self.eat(&K::Comma) {
                    break;
                }
            }
            let body = self.parse_block()?;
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
                let handler_body = self.parse_block()?;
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
        if self.eat(&K::Raise) {
            let value =
                if self.check(&K::Semicolon) || self.check(&K::RBrace) || self.check(&K::Eof) {
                    None
                } else {
                    Some(self.expression(0)?)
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
        // Tuple unpacking assignment: `(a, b) = rhs` desugars to
        // `var __unpack_N = rhs; a = __unpack_N[0]; b = __unpack_N[1];`
        // Detected by a token scan so ordinary parenthesized
        // expressions backtrack untouched.
        if self.check(&K::LParen) {
            let mut idx = self.pos + 1;
            fn tok<'a>(p: &'a Parser, i: usize) -> Option<&'a K> {
                p.tokens.get(i).map(|t| &t.kind)
            }
            let mut is_unpack = matches!(tok(self, idx), Some(K::Ident(_)));
            let mut scan = idx;
            while is_unpack {
                match tok(self, scan) {
                    Some(K::Ident(_)) => {
                        scan += 1;
                        if matches!(tok(self, scan), Some(K::Comma)) {
                            scan += 1;
                            if matches!(tok(self, scan), Some(K::RParen)) {
                                break;
                            }
                            continue;
                        }
                        break;
                    }
                    _ => {
                        is_unpack = false;
                        break;
                    }
                }
            }
            is_unpack = is_unpack
                && matches!(tok(self, scan), Some(K::RParen))
                && matches!(tok(self, scan + 1), Some(K::Eq));
            if is_unpack {
                self.advance(); // '('
                let mut targets = Vec::new();
                loop {
                    targets.push(self.ident()?);
                    if !self.eat(&K::Comma) {
                        break;
                    }
                    if self.check(&K::RParen) {
                        break;
                    }
                }
                self.expect(&K::RParen, "expected ')' in unpack target")?;
                self.expect(&K::Eq, "expected '=' in unpack assignment")?;
                let rhs = self.expression(0)?;
                self.terminator();
                let n = self.with_counter;
                self.with_counter += 1;
                let tmp = format!("__unpack_{n}");
                let mut stmts = vec![Stmt::Var(VarDecl {
                    mutable: false,
                    name: tmp.clone(),
                    ty: None,
                    value: Some(rhs),
                    is_static: false,
                })];
                for (i, t) in targets.into_iter().enumerate() {
                    stmts.push(Stmt::Expr(Expr::Assign {
                        target: Box::new(Expr::Name(t)),
                        op: "=".to_string(),
                        value: Box::new(Expr::Index {
                            object: Box::new(Expr::Name(tmp.clone())),
                            index: Box::new(Expr::Literal(Literal::Int(i as i64))),
                        }),
                    }));
                }
                return Ok(Stmt::Block(stmts));
            }
        }
        let e = self.expression(0)?;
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
    fn expression(&mut self, min: u8) -> Result<Expr, Diagnostic> {
        let mut left = self.prefix()?;
        loop {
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
                let index = self.expression(0)?;
                self.expect(&K::RBracket, "expected ']' after index")?;
                left = Expr::Index {
                    object: Box::new(left),
                    index: Box::new(index),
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
            self.advance();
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
            K::Await => Ok(Expr::Await(Box::new(self.expression(14)?))),
            K::Minus | K::Plus | K::Bang | K::Not | K::Tilde => {
                let op = match t.kind {
                    K::Minus => "-",
                    K::Plus => "+",
                    K::Bang | K::Not => "not",
                    _ => "~",
                };
                Ok(Expr::Unary {
                    op: op.into(),
                    expr: Box::new(self.expression(14)?),
                })
            }
            K::LParen => {
                if self.eat(&K::RParen) {
                    return Ok(Expr::List(Vec::new()));
                }
                let first = self.expression(0)?;
                if !self.eat(&K::Comma) {
                    self.expect(&K::RParen, "expected ')'")?;
                    return Ok(first);
                }
                // Tuple literal desugars to a list: (1, "a"), (1,), ().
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
                Ok(Expr::List(xs))
            }
            K::LBracket => {
                let mut xs = Vec::new();
                if !self.check(&K::RBracket) {
                    loop {
                        xs.push(self.expression(0)?);
                        if !self.eat(&K::Comma) {
                            break;
                        }
                    }
                }
                self.expect(&K::RBracket, "expected ']'")?;
                Ok(Expr::List(xs))
            }
            K::LBrace => {
                let mut entries = Vec::new();
                if !self.check(&K::RBrace) {
                    loop {
                        let key = self.expression(0)?;
                        self.expect(&K::Colon, "expected ':' between map key and value")?;
                        let value = self.expression(0)?;
                        entries.push((key, value));
                        if !self.eat(&K::Comma) {
                            break;
                        }
                        if self.check(&K::RBrace) {
                            break;
                        }
                    }
                }
                self.expect(&K::RBrace, "expected '}' after map literal")?;
                Ok(Expr::Map(entries))
            }
            other => Err(Diagnostic::at(
                format!("expected expression, got {:?}", other),
                t.line,
                t.column,
            )),
        }
    }
}
