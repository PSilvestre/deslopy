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
    let (steps, fallback) = match body {
        [steps @ .., Stmt::Return(ret)] => (steps, ret.value.as_deref()),
        _ => (body, None),
    };
    let (pairs, rest) = steps.as_chunks::<2>();
    if pairs.is_empty() || !rest.is_empty() {
        return None;
    }
    let params: Vec<_> = function.parameters.iter().map(|p| p.name().as_str()).collect();
    let mut chain = Vec::new();
    for [assign, check] in pairs {
        let (result, value) = assignment(assign)?;
        if params.contains(&result) || !returns_result(check, result) {
            return None;
        }
        chain.push(handler(value.as_call_expr()?, &params, items, resolver)?);
    }
    if let Some(value) = fallback.filter(|v| !v.is_none_literal_expr()) {
        chain.push(handler(value.as_call_expr()?, &params, items, resolver)?);
    }
    chain.iter().any(|(id, _)| *id != chain[0].0).then_some(chain)
}

fn handler(
    call: &ExprCall,
    params: &[&str],
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<(ItemId, Vec<usize>)> {
    let callee = name(&call.func)?;
    let [id] = resolver.items(&call.func)[..] else { return None };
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

fn returns_result(stmt: &Stmt, result: &str) -> bool {
    let Stmt::If(check) = stmt else { return false };
    let Some(compare) = check.test.as_compare_expr() else { return false };
    matches!((&compare.ops[..], &check.body[..]), ([CmpOp::IsNot], [Stmt::Return(ret)])
        if check.elif_else_clauses.is_empty() && name(compare.first_operand()) == Some(result)
            && matches!(compare.second_operand(), Expr::NoneLiteral(_)) && ret.value.as_deref().and_then(name) == Some(result))
}
