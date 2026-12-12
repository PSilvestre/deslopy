use ruff_python_ast::comparable::{ComparableExpr, ComparableStmt};
use ruff_python_ast::{Expr, Stmt};

use super::{FileId, Pattern, Resolver, returned};
use crate::model::from_python::definitions::shape;

/// Compare the whole try statement when the caller translates exceptions.
pub(super) fn branch(stmt: &Stmt, file: FileId, resolver: &Resolver<'_, '_>) -> Option<Pattern> {
    let branch = match stmt {
        Stmt::If(branch) => branch,
        Stmt::Try(guard) => {
            let [Stmt::If(branch)] = &guard.body[..] else { return None };
            branch
        }
        _ => return None,
    };
    let probe = branch.test.as_call_expr()?;
    let [object, Expr::StringLiteral(capability)] = &probe.arguments.args[..] else { return None };
    if !probe.arguments.keywords.is_empty()
        || !resolver.standard(&probe.func, "builtins.pyi", "hasattr")
    {
        return None;
    }
    let [fallback] = &branch.elif_else_clauses[..] else { return None };
    let first = returned(&branch.body)?.func.as_attribute_expr()?;
    let other = returned(&fallback.body)?.func.as_attribute_expr()?;
    let subject = ComparableExpr::from(object);
    if fallback.test.is_some()
        || first.attr.as_str() != capability.value.to_str()
        || first.attr == other.attr
        || ComparableExpr::from(first.value.as_ref()) != subject
        || ComparableExpr::from(other.value.as_ref()) != subject
    {
        return None;
    }
    let methods = format!("{} or {}", first.attr, other.attr);
    let (class, methods) = match resolver.module_name(object) {
        Some(module) => (None, format!("{module}.{methods}")),
        None => (Some(resolver.class_of(object)?), methods),
    };
    // Equal names in handlers from different modules can denote different exceptions.
    Some(Pattern::Adapter(
        class,
        methods,
        shape(ComparableStmt::from(stmt)),
        stmt.is_try_stmt().then_some(file),
    ))
}
