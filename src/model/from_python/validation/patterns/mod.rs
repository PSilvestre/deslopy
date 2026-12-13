//! Evidence that Python code can share construction, access, dispatch, or traversal.

mod adapter;
mod conversions;
mod dataclass_copy;
mod handlers;
mod policy;
mod properties;
mod repetition;
mod selection;
mod state_scope;
mod traversal;

use std::collections::{BTreeMap, BTreeSet};

use ruff_python_ast::{Expr, ExprCall, Stmt, StmtFunctionDef};

use super::{Resolver, Slot};
use crate::model::{Checks, FileId, Finding, Item, ItemId, Model, Smell};
use ruff_text_size::{Ranged, TextRange};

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
        (Smell::EmptyContextManager, state_scope::empty),
    ]
    .into_iter()
    .filter_map(|(smell, check)| checks.contains(&smell).then_some(check))
    .collect()
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Pattern {
    Cleanup(ItemId, String, String),
    Translation(FileId, String, String),
    Unpacked(ItemId, ItemId, Vec<(Slot, String)>),
    Default(ItemId, String),
    Invariant(ItemId, String, String),
    Transaction(ItemId, String),
    Construction(Vec<ItemId>, String),
    Dispatch(BTreeMap<String, ItemId>),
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
    other: BTreeSet<u32>,
    /// The operation or product selected by a switch.
    role: String,
}

#[derive(Default)]
pub(super) struct Patterns {
    sites: BTreeMap<Pattern, BTreeMap<ItemId, Site>>,
    writers: BTreeMap<ItemId, BTreeSet<ItemId>>,
}

impl Patterns {
    pub(super) fn assignment(&mut self, field: ItemId, holder: ItemId) {
        self.writers.entry(field).or_default().insert(holder);
    }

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
        let mut add = |pattern, role, at: TextRange| {
            let calls = matches!(pattern, Pattern::Unpacked(..));
            let line = resolver.line(at);
            let site = self.sites.entry(pattern).or_default().entry(item).or_insert_with(|| Site {
                at: (file, line),
                quote: resolver.quote(at),
                role,
                other: BTreeSet::new(),
            });
            if calls && line != site.at.1 {
                site.other.insert(line);
            }
        };
        for (pattern, at) in repetition::read(rules, function, (item, items), file, resolver) {
            add(pattern, String::new(), at);
        }
        for (index, stmt) in function.body.iter().enumerate() {
            let mut record = |pattern, role| add(pattern, role, stmt.range());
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

    pub(super) fn findings(
        self,
        model: &Model,
        required_calls: impl Fn(ItemId, &[(Slot, String)]) -> Option<usize>,
    ) -> Vec<Finding> {
        self.sites
            .into_iter()
            .filter_map(|(pattern, sites)| {
                let count = sites.values().map(|s| 1 + s.other.len()).sum::<usize>();
                if count < 2 || (matches!(pattern, Pattern::Default(..)) && count < 3) {
                    return None;
                }
                if let Pattern::Unpacked(target, class, ref fields) = pattern {
                    let module = model.items[target.index()].owner;
                    if required_calls(target, fields)? != count
                        || (module != model.items[class.index()].owner
                            && !model
                                .references
                                .iter()
                                .any(|r| r.from == module && r.item == class))
                    {
                        return None;
                    }
                }
                if matches!(pattern, Pattern::Policy(_) | Pattern::Invariant(..)) {
                    let mut modules = sites.keys().map(|id| model.items[id.index()].owner);
                    let first = modules.next()?;
                    if modules.all(|m| m == first) {
                        return None;
                    }
                }
                let notes = pattern.writers(model, &sites, &self.writers);
                let (smell, detail) = pattern.describe(model, &sites)?;
                let (&first, site) =
                    sites.iter().find(|(id, _)| model.in_scope(model.items[id.index()].owner))?;
                let mut names: Vec<_> = sites.keys().map(|&id| model.qualified(id)).collect();
                names.sort_unstable();
                let names = names.join(", ");
                Some(Finding {
                    smell,
                    key: format!("{names}: {detail}"),
                    message: format!(
                        "{count} {} {detail}",
                        if count == sites.len() { "functions" } else { "calls" }
                    ),
                    module: model.items[first.index()].owner,
                    at: site.at,
                    quote: site.quote.clone(),
                    also: sites
                        .iter()
                        .flat_map(|(&id, s)| {
                            (id != first)
                                .then_some(s.at)
                                .into_iter()
                                .chain(s.other.iter().map(|&line| (s.at.0, line)))
                        })
                        .collect(),
                    notes,
                    kinds: Vec::new(),
                })
            })
            .collect()
    }
}

impl Pattern {
    fn writers(
        &self,
        model: &Model,
        sites: &BTreeMap<ItemId, Site>,
        assignments: &BTreeMap<ItemId, BTreeSet<ItemId>>,
    ) -> Vec<String> {
        let Pattern::Invariant(field, ..) = self else { return Vec::new() };
        let Some(writers) = assignments.get(field) else { return Vec::new() };
        let mut names: Vec<_> = writers.iter().map(|&id| model.qualified(id)).collect();
        names.sort_unstable();
        let modules = sites.values().map(|site| site.at.0).collect::<BTreeSet<_>>();
        vec![format!(
            "{} guards across {} modules. Review {} before moving validation. Direct assignments occur in {}",
            sites.len(),
            modules.len(),
            crate::words::counted(names.len(), "writer"),
            crate::words::listed(&names)
        )]
    }

    fn describe(self, model: &Model, sites: &BTreeMap<ItemId, Site>) -> Option<(Smell, String)> {
        let roles = || {
            let names: BTreeSet<_> = sites.values().map(|s| s.role.as_str()).collect();
            (names.len() >= 2).then(|| names.into_iter().collect::<Vec<_>>().join(", "))
        };
        Some(match self {
            Pattern::Cleanup(id, field, action) => (
                Smell::RepeatedCleanup,
                format!("call `{}.{field}.{action}()` and reset the field", model.qualified(id)),
            ),
            Pattern::Translation(_, source, target) => (
                Smell::RepeatedErrorTranslation,
                format!("translate `{source}` to `{target}` with the same cause"),
            ),
            Pattern::Unpacked(target, class, fields) => {
                let fields = fields
                    .iter()
                    .map(|(slot, field)| match slot {
                        Slot::At(i) => format!("#{}={field}", i + 1),
                        Slot::Named(name) if name == field => field.clone(),
                        Slot::Named(name) => format!("{name}={field}"),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    Smell::UnpackedObject,
                    format!(
                        "pass {fields} from `{}` to `{}`",
                        model.qualified(class),
                        model.qualified(target)
                    ),
                )
            }
            Pattern::Default(field, value) => (
                Smell::RepeatedDefault,
                format!("use `{value}` when `{}` is None", model.qualified(field)),
            ),
            Pattern::Invariant(field, condition, error) => (
                Smell::ScatteredInvariant,
                format!("raise `{error}` when `{} {condition}`", model.qualified(field)),
            ),
            Pattern::Transaction(class, error) => (
                Smell::RepeatedTransaction,
                format!("commit `{}` and roll back on `{error}`", model.qualified(class)),
            ),
            Pattern::Construction(_, expr) => {
                (Smell::RepeatedConstruction, format!("build `{expr}`"))
            }
            Pattern::Dispatch(table) => {
                let pairs = table
                    .iter()
                    .map(|(key, target)| format!("{key} → {}", model.qualified(*target)))
                    .collect::<Vec<_>>()
                    .join(", ");
                (Smell::ManualDispatch, format!("repeat the dispatch {pairs}"))
            }
            Pattern::Policy(expression) => {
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
                let name = class
                    .map_or(methods.clone(), |id| format!("{}.{methods}", model.qualified(id)));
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
        })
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
