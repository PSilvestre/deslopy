//! A permission applies across every field of a record. Count its users once.
use super::Record;
use crate::model::{Checks, Finding, ItemId, Model, Smell};
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Default)]
pub(super) struct Review {
    enabled: Checks,
    pending: BTreeSet<(usize, Smell, ItemId)>,
    blocked: HashSet<usize>,
    suggestions: Vec<(usize, Finding)>,
}

impl Review {
    pub(super) fn new(checks: &Checks) -> Self {
        Self { enabled: checks.clone(), ..Self::default() }
    }

    fn enabled(&self, rule: Smell) -> bool {
        self.enabled.contains(&rule)
    }

    pub(super) fn permit(&mut self, index: usize, rule: Smell, allowed: &HashSet<ItemId>) {
        if self.enabled(Smell::UnusedPermission) {
            self.pending.extend(allowed.iter().map(|&id| (index, rule, id)));
        }
    }

    pub(super) fn used(&mut self, index: usize, rule: Smell, id: ItemId) {
        self.pending.remove(&(index, rule, id));
    }

    pub(super) fn block(&mut self, index: usize) {
        self.blocked.insert(index);
    }

    pub(super) fn suggest(&mut self, index: usize, finding: Finding) {
        self.suggestions.push((index, finding));
    }

    pub(super) fn finish(self, records: &[Record], model: &Model) -> Vec<Finding> {
        if !model.complete || model.scope.is_some() || records.is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        if self.enabled(Smell::StaleDependent) {
            hits.extend(stale(records, model));
        }
        for (index, rule, id) in self.pending {
            let role = match rule {
                Smell::InvariantWrite => "writers",
                Smell::InvariantRead => "readers",
                Smell::InvariantConstruction => "constructors",
                _ => continue,
            };
            let name = model.qualified(id);
            hits.push(records[index].issue(
                Smell::UnusedPermission,
                &format!("{role} {name}"),
                &format!("no use of the `{role}` permission for `{name}`"),
            ));
        }
        hits.extend(
            self.suggestions
                .into_iter()
                .filter_map(|(index, hit)| (!self.blocked.contains(&index)).then_some(hit)),
        );
        hits
    }
}

fn stale(records: &[Record], model: &Model) -> Vec<Finding> {
    let mut hits = Vec::new();
    let mut users = HashMap::<ItemId, Vec<ItemId>>::new();
    for reference in &model.references {
        if let Some(caller) = reference.holder {
            users.entry(reference.item).or_default().push(caller);
        }
    }
    for record in records.iter().filter(|r| !r.dependents.is_empty() && !r.subjects.is_empty()) {
        let mut reached = record.subjects.clone();
        let mut todo: Vec<_> = reached.iter().copied().collect();
        while let Some(item) = todo.pop() {
            for &id in users.get(&item).into_iter().flatten() {
                if reached.insert(id) {
                    todo.push(id);
                }
            }
        }
        let owners: Vec<_> =
            reached.iter().filter_map(|id| model.items[id.index()].parent).collect();
        reached.extend(owners);
        for &id in record.dependents.difference(&reached) {
            let name = model.qualified(id);
            hits.push(record.issue(
                Smell::StaleDependent,
                &name,
                &format!("no reference path from `{name}` to the protected symbols"),
            ));
        }
    }
    hits
}
