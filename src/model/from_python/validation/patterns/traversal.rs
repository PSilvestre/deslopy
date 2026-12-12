use ruff_python_ast::helpers::any_over_body;
use ruff_python_ast::{Expr, ExprCall, Stmt, StmtFunctionDef};

use super::{Resolver, assignment, name};
use crate::model::from_python::definitions::{receiver, statements};

/// A work list starts with the receiver. Each turn takes one node and adds its children last.
pub(super) fn walk(
    function: &StmtFunctionDef,
    index: usize,
    resolver: &Resolver<'_, '_>,
) -> Option<String> {
    let [Stmt::While(step), after @ ..] = function.body.get(index..)? else { return None };
    let queue = name(&step.test)?;
    let (assigned, seed) = assignment(function.body.get(index.checked_sub(1)?)?)?;
    if assigned != queue || !step.orelse.is_empty() {
        return None;
    }
    let container = seeded(seed, receiver(function)?.name.as_str(), resolver)?;
    let [take, work @ .., extend] = &step.body[..] else { return None };
    let (node, take) = assignment(take)?;
    let pop = pop_method(take, queue, container)?;
    let extend = extend.as_expr_stmt()?.value.as_call_expr()?;
    if method(extend, queue)? != "extend" || !visits(work, queue, node) {
        return None;
    }
    if any_over_body(after, |part| name(part) == Some(queue)) {
        return None;
    }
    Some(format!("{container}.{pop} → {}", children(sole(extend)?, node)?))
}

fn pop_method<'a>(expr: &'a Expr, queue: &str, container: &str) -> Option<&'a str> {
    let take = expr.as_call_expr()?;
    let pop = method(take, queue)?;
    (take.arguments.is_empty() && (pop == "pop" || (container == "deque" && pop == "popleft")))
        .then_some(pop)
}

fn children(expr: &Expr, node: &str) -> Option<String> {
    match expr {
        Expr::Call(call) if call.arguments.is_empty() => Some(format!("{}()", method(call, node)?)),
        Expr::Attribute(field) if name(&field.value)? == node => Some(field.attr.to_string()),
        _ => None,
    }
}

fn seeded(seed: &Expr, receiver: &str, resolver: &Resolver<'_, '_>) -> Option<&'static str> {
    let (container, seed) = match seed {
        Expr::List(_) => ("list", seed),
        Expr::Call(call) if resolver.standard(&call.func, "collections/__init__.pyi", "deque") => {
            ("deque", sole(call)?)
        }
        _ => return None,
    };
    let [root] = &seed.as_list_expr()?.elts[..] else { return None };
    if name(root)? != receiver {
        return None;
    }
    Some(container)
}

fn visits(work: &[Stmt], queue: &str, node: &str) -> bool {
    !work.is_empty()
        && statements(work).into_iter().all(|stmt| match stmt {
            Stmt::If(_) => true,
            Stmt::Assign(assign) => assign.targets.iter().all(|target| {
                target.as_attribute_expr().is_some_and(|field| name(&field.value) == Some(node))
            }),
            _ => false,
        })
        && !any_over_body(work, |expr| {
            name(expr) == Some(queue)
                || expr.is_named_expr()
                || expr.is_await_expr()
                || expr.is_yield_expr()
                || expr.is_yield_from_expr()
        })
}

fn method<'a>(call: &'a ExprCall, object: &str) -> Option<&'a str> {
    let attr = call.func.as_attribute_expr()?;
    (name(&attr.value)? == object).then_some(attr.attr.as_str())
}

fn sole(call: &ExprCall) -> Option<&Expr> {
    let [one] = &call.arguments.args[..] else { return None };
    call.arguments.keywords.is_empty().then_some(one)
}
