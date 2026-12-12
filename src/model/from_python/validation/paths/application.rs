//! Reachability between module definitions. A reference to a member reaches its class.

use ruff_python_ast::{CmpOp, Expr, Stmt, helpers::resolve_imported_module_path};

use super::{BTreeSet, Graph, HashSet, ItemId, ItemKind, Model, Origin, Paths, Report};
use crate::model::{Finding, from_python::definitions::decorated};

#[derive(Default)]
pub(super) struct Application {
    entries: HashSet<String>,
    launchers: HashSet<String>,
    packages: HashSet<String>,
    plugins: HashSet<String>,
    literals: HashSet<String>,
}

impl Application {
    pub(super) fn entry(&mut self, path: &str) {
        let (module, target) = path.split_once(':').unwrap_or((path, ""));
        let target = target.trim().split('.').next().unwrap_or_default();
        if target.is_empty() {
            self.plugins.insert(module.trim().to_owned());
        } else {
            self.entries.insert(format!("{}.{target}", module.trim()));
        }
    }

    pub(super) fn module(&mut self, body: &[Stmt], origin: &Origin, package: bool) {
        for stmt in body {
            match stmt {
                // Plugin systems find implementations by the name of the hook specification.
                Stmt::FunctionDef(f) if decorated(&f.decorator_list, "hookspec") => {
                    self.literal(&f.name);
                }
                Stmt::ImportFrom(i) if i.names.iter().any(|alias| alias.name.as_str() == "*") => {
                    let mut path: Vec<_> = origin.name.split('.').map(str::to_owned).collect();
                    if package {
                        path.push("__init__".into());
                    }
                    if let Some(module) =
                        resolve_imported_module_path(i.level, i.module.as_deref(), Some(&path))
                    {
                        self.literal(&module);
                    }
                }
                _ => {}
            }
        }
        if package {
            self.packages.insert(origin.name.clone());
        }
        if origin.name.rsplit('.').next() == Some("__main__") || body.iter().any(main_guard) {
            self.launchers.insert(origin.name.clone());
        }
    }

    pub(super) fn literal(&mut self, name: &str) {
        if name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | ':')) {
            self.literals.insert(name.replace(':', "."));
        }
    }

    pub(super) fn exposed(&self, module: &str, name: &str) -> bool {
        // A bare method name can come from getattr. A qualified name must include its class.
        self.literals.contains(name)
            || name.rsplit_once('.').is_some_and(|(_, method)| self.literals.contains(method))
            || self.target(module, name)
    }

    pub(super) fn target(&self, module: &str, name: &str) -> bool {
        let key = format!("{module}.{name}");
        self.literals.contains(module) || self.literals.contains(&key)
    }

    pub(super) fn declared(&self, module: &str, key: &str) -> bool {
        self.entries.contains(key) || self.plugins.contains(module)
    }

    fn eligible(&self, model: &Model, mut candidates: BTreeSet<ItemId>) -> BTreeSet<ItemId> {
        let entry = |id| self.entries.contains(&model.qualified(id));
        let roots = model
            .items
            .iter()
            .enumerate()
            .filter(|(n, item)| item.parent.is_none() && entry(ItemId::new(*n)))
            .map(|(_, item)| model.tree.display(item.owner))
            .chain(self.launchers.iter().cloned());
        let packages: HashSet<_> = roots.map(|module| self.package(&module).to_owned()).collect();
        candidates.retain(|&id| {
            let item = &model.items[id.index()];
            let module = model.tree.display(item.owner);
            let scope = self.package(&module);
            let launched = packages.contains(scope)
                || scope.match_indices('.').any(|(i, _)| packages.contains(&scope[..i]));
            launched && !self.exposed(&module, &item.name)
        });
        candidates
    }

    fn package<'a>(&self, module: &'a str) -> &'a str {
        if self.packages.contains(module) {
            return module;
        }
        module.rsplit_once('.').map_or("", |(parent, _)| parent)
    }
}

fn main_guard(stmt: &Stmt) -> bool {
    let Some(test) = stmt.as_if_stmt().and_then(|s| s.test.as_compare_expr()) else {
        return false;
    };
    let guard = |name: &Expr, value: &Expr| {
        name.as_name_expr().is_some_and(|n| n.id == "__name__")
            && value.as_string_literal_expr().is_some_and(|s| s.value.to_str() == "__main__")
    };
    test.ops.as_ref() == [CmpOp::Eq]
        && (guard(test.first_operand(), test.second_operand())
            || guard(test.second_operand(), test.first_operand()))
}

impl Graph<'_> {
    fn isolated(&self) -> Vec<Vec<ItemId>> {
        let mut remaining: BTreeSet<_> = self.definitions.keys().copied().collect();
        // Module code and references from outside the candidate set keep their targets live.
        let mut live = Vec::new();
        for (&id, callers) in &self.callers {
            if callers.iter().any(|c| c.is_none_or(|id| !remaining.contains(&id))) {
                live.push(id);
            }
        }
        while let Some(id) = live.pop() {
            if remaining.remove(&id) {
                live.extend(self.calls.get(&id).into_iter().flatten().copied());
            }
        }
        // In the remainder, follow both directions to report a connected group once.
        let mut groups = Vec::new();
        while let Some(root) = remaining.pop_first() {
            let mut group = vec![root];
            let mut index = 0;
            while let Some(id) = group.get(index) {
                let calls = self.calls.get(id).into_iter().flatten();
                let callers = self.callers.get(id).into_iter().flatten().flatten();
                group.extend(calls.chain(callers).copied().filter(|id| remaining.remove(id)));
                index += 1;
            }
            if group.len() > 1 {
                groups.push(group);
            }
        }
        groups
    }
}

impl Paths {
    pub(super) fn subsystems(
        &self,
        model: &Model,
        candidates: BTreeSet<ItemId>,
        tested: &HashSet<String>,
    ) -> Vec<Finding> {
        let mut graph = Graph::default();
        let mut classes = HashSet::new();
        for id in self.application.eligible(model, candidates) {
            let item = &model.items[id.index()];
            graph.definitions.insert(id, &self.definitions[&id]);
            if item.kind == ItemKind::Type {
                classes.insert(id);
            }
        }
        graph.connect(model, &classes);
        graph
            .isolated()
            .into_iter()
            .filter_map(|mut group| {
                let private = |id: ItemId| model.items[id.index()].name.starts_with('_');
                group.sort_by_key(|&id| (private(id), model.qualified(id)));
                (!private(group[0])).then(|| graph.report(model, &group, Report::Subsystem, tested))
            })
            .collect()
    }
}
