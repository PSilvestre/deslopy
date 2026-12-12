use std::collections::{BTreeMap, BTreeSet};

use ruff_python_ast::{CmpOp, Expr, Pattern as Case, Stmt};
use ty_python_semantic::types::Type;

use super::{Checks, FileId, Item, ItemId, Pattern, Resolver, Smell, name, returned};
use crate::model::ItemKind;

pub(super) fn switch(
    rules: &Checks,
    body: &[Stmt],
    index: usize,
    file: FileId,
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<(Pattern, String)> {
    let constructors = rules.contains(&Smell::ConstructorFamily);
    let backends = rules.contains(&Smell::RepeatedBackend);
    let dispatch = rules.contains(&Smell::ManualDispatch);
    if !(constructors || backends || dispatch) {
        return None;
    }
    let arms = arms(body, index)?;
    if constructors && let Some(pair) = family(&arms, items, resolver) {
        return Some(pair);
    }
    if backends && let Some(pair) = backend(&arms, file, items, resolver) {
        return Some(pair);
    }
    if !dispatch {
        return None;
    }
    Some((table(&arms, items, resolver)?, String::new()))
}

/// The kind and constructor in each arm must agree, for example CSV and `CsvReader`.
fn family(
    arms: &[Arm<'_>],
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<(Pattern, String)> {
    let mut kinds = BTreeSet::new();
    let mut choice = None;
    for &(subject, value, body) in arms {
        let selector = resolver.single(subject)?;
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
    Some((Pattern::Family(id, selector, kinds.into_iter().collect()), role))
}

/// Each operation must use the same module for each selector value.
fn backend(
    arms: &[Arm<'_>],
    file: FileId,
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<(Pattern, String)> {
    let mut modules = BTreeMap::new();
    let mut choice = None;
    for &(subject, value, body) in arms {
        let kind = resolver.single(value)?;
        let call = returned(body)?;
        let method = call.func.as_attribute_expr()?;
        let module = resolver.module_name(&method.value)?;
        let key = (name(subject)?, method.attr.as_str());
        if items[kind.index()].kind != ItemKind::Constant
            || items[resolver.single(&call.func)?.index()].kind != ItemKind::Function
            || choice.is_some_and(|old| old != key)
            || modules.insert(kind, module.to_owned()).is_some()
        {
            return None;
        }
        choice = Some(key);
    }
    let (selector, operation) = choice?;
    let different = modules.values().collect::<BTreeSet<_>>().len() > 1;
    different.then(|| (Pattern::Backend(file, selector.to_owned(), modules), operation.to_owned()))
}

type Arm<'a> = (&'a Expr, &'a Expr, &'a [Stmt]);

fn guard(stmt: &Stmt) -> Option<Arm<'_>> {
    let branch = stmt.as_if_stmt()?;
    if !branch.elif_else_clauses.is_empty() {
        return None;
    }
    returned(&branch.body)?;
    comparison(&branch.test, &branch.body)
}

fn arms(body: &[Stmt], index: usize) -> Option<Vec<Arm<'_>>> {
    let (before, body) = body.split_at(index);
    // A suffix could hide a conflicting choice earlier in the same switch.
    if before.last().and_then(guard).is_some() {
        return None;
    }
    let body = match body {
        [steps @ .., Stmt::Raise(_)] => steps,
        _ => body,
    };
    let (stmt, guards) = body.split_last()?;
    let mut arms = guards.iter().map(guard).collect::<Option<Vec<_>>>()?;
    arms.extend(branches(stmt)?);
    (arms.len() >= 2).then_some(arms)
}

fn branches(stmt: &Stmt) -> Option<Vec<Arm<'_>>> {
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

/// Only the target function changes between arms. A table must preserve every argument.
fn table(arms: &[Arm<'_>], items: &[Item], resolver: &Resolver<'_, '_>) -> Option<Pattern> {
    let mut table = BTreeMap::new();
    let mut common = None;
    for &(subject, value, body) in arms {
        let key = value.as_string_literal_expr()?.value.to_str();
        let call = returned(body)?;
        name(&call.func)?;
        let target = resolver.single(&call.func)?;
        let args = call.arguments.args.iter().map(name).collect::<Option<Vec<_>>>()?;
        let signature = (name(subject)?, args);
        if !call.arguments.keywords.is_empty()
            || items[target.index()].kind != ItemKind::Function
            || items[target.index()].parent.is_some()
            || common.as_ref().is_some_and(|s| s != &signature)
            || table.insert(format!("{key:?}"), target).is_some()
        {
            return None;
        }
        common = Some(signature);
    }
    let first = table.values().next()?;
    table.values().any(|v| v != first).then_some(Pattern::Dispatch(table))
}
