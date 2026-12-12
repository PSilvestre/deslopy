//! Keep a guard, its action, and the state that it changes together.

use ruff_python_ast::comparable::ComparableExpr;
use ruff_python_ast::{CmpOp, ExceptHandler, Expr, ExprIf, Stmt, StmtIf, StmtTry};

use super::{FileId, Item, ItemId, Pattern, Resolver, name};
use crate::model::ItemKind;
use crate::model::from_python::validation::clients::render;

fn same(a: &Expr, b: &Expr) -> bool {
    ComparableExpr::from(a) == ComparableExpr::from(b)
}

fn action(stmt: &Stmt) -> Option<(&Expr, &str)> {
    let call = stmt.as_expr_stmt()?.value.as_call_expr()?;
    let method = call.func.as_attribute_expr()?;
    call.arguments.is_empty().then_some((&method.value, method.attr.as_str()))
}

pub(super) fn cleanup(branch: &StmtIf, class: ItemId, owner: &str) -> Option<Pattern> {
    let cmp = branch.test.as_compare_expr()?;
    let subject = cmp.first_operand();
    let field = subject.as_attribute_expr()?;
    let [cancel, Stmt::Assign(reset), ..] = &branch.body[..] else { return None };
    let (resource, method) = action(cancel)?;
    let [target] = &reset.targets[..] else { return None };
    (branch.elif_else_clauses.is_empty()
        && cmp.ops[..] == [CmpOp::IsNot]
        && cmp.second_operand().is_none_literal_expr()
        && name(&field.value)? == owner
        && same(subject, resource)
        && same(subject, target)
        && reset.value.is_none_literal_expr())
    .then(|| Pattern::Cleanup(class, field.attr.to_string(), method.to_owned()))
}

fn field(expr: &Expr, resolver: &Resolver<'_, '_>, items: &[Item]) -> Option<ItemId> {
    let mut receiver = expr.as_attribute_expr()?.value.as_ref();
    while let Expr::Attribute(attr) = receiver {
        receiver = &attr.value;
    }
    name(receiver)?;
    let id = resolver.single(expr)?;
    (items[id.index()].kind == ItemKind::Field).then_some(id)
}

pub(super) fn fallback(
    choice: &ExprIf,
    resolver: &Resolver<'_, '_>,
    items: &[Item],
) -> Option<Pattern> {
    let cmp = choice.test.as_compare_expr()?;
    let (value, default) = match &cmp.ops[..] {
        [CmpOp::Is] => (&choice.orelse, &choice.body),
        [CmpOp::IsNot] => (&choice.body, &choice.orelse),
        _ => return None,
    };
    if !cmp.second_operand().is_none_literal_expr()
        || !same(value, cmp.first_operand())
        || !default.is_literal_expr()
        || default.is_none_literal_expr()
    {
        return None;
    }
    Some(Pattern::Default(field(value, resolver, items)?, render(default)))
}

pub(super) fn invariant(
    branch: &StmtIf,
    resolver: &Resolver<'_, '_>,
    items: &[Item],
) -> Option<Pattern> {
    let cmp = branch.test.as_compare_expr()?;
    let [op] = &cmp.ops[..] else { return None };
    let [Stmt::Raise(raise)] = &branch.body[..] else { return None };
    let error = &raise.exc.as_deref()?.as_call_expr()?.func;
    let kind = name(error)?;
    let value = cmp.second_operand();
    if !branch.elif_else_clauses.is_empty()
        || !(value.is_number_literal_expr() || value.is_string_literal_expr())
        || !resolver.standard(error, "builtins.pyi", kind)
    {
        return None;
    }
    let condition = format!("{} {}", op.as_str(), render(value));
    Some(Pattern::Invariant(
        field(cmp.first_operand(), resolver, items)?,
        condition,
        kind.to_owned(),
    ))
}

pub(super) fn translation(block: &StmtTry, file: FileId) -> Option<(Pattern, &ExceptHandler)> {
    let [handler] = &block.handlers[..] else { return None };
    let ExceptHandler::ExceptHandler(catch) = handler;
    let [Stmt::Raise(raise)] = &catch.body[..] else { return None };
    let error = catch.name.as_deref()?;
    let target = raise.exc.as_deref()?.as_call_expr()?;
    let source = catch.type_.as_deref()?;
    if name(raise.cause.as_deref()?)? != error || same(source, &target.func) {
        return None;
    }
    Some((Pattern::Translation(file, render(source), render(raise.exc.as_deref()?)), handler))
}

pub(super) fn transaction(block: &StmtTry, resolver: &Resolver<'_, '_>) -> Option<Pattern> {
    let [ExceptHandler::ExceptHandler(catch)] = &block.handlers[..] else { return None };
    let [rollback, Stmt::Raise(raise)] = &catch.body[..] else { return None };
    let [_, .., commit] = &block.body[..] else { return None };
    let (db, "commit") = action(commit)? else { return None };
    let (other, "rollback") = action(rollback)? else { return None };
    let error = catch.type_.as_deref()?;
    let kind = name(error)?;
    if !block.finalbody.is_empty()
        || !block.orelse.is_empty()
        || raise.exc.is_some()
        || name(db)? != name(other)?
        || !resolver.standard(error, "builtins.pyi", kind)
    {
        return None;
    }
    Some(Pattern::Transaction(resolver.class_of(db)?, kind.to_owned()))
}
