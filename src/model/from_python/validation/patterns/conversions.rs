use ruff_python_ast::helpers::AwaitVisitor;
use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{Expr, Stmt};

use super::{Finding, Origin, Resolver, Smell, name};

pub(super) fn find(body: &[Stmt], resolver: &Resolver<'_, '_>, origin: &Origin) -> Vec<Finding> {
    collect(body, resolver, origin, Smell::RedundantConversion, |outer, input| {
        match (outer, input) {
            ("list", Expr::List(_) | Expr::ListComp(_)) | ("tuple", Expr::Tuple(_)) => true,
            (_, Expr::Call(_)) => sequence(input, resolver).is_some(),
            _ => false,
        }
    })
}

pub(super) fn temporary_lists(
    body: &[Stmt],
    resolver: &Resolver<'_, '_>,
    origin: &Origin,
) -> Vec<Finding> {
    collect(body, resolver, origin, Smell::TemporaryList, |outer, input| {
        if outer != "tuple" || !input.is_list_comp_expr() {
            return false;
        }
        // A tuple cannot consume an asynchronous generator.
        let mut visitor = AwaitVisitor::default();
        visitor.visit_expr(input);
        !visitor.seen_await
    })
}

fn collect(
    body: &[Stmt],
    resolver: &Resolver<'_, '_>,
    origin: &Origin,
    smell: Smell,
    matches: impl Fn(&str, &Expr) -> bool,
) -> Vec<Finding> {
    let mut hits = Vec::new();
    Used(|expr: &Expr| {
        if let Some((outer, input)) = sequence(expr, resolver)
            && matches(outer, input)
        {
            let text = super::super::clients::render(expr);
            hits.push((
                format!(": {text}"),
                format!("`{outer}` consumes an intermediate sequence in `{text}`"),
                (resolver.line(expr), resolver.quote(expr)),
            ));
        }
    })
    .visit_body(body);
    origin.findings(smell, hits)
}

fn sequence<'a>(expr: &'a Expr, resolver: &Resolver<'_, '_>) -> Option<(&'a str, &'a Expr)> {
    let call = expr.as_call_expr()?;
    let [input] = &call.arguments.args[..] else { return None };
    let constructor = name(&call.func)?;
    (matches!(constructor, "tuple" | "list")
        && call.arguments.keywords.is_empty()
        && !input.is_starred_expr()
        && resolver.standard(&call.func, "builtins.pyi", constructor))
    .then_some((constructor, input))
}

/// A bare call can keep an object alive. Only inspect conversions whose results the code uses.
struct Used<F>(F);

impl<F: FnMut(&Expr)> Visitor<'_> for Used<F> {
    fn visit_stmt(&mut self, stmt: &Stmt) {
        if let Stmt::Expr(stmt) = stmt {
            visitor::walk_expr(self, &stmt.value);
        } else {
            visitor::walk_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &Expr) {
        (self.0)(expr);
        visitor::walk_expr(self, expr);
    }
}
