//! These facts are claims about values after a write. They never justify a fix on their own.
use crate::model::Smell;
use crate::model::from_python::Resolver;
use ruff_python_ast::{AnyNodeRef, CmpOp, Expr, ExprCall, Stmt, UnaryOp};
use ruff_text_size::Ranged;
use serde::Deserialize;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Property {
    Sorted,
    Unique,
    NonNull,
    NonEmpty,
    Positive,
    Immutable,
    Stripped,
    Lowercase,
}

fn unary_call(call: &ExprCall, expr: &Expr) -> bool {
    matches!(&call.arguments.args[..], [arg] if arg.range() == expr.range())
        && call.arguments.keywords.is_empty()
}

pub(super) fn repeated(
    properties: &[Property],
    expr: &Expr,
    parents: &[AnyNodeRef<'_>],
    resolver: &Resolver<'_, '_>,
) -> Option<(Smell, &'static str)> {
    let builtin = |e, name| resolver.standard(e, "builtins.pyi", name);
    let has = |p| properties.contains(&p);
    match parents {
        [.., AnyNodeRef::ExprCall(call), AnyNodeRef::Arguments(_)] if unary_call(call, expr) => {
            if has(Property::Sorted) && builtin(&call.func, "sorted") {
                return Some((Smell::RedundantSort, "sorts a declared sorted field"));
            }
            if has(Property::Unique)
                && builtin(&call.func, "set")
                && let [.., AnyNodeRef::ExprCall(outer), AnyNodeRef::Arguments(_), _, _] = parents
                && outer.arguments.args.len() == 1
                && outer.arguments.args[0].range() == call.range()
                && builtin(&outer.func, "len")
            {
                return Some((
                    Smell::RedundantDedup,
                    "counts distinct values of a declared unique field",
                ));
            }
            if has(Property::Immutable)
                && ["copy", "deepcopy"]
                    .iter()
                    .any(|name| resolver.standard(&call.func, "copy.pyi", name))
            {
                return Some((Smell::RedundantCopy, "copies a declared immutable field"));
            }
        }
        [.., AnyNodeRef::ExprCall(call), AnyNodeRef::ExprAttribute(method)]
            if call.func.range() == method.range()
                && call.arguments.is_empty()
                && (builtin(expr, "str") || builtin(&call.func, method.attr.as_str())) =>
        {
            match method.attr.as_str() {
                "strip" if has(Property::Stripped) => {
                    return Some((
                        Smell::RedundantNormalization,
                        "strips an already trimmed field",
                    ));
                }
                "lower" if has(Property::Lowercase) => {
                    return Some((
                        Smell::RedundantNormalization,
                        "lowercases a declared lowercase field",
                    ));
                }
                _ => {}
            }
        }
        [.., AnyNodeRef::StmtIf(branch), test]
            if branch.elif_else_clauses.is_empty()
                && matches!(&branch.body[..], [Stmt::Raise(_) | Stmt::Return(_)])
                && guard(*test, expr, properties, resolver) =>
        {
            return Some((Smell::RedundantGuard, "checks a declared guarantee again for"));
        }
        _ => {}
    }
    None
}

fn guard(
    test: AnyNodeRef<'_>,
    expr: &Expr,
    properties: &[Property],
    resolver: &Resolver<'_, '_>,
) -> bool {
    match test {
        AnyNodeRef::ExprCompare(c) if c.first_operand().range() == expr.range() => {
            (properties.contains(&Property::NonNull)
                && c.ops[..] == [CmpOp::Is]
                && c.second_operand().is_none_literal_expr())
                || (properties.contains(&Property::Positive)
                    && c.ops[..] == [CmpOp::LtE]
                    && resolver.written_as(c.second_operand()) == "0")
        }
        AnyNodeRef::ExprUnaryOp(op) => {
            op.op == UnaryOp::Not && properties.contains(&Property::NonEmpty)
        }
        _ => false,
    }
}
