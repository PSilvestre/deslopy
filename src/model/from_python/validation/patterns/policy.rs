use ruff_python_ast::helpers::{any_over_expr, body_without_leading_docstring};
use ruff_python_ast::{Expr, Stmt, StmtFunctionDef};

use super::super::clients::Parameters;
use super::plain;

/// Compare decisions on inputs alone. Equal names can refer to different globals.
pub(super) fn predicate(function: &StmtFunctionDef) -> Option<String> {
    let [Stmt::Return(ret)] = body_without_leading_docstring(&function.body) else { return None };
    let expr = ret.value.as_deref()?;
    expr.as_bool_op_expr()?;
    if !function.decorator_list.is_empty() || function.is_async {
        return None;
    }
    let mut comparisons = 0;
    let mut threshold = false;
    let mut inputs = std::collections::BTreeSet::new();
    let invalid = any_over_expr(expr, |part| {
        match part {
            Expr::BoolOp(_) => {}
            Expr::Compare(_) => comparisons += 1,
            Expr::Name(name) => {
                if !function
                    .parameters
                    .iter_non_variadic_params()
                    .any(|p| p.parameter.name.as_str() == name.id.as_str())
                {
                    return true;
                }
                inputs.insert(name.id.clone());
            }
            Expr::NumberLiteral(_) | Expr::StringLiteral(_) => threshold = true,
            other => return !plain(other),
        }
        false
    });
    (!invalid && comparisons >= 2 && inputs.len() >= 2 && threshold)
        .then(|| Parameters::new(function).normalized(expr))
}
