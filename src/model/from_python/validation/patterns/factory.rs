use std::collections::BTreeSet;

use ruff_python_ast::{CmpOp, Expr, Pattern as Case, Stmt};
use ty_python_semantic::types::Type;

use super::{Item, ItemId, Pattern, Resolver, returned};
use crate::model::ItemKind;

/// The kind and constructor in each arm must agree, for example CSV and `CsvReader`.
pub(super) fn switch(
    body: &[Stmt],
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<(Pattern, String)> {
    let (stmt, rest) = body.split_first()?;
    if !rest.is_empty() && !matches!(rest, [Stmt::Raise(_)]) {
        return None;
    }
    let mut kinds = BTreeSet::new();
    let mut choice = None;
    for (subject, value, body) in arms(stmt)? {
        let [selector] = resolver.items(subject)[..] else { return None };
        if !matches!(items[selector.index()].kind, ItemKind::Field | ItemKind::Constant) {
            return None;
        }
        let (kind, role) = product(value, body, items, resolver)?;
        let key = (selector, resolver.written_as(subject), role);
        if choice.as_ref().is_some_and(|old| old != &key) || !kinds.insert(kind) {
            return None;
        }
        choice = Some(key);
    }
    let (id, selector, role) = choice?;
    (kinds.len() >= 2).then(|| (Pattern::Family(id, selector, kinds.into_iter().collect()), role))
}

type Arm<'a> = (&'a Expr, &'a Expr, &'a [Stmt]);

fn arms(stmt: &Stmt) -> Option<Vec<Arm<'_>>> {
    let mut arms = Vec::new();
    match stmt {
        Stmt::If(chain) => {
            let clauses = std::iter::once((Some(chain.test.as_ref()), &chain.body))
                .chain(chain.elif_else_clauses.iter().map(|arm| (arm.test.as_ref(), &arm.body)));
            for (test, body) in clauses {
                if let Some(test) = test {
                    arms.push(comparison(test, body)?);
                } else if !matches!(&body[..], [Stmt::Raise(_)]) {
                    return None;
                }
            }
        }
        Stmt::Match(switch) => {
            for case in &switch.cases {
                if case.guard.is_some() {
                    return None;
                }
                match &case.pattern {
                    Case::MatchValue(kind) => {
                        arms.push((switch.subject.as_ref(), &kind.value, &case.body[..]));
                    }
                    other
                        if other.is_irrefutable() && matches!(&case.body[..], [Stmt::Raise(_)]) => {
                    }
                    _ => return None,
                }
            }
        }
        _ => return None,
    }
    Some(arms)
}

fn comparison<'a>(test: &'a Expr, body: &'a [Stmt]) -> Option<Arm<'a>> {
    let compare = test.as_compare_expr()?;
    matches!(&compare.ops[..], [CmpOp::Eq | CmpOp::Is])
        .then(|| (compare.first_operand(), compare.second_operand(), body))
}

fn product(
    value: &Expr,
    body: &[Stmt],
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<((Option<ItemId>, String), String)> {
    let (member, kind) = if let Expr::StringLiteral(s) = value {
        (None, s.value.to_str().to_owned())
    } else {
        let member = resolver.member_of(value)?;
        (Some(member), items[member.index()].name.rsplit('.').next()?.to_lowercase())
    };
    let ctor = returned(body)?.func.as_ref();
    if !matches!(resolver.type_of(ctor)?, Type::ClassLiteral(_)) {
        return None;
    }
    let class = resolver.class_of(ctor)?;
    let product = items[class.index()].name.rsplit('.').next()?;
    let (prefix, role) = product.split_at_checked(kind.len())?;
    (!kind.is_empty() && prefix.eq_ignore_ascii_case(&kind) && role.starts_with(char::is_uppercase))
        .then(|| ((member, kind), role.to_owned()))
}
