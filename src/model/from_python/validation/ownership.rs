//! Compare what a class owns with the operations that need it.

use ruff_python_ast::helpers::{any_over_body, body_without_leading_docstring};
use ruff_python_ast::{AnyNodeRef, CmpOp, Expr, Stmt, StmtClassDef, StmtFunctionDef};
use ruff_text_size::Ranged;
use std::collections::{BTreeSet, HashMap};
use ty_python_semantic::types::Type;

use super::{Bases, Finding, ItemId, ItemKind, Model, Resolver, Seen, Smell};
use crate::model::from_python::{
    Origin,
    definitions::{dunder, receiver},
};

#[derive(Default)]
pub(super) struct Ownership {
    candidates: Vec<(ItemId, String, Finding)>,
    uses: HashMap<ItemId, BTreeSet<Option<String>>>,
    findings: Vec<Finding>,
}

impl Seen {
    pub(in crate::model::from_python) fn ownership(
        &mut self,
        body: &[Stmt],
        resolver: &Resolver<'_, '_>,
        origin: &Origin,
        model: &Model,
    ) {
        let has = |s| self.checks.contains(&s);
        if ![Smell::CallableClass, Smell::ExclusiveFields, Smell::FeatureEnvy].into_iter().any(has)
        {
            return;
        }
        for class in body.iter().filter_map(Stmt::as_class_def_stmt) {
            if !class.bases().is_empty()
                || !class.keywords().is_empty()
                || !class.decorator_list.is_empty()
            {
                continue;
            }
            let Some(id) = resolver.defined(class.name.start()) else { continue };
            if has(Smell::CallableClass)
                && let Some(operation) = stateless(class)
            {
                let hit = origin.finding(
                    Smell::CallableClass,
                    &format!(".{}", class.name),
                    format!("clients construct `{}` only to call `{operation}`", class.name),
                    [(resolver.line(&class.name), resolver.quote(&class.name))],
                );
                self.ownership.candidates.push((id, operation.to_owned(), hit));
            }
            for method in class.body.iter().filter_map(Stmt::as_function_def_stmt) {
                if !method.decorator_list.is_empty() {
                    continue;
                }
                let report = if has(Smell::ExclusiveFields) && method.name.as_str() == "__init__" {
                    exclusive(method, class, resolver).map(|(a, b)| {
                        (
                            Smell::ExclusiveFields,
                            format!("`{}` requires exactly one of `{a}` and `{b}`", class.name),
                        )
                    })
                } else if has(Smell::FeatureEnvy) && !dunder(&method.name) {
                    foreign_fields(method, id, resolver, model).map(|(target, n)| {
                        (
                            Smell::FeatureEnvy,
                            format!(
                                "`{}.{}` ignores its receiver and reads {n} fields of `{}`",
                                class.name,
                                method.name,
                                model.qualified(target)
                            ),
                        )
                    })
                } else {
                    None
                };
                if let Some((smell, message)) = report {
                    self.ownership.findings.push(origin.finding(
                        smell,
                        &format!(".{}.{}", class.name, method.name),
                        message,
                        [(resolver.line(&method.name), resolver.quote(&method.name))],
                    ));
                }
            }
        }
    }

    pub(super) fn ownership_findings(&mut self, model: &Model, below: &Bases) -> Vec<Finding> {
        let mut hits = std::mem::take(&mut self.ownership.findings);
        for (id, operation, hit) in std::mem::take(&mut self.ownership.candidates) {
            if model.complete
                && !self.exposed(model, id)
                && !below.contains_key(&id)
                && self
                    .ownership
                    .uses
                    .get(&id)
                    .is_some_and(|calls| calls.len() == 1 && calls.contains(&Some(operation)))
            {
                hits.push(hit);
            }
        }
        hits
    }
}

impl Ownership {
    pub(super) fn reference(&mut self, id: ItemId, parents: &[AnyNodeRef<'_>]) {
        let operation = match parents {
            [
                ..,
                AnyNodeRef::ExprCall(call),
                AnyNodeRef::ExprAttribute(attr),
                AnyNodeRef::ExprCall(make),
            ] if call.func.range() == attr.range() && make.arguments.is_empty() => {
                Some(attr.attr.to_string())
            }
            [.., AnyNodeRef::ExprCall(call), AnyNodeRef::ExprCall(make)]
                if call.func.range() == make.range() && make.arguments.is_empty() =>
            {
                Some("__call__".to_owned())
            }
            _ => None,
        };
        self.uses.entry(id).or_default().insert(operation);
    }
}

fn stateless(class: &StmtClassDef) -> Option<&str> {
    let [Stmt::FunctionDef(method)] = body_without_leading_docstring(&class.body) else {
        return None;
    };
    let owner = receiver(method)?.name.as_str();
    let body = body_without_leading_docstring(&method.body);
    if !class.name.starts_with('_')
        || !method.decorator_list.is_empty()
        || (dunder(&method.name) && method.name.as_str() != "__call__")
        || matches!(body, [Stmt::Pass(_) | Stmt::Expr(_) | Stmt::Raise(_)])
        || any_over_body(body, |e| name(e) == Some(owner))
    {
        return None;
    }
    Some(&method.name)
}

fn name(expr: &Expr) -> Option<&str> {
    Some(expr.as_name_expr()?.id.as_str())
}

fn foreign_fields(
    method: &StmtFunctionDef,
    owner: ItemId,
    resolver: &Resolver<'_, '_>,
    model: &Model,
) -> Option<(ItemId, usize)> {
    let mut params = method.parameters.iter();
    let receiver = params.next()?.name();
    let parameter = params.next()?.as_parameter();
    let other = &parameter.name;
    if params.next().is_some() || !matches!(resolver.type_of(parameter)?, Type::NominalInstance(_))
    {
        return None;
    }
    let mut fields = BTreeSet::new();
    let mut class = None;
    let invalid = any_over_body(&method.body, |expr| {
        if name(expr) == Some(receiver.as_str()) {
            return true;
        }
        let Expr::Attribute(attr) = expr else { return false };
        let Some(base) = attr.value.as_name_expr() else { return false };
        if base.id.as_str() != other.as_str() {
            return false;
        }
        if !resolver.bound_at(base, other.start()) {
            return true;
        }
        let Some(id) = resolver.single(expr) else { return true };
        let item = &model.items[id.index()];
        let Some(parent) = item.parent else { return true };
        fields.insert(id);
        !attr.ctx.is_load()
            || item.kind != ItemKind::Field
            || parent == owner
            || class.replace(parent).is_some_and(|old| old != parent)
    });
    (!invalid && fields.len() >= 3).then_some((class?, fields.len()))
}

fn absent(expr: &Expr) -> Option<&str> {
    let cmp = expr.as_compare_expr()?;
    match (&cmp.ops[..], cmp.second_operand()) {
        ([CmpOp::Is], Expr::NoneLiteral(_)) => name(cmp.first_operand()),
        _ => None,
    }
}

fn exclusive<'a>(
    init: &'a StmtFunctionDef,
    class: &StmtClassDef,
    resolver: &Resolver<'_, '_>,
) -> Option<(&'a str, &'a str)> {
    let owner = receiver(init)?.name.as_str();
    let [Stmt::If(guard), rest @ ..] = body_without_leading_docstring(&init.body) else {
        return None;
    };
    let cmp = guard.test.as_compare_expr()?;
    if cmp.ops[..] != [CmpOp::Eq]
        || !matches!(&guard.body[..], [Stmt::Raise(_)])
        || !guard.elif_else_clauses.is_empty()
    {
        return None;
    }
    let (a, b) = (absent(cmp.first_operand())?, absent(cmp.second_operand())?);
    let stored = |key: &str| {
        let optional = init.parameters.iter_non_variadic_params().any(|p| {
            p.parameter.name.as_str() == key
                && p.parameter
                    .annotation
                    .as_deref()
                    .is_some_and(|ann| resolver.optional_annotation(ann))
        });
        optional
            && rest.iter().any(|stmt| {
                let Stmt::Assign(set) = stmt else { return false };
                let [Expr::Attribute(field)] = &set.targets[..] else { return false };
                name(&field.value) == Some(owner)
                    && field.attr.as_str() == key
                    && name(&set.value) == Some(key)
            })
    };
    if a == b || !stored(a) || !stored(b) {
        return None;
    }
    let consumes = class.body.iter().filter_map(Stmt::as_function_def_stmt).any(|method| {
        if method.name.as_str() == "__init__" {
            return false;
        }
        [a, b].iter().all(|&key| {
            any_over_body(&method.body, |expr| {
                let Expr::Attribute(attr) = expr else { return false };
                attr.ctx.is_load() && name(&attr.value) == Some(owner) && attr.attr.as_str() == key
            })
        })
    });
    consumes.then_some((a, b))
}
