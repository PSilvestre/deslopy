use ruff_python_ast::{CmpOp, Expr, ExprCall, Stmt, StmtFunctionDef};

use super::{Item, ItemId, Resolver, assignment, name};
use crate::model::ItemKind;

/// Each call receives plain parameters. Results other than None stop the chain.
pub(super) fn chain(
    function: &StmtFunctionDef,
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<Vec<(ItemId, Vec<usize>)>> {
    let body = ruff_python_ast::helpers::body_without_leading_docstring(&function.body);
    let (mut steps, fallback) = match body {
        [steps @ .., Stmt::Return(ret)] => (steps, ret.value.as_deref()),
        _ => (body, None),
    };
    let params: Vec<_> = function.parameters.iter().map(|p| p.name().as_str()).collect();
    let mut chain = Vec::new();
    while !steps.is_empty() {
        let (result, call) = step(&mut steps)?;
        if params.contains(&result) {
            return None;
        }
        chain.push(handler(call, &params, items, resolver)?);
    }
    if let Some(value) = fallback.filter(|v| !v.is_none_literal_expr()) {
        chain.push(handler(value.as_call_expr()?, &params, items, resolver)?);
    }
    let first = chain.first()?.0;
    chain.iter().any(|(id, _)| *id != first).then_some(chain)
}

fn handler(
    call: &ExprCall,
    params: &[&str],
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<(ItemId, Vec<usize>)> {
    let callee = name(&call.func)?;
    let id = resolver.single(&call.func)?;
    if items[id.index()].kind != ItemKind::Function
        || params.contains(&callee)
        || !call.arguments.keywords.is_empty()
    {
        return None;
    }
    let slots = call
        .arguments
        .args
        .iter()
        .map(|arg| params.iter().position(|&p| Some(p) == name(arg)))
        .collect::<Option<_>>()?;
    Some((id, slots))
}

/// Read either a separate assignment or a binding inside the comparison.
fn step<'a>(steps: &mut &'a [Stmt]) -> Option<(&'a str, &'a ExprCall)> {
    let (first, rest) = steps.split_first()?;
    let (assigned, check, tail) = if first.is_if_stmt() {
        (None, first, rest)
    } else {
        let (check, tail) = rest.split_first()?;
        (Some(assignment(first)?), check, tail)
    };
    let check = check.as_if_stmt()?;
    let compare = check.test.as_compare_expr()?;
    let (result, value) = match (assigned, compare.first_operand()) {
        (Some(pair), tested) if name(tested) == Some(pair.0) => pair,
        (None, Expr::Named(bind)) => (name(&bind.target)?, bind.value.as_ref()),
        _ => return None,
    };
    let [Stmt::Return(exit)] = &check.body[..] else { return None };
    if !check.elif_else_clauses.is_empty()
        || compare.ops[..] != [CmpOp::IsNot]
        || !compare.second_operand().is_none_literal_expr()
        || name(exit.value.as_deref()?)? != result
    {
        return None;
    }
    *steps = tail;
    Some((result, value.as_call_expr()?))
}
