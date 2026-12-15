use crate::{ast::*, diagnostic::Diagnostic};
use std::collections::HashSet;
pub fn check(m: &Module) -> Result<(), Vec<Diagnostic>> {
    let mut errors = vec![];
    let mut globals: HashSet<String> = HashSet::new();
    // Every registered standard-library builtin is a predefined global symbol.
    // Keep this list sourced from stdlib metadata so newly added builtins (for
    // example sqrt/floor/ceil/min/abs) are not misdiagnosed as uninitialized locals.
    globals.extend(
        crate::stdlib::BUILTINS
            .iter()
            .map(|builtin| builtin.name.to_string()),
    );
    globals.extend(
        crate::stdlib::EXCEPTION_TYPES
            .iter()
            .map(|name| name.to_string()),
    );
    for item in &m.items {
        match item {
            Item::Function(f) => {
                globals.insert(f.name.clone());
            }
            Item::Class(c) => {
                globals.insert(c.name.clone());
            }
            Item::Statement(Stmt::Var(v)) => {
                globals.insert(v.name.clone());
            }
            _ => {}
        }
    }
    for item in &m.items {
        match item {
            Item::Function(f) => {
                let mut assigned = globals.clone();
                assigned.extend(f.params.iter().map(|p| p.name.clone()));
                walk(&f.body, &mut assigned, &mut errors);
            }
            Item::Class(c) => {
                for member in &c.members {
                    if let ClassMember::Method(f) = member {
                        let mut a = globals.clone();
                        a.extend(f.params.iter().map(|p| p.name.clone()));
                        if c.base.is_some() {
                            // `super` is implicitly bound in derived-class methods.
                            a.insert("super".into());
                        }
                        walk(&f.body, &mut a, &mut errors);
                    }
                }
            }
            _ => {}
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn expr(e: &Expr, a: &mut HashSet<String>, errors: &mut Vec<Diagnostic>) {
    match e {
        Expr::Name(n) => {
            // Internal desugar callees are not variables.
            if n.starts_with("__swpl_") {
                return;
            }
            if !a.contains(n) {
                errors.push(Diagnostic::error(format!(
                    "'{}' may be used before initialization",
                    n
                )));
            }
        }
        Expr::List(xs) | Expr::Tuple(xs) => {
            for x in xs {
                expr(x, a, errors);
            }
        }
        Expr::Map(xs) => {
            for (k, v) in xs {
                expr(k, a, errors);
                expr(v, a, errors);
            }
        }
        Expr::Unary { expr: x, .. } => expr(x, a, errors),
        Expr::Binary { left, right, .. }
        | Expr::Range {
            start: left,
            end: right,
            ..
        } => {
            expr(left, a, errors);
            expr(right, a, errors);
        }
        Expr::Assign { target, op, value } => {
            if !matches!(target.as_ref(), Expr::Name(_)) {
                expr(target, a, errors);
            }
            expr(value, a, errors);
            // `=` and walrus `:=` initialize a Name target where they
            // appear (even nested in a condition), so later reads in the
            // same flow are definitely assigned.
            if op == "=" || op == ":=" {
                if let Expr::Name(n) = target.as_ref() {
                    a.insert(n.clone());
                }
            }
        }
        Expr::Call {
            callee,
            args,
            kwargs,
            type_args: _,
        } => {
            expr(callee, a, errors);
            for x in args {
                expr(x, a, errors);
            }
            for (_, x) in kwargs {
                expr(x, a, errors);
            }
        }
        Expr::Member { object, .. } => expr(object, a, errors),
        Expr::Index { object, index } => {
            expr(object, a, errors);
            expr(index, a, errors);
        }
        Expr::Await(inner) => expr(inner, a, errors),
        Expr::Ternary {
            then_expr,
            condition,
            else_expr,
        } => {
            expr(then_expr, a, errors);
            expr(condition, a, errors);
            expr(else_expr, a, errors);
        }
        Expr::ChainCompare { operands, .. } => {
            for op in operands {
                expr(op, a, errors);
            }
        }
        Expr::Literal(_) => {}
    }
}
fn walk(body: &[Stmt], a: &mut HashSet<String>, errors: &mut Vec<Diagnostic>) {
    for s in body {
        match s {
            Stmt::Var(v) => {
                if let Some(e) = &v.value {
                    expr(e, a, errors);
                    a.insert(v.name.clone());
                }
            }
            Stmt::Expr(e) => {
                expr(e, a, errors);
                if let Expr::Assign { target, .. } = e {
                    if let Expr::Name(n) = target.as_ref() {
                        a.insert(n.clone());
                    }
                }
            }
            Stmt::Return(Some(e)) => expr(e, a, errors),
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                expr(condition, a, errors);
                let mut left = a.clone();
                let mut right = a.clone();
                walk(then_body, &mut left, errors);
                walk(else_body, &mut right, errors);
                *a = left.intersection(&right).cloned().collect();
            }
            Stmt::While { condition, body } => {
                expr(condition, a, errors);
                let mut inner = a.clone();
                walk(body, &mut inner, errors);
            }
            Stmt::For {
                name,
                iterable,
                body,
            } => {
                expr(iterable, a, errors);
                let mut inner = a.clone();
                inner.insert(name.clone());
                walk(body, &mut inner, errors);
            }
            Stmt::Block(b) => walk(b, a, errors),
            Stmt::Raise(Some(e)) => expr(e, a, errors),
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                let mut paths = Vec::new();
                let mut normal = a.clone();
                walk(body, &mut normal, errors);
                paths.push(normal);
                for h in handlers {
                    let mut branch = a.clone();
                    if let Some(n) = &h.name {
                        branch.insert(n.clone());
                    }
                    walk(&h.body, &mut branch, errors);
                    paths.push(branch);
                }
                if !else_body.is_empty() {
                    let mut branch = paths[0].clone();
                    walk(else_body, &mut branch, errors);
                    paths[0] = branch;
                }
                let mut merged = paths
                    .into_iter()
                    .reduce(|x, y| x.intersection(&y).cloned().collect())
                    .unwrap_or_else(|| a.clone());
                walk(finally_body, &mut merged, errors);
                *a = merged;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exception_types_are_predefined_names() {
        let source = "fn main() { raise ValueError(\"bad value\"); }";
        let tokens = crate::lexer::Lexer::new(source).tokenize().unwrap();
        let module = crate::parser::Parser::new(tokens).parse_module().unwrap();
        assert!(check(&module).is_ok());
    }
}
