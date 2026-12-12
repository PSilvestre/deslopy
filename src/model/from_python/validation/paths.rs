//! Private module functions that can disappear together. Count each caller once.

use std::collections::{BTreeMap, BTreeSet};

use ruff_python_ast::Stmt;
use ruff_text_size::{Ranged, TextRange};

use super::{
    Checks, FileId, Finding, HashMap, HashSet, ItemId, Model, Resolver, Seen, Smell, delegation,
};
use crate::model::from_python::{Origin, definitions::Defined};

pub(super) struct Function {
    at: (FileId, u32),
    lines: u32,
    quote: String,
    forwards: Option<ItemId>,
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
        } else if let Some((_, function)) = value.as_str().and_then(|s| s.split_once(':')) {
            self.outside_use(function.trim());
        }
    }

    pub(in crate::model::from_python) fn private_functions(
        &mut self,
        body: &[Stmt],
        resolver: &Resolver<'_, '_>,
        origin: &Origin,
        definitions: &HashMap<ItemId, Defined>,
    ) {
        if !self.paths_enabled() {
            return;
        }
        for stmt in body {
            let Stmt::FunctionDef(f) = stmt else { continue };
            if !f.name.starts_with('_') || f.name.ends_with("__") || !f.decorator_list.is_empty() {
                continue;
            }
            let Some(id) = resolver.defined(f.name.start()) else { continue };
            if definitions.get(&id).is_none_or(|d| d.times != 1) {
                continue;
            }
            let start = resolver.line(f);
            let function = Function {
                at: (origin.file, start),
                lines: resolver.line(TextRange::empty(f.end())) - start + 1,
                quote: resolver.quote(&f.name),
                forwards: delegation::forwarder(stmt, resolver).map(|(_, _, target)| target),
            };
            self.paths.insert(id, function);
        }
    }

    pub(super) fn paths_enabled(&self) -> bool {
        self.checks.contains(&Smell::DeletionCandidate)
            || self.checks.contains(&Smell::ForwardingChain)
    }

    pub(super) fn paths(&self, model: &Model) -> Vec<Finding> {
        if !model.complete || self.paths.is_empty() {
            return Vec::new();
        }
        let mut graph = Graph::default();
        for (&id, function) in &self.paths {
            let item = &model.items[id.index()];
            if !self.exported(model, id)
                && !self.public_api(model, id)
                && !self.escaped.contains(&id)
                && !self.outside_uses.contains(&item.name)
                && !self.unknown.contains(&item.name)
            {
                graph.functions.insert(id, function);
            }
        }
        for r in &model.references {
            if graph.functions.contains_key(&r.item) {
                graph.callers.entry(r.item).or_default().insert(r.holder);
                if let Some(from) = r.holder {
                    graph.calls.entry(from).or_default().insert(r.item);
                }
            }
        }
        graph.findings(model, &self.checks, &self.tested)
    }
}

#[derive(Default)]
struct Graph<'a> {
    functions: BTreeMap<ItemId, &'a Function>,
    callers: HashMap<ItemId, BTreeSet<Option<ItemId>>>,
    calls: HashMap<ItemId, BTreeSet<ItemId>>,
}

impl Graph<'_> {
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
        while let Some(next) = self.functions.get(&at).and_then(|f| f.forwards) {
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
        for &root in self.functions.keys().filter(|id| !self.callers.contains_key(id)) {
            let group = self.exclusive(root);
            covered.extend(group.iter().copied());
            if checks.contains(&Smell::DeletionCandidate) {
                hits.push(self.report(model, &group, None, tested));
            }
        }
        if checks.contains(&Smell::ForwardingChain) {
            for &root in self.functions.keys() {
                if covered.contains(&root) || self.has_predecessor(root) {
                    continue;
                }
                if let Some((path, target)) = self.chain(root) {
                    hits.push(self.report(model, &path, Some(target), tested));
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
                .any(|id| self.functions.get(id).is_some_and(|f| f.forwards == Some(root)))
    }

    fn report(
        &self,
        model: &Model,
        group: &[ItemId],
        target: Option<ItemId>,
        tested: &HashSet<String>,
    ) -> Finding {
        let root = group[0];
        let first = self.functions[&root];
        let key = model.qualified(root);
        let lines: u32 = group.iter().map(|id| self.functions[id].lines).sum();
        let names = group.iter().map(|&id| model.qualified(id)).collect::<Vec<_>>();
        let (smell, message, plan) = if let Some(target) = target {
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
        } else {
            (
                Smell::DeletionCandidate,
                format!("`{key}` has no known production caller"),
                format!("review {}", names.join(", ")),
            )
        };
        let count = crate::words::counted(lines as usize, "definition line");
        let mut notes = vec![plan, format!("{count} before caller and import changes")];
        if group.iter().any(|id| tested.contains(&model.items[id.index()].name)) {
            notes.push(
                "tests mention a name in this group. Check their coverage before removal".into(),
            );
        }
        Finding {
            smell,
            key,
            message,
            notes,
            module: model.items[root.index()].owner,
            at: first.at,
            quote: first.quote.clone(),
            also: group[1..].iter().map(|id| self.functions[id].at).collect(),
            kinds: Vec::new(),
        }
    }
}
