//! `copied-override`: sibling classes, below one class of the project, whose
//! methods of one name repeat the same statements, at the start or at the end.
//! The base class can hold them, and let each subclass override only the step
//! that differs: a Template Method. A statement counts with the statements it
//! holds, and three make a finding. What no Template Method takes in does not
//! count: a docstring, `pass`, an import, a `del`, and the call of the method
//! that it overrides, `super().bind(...)`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use ruff_python_ast::comparable::ComparableStmt;
use ruff_python_ast::{Expr, Stmt, StmtClassDef};

use super::definitions::{shape, statements};
use super::inherit::below;
use super::resolve::Resolver;
use crate::limits::Limit;
use crate::model::{FileId, Finding, ItemId, Model, Smell};

/// What the references pass sees of the methods of each class.
#[derive(Default)]
pub(super) struct Overrides(HashMap<ItemId, Vec<Method>>);

/// A method of a class, by its statements.
struct Method {
    name: String,
    at: (FileId, u32),
    steps: Vec<Step>,
}

/// A statement of a method's body.
struct Step {
    /// What it does, by the shape of its code.
    shape: u64,
    /// How many statements it is, with those it holds.
    size: usize,
    quote: String,
}

impl Overrides {
    /// Notes the methods of `class`, the item `item`, written in `file`.
    pub(super) fn class(
        &mut self,
        class: &StmtClassDef,
        item: ItemId,
        file: FileId,
        resolver: &Resolver<'_, '_>,
    ) {
        self.0.insert(item, methods(class, file, resolver));
    }

    /// A finding for each method name whose overrides, in sibling classes,
    /// repeat the same statements.
    pub(super) fn settle(self, model: &Model) -> Vec<Finding> {
        let below: BTreeMap<ItemId, Vec<ItemId>> = below(&model.bases).into_iter().collect();
        let mut findings = Vec::new();
        for (base, mut children) in below {
            children.sort();
            children.dedup();
            let mut named: BTreeMap<&str, Vec<(ItemId, &Method)>> = BTreeMap::new();
            for child in children {
                for method in self.0.get(&child).into_iter().flatten() {
                    named.entry(&method.name).or_default().push((child, method));
                }
            }
            for (name, overrides) in named {
                findings.extend(copied(base, name, &overrides, model));
            }
        }
        findings
    }
}

/// The methods of `class`, written in `file`.
fn methods(class: &StmtClassDef, file: FileId, resolver: &Resolver<'_, '_>) -> Vec<Method> {
    let functions = class.body.iter().filter_map(Stmt::as_function_def_stmt);
    functions
        .map(|function| {
            let body = function.body.iter().filter(|stmt| !trivial(stmt, &function.name));
            let steps = body.map(|stmt| {
                let shape = shape(ComparableStmt::from(stmt));
                let size = statements(std::slice::from_ref(stmt)).len();
                Step { shape, size, quote: resolver.quote(stmt) }
            });
            Method {
                name: function.name.to_string(),
                at: (file, resolver.line(&function.name)),
                steps: steps.collect(),
            }
        })
        .collect()
}

/// Whether `stmt`, in the method `method`, is a step that no Template Method
/// takes in.
fn trivial(stmt: &Stmt, method: &str) -> bool {
    let value = match stmt {
        Stmt::Import(_) | Stmt::ImportFrom(_) | Stmt::Delete(_) | Stmt::Pass(_) => return true,
        Stmt::Expr(statement) => &*statement.value,
        Stmt::Return(statement) => match &statement.value {
            Some(value) => &**value,
            None => return false,
        },
        _ => return false,
    };
    let overridden = |func: &Expr| match func {
        Expr::Attribute(attribute) => {
            attribute.attr.as_str() == method
                && matches!(&*attribute.value, Expr::Call(call)
                    if matches!(&*call.func, Expr::Name(name) if name.id.as_str() == "super"))
        }
        _ => false,
    };
    match value {
        Expr::StringLiteral(_) | Expr::EllipsisLiteral(_) => matches!(stmt, Stmt::Expr(_)),
        Expr::Call(call) => overridden(&call.func),
        _ => false,
    }
}

/// A finding for `overrides` of `method`, in subclasses of `base`, if two
/// of them repeat the same statements.
fn copied(
    base: ItemId,
    method: &str,
    overrides: &[(ItemId, &Method)],
    model: &Model,
) -> Option<Finding> {
    let mut sharing = BTreeSet::new();
    // The two that share the most: the size, and the class, method and shared steps of the first.
    let mut best: Option<(usize, ItemId, &Method, Vec<&Step>)> = None;
    for (at, &(class, one)) in overrides.iter().enumerate() {
        for (_, other) in &overrides[at + 1..] {
            let steps = shared(&one.steps, &other.steps);
            let size = steps.iter().map(|step| step.size).sum();
            if size >= Limit::SharedStatements.get() {
                sharing.extend([one.at, other.at]);
                if best.as_ref().is_none_or(|best| size > best.0) {
                    best = Some((size, class, one, steps));
                }
            }
        }
    }
    let (size, class, first, steps) = best?;
    let mut classes: Vec<&str> = (overrides.iter())
        .filter(|(_, one)| sharing.contains(&one.at))
        .map(|(class, _)| model.items[class.index()].name.as_str())
        .collect();
    classes.sort_unstable();
    let base = model.qualified(base);
    let quote = steps.iter().take(6).map(|step| step.quote.as_str()).collect::<Vec<_>>();
    Some(Finding {
        smell: Smell::CopiedOverride,
        key: format!("{base}.{method}"),
        message: format!(
            "Subclasses of `{base}` repeat up to {size} statements in `{method}`: `{}`",
            classes.join("`, `")
        ),
        module: model.items[class.index()].owner,
        at: first.at,
        quote: quote.join("\n"),
        also: sharing.into_iter().filter(|&at| at != first.at).collect(),
        notes: Vec::new(),
        kinds: Vec::new(),
    })
}

/// The steps of `one` that `other` has too, in the same place: at the start
/// or at the end.
fn shared<'a>(one: &'a [Step], other: &[Step]) -> Vec<&'a Step> {
    let same = |a: &Step, b: &Step| a.shape == b.shape;
    let start = one.iter().zip(other).take_while(|(a, b)| same(a, b)).count();
    let left = one.len().min(other.len()) - start;
    let end = (one.iter().rev().zip(other.iter().rev()))
        .take(left)
        .take_while(|(a, b)| same(a, b))
        .count();
    one[..start].iter().chain(&one[one.len() - end..]).collect()
}
