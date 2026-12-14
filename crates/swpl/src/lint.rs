//! First executable lint pass. This pass deliberately starts with checks that
//! can be proven from the current AST; it does not guess source locations.
use crate::{
    ast::{Expr, Item, Module, Stmt},
    diagnostic::Diagnostic,
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct LintConfig {
    pub deny_warnings: bool,
    pub allow: HashSet<String>,
    pub deny: HashSet<String>,
}
impl Default for LintConfig {
    fn default() -> Self {
        Self {
            deny_warnings: false,
            allow: HashSet::new(),
            deny: HashSet::new(),
        }
    }
}

fn expr(e: &Expr, used: &mut HashSet<String>) {
    match e {
        Expr::Name(n) => {
            used.insert(n.clone());
        }
        Expr::List(xs) | Expr::Tuple(xs) => {
            for x in xs {
                expr(x, used);
            }
        }
        Expr::Map(xs) => {
            for (k, v) in xs {
                expr(k, used);
                expr(v, used);
            }
        }
        Expr::Unary { expr: x, .. } => expr(x, used),
        Expr::Binary { left, right, .. } => {
            expr(left, used);
            expr(right, used);
        }
        Expr::Assign { target, op, value } => {
            if op != "=" || !matches!(target.as_ref(), Expr::Name(_)) {
                expr(target, used);
            }
            expr(value, used);
        }
        Expr::Call {
            callee,
            args,
            kwargs,
            type_args: _,
        } => {
            expr(callee, used);
            for a in args {
                expr(a, used);
            }
            for (_, a) in kwargs {
                expr(a, used);
            }
        }
        Expr::Member { object, .. } => expr(object, used),
        Expr::Index { object, index } => {
            expr(object, used);
            expr(index, used);
        }
        Expr::Range { start, end, .. } => {
            expr(start, used);
            expr(end, used);
        }
        Expr::Await(inner) => expr(inner, used),
        Expr::Ternary {
            then_expr,
            condition,
            else_expr,
        } => {
            expr(then_expr, used);
            expr(condition, used);
            expr(else_expr, used);
        }
        Expr::ChainCompare { operands, .. } => {
            for op in operands {
                expr(op, used);
            }
        }
        Expr::Literal(_) => {}
    }
}
fn stmts(xs: &[Stmt], used: &mut HashSet<String>) {
    for s in xs {
        match s {
            Stmt::Var(v) => {
                if let Some(e) = &v.value {
                    expr(e, used);
                }
            }
            Stmt::Expr(e) => expr(e, used),
            Stmt::Return(e) | Stmt::Raise(e) => {
                if let Some(e) = e {
                    expr(e, used);
                }
            }
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                expr(condition, used);
                stmts(then_body, used);
                stmts(else_body, used);
            }
            Stmt::While { condition, body } => {
                expr(condition, used);
                stmts(body, used);
            }
            Stmt::For { iterable, body, .. } => {
                expr(iterable, used);
                stmts(body, used);
            }
            Stmt::Block(body) => stmts(body, used),
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                stmts(body, used);
                for h in handlers {
                    stmts(&h.body, used);
                }
                stmts(else_body, used);
                stmts(finally_body, used);
            }
            Stmt::Break | Stmt::Continue => {}
        }
    }
}

fn declarations(xs: &[Stmt], declared: &mut Vec<String>) {
    for s in xs {
        match s {
            Stmt::Var(v) => declared.push(v.name.clone()),
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                declarations(then_body, declared);
                declarations(else_body, declared);
            }
            Stmt::While { body, .. } | Stmt::Block(body) => declarations(body, declared),
            Stmt::For { name, body, .. } => {
                declared.push(name.clone());
                declarations(body, declared);
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                declarations(body, declared);
                for h in handlers {
                    if let Some(n) = &h.name {
                        declared.push(n.clone());
                    }
                    declarations(&h.body, declared);
                }
                declarations(else_body, declared);
                declarations(finally_body, declared);
            }
            _ => {}
        }
    }
}

fn unreachable(xs: &[Stmt], out: &mut Vec<Diagnostic>, config: &LintConfig, owner: &str) {
    let mut terminated = false;
    for stmt in xs {
        if terminated {
            push_lint(
                out,
                config,
                "W0004",
                format!("unreachable statement in '{}'", owner),
                "remove this statement or move it before the terminating control-flow statement",
            );
            break;
        }
        match stmt {
            Stmt::Return(_) | Stmt::Raise(_) | Stmt::Break | Stmt::Continue => terminated = true,
            Stmt::Block(body) => {
                unreachable(body, out, config, owner);
                terminated = body.last().is_some_and(|s| {
                    matches!(
                        s,
                        Stmt::Return(_) | Stmt::Raise(_) | Stmt::Break | Stmt::Continue
                    )
                });
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                unreachable(then_body, out, config, owner);
                unreachable(else_body, out, config, owner);
                terminated = !then_body.is_empty()
                    && !else_body.is_empty()
                    && [then_body.last(), else_body.last()].iter().all(|last| {
                        last.is_some_and(|s| matches!(s, Stmt::Return(_) | Stmt::Raise(_)))
                    });
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } => {
                unreachable(body, out, config, owner)
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                unreachable(body, out, config, owner);
                for h in handlers {
                    unreachable(&h.body, out, config, owner);
                }
                unreachable(else_body, out, config, owner);
                unreachable(finally_body, out, config, owner);
                terminated = !finally_body.is_empty()
                    && finally_body
                        .last()
                        .is_some_and(|s| matches!(s, Stmt::Return(_) | Stmt::Raise(_)));
            }
            _ => {}
        }
    }
}

fn type_names(ty: &crate::ast::TypeExpr, used: &mut HashSet<String>) {
    match ty {
        crate::ast::TypeExpr::Named(name) => {
            used.insert(name.clone());
        }
        crate::ast::TypeExpr::Generic(name, args) => {
            used.insert(name.clone());
            for arg in args {
                type_names(arg, used);
            }
        }
        crate::ast::TypeExpr::Optional(inner) => type_names(inner, used),
    }
}
fn type_names_stmts(xs: &[Stmt], used: &mut HashSet<String>) {
    for stmt in xs {
        match stmt {
            Stmt::Var(v) => {
                if let Some(ty) = &v.ty {
                    type_names(ty, used)
                }
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                type_names_stmts(then_body, used);
                type_names_stmts(else_body, used)
            }
            Stmt::While { body, .. } | Stmt::For { body, .. } | Stmt::Block(body) => {
                type_names_stmts(body, used)
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                type_names_stmts(body, used);
                for h in handlers {
                    if let Some(ty) = &h.ty {
                        type_names(ty, used);
                    }
                    type_names_stmts(&h.body, used);
                }
                type_names_stmts(else_body, used);
                type_names_stmts(finally_body, used)
            }
            _ => {}
        }
    }
}

fn constant_conditions(xs: &[Stmt], out: &mut Vec<Diagnostic>, config: &LintConfig, owner: &str) {
    for stmt in xs {
        match stmt {
            Stmt::If {
                condition,
                then_body,
                else_body,
            } => {
                if let Expr::Literal(crate::ast::Literal::Bool(value)) = condition {
                    let dead = if *value { else_body } else { then_body };
                    if !dead.is_empty() {
                        push_lint(out,config,"W0006",format!("constant boolean condition makes one branch of '{}' unreachable",owner),"remove the constant branch or replace the condition with a runtime expression");
                    }
                }
                constant_conditions(then_body, out, config, owner);
                constant_conditions(else_body, out, config, owner);
            }
            Stmt::While { condition, body } => {
                if matches!(condition, Expr::Literal(crate::ast::Literal::Bool(false)))
                    && !body.is_empty()
                {
                    push_lint(
                        out,
                        config,
                        "W0006",
                        format!("while loop in '{}' has a constant false condition", owner),
                        "remove the loop or use a runtime condition",
                    );
                }
                constant_conditions(body, out, config, owner);
            }
            Stmt::For { body, .. } | Stmt::Block(body) => {
                constant_conditions(body, out, config, owner)
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
            } => {
                constant_conditions(body, out, config, owner);
                for h in handlers {
                    constant_conditions(&h.body, out, config, owner);
                }
                constant_conditions(else_body, out, config, owner);
                constant_conditions(finally_body, out, config, owner);
            }
            _ => {}
        }
    }
}

fn push_lint(
    out: &mut Vec<Diagnostic>,
    config: &LintConfig,
    code: &str,
    message: String,
    help: &str,
) {
    if config.allow.contains(code) {
        return;
    }
    let mut d = Diagnostic::warning_at(message, 0, 0)
        .with_code(code)
        .with_help(help);
    if config.deny.contains(code) {
        d.message.push_str(" (denied by lint configuration)");
        d.is_error = true;
        d.severity = crate::diagnostic::Severity::Error;
    }
    out.push(d);
}

/// Static warning pass. Checks reachability, unused local declarations, and
/// unreferenced free functions. It intentionally avoids claiming precise
/// source positions until the parser carries spans into the HIR.
pub fn analyze(module: &Module, config: &LintConfig) -> Vec<Diagnostic> {
    let mut functions = HashMap::new();
    let mut used = HashSet::new();
    for item in &module.items {
        if let Item::Function(f) = item {
            functions.insert(f.name.clone(), f);
        }
    }
    for f in functions.values() {
        stmts(&f.body, &mut used);
    }
    for item in &module.items {
        match item {
            Item::Class(class) => {
                for member in &class.members {
                    if let crate::ast::ClassMember::Method(method) = member {
                        stmts(&method.body, &mut used);
                    }
                }
            }
            Item::Statement(s) => stmts(std::slice::from_ref(s), &mut used),
            _ => {}
        }
    }
    let mut type_used = used.clone();
    for item in &module.items {
        match item {
            Item::Function(f) => {
                for p in &f.params {
                    if let Some(t) = &p.ty {
                        type_names(t, &mut type_used);
                    }
                }
                if let Some(t) = &f.return_type {
                    type_names(t, &mut type_used);
                }
                type_names_stmts(&f.body, &mut type_used);
            }
            Item::Class(c) => {
                if let Some(t) = &c.base {
                    type_names(t, &mut type_used);
                }
                for member in &c.members {
                    match member {
                        crate::ast::ClassMember::Field(v) => {
                            if let Some(t) = &v.ty {
                                type_names(t, &mut type_used)
                            }
                        }
                        crate::ast::ClassMember::Method(f) => {
                            for p in &f.params {
                                if let Some(t) = &p.ty {
                                    type_names(t, &mut type_used);
                                }
                            }
                            if let Some(t) = &f.return_type {
                                type_names(t, &mut type_used);
                            }
                            type_names_stmts(&f.body, &mut type_used);
                        }
                    }
                }
            }
            Item::Statement(s) => type_names_stmts(std::slice::from_ref(s), &mut type_used),
            Item::Import(_) => {}
        }
    }
    let mut out = Vec::new();
    for item in &module.items {
        if let Item::Import(import) = item {
            let imported: Vec<String> = if !import.names.is_empty() {
                import
                    .names
                    .iter()
                    .map(|(name, alias)| alias.clone().unwrap_or_else(|| name.clone()))
                    .collect()
            } else if let Some(alias) = &import.alias {
                vec![alias.clone()]
            } else {
                import.module.first().cloned().into_iter().collect()
            };
            for name in imported {
                if !type_used.contains(&name) {
                    push_lint(
                        &mut out,
                        config,
                        "W0007",
                        format!("import '{}' is never used", name),
                        "remove the import or use it in code or a type annotation",
                    );
                }
            }
        }
    }
    for name in functions.keys() {
        if name != "main" && !used.contains(name) {
            push_lint(
                &mut out,
                config,
                "W0002",
                format!("function '{}' is never referenced", name),
                "call this function or remove it if it is no longer needed",
            );
        }
    }
    fn analyze_function(f: &crate::ast::Function, config: &LintConfig, out: &mut Vec<Diagnostic>) {
        // `extern fn` parameters are consumed by native code, never by a
        // SWPL body -- unused-parameter warnings would be pure noise.
        if f.is_extern {
            return;
        }
        let mut declared = Vec::new();
        let mut referenced = HashSet::new();
        declarations(&f.body, &mut declared);
        stmts(&f.body, &mut referenced);
        let mut emitted = HashSet::new();
        for name in declared {
            if !name.starts_with('_') && !referenced.contains(&name) && emitted.insert(name.clone())
            {
                push_lint(
                    out,
                    config,
                    "W0003",
                    format!("local variable '{}' in '{}' is never read", name, f.name),
                    "read the variable or remove the declaration",
                );
            }
        }
        for parameter in &f.params {
            if parameter.name != "self"
                && !parameter.name.starts_with('_')
                && !referenced.contains(&parameter.name)
            {
                push_lint(
                    out,
                    config,
                    "W0005",
                    format!(
                        "parameter '{}' in '{}' is never read",
                        parameter.name, f.name
                    ),
                    "use the parameter or prefix its name with '_' when intentionally unused",
                );
            }
        }
        unreachable(&f.body, out, config, &f.name);
        constant_conditions(&f.body, out, config, &f.name);
    }
    for f in functions.values() {
        analyze_function(f, config, &mut out);
    }
    for item in &module.items {
        if let Item::Class(class) = item {
            for member in &class.members {
                if let crate::ast::ClassMember::Method(method) = member {
                    analyze_function(method, config, &mut out);
                }
            }
        }
    }
    out.sort_by(|a, b| a.code.cmp(&b.code).then_with(|| a.message.cmp(&b.message)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_unreferenced_functions_and_respects_allowlist() {
        let m = crate::parser::Parser::new(
            crate::lexer::Lexer::new("fn unused() { } fn main() { }")
                .tokenize()
                .unwrap(),
        )
        .parse_module()
        .unwrap();
        let ds = analyze(&m, &LintConfig::default());
        assert_eq!(ds.len(), 1);
        assert_eq!(ds[0].code.as_deref(), Some("W0002"));
        let mut cfg = LintConfig::default();
        cfg.allow.insert("W0002".into());
        assert!(analyze(&m, &cfg).is_empty());
    }
    #[test]
    fn reports_unused_locals_and_unreachable_statements() {
        let m = crate::parser::Parser::new(
            crate::lexer::Lexer::new("fn main() { let unused = 1; return; print(2); }")
                .tokenize()
                .unwrap(),
        )
        .parse_module()
        .unwrap();
        let ds = analyze(&m, &LintConfig::default());
        assert!(ds.iter().any(|d| d.code.as_deref() == Some("W0003")));
        assert!(ds.iter().any(|d| d.code.as_deref() == Some("W0004")));
        let mut cfg = LintConfig::default();
        cfg.allow.insert("W0004".into());
        assert!(!analyze(&m, &cfg)
            .iter()
            .any(|d| d.code.as_deref() == Some("W0004")));
    }
    #[test]
    fn reports_unused_parameters_but_ignores_self() {
        let m = crate::parser::Parser::new(
            crate::lexer::Lexer::new("fn work(self, unused: int) { return 1; } fn main() { }")
                .tokenize()
                .unwrap(),
        )
        .parse_module()
        .unwrap();
        let ds = analyze(&m, &LintConfig::default());
        assert!(ds.iter().any(|d| d.code.as_deref() == Some("W0005")));
        assert!(!ds.iter().any(|d| d.message.contains("parameter 'self'")));
    }
    #[test]
    fn reports_constant_boolean_branches() {
        let m = crate::parser::Parser::new(
            crate::lexer::Lexer::new("fn main() { if true { print(1); } else { print(2); } }")
                .tokenize()
                .unwrap(),
        )
        .parse_module()
        .unwrap();
        let ds = analyze(&m, &LintConfig::default());
        assert!(ds.iter().any(|d| d.code.as_deref() == Some("W0006")));
    }
    #[test]
    fn reports_unused_imports_but_respects_alias_usage() {
        let m = crate::parser::Parser::new(
            crate::lexer::Lexer::new(
                "import unused_pkg; import math as m; fn main() { m.sqrt(4); }",
            )
            .tokenize()
            .unwrap(),
        )
        .parse_module()
        .unwrap();
        let ds = analyze(&m, &LintConfig::default());
        assert!(ds
            .iter()
            .any(|d| d.code.as_deref() == Some("W0007") && d.message.contains("unused_pkg")));
        assert!(!ds
            .iter()
            .any(|d| d.code.as_deref() == Some("W0007") && d.message.contains("'m'")));
    }
}
