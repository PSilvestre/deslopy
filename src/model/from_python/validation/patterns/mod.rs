//! Evidence that Python code can share construction, access, dispatch, or traversal.

mod adapter;
mod conversions;
mod dataclass_copy;
mod handlers;
mod policy;
mod properties;
mod selection;
mod state_scope;
mod traversal;

use std::collections::{BTreeMap, BTreeSet};

use ruff_python_ast::{Expr, ExprCall, Stmt, StmtFunctionDef};

use super::Resolver;
use crate::model::{Checks, FileId, Finding, Item, ItemId, Model, Smell};

use crate::model::from_python::Origin;

pub(in crate::model::from_python) type Check =
    fn(&[Stmt], &Resolver<'_, '_>, &Origin) -> Vec<Finding>;

pub(in crate::model::from_python) fn field_checks(checks: &Checks) -> Vec<Check> {
    [
        (Smell::RedundantConversion, conversions::find as Check),
        (Smell::TemporaryList, conversions::temporary_lists),
        (Smell::DataclassCopy, dataclass_copy::find),
        (Smell::RedundantModel, dataclass_copy::conversions),
        (Smell::RepeatedProperty, properties::find),
    ]
    .into_iter()
    .filter_map(|(smell, check)| checks.contains(&smell).then_some(check))
    .collect()
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Pattern {
    Policy(String),
    Walk(ItemId, String),
    State(ItemId, String),
    Chain(Vec<(ItemId, Vec<usize>)>),
    Adapter(Option<ItemId>, String, u64, Option<FileId>),
    Backend(FileId, String, BTreeMap<ItemId, String>),
    Family(ItemId, String, Vec<(Option<ItemId>, String)>),
}

struct Site {
    at: (FileId, u32),
    quote: String,
    /// The operation or product selected by a switch.
    role: String,
}

#[derive(Default)]
pub(super) struct Patterns(BTreeMap<Pattern, BTreeMap<ItemId, Site>>);

impl Patterns {
    pub(super) fn read(
        &mut self,
        rules: &Checks,
        function: &StmtFunctionDef,
        (item, items): (ItemId, &[Item]),
        file: FileId,
        resolver: &Resolver<'_, '_>,
    ) {
        if rules.is_empty() {
            return;
        }
        for (index, stmt) in function.body.iter().enumerate() {
            let mut record = |pattern, role| {
                self.0.entry(pattern).or_default().entry(item).or_insert_with(|| Site {
                    at: (file, resolver.line(stmt)),
                    quote: resolver.quote(stmt),
                    role,
                });
            };
            if index == 0
                && rules.contains(&Smell::DuplicatePolicy)
                && items[item.index()].parent.is_none()
                && let Some(expression) = policy::predicate(function)
            {
                record(Pattern::Policy(expression), String::new());
            }
            if rules.contains(&Smell::RepeatedStateScope)
                && let Some(class) = items[item.index()].parent
                && let Some(scope) = state_scope::scope(function, &function.body[index..])
            {
                record(Pattern::State(class, scope), String::new());
            }
            if index == 0
                && rules.contains(&Smell::RepeatedHandlerChain)
                && let Some(chain) = handlers::chain(function, items, resolver)
            {
                record(Pattern::Chain(chain), String::new());
            }
            if rules.contains(&Smell::RepeatedTraversal)
                && let Some(class) = items[item.index()].parent
                && let Some(walk) = traversal::walk(function, index, resolver)
            {
                record(Pattern::Walk(class, walk), String::new());
            }
            if rules.contains(&Smell::RepeatedAdapter)
                && let Some(pattern) = adapter::branch(stmt, file, resolver)
            {
                record(pattern, String::new());
            }
            if let Some((pattern, role)) =
                selection::switch(rules, &function.body, index, file, items, resolver)
            {
                record(pattern, role);
            }
        }
    }

    pub(super) fn findings(self, model: &Model) -> Vec<Finding> {
        self.0
            .into_iter()
            .filter_map(|(pattern, sites)| {
                if sites.len() < 2 {
                    return None;
                }
                let roles = || {
                    let names: BTreeSet<_> = sites.values().map(|s| s.role.as_str()).collect();
                    (names.len() >= 2).then(|| names.into_iter().collect::<Vec<_>>().join(", "))
                };
                let (smell, detail) = match pattern {
                    Pattern::Policy(expression) => {
                        let mut modules = sites.keys().map(|id| model.items[id.index()].owner);
                        let first = modules.next()?;
                        if modules.all(|m| m == first) {
                            return None;
                        }
                        (Smell::DuplicatePolicy, format!("repeat the decision `{expression}`"))
                    }
                    Pattern::Walk(class, walk) => (
                        Smell::RepeatedTraversal,
                        format!("walk the children of `{}` with `{walk}`", model.qualified(class)),
                    ),
                    Pattern::State(class, state) => (
                        Smell::RepeatedStateScope,
                        format!("save and restore `{state}` on `{}`", model.qualified(class)),
                    ),
                    Pattern::Chain(handlers) => {
                        let names: Vec<_> = handlers
                            .iter()
                            .map(|(id, slots)| {
                                format!(
                                    "{}({})",
                                    model.qualified(*id),
                                    slots
                                        .iter()
                                        .map(|i| format!("arg{}", i + 1))
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                )
                            })
                            .collect();
                        (Smell::RepeatedHandlerChain, format!("try {} in order", names.join(", ")))
                    }
                    Pattern::Adapter(class, methods, ..) => {
                        let name = class.map_or(methods.clone(), |id| {
                            format!("{}.{methods}", model.qualified(id))
                        });
                        (Smell::RepeatedAdapter, format!("repeat the same fallback for `{name}`"))
                    }
                    Pattern::Backend(_, selector, modules) => {
                        let choices = modules
                            .iter()
                            .map(|(id, module)| format!("{} → {module}", model.qualified(*id)))
                            .collect::<Vec<_>>()
                            .join(", ");
                        (
                            Smell::RepeatedBackend,
                            format!("select backends by `{selector}` for {} ({choices})", roles()?),
                        )
                    }
                    Pattern::Family(_, selector, kinds) => {
                        let kinds: Vec<_> = kinds.iter().map(|(_, name)| name.as_str()).collect();
                        let roles = roles()?;
                        (
                            Smell::ConstructorFamily,
                            format!("select {roles} with `{selector}` for {}", kinds.join(", ")),
                        )
                    }
                };
                let (&first, site) =
                    sites.iter().find(|(id, _)| model.in_scope(model.items[id.index()].owner))?;
                let mut names: Vec<_> = sites.keys().map(|&id| model.qualified(id)).collect();
                names.sort_unstable();
                let names = names.join(", ");
                Some(Finding {
                    smell,
                    key: format!("{names}: {detail}"),
                    message: format!("{} functions {detail}", sites.len()),
                    module: model.items[first.index()].owner,
                    at: site.at,
                    quote: site.quote.clone(),
                    also: sites.iter().filter(|(id, _)| **id != first).map(|(_, s)| s.at).collect(),
                    notes: Vec::new(),
                    kinds: Vec::new(),
                })
            })
            .collect()
    }
}

fn name(expr: &Expr) -> Option<&str> {
    Some(expr.as_name_expr()?.id.as_str())
}

fn returned(body: &[Stmt]) -> Option<&ExprCall> {
    let [Stmt::Return(ret)] = body else { return None };
    ret.value.as_ref()?.as_call_expr()
}

fn assignment(stmt: &Stmt) -> Option<(&str, &Expr)> {
    let assign = stmt.as_assign_stmt()?;
    let [target] = &assign.targets[..] else { return None };
    Some((name(target)?, &assign.value))
}

fn plain(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Name(_)
            | Expr::NoneLiteral(_)
            | Expr::NumberLiteral(_)
            | Expr::StringLiteral(_)
            | Expr::BooleanLiteral(_)
    )
}
