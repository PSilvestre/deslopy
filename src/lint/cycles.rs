//! `module-cycle`: sibling modules that use each other in a circle, so there
//! is no order to read them in. A module uses a sibling when code written in
//! it or inside it names an item written in the sibling or inside it. What a
//! module and the modules inside it use of each other makes no circle. The
//! top-level packages of a project are siblings too: nothing keeps them in
//! order. A run on a scope reports the circles of the modules in it.
//!
//! A package in a circle can hold two layers: a module in it that the circle
//! uses, and another that uses the circle. The report names them, as moving
//! one out of the package cuts the circle.

use std::collections::{BTreeMap, BTreeSet};

use super::{Diagnostic, Lint, Tie, circle_report, counted, files_where, listed};
use crate::graph::circles;
use crate::model::{Model, NodeId, Tree};
use crate::words::agreeing;

pub(super) fn check(model: &Model) -> Vec<Diagnostic> {
    let tree = &model.tree;
    // By parent, the ties between its children.
    let mut ties: BTreeMap<NodeId, BTreeMap<(NodeId, NodeId), Tie>> = BTreeMap::new();
    let mut inner = Inner::new();
    for reference in &model.references {
        let item = &model.items[reference.item.index()];
        if let Some((parent, user, used)) = siblings(tree, reference.from, item.owner) {
            let tie = ties.entry(parent).or_default().entry((user, used)).or_default();
            tie.add(model, reference.item, reference, user);
            let within = |member: NodeId, of: NodeId| child_of(tree, member, of);
            let ends = (within(user, reference.from), within(used, item.owner));
            let (from, to) = inner.entry((user, used)).or_default();
            from.extend(ends.0);
            to.extend(ends.1);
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
                let mut diagnostic = diagnostic(model, parent, &members, &ties);
                diagnostic.notes.extend(layers(model, &members, &inner));
                diagnostics.push(diagnostic);
            }
        }
    }
    diagnostics
}

/// By tie between two sibling modules, the modules right inside the user that use, and right
/// inside the used one that are used.
type Inner = BTreeMap<(NodeId, NodeId), (BTreeSet<NodeId>, BTreeSet<NodeId>)>;

/// The child of `member` that holds `module`, unless `module` is `member`.
fn child_of(tree: &Tree, member: NodeId, module: NodeId) -> Option<NodeId> {
    tree.ancestors(module).find(|&node| tree.parent(node) == Some(member))
}

/// A note for each package among `members` that holds modules that the circle only uses, below
/// it, and modules that only use the circle, above it: the package holds two layers.
fn layers(model: &Model, members: &[NodeId], inner: &Inner) -> Vec<String> {
    let tree = &model.tree;
    let mut notes = Vec::new();
    for &member in members {
        let (mut using, mut used) = (BTreeSet::new(), BTreeSet::new());
        for ((user, target), (from, to)) in inner {
            if !(members.contains(user) && members.contains(target)) {
                continue;
            }
            if *user == member {
                using.extend(from);
            }
            if *target == member {
                used.extend(to);
            }
        }
        let below: Vec<NodeId> = used.difference(&using).copied().collect();
        let above: Vec<NodeId> = using.difference(&used).copied().collect();
        if below.is_empty() || above.is_empty() {
            continue;
        }
        let package = &tree.node(member).name;
        let names = |modules: &[NodeId]| {
            let names: Vec<String> = modules
                .iter()
                .map(|&module| format!("`{package}.{}`", tree.node(module).name))
                .collect();
            listed(&names)
        };
        let both: Vec<NodeId> = used.intersection(&using).copied().collect();
        let verb = |modules: &[NodeId], one: &str, more: &str| {
            format!("{} {}", names(modules), agreeing(modules.len(), one, more))
        };
        let both = match &both[..] {
            [] => String::new(),
            both => format!("; {} both", verb(both, "does", "do")),
        };
        notes.push(format!(
            "`{}` holds two layers: the circle uses {}, and {} the circle{both}; move one layer out of `{package}`",
            tree.display(member),
            names(&below),
            verb(&above, "uses", "use"),
        ));
    }
    notes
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
