//! Group definitions by their production references. Count each caller once.

mod application;
mod collapse;

use std::collections::{BTreeMap, BTreeSet};

use ruff_python_ast::{
    Expr, ExprCall, Stmt, StmtClassDef, StmtFunctionDef,
    helpers::{any_over_body, contains_effect},
};
use ruff_text_size::{Ranged, TextRange};

use super::{
    Bases, Checks, FileId, Finding, HashMap, HashSet, ItemId, ItemKind, Model, NodeId, Resolver,
    Seen, Smell, bare, delegation, reductions,
};
use crate::model::from_python::{
    Origin,
    definitions::{Defined, last_name, statements},
};

#[derive(Default)]
pub(super) struct Paths {
    definitions: HashMap<ItemId, Definition>,
    application: application::Application,
    collapse: collapse::Layers,
    modules: HashMap<NodeId, Finding>,
    imports: HashSet<String>,
    imported: HashSet<ItemId>,
    test_names: HashSet<String>,
    test_calls: HashMap<ItemId, BTreeSet<(FileId, u32)>>,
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

fn imports(stmt: &Stmt, set: &mut HashSet<String>) {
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

    fn test_call(
        &mut self,
        call: &ExprCall,
        file: FileId,
        aliases: &HashSet<&str>,
        resolver: &Resolver<'_, '_>,
    ) {
        if !self.test_calls.is_empty()
            && let Some(name) = last_name(&call.func)
            && (self.test_names.contains(name) || aliases.contains(name))
            && let Some(id) = resolver.single(&call.func)
            && let Some(sites) = self.test_calls.get_mut(&id)
        {
            sites.insert((file, resolver.line(call)));
        }
    }

    fn collect(
        &mut self,
        body: &[Stmt],
        resolver: &Resolver<'_, '_>,
        origin: &Origin,
        definitions: &HashMap<ItemId, Defined>,
        package: bool,
        checks: &Checks,
    ) {
        let application = checks.contains(&Smell::UnreachableSubsystem);
        let tests = checks.contains(&Smell::TestOnlyFunction);
        let collapse = checks.contains(&Smell::CollapsibleAbstraction);
        let methods =
            checks.contains(&Smell::UnusedPublicMethod) || checks.contains(&Smell::TestOnlyMethod);
        let classes =
            methods || application || collapse || checks.contains(&Smell::DeletionCandidate);
        if classes || tests {
            self.module(body, origin, resolver, package, tests);
        }
        let function = |stmt: &Stmt, method: bool| {
            let f = stmt.as_function_def_stmt()?;
            let public = if method { methods } else { application || tests };
            if (!public && !private(&f.name)) || super::super::definitions::dunder(&f.name) {
                return None;
            }
            if method
                && (f.name.starts_with("__") || f.name.ends_with('_') || !reductions::eligible(f))
            {
                return None;
            }
            if method && !private(&f.name) {
                if f.parameters
                    .iter_non_variadic_params()
                    .any(|p| p.default.as_deref().is_some_and(|e| contains_effect(e, |_| false)))
                {
                    return None;
                }
            } else if !plain_function(f) {
                return None;
            }
            let id = resolver.defined(f.name.start())?;
            (definitions.get(&id)?.times == 1).then_some(id)
        };
        for stmt in body {
            if let Some(id) = function(stmt, false) {
                self.record(id, stmt, origin.file, resolver, true);
            } else if let Stmt::ClassDef(c) = stmt
                && classes
                && plain_class(c)
            {
                if (application || collapse || private(&c.name))
                    && c.body.iter().all(definitions_only)
                    && let Some(id) = resolver.defined(c.name.start())
                {
                    self.record(id, stmt, origin.file, resolver, false);
                    if collapse {
                        self.collapse.record(id, c, resolver);
                    }
                }
                for method in &c.body {
                    if let Some(id) = function(method, true) {
                        self.record(id, method, origin.file, resolver, false);
                    }
                }
            }
        }
    }

    fn module(
        &mut self,
        body: &[Stmt],
        origin: &Origin,
        resolver: &Resolver<'_, '_>,
        package: bool,
        tests: bool,
    ) {
        self.application.module(body, origin, package);
        let mut classes = HashSet::new();
        for stmt in statements(body) {
            imports(stmt, &mut self.imports);
            if tests
                && !package
                && let Stmt::ImportFrom(import) = stmt
            {
                self.imported.extend(resolver.imported(import, true));
            }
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
        self.paths.collect(body, resolver, origin, definitions, package, &self.checks);
    }

    pub(super) fn checks_public_methods(&self) -> bool {
        self.checks.contains(&Smell::UnusedPublicMethod)
            || self.checks.contains(&Smell::TestOnlyMethod)
    }

    fn method_exposed(
        &self,
        model: &Model,
        id: ItemId,
        class: ItemId,
        below: &Bases,
        check: Smell,
    ) -> bool {
        let item = &model.items[id.index()];
        let name = bare(&item.name);
        let owner = &model.items[class.index()].name;
        let module = model.tree.display(item.owner);
        let app = &self.paths.application;
        // A bare class name in a string annotation gives no evidence of a method call.
        let exposed = if check == Smell::TestOnlyMethod {
            self.class_values.contains(&class) || app.target(&module, owner)
        } else {
            app.exposed(&module, owner)
        };
        exposed
            || below.contains_key(&class)
            || self.unresolved_attributes.contains(name)
            || app.exposed(&module, name)
            || app.exposed(&module, &item.name)
    }

    /// Select candidates before reading tests. Only production uses can rule out a test helper.
    pub(in crate::model::from_python) fn test_targets(&mut self, model: &Model, below: &Bases) {
        let functions = self.checks.contains(&Smell::TestOnlyFunction);
        let methods = self.checks.contains(&Smell::TestOnlyMethod);
        if !model.complete || !(functions || methods) {
            return;
        }
        let mut used = std::mem::take(&mut self.paths.imported);
        used.extend(model.references.iter().map(|r| r.item));
        for (&id, def) in &self.paths.definitions {
            let item = &model.items[id.index()];
            let name = bare(&item.name);
            if item.kind != ItemKind::Function
                || name.starts_with('_')
                || used.contains(&id)
                || model.files[def.at.0.index()].path.ends_with("__init__.py")
            {
                continue;
            }
            let candidate = match item.parent {
                Some(class) => {
                    methods
                        && item.takes_self
                        && !self.method_exposed(model, id, class, below, Smell::TestOnlyMethod)
                }
                None => {
                    functions
                        && !self.exported(model, id)
                        && !self.paths.application.exposed(&model.tree.display(item.owner), name)
                }
            };
            if candidate {
                self.paths.test_names.insert(name.to_owned());
                self.paths.test_calls.insert(id, BTreeSet::new());
            }
        }
    }

    pub(in crate::model::from_python) fn test_uses(
        &mut self,
        body: &[Stmt],
        file: FileId,
        resolver: &Resolver<'_, '_>,
    ) {
        if !self.tracks_names() {
            return;
        }
        let names = self.review_calls || self.paths_enabled();
        // A test can import a private function under a public name.
        let mut aliases = HashSet::new();
        for statement in statements(body) {
            if self.paths_enabled() {
                imports(statement, &mut self.tested);
            }
            if let Stmt::ImportFrom(import) = statement {
                for alias in &import.names {
                    if names {
                        self.tested.insert(alias.name.to_string());
                    }
                    aliases.extend(alias.asname.as_deref());
                }
            }
        }
        any_over_body(body, |expr| {
            if let Expr::Call(call) = expr {
                self.paths.test_call(call, file, &aliases, resolver);
            } else if let Expr::StringLiteral(s) = expr {
                self.outside_use(s.value.to_str());
            } else if matches!(expr, Expr::Name(_) | Expr::Attribute(_))
                && let Some(name) = last_name(expr)
            {
                // Use a conservative name match. Resolving every public name loads the full test suite.
                if names {
                    self.tested.insert(name.to_owned());
                }
                if !self.checks.contains(&Smell::UnusedReturn)
                    || (!name.starts_with('_') && !aliases.contains(name))
                {
                    return false;
                }
                let items = resolver.items(expr);
                if items.is_empty() {
                    self.outside_use(name);
                }
                for item in items {
                    if let Some(signature) = self.signatures.get_mut(&item) {
                        signature.private_result = None;
                    }
                }
            }
            false
        });
    }

    fn test_only_callers(&self, model: &Model, fixed: &HashSet<ItemId>) -> Vec<Finding> {
        let mut hits = Vec::new();
        for (&id, sites) in &self.paths.test_calls {
            if sites.is_empty() || self.indirect(model, id, fixed) {
                continue;
            }
            let def = &self.paths.definitions[&id];
            let key = model.qualified(id);
            hits.push(Finding {
                smell: if model.items[id.index()].parent.is_some() {
                    Smell::TestOnlyMethod
                } else {
                    Smell::TestOnlyFunction
                },
                message: format!("deslopy found calls to `{key}` only in tests"),
                key,
                module: model.items[id.index()].owner,
                at: def.at,
                quote: def.quote.clone(),
                also: sites.iter().copied().collect(),
                notes: Vec::new(),
                kinds: Vec::new(),
            });
        }
        hits
    }

    fn unused_public_methods(
        &self,
        model: &Model,
        fixed: &HashSet<ItemId>,
        below: &Bases,
    ) -> Vec<Finding> {
        let mut used = HashSet::new();
        let mut clients = HashMap::<_, BTreeMap<_, _>>::new();
        for r in &model.references {
            let item = &model.items[r.item.index()];
            let Some(class) = item.parent else { continue };
            if !item.takes_self || bare(&item.name).starts_with('_') {
                continue;
            }
            used.insert(r.item);
            if r.holder != Some(class)
                && r.holder.is_none_or(|id| model.items[id.index()].parent != Some(class))
            {
                clients.entry(class).or_default().entry(r.item).or_insert((r.file, r.line));
            }
        }
        // Several missing methods can indicate an external API or a dynamic client.
        let mut candidates = HashMap::new();
        for (&id, def) in &self.paths.definitions {
            let item = &model.items[id.index()];
            let Some(class) = item.parent else { continue };
            let Some(others) = clients.get(&class).filter(|sites| sites.len() >= 2) else {
                continue;
            };
            let name = bare(&item.name);
            if !item.takes_self
                || name.starts_with('_')
                || used.contains(&id)
                || self.tested.contains(name)
                || self.method_exposed(model, id, class, below, Smell::UnusedPublicMethod)
                || self.protected(model, id, fixed)
                || model.files[def.at.0.index()].path.ends_with("__init__.py")
            {
                continue;
            }
            candidates.entry(class).and_modify(|c| *c = None).or_insert(Some((id, def, others)));
        }
        candidates
            .into_values()
            .flatten()
            .map(|(id, def, others)| {
                let key = model.qualified(id);
                let mut sites: Vec<_> = others.values().take(2).copied().collect();
                sites.dedup();
                Finding {
                    smell: Smell::UnusedPublicMethod,
                    message: format!("deslopy found no use of `{key}`"),
                    key,
                    module: model.items[id.index()].owner,
                    at: def.at,
                    quote: def.quote.clone(),
                    also: sites,
                    notes: Vec::new(),
                    kinds: Vec::new(),
                }
            })
            .collect()
    }

    pub(super) fn literal_path(&mut self, name: &str) {
        if self.checks.contains(&Smell::UnreachableSubsystem)
            || self.checks.contains(&Smell::TestOnlyFunction)
            || self.checks_public_methods()
        {
            self.paths.application.literal(name);
        }
    }

    pub(super) fn paths_enabled(&self) -> bool {
        self.checks.contains(&Smell::DeletionCandidate)
            || self.checks.contains(&Smell::ForwardingChain)
            || self.checks.contains(&Smell::TestOnlyFunction)
            || self.checks_public_methods()
            || self.checks.contains(&Smell::UnreachableSubsystem)
            || self.checks.contains(&Smell::CollapsibleAbstraction)
    }

    fn protected(&self, model: &Model, id: ItemId, fixed: &HashSet<ItemId>) -> bool {
        self.exported(model, id)
            || model.items[id.index()].parent.is_some_and(|p| self.escaped.contains(&p))
            || self.indirect(model, id, fixed)
    }

    fn indirect(&self, model: &Model, id: ItemId, fixed: &HashSet<ItemId>) -> bool {
        let item = &model.items[id.index()];
        let name = bare(&item.name);
        self.paths.uncertain_classes.contains(&item.parent.unwrap_or(id))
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
        hits.extend(self.test_only_callers(model, fixed));
        if self.checks.contains(&Smell::UnusedPublicMethod) {
            hits.extend(self.unused_public_methods(model, fixed, below));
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
