//! `module-cycle`: sibling modules that use each other in a circle, so there
//! is no order to read them in. A module uses a sibling when code written in
//! it or inside it names an item written in the sibling or inside it. What a
//! module and the modules inside it use of each other makes no circle. The
//! top-level packages of a project are siblings too: nothing keeps them in
//! order. A run on a scope reports the circles of the modules in it.

use std::collections::BTreeMap;

use super::{Diagnostic, Lint, Tie, circle_report, counted, files_where, listed};
use crate::graph::circles;
use crate::model::{Model, NodeId, Tree};

pub(super) fn check(model: &Model) -> Vec<Diagnostic> {
    let tree = &model.tree;
    // By parent, the ties between its children.
    let mut ties: BTreeMap<NodeId, BTreeMap<(NodeId, NodeId), Tie>> = BTreeMap::new();
    for reference in &model.references {
        let item = &model.items[reference.item.index()];
        if let Some((parent, user, used)) = siblings(tree, reference.from, item.owner) {
            let tie = ties.entry(parent).or_default().entry((user, used)).or_default();
            tie.add(model, reference.item, reference, user);
        }
    }
    let mut diagnostics = Vec::new();
    for (parent, ties) in ties {
        let mut children: Vec<NodeId> = ties.keys().flat_map(|&(a, b)| [a, b]).collect();
        children.sort();
        children.dedup();
        let place = |child: NodeId| children.binary_search(&child).expect("a tied child");
        let mut uses = vec![Vec::new(); children.len()];
        for &(user, used) in ties.keys() {
            uses[place(user)].push(place(used));
        }
        for circle in circles(&uses) {
            let members: Vec<NodeId> = circle.into_iter().map(|at| children[at]).collect();
            if model.in_scope(parent) {
                diagnostics.push(diagnostic(model, parent, &members, &ties));
            }
        }
    }
    diagnostics
}

/// The module that holds both `a` and `b`, and its children that hold each,
/// unless one of the two holds the other.
fn siblings(tree: &Tree, a: NodeId, b: NodeId) -> Option<(NodeId, NodeId, NodeId)> {
    let parent = tree.common_ancestor(a, b);
    if parent == a || parent == b {
        return None;
    }
    let child = |of: NodeId| tree.ancestors(of).find(|&node| tree.parent(node) == Some(parent));
    Some((parent, child(a)?, child(b)?))
}

fn diagnostic(
    model: &Model,
    parent: NodeId,
    members: &[NodeId],
    ties: &BTreeMap<(NodeId, NodeId), Tie>,
) -> Diagnostic {
    let tree = &model.tree;
    let name = |module: NodeId| tree.node(module).name.clone();
    let mut names: Vec<String> = members.iter().map(|&member| name(member)).collect();
    names.sort();
    let mut keys: Vec<String> = members.iter().map(|&m| tree.display(m)).collect();
    keys.sort();
    let inside = ties
        .iter()
        .filter(|((user, used), _)| members.contains(user) && members.contains(used))
        .map(|(&(user, used), tie)| ((name(user), name(used)), tie))
        .collect();
    let (location, ties, picture) = circle_report(model, "uses", "module", members.len(), inside);
    let mut notes = vec![format!("members: {}", listed(&names))];
    notes.extend(ties);
    Diagnostic {
        lint: Lint::ModuleCycle,
        key: keys.join(","),
        message: format!(
            "{} in `{}` use each other in a circle",
            counted(members.len(), "module"),
            tree.display(parent)
        ),
        location,
        notes,
        picture,
        size: members.len(),
        files: files_where(model, |file| members.iter().any(|&m| tree.is_within(file.module, m))),
        weight: 0,
    }
}
