use ruff_python_ast::helpers::any_over_body;
use ruff_python_ast::{Expr, Stmt};

use super::{Finding, Origin, Resolver, Smell, name};

pub(super) fn find(body: &[Stmt], resolver: &Resolver<'_, '_>, origin: &Origin) -> Vec<Finding> {
    let mut hits = Vec::new();
    any_over_body(body, |expr| {
        if let Some(outer) = redundant(expr, resolver) {
            let text = super::super::clients::render(expr);
            hits.push((
                format!(": {text}"),
                format!("`{outer}` consumes an intermediate sequence in `{text}`"),
                (resolver.line(expr), resolver.quote(expr)),
            ));
        }
        false
    });
    origin.findings(Smell::RedundantConversion, hits)
}

fn redundant<'a>(expr: &'a Expr, resolver: &Resolver<'_, '_>) -> Option<&'a str> {
    let call = expr.as_call_expr()?;
    let [input] = &call.arguments.args[..] else { return None };
    let outer = name(&call.func)?;
    if !matches!(outer, "tuple" | "list" | "set" | "frozenset" | "dict")
        || !call.arguments.keywords.is_empty()
    {
        return None;
    }
    match input {
        Expr::Call(inner) => {
            let constructor = name(&inner.func)?;
            if !matches!(constructor, "list" | "tuple")
                || inner.arguments.args.len() != 1
                || !inner.arguments.keywords.is_empty()
                || inner.arguments.args[0].is_starred_expr()
                || !resolver.standard(&inner.func, "builtins.pyi", constructor)
            {
                return None;
            }
        }
        Expr::ListComp(_) if outer == "tuple" || outer == "list" => {}
        _ => return None,
    }
    resolver.standard(&call.func, "builtins.pyi", outer).then_some(outer)
}
