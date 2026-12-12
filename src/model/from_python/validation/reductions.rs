//! Suggestions that depend on knowing the callers and the value each one passes.

use ruff_python_ast::helpers::{any_over_body, any_over_expr, body_without_leading_docstring};
use ruff_python_ast::{Expr, Stmt, StmtFunctionDef};
use ruff_text_size::Ranged;

use super::{Calls, Checks, Finding, Parameter, Smell, last_name};

pub(super) fn eligible(f: &StmtFunctionDef) -> bool {
    let body = body_without_leading_docstring(&f.body);
    !super::super::definitions::dunder(&f.name)
        && f.decorator_list.is_empty()
        && f.parameters.vararg.is_none()
        && f.parameters.kwarg.is_none()
        && !matches!(body, [] | [Stmt::Pass(_) | Stmt::Raise(_)])
        && !matches!(body, [Stmt::Expr(e)] if e.value.is_ellipsis_literal_expr())
        && !any_over_body(
            body,
            |e| matches!(e, Expr::Call(c) if matches!(last_name(&c.func), Some("locals" | "vars" | "exec" | "eval"))),
        )
}

/// Only an unconditional assignment before the first use discards the incoming value.
pub(super) fn overwritten(f: &StmtFunctionDef, name: &str) -> bool {
    let uses = |e: &Expr| e.as_name_expr().is_some_and(|n| n.id.as_str() == name);
    for stmt in body_without_leading_docstring(&f.body) {
        let Stmt::Assign(a) = stmt else { return false };
        if any_over_expr(&a.value, uses) {
            return false;
        }
        let [Expr::Name(target)] = &a.targets[..] else { return false };
        if target.id.as_str() == name {
            return true;
        }
    }
    false
}

pub(super) fn simple(f: &StmtFunctionDef) -> bool {
    let [Stmt::Return(ret)] = f.body.as_slice() else { return false };
    let Some(expr) = ret.value.as_deref() else { return false };
    let Some(p) = f.parameters.iter_non_variadic_params().next() else { return false };
    if f.is_async
        || !f.name.starts_with('_')
        || f.name.ends_with("__")
        || f.parameters.len() != 1
        || p.default.is_some()
        || !matches!(expr, Expr::Call(_) | Expr::BinOp(_) | Expr::Attribute(_))
    {
        return false;
    }
    let mut reads = 0;
    let invalid = any_over_expr(expr, |part| {
        if let Expr::Name(n) = part
            && n.id.as_str() == p.parameter.name.as_str()
        {
            reads += 1;
        }
        !matches!(
            part,
            Expr::Name(_) | Expr::Attribute(_) | Expr::NumberLiteral(_) | Expr::StringLiteral(_)
        ) && part.range() != expr.range()
    });
    !invalid && reads == 1
}

impl Calls<'_> {
    pub(super) fn reductions(&self, checks: &Checks) -> Vec<Finding> {
        if self.seen.iter().any(|c| c.spread) {
            return Vec::new();
        }
        let mut hits = Vec::new();
        if let Some((helper, body)) = &self.signature.helper
            && let [call] = self.seen
            && call.site.0 == self.signature.file
            && !body.contains(call.start)
        {
            let mut hit = self.report(
                Smell::SingleUseAbstraction,
                helper,
                format!("`{}` wraps one expression for one call", self.name),
            );
            self.name.clone_into(&mut hit.key);
            hits.push(hit);
        }
        for p in &self.signature.params {
            if !p.name.starts_with('_') && !matches!(p.name.as_str(), "self" | "cls") {
                hits.extend(self.reduction(checks, p));
            }
        }
        hits
    }

    fn reduction(&self, checks: &Checks, p: &Parameter) -> Option<Finding> {
        let (function, name) = (self.name, &p.name);
        if p.unused {
            return checks.contains(&Smell::UnusedParameter).then(|| {
                self.report(
                    Smell::UnusedParameter,
                    p,
                    format!("`{function}` never reads the incoming value of `{name}`"),
                )
            });
        }
        let value = self.constant(p)?;
        if p.selector.as_deref() == Some(value) {
            return None;
        }
        let n = self.seen.len();
        let message = format!("all {n} known calls to `{function}` pass `{name} = {value}`");
        if checks.contains(&Smell::DeadBranch)
            && let Some(line) = p.condition
            && matches!(value, "True" | "False")
        {
            return Some(self.report(
                Smell::DeadBranch,
                p,
                format!("{message}, so one branch at line {line} never runs"),
            ));
        }
        checks
            .contains(&Smell::ConstantArgument)
            .then(|| self.report(Smell::ConstantArgument, p, message))
    }
}
