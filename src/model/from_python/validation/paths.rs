//! Group definitions by their production references. Count each caller once.

mod application;
mod collapse;

use std::collections::{BTreeMap, BTreeSet};

use ruff_python_ast::{Expr, Stmt, StmtClassDef, StmtFunctionDef};
use ruff_text_size::{Ranged, TextRange};

use super::{
    Bases, Checks, FileId, Finding, HashMap, HashSet, ItemId, ItemKind, Model, NodeId, Resolver,
    Seen, Smell, bare, delegation, reductions,
};
use crate::model::from_python::{
    Origin,
    definitions::{Defined, statements},
};

#[derive(Default)]
pub(super) struct Paths {
    definitions: HashMap<ItemId, Definition>,
    application: application::Application,
    collapse: collapse::Layers,
    modules: HashMap<NodeId, Finding>,
    imports: HashSet<String>,
    pub(super) uncertain_classes: HashSet<ItemId>,
    mentions: HashSet<String>,
}

struct Definition {
    at: (FileId, u32),
    lines: u32,
    quote: String,
    forwards: Option<ItemId>,
}

fn private(name: &str) -> bool {
    name.starts_with('_') && !name.ends_with("__")
}

fn names(path: &str, set: &mut HashSet<String>) {
    set.extend(path.split(['.', ':']).map(str::trim).filter(|s| private(s)).map(str::to_owned));
}

pub(super) fn imports(stmt: &Stmt, set: &mut HashSet<String>) {
    let aliases = match stmt {
        Stmt::Import(import) => &import.names,
        Stmt::ImportFrom(import) => {
            if let Some(module) = &import.module {
                names(module, set);
            }
            &import.names
        }
        _ => return,
    };
    for alias in aliases {
        names(&alias.name, set);
    }
}

fn plain_class(c: &StmtClassDef) -> bool {
    c.decorator_list.is_empty() && c.bases().is_empty() && c.keywords().is_empty()
}

fn plain_function(f: &StmtFunctionDef) -> bool {
    f.decorator_list.is_empty()
        && f.parameters
            .iter_non_variadic_params()
            .all(|p| p.default.as_deref().is_none_or(Expr::is_literal_expr))
}

/// Do not propose a whole container when its body can register code at import time.
fn definitions_only(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::FunctionDef(f) => plain_function(f),
        Stmt::Pass(_) => true,
        Stmt::Expr(e) => e.value.is_string_literal_expr(),
        _ => false,
    }
}

fn plain_module(body: &[Stmt]) -> bool {
    body.iter().any(|s| matches!(s, Stmt::FunctionDef(_) | Stmt::ClassDef(_)))
        && body.iter().all(|s| match s {
            Stmt::Import(_) | Stmt::ImportFrom(_) => true,
            Stmt::ClassDef(c) => plain_class(c) && c.body.iter().all(definitions_only),
            _ => definitions_only(s),
        })
}

impl Paths {
    pub(super) fn mention(&mut self, path: &str) {
        names(path, &mut self.mentions);
    }

    fn module(
        &mut self,
        body: &[Stmt],
        origin: &Origin,
        resolver: &Resolver<'_, '_>,
        package: bool,
    ) {
        self.application.module(body, origin, package);
        let mut classes = HashSet::new();
        for stmt in statements(body) {
            imports(stmt, &mut self.imports);
            if let Stmt::ClassDef(c) = stmt
                && let Some(id) = resolver.defined(c.name.start())
                && !classes.insert(id)
            {
                self.uncertain_classes.insert(id);
            }
        }
        if !package && private(bare(&origin.name)) && plain_module(body) {
            let message = format!("`{}` has no known production import", origin.name);
            let hit = origin.finding(
                Smell::DeletionCandidate,
                "",
                message,
                [(resolver.line(&body[0]), resolver.quote(&body[0]))],
            );
            self.modules.insert(origin.node, hit);
        }
    }

    fn record(
        &mut self,
        id: ItemId,
        stmt: &Stmt,
        file: FileId,
        resolver: &Resolver<'_, '_>,
        top: bool,
    ) {
        let start = resolver.line(stmt);
        let definition = Definition {
            at: (file, start),
            lines: resolver.line(TextRange::empty(stmt.end())) - start + 1,
            quote: resolver.quote(stmt),
            forwards: if top {
                delegation::forwarder(stmt, resolver, false).map(|(_, _, target)| target)
            } else {
                None
            },
        };
        self.definitions.insert(id, definition);
    }
}

impl Seen {
    pub(in crate::model::from_python) fn entry_points(&mut self, project: &toml::Table) {
        if !self.paths_enabled() {
            return;
        }
        let Some(metadata) = project.get("project") else { return };
        for section in ["scripts", "gui-scripts", "entry-points"] {
            if let Some(value) = metadata.get(section) {
                self.entry_point(value);
            }
        }
    }

    fn entry_point(&mut self, value: &toml::Value) {
        if let Some(table) = value.as_table() {
            table.values().for_each(|v| self.entry_point(v));
        } else if let Some(path) = value.as_str() {
            self.paths.mention(path);
            self.paths.application.entry(path);
        }
    }

    pub(in crate::model::from_python) fn collect_paths(
        &mut self,
        body: &[Stmt],
        resolver: &Resolver<'_, '_>,
        origin: &Origin,
        definitions: &HashMap<ItemId, Defined>,
        package: bool,
    ) {
        if !self.paths_enabled() {
            return;
        }
        let application = self.checks.contains(&Smell::UnreachableSubsystem);
        let collapse = self.checks.contains(&Smell::CollapsibleAbstraction);
        let classes = application || collapse || self.checks.contains(&Smell::DeletionCandidate);
        if classes {
            self.paths.module(body, origin, resolver, package);
        }
        let function = |stmt: &Stmt, method: bool| {
            let f = stmt.as_function_def_stmt()?;
            if ((!application || method) && !private(&f.name))
                || !plain_function(f)
                || super::super::definitions::dunder(&f.name)
            {
                return None;
            }
            if method
                && (f.name.starts_with("__") || f.name.ends_with('_') || !reductions::eligible(f))
            {
                return None;
            }
            let id = resolver.defined(f.name.start())?;
            (definitions.get(&id)?.times == 1).then_some(id)
        };
        for stmt in body {
            if let Some(id) = function(stmt, false) {
                self.paths.record(id, stmt, origin.file, resolver, true);
            } else if let Stmt::ClassDef(c) = stmt
                && classes
                && plain_class(c)
            {
                if (application || collapse || private(&c.name))
                    && c.body.iter().all(definitions_only)
                    && let Some(id) = resolver.defined(c.name.start())
                {
                    self.paths.record(id, stmt, origin.file, resolver, false);
                    if collapse {
                        self.paths.collapse.record(id, c, resolver);
                    }
                }
                for method in &c.body {
                    if let Some(id) = function(method, true) {
                        self.paths.record(id, method, origin.file, resolver, false);
                    }
                }
            }
        }
    }

    pub(super) fn literal_path(&mut self, name: &str) {
        if self.checks.contains(&Smell::UnreachableSubsystem) {
            self.paths.application.literal(name);
        }
    }

    pub(super) fn paths_enabled(&self) -> bool {
        self.checks.contains(&Smell::DeletionCandidate)
            || self.checks.contains(&Smell::ForwardingChain)
            || self.checks.contains(&Smell::UnreachableSubsystem)
            || self.checks.contains(&Smell::CollapsibleAbstraction)
    }

    fn protected(&self, model: &Model, id: ItemId, fixed: &HashSet<ItemId>) -> bool {
        let item = &model.items[id.index()];
        let name = bare(&item.name);
        self.paths.uncertain_classes.contains(&item.parent.unwrap_or(id))
            || item.parent.is_some_and(|p| self.escaped.contains(&p))
            || self.exported(model, id)
            || self.public_api(model, id)
            || self.escaped.contains(&id)
            || fixed.contains(&id)
            || self.outside_uses.contains(name)
            || self.paths.mentions.contains(name)
            || self.unknown.contains(name)
    }

    pub(super) fn paths(
        &mut self,
        model: &Model,
        fixed: &HashSet<ItemId>,
        below: &Bases,
    ) -> Vec<Finding> {
        if !model.complete || !self.paths_enabled() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        let candidates = self.paths.definitions.keys().copied().filter(|&id| {
            model.items[id.index()].parent.is_none()
                && !below.contains_key(&id)
                && !self.protected(model, id, fixed)
        });
        if self.checks.contains(&Smell::UnreachableSubsystem) {
            hits = self.paths.subsystems(model, candidates.clone().collect(), &self.tested);
        }
        if self.checks.contains(&Smell::CollapsibleAbstraction) {
            hits.extend(self.collapsible(model, &candidates.collect(), fixed));
        }
        if self.checks.contains(&Smell::DeletionCandidate)
            || self.checks.contains(&Smell::ForwardingChain)
        {
            hits.extend(self.private_groups(model, fixed, below));
        }
        hits
    }

    fn private_groups(
        &mut self,
        model: &Model,
        fixed: &HashSet<ItemId>,
        below: &Bases,
    ) -> Vec<Finding> {
        let mut modules = std::mem::take(&mut self.paths.modules);
        let mut classes = HashSet::new();
        let mut graph = Graph::default();
        modules.retain(|_, hit| {
            let name = bare(&hit.key);
            self.checks.contains(&Smell::DeletionCandidate)
                && !self.paths.imports.contains(name)
                && !self.outside_uses.contains(name)
                && !self.paths.mentions.contains(name)
        });
        for (&id, definition) in &self.paths.definitions {
            let item = &model.items[id.index()];
            if !private(bare(&item.name))
                || self.protected(model, id, fixed)
                || item.parent.is_some_and(|p| below.contains_key(&p))
            {
                continue;
            }
            if item.kind == ItemKind::Type && !self.paths.imports.contains(&item.name) {
                classes.insert(id);
            }
            graph.definitions.insert(id, definition);
        }
        let mut hits = Vec::new();
        let container = |id: ItemId| model.items[id.index()].parent.unwrap_or(id);
        for r in &model.references {
            let target = &model.items[r.item.index()];
            if r.from != target.owner {
                modules.remove(&target.owner);
            }
            let class = container(r.item);
            if r.holder.map(container) != Some(class) {
                classes.remove(&class);
            }
        }
        graph.definitions.retain(|&id, _| {
            let item = &model.items[id.index()];
            !modules.contains_key(&item.owner)
                && (item.kind != ItemKind::Type || classes.contains(&id))
                && item.parent.is_none_or(|p| !classes.contains(&p))
        });
        graph.connect(model, &classes);
        for mut hit in modules.into_values() {
            let lines = model.files[hit.at.0.index()].lines;
            hit.notes.push(format!(
                "review all {} in this file, including imports",
                crate::words::counted(lines, "line")
            ));
            if self.tested.contains(bare(&hit.key)) {
                hit.notes.push(TESTS.into());
            }
            hits.push(hit);
        }
        hits.extend(graph.findings(model, &self.checks, &self.tested));
        hits
    }
}

const TESTS: &str = "tests mention a name in this group. Check their coverage before removal";

#[derive(Clone, Copy)]
enum Report {
    Deletion,
    Subsystem,
    Chain(ItemId),
}

#[derive(Default)]
struct Graph<'a> {
    definitions: BTreeMap<ItemId, &'a Definition>,
    callers: HashMap<ItemId, BTreeSet<Option<ItemId>>>,
    calls: HashMap<ItemId, BTreeSet<ItemId>>,
}

impl Graph<'_> {
    /// Attribute a method's calls to the whole class when the report covers that class.
    fn connect(&mut self, model: &Model, classes: &HashSet<ItemId>) {
        let owner = |id: ItemId| {
            model.items[id.index()].parent.filter(|p| classes.contains(p)).unwrap_or(id)
        };
        for r in &model.references {
            let target = owner(r.item);
            let caller = r.holder.map(owner);
            if !self.definitions.contains_key(&target)
                || (classes.contains(&target) && caller == Some(target))
            {
                continue;
            }
            self.callers.entry(target).or_default().insert(caller);
            if let Some(from) = caller {
                self.calls.entry(from).or_default().insert(target);
            }
        }
    }

    /// A helper joins the group only after all its callers have joined.
    fn exclusive(&self, root: ItemId) -> Vec<ItemId> {
        let mut group = vec![root];
        let mut pending = HashMap::new();
        let mut index = 0;
        while let Some(from) = group.get(index) {
            index += 1;
            for &target in self.calls.get(from).into_iter().flatten() {
                let left = pending.entry(target).or_insert(self.callers[&target].len());
                *left -= 1;
                if *left == 0 {
                    group.push(target);
                }
            }
        }
        group
    }

    fn chain(&self, root: ItemId) -> Option<(Vec<ItemId>, ItemId)> {
        let mut path = Vec::new();
        let mut at = root;
        while let Some(next) = self.definitions.get(&at).and_then(|f| f.forwards) {
            path.push(at);
            at = next;
            if path.contains(&at) {
                return None;
            }
            if self.callers.get(&at).is_none_or(|callers| callers.len() != 1) {
                break;
            }
        }
        (path.len() >= 2).then_some((path, at))
    }

    fn findings(&self, model: &Model, checks: &Checks, tested: &HashSet<String>) -> Vec<Finding> {
        let mut hits = Vec::new();
        let mut covered = HashSet::new();
        for &root in self.definitions.keys().filter(|id| !self.callers.contains_key(id)) {
            let group = self.exclusive(root);
            covered.extend(group.iter().copied());
            if checks.contains(&Smell::DeletionCandidate) {
                hits.push(self.report(model, &group, Report::Deletion, tested));
            }
        }
        if checks.contains(&Smell::ForwardingChain) {
            for &root in self.definitions.keys() {
                if covered.contains(&root) || self.has_predecessor(root) {
                    continue;
                }
                if let Some((path, target)) = self.chain(root) {
                    hits.push(self.report(model, &path, Report::Chain(target), tested));
                }
            }
        }
        hits
    }

    fn has_predecessor(&self, root: ItemId) -> bool {
        let Some(callers) = self.callers.get(&root) else { return false };
        callers.len() == 1
            && callers
                .iter()
                .flatten()
                .any(|id| self.definitions.get(id).is_some_and(|f| f.forwards == Some(root)))
    }

    fn report(
        &self,
        model: &Model,
        group: &[ItemId],
        report: Report,
        tested: &HashSet<String>,
    ) -> Finding {
        let root = group[0];
        let first = self.definitions[&root];
        let key = model.qualified(root);
        let lines: u32 = group.iter().map(|id| self.definitions[id].lines).sum();
        let names = group.iter().map(|&id| model.qualified(id)).collect::<Vec<_>>();
        let (smell, message, plan) = match report {
            Report::Chain(target) => {
                let end = model.qualified(target);
                let route = names.join(" → ");
                let callers = self.callers[&root]
                    .iter()
                    .map(|id| id.map_or_else(|| "module code".to_owned(), |id| model.qualified(id)))
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    Smell::ForwardingChain,
                    format!("`{key}` starts a chain of {} forwarding functions", group.len()),
                    format!("before {callers} → {route} → {end}. After {callers} → {end}"),
                )
            }
            Report::Subsystem => (
                Smell::UnreachableSubsystem,
                format!(
                    "no known application entry point reaches the group of {} definitions that includes `{key}`",
                    group.len()
                ),
                format!("review {}", names.join(", ")),
            ),
            Report::Deletion => (
                Smell::DeletionCandidate,
                format!("`{key}` has no known production caller"),
                format!("review {}", names.join(", ")),
            ),
        };
        let count = crate::words::counted(lines as usize, "definition line");
        let mut notes = vec![plan, format!("{count} before caller and import changes")];
        if group.iter().any(|id| tested.contains(bare(&model.items[id.index()].name))) {
            notes.push(TESTS.into());
        }
        Finding {
            smell,
            key,
            message,
            notes,
            module: model.items[root.index()].owner,
            at: first.at,
            quote: first.quote.clone(),
            also: group[1..].iter().map(|id| self.definitions[id].at).collect(),
            kinds: Vec::new(),
        }
    }
}
