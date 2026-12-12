use ruff_python_ast::helpers::any_over_body;
use ruff_python_ast::{Expr, ExprCall, Stmt, StmtFunctionDef};

use super::{Finding, Origin, Resolver, Smell, assignment, name, plain};
use crate::model::from_python::definitions::receiver;

/// An adjacent save and try. Setup runs inside the protected region.
pub(super) fn scope(function: &StmtFunctionDef, body: &[Stmt]) -> Option<String> {
    let [save, Stmt::Try(guard), after @ ..] = body else { return None };
    let (saved, original) = assignment(save)?;
    let [restore] = &guard.finalbody[..] else { return None };
    let [setup, work @ ..] = &guard.body[..] else { return None };
    let owner = receiver(function)?.name.as_str();
    if !function.decorator_list.is_empty() || function.is_async {
        return None;
    }
    if work.is_empty() || saved == owner || !guard.handlers.is_empty() || !guard.orelse.is_empty() {
        return None;
    }
    if any_over_body(&guard.body, |expr| {
        name(expr) == Some(saved)
            || expr.as_name_expr().is_some_and(|n| n.id == owner && !n.ctx.is_load())
    }) || any_over_body(after, |expr| name(expr) == Some(saved))
    {
        return None;
    }
    protocol(owner, saved, original, setup, restore)
}

fn protocol(
    owner: &str,
    saved: &str,
    original: &Expr,
    setup: &Stmt,
    restore: &Stmt,
) -> Option<String> {
    if let Expr::Attribute(field) = original {
        let path = member(original, owner)?;
        let change = setup.as_assign_stmt()?;
        let undo = restore.as_assign_stmt()?;
        let ([changed], [restored]) = (&change.targets[..], &undo.targets[..]) else { return None };
        return (plain(&change.value)
            && member(changed, owner)? == path
            && member(restored, owner)? == path
            && name(&undo.value)? == saved
            && name(&field.value)? == owner)
            .then_some(path);
    }
    methods(owner, saved, original.as_call_expr()?, setup, restore)
}

fn methods(
    owner: &str,
    saved: &str,
    get: &ExprCall,
    setup: &Stmt,
    restore: &Stmt,
) -> Option<String> {
    let change = setup.as_expr_stmt()?.value.as_call_expr()?;
    let undo = restore.as_expr_stmt()?.value.as_call_expr()?;
    let getter = member(&get.func, owner)?;
    let setter = member(&undo.func, owner)?;
    if !get.arguments.is_empty()
        || member(&change.func, owner)? != setter
        || getter.rsplit_once('.')?.0 != setter.rsplit_once('.')?.0
        || change.arguments.args.len() != undo.arguments.args.len()
        || !change.arguments.keywords.is_empty()
        || !change.arguments.args.iter().all(plain)
    {
        return None;
    }
    Some(format!("{getter}() then {setter}({})", saved_args(undo, saved)?))
}

fn member(expr: &Expr, owner: &str) -> Option<String> {
    let field = expr.as_attribute_expr()?;
    if name(&field.value) == Some(owner) {
        return Some(format!("self.{}", field.attr));
    }
    let parent = field.value.as_attribute_expr()?;
    (name(&parent.value)? == owner).then(|| format!("self.{}.{}", parent.attr, field.attr))
}

fn saved_args(call: &ExprCall, saved: &str) -> Option<String> {
    if call.arguments.args.is_empty() || !call.arguments.keywords.is_empty() {
        return None;
    }
    let parts: Option<Vec<_>> = call
        .arguments
        .args
        .iter()
        .map(|arg| {
            if name(arg) == Some(saved) {
                return Some("saved".to_owned());
            }
            let sub = arg.as_subscript_expr()?;
            let key = sub.slice.as_string_literal_expr()?.value.to_str();
            (name(&sub.value)? == saved).then(|| format!("saved[{key:?}]"))
        })
        .collect();
    Some(parts?.join(", "))
}

/// A generator that lends its input without changing it or taking responsibility for it.
pub(super) fn empty(body: &[Stmt], resolver: &Resolver<'_, '_>, origin: &Origin) -> Vec<Finding> {
    body.iter()
        .filter_map(Stmt::as_function_def_stmt)
        .filter_map(|f| {
            let [decorator] = &f.decorator_list[..] else { return None };
            let [Stmt::Expr(stmt)] =
                ruff_python_ast::helpers::body_without_leading_docstring(&f.body)
            else {
                return None;
            };
            let yielded = stmt.value.as_yield_expr()?.value.as_deref()?;
            let param = f.parameters.iter_non_variadic_params().next()?;
            let kind = if f.is_async { "asynccontextmanager" } else { "contextmanager" };
            if !f.name.starts_with('_')
                || resolver.public(&f.name)
                || f.parameters.iter().count() != 1
                || param.default.is_some()
                || name(yielded)? != param.parameter.name.as_str()
                || !resolver.standard(&decorator.expression, "contextlib.pyi", kind)
            {
                return None;
            }
            Some(origin.finding(
                Smell::EmptyContextManager,
                &format!(".{}", f.name),
                format!("`{}` only yields its input without setup or cleanup", f.name),
                [(resolver.line(stmt), resolver.quote(stmt))],
            ))
        })
        .collect()
}
