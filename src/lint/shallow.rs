//! `shallow-module`: a top-level package, or a package with submodules, that
//! shows more functions than a reader holds in mind, at least as many as it
//! hides, and a list that long: more things, or more functions of one thing.
//! A reader learns an interface one list at a time, the things it shows and
//! then the functions of one thing, so a few small classes pass where one
//! wide class does not. A thing's functions are its methods and the module's
//! functions that use it; one that uses none of the module's classes is a
//! thing of its own. It counts its working functions: those that are not
//! wrappers and implement no protocol, each at its thing's home, so a method
//! at its class's. It shows those that code outside it uses, through
//! wrappers; code is outside by its function's home, or by its module where
//! no function holds it. It shows a thing when it shows one of its
//! functions.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::{Diagnostic, Lint, Picture, counted, files_where, listed, module_location};
use crate::graph::{Graph, ThingId};
use crate::limits::Limit;
use crate::model::{ItemId, ItemKind, Model, NodeId, NodeKind, Tree};

pub(super) fn check(model: &Model, graph: &Graph) -> Vec<Diagnostic> {
    let tree = &model.tree;
    let judged = judged(tree);
    let (total, shown) = counted_functions(model, graph, &judged);
    let known = types_known(model, graph);
    let mut diagnostics = Vec::new();
    for module in judged {
        let total = total.get(&module).copied().unwrap_or(0);
        let Some(shown) = shown.get(&module) else {
            continue;
        };
        let hidden = total.saturating_sub(shown.len());
        let (notes, long) = too_long(&lists(model, graph, &known, module, shown));
        let shallow = shown.len() > Limit::HeldInMind.get()
            && !notes.is_empty()
            && hidden <= shown.len() * Limit::BreakEven.get();
        if shallow && model.in_scope(module) {
            let name = tree.display(module);
            diagnostics.push(Diagnostic {
                lint: Lint::ShallowModule,
                key: name.clone(),
                message: format!(
                    "`{name}` is shallow: it shows {} of its {}",
                    shown.len(),
                    counted(total, "function")
                ),
                location: module_location(model, module),
                notes,
                picture: Picture::Lists { shown: shown.len(), hidden, lists: long },
                size: shown.len(),
                files: files_where(model, |file| within(tree, file.module, module)),
                weight: 0,
            });
        }
    }
    diagnostics
}

/// By each `judged` module, how many working functions it has, and those it shows.
fn counted_functions(
    model: &Model,
    graph: &Graph,
    judged: &BTreeSet<NodeId>,
) -> (HashMap<NodeId, usize>, HashMap<NodeId, BTreeSet<ItemId>>) {
    let tree = &model.tree;
    let home = |item: ItemId| graph.things[graph.thing_of[item.index()].index()].home;
    let working = |item: ItemId| {
        let function = &model.items[item.index()];
        function.kind == ItemKind::Function
            && !function.protocol
            && !model.wrappers.contains_key(&item)
    };
    let mut total: HashMap<NodeId, usize> = HashMap::new();
    for index in 0..model.items.len() {
        let item = ItemId::new(index);
        if working(item) {
            for module in modules_around(tree, home(item)).filter(|m| judged.contains(m)) {
                *total.entry(module).or_default() += 1;
            }
        }
    }
    let mut shown: HashMap<NodeId, BTreeSet<ItemId>> = HashMap::new();
    for usage in &graph.uses {
        if !working(usage.item) {
            continue;
        }
        let at = home(usage.item);
        let reference = &model.references[usage.reference];
        let user = usage.user.map_or(reference.from, |user| graph.things[user.index()].home);
        for module in modules_around(tree, at) {
            if within(tree, user, module) {
                break;
            }
            if judged.contains(&module) {
                shown.entry(module).or_default().insert(usage.item);
            }
        }
    }
    (total, shown)
}

/// The types each free function knows: those whose items its code uses.
fn types_known(model: &Model, graph: &Graph) -> HashMap<ThingId, BTreeSet<ThingId>> {
    let kind = |thing: ThingId| model.items[graph.things[thing.index()].item.index()].kind;
    let mut known: HashMap<ThingId, BTreeSet<ThingId>> = HashMap::new();
    for usage in &graph.uses {
        let used = graph.thing_of[usage.item.index()];
        if let Some(user) = usage.user
            && kind(user) == ItemKind::Function
            && kind(used) == ItemKind::Type
        {
            known.entry(user).or_default().insert(used);
        }
    }
    known
}

/// The lists a reader learns what `module` shows by, one at a time: each
/// thing it shows, by name, with the names of its functions there, widest
/// first. A method is on its type's list, and a free function on the list
/// of each type of `module` it knows, or on its own if it knows none.
fn lists(
    model: &Model,
    graph: &Graph,
    known: &HashMap<ThingId, BTreeSet<ThingId>>,
    module: NodeId,
    shown: &BTreeSet<ItemId>,
) -> Vec<(String, Vec<String>)> {
    let name = |item: ItemId| model.items[item.index()].name.clone();
    let of_module = |ty: &ThingId| within(&model.tree, graph.things[ty.index()].home, module);
    let mut lists: BTreeMap<ThingId, Vec<String>> = BTreeMap::new();
    for &function in shown {
        let thing = graph.thing_of[function.index()];
        let mut on = vec![thing];
        if graph.things[thing.index()].item == function {
            let types = known.get(&thing).into_iter().flatten();
            let types: Vec<ThingId> = types.filter(|ty| of_module(ty)).copied().collect();
            if !types.is_empty() {
                on = types;
            }
        }
        for list in on {
            lists.entry(list).or_default().push(name(function));
        }
    }
    let mut lists: Vec<(String, Vec<String>)> = lists
        .into_iter()
        .map(|(thing, mut functions)| {
            functions.sort();
            (name(graph.things[thing.index()].item), functions)
        })
        .collect();
    lists.sort();
    lists.sort_by_key(|(_, functions)| Reverse(functions.len()));
    lists
}

/// A note for each of `lists` longer than a reader holds in mind, the list
/// of things first, then each thing's functions; and each such list's name
/// and length, `things` for the list of things.
fn too_long(lists: &[(String, Vec<String>)]) -> (Vec<String>, Vec<(String, usize)>) {
    let (mut notes, mut long) = (Vec::new(), Vec::new());
    if lists.len() > Limit::HeldInMind.get() {
        let names: Vec<String> = lists.iter().map(|(thing, _)| thing.clone()).collect();
        let count = counted(lists.len(), "thing");
        notes.push(format!("shows {count}: {}", listed(&names)));
        long.push(("things".to_owned(), lists.len()));
    }
    for (thing, functions) in lists {
        if functions.len() > Limit::HeldInMind.get() {
            let count = counted(functions.len(), "function");
            notes.push(format!("`{thing}` shows {count}: {}", listed(functions)));
            long.push((thing.clone(), functions.len()));
        }
    }
    (notes, long)
}

/// Every top-level package, and every non-test package with submodules.
fn judged(tree: &Tree) -> BTreeSet<NodeId> {
    let mut parents = BTreeSet::new();
    for id in tree.ids() {
        if let Some(parent) = tree.parent(id).filter(|_| !tree.is_test(id)) {
            parents.insert(parent);
        }
    }
    tree.ids()
        .filter(|&id| {
            !tree.is_test(id)
                && match tree.node(id).kind {
                    NodeKind::Package => true,
                    NodeKind::Module => parents.contains(&id),
                    NodeKind::Workspace => false,
                }
        })
        .collect()
}

/// `node`, then the modules around it, up to its top-level package.
fn modules_around(tree: &Tree, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    let package = tree.package_of(node);
    tree.ancestors(node).take_while(move |&a| {
        tree.package_of(a) == package && tree.node(a).kind != NodeKind::Workspace
    })
}

/// Whether `node` is in `module`'s subtree, in the same top-level package.
fn within(tree: &Tree, node: NodeId, module: NodeId) -> bool {
    tree.is_within(node, module) && tree.package_of(node) == tree.package_of(module)
}
