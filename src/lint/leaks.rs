//! `field-leak`: code that works on an attribute of a class it is not part
//! of. A class that keeps at least one of its attributes to itself guards
//! those that a method of its own uses, a method that works on an instance,
//! not a wrapper or a constructor. Each guarded attribute that an outsider
//! writes, or uses while its value can change, directly or through a getter
//! or setter, is known outside it. An attribute that only construction sets
//! and no method uses, a collaborator that a context object hands out, is
//! the class's interface. A run on a scope reports the classes in it, and
//! names the sites in it first. Reading an immutable
//! value is no leak, with or without a getter: a number, text, `None`, a
//! function, an instance of a value class, a tuple of these, or a copy.
//! Whoever reads a value depends on what it is, not on how the class keeps
//! it. Neither is calling a method that passes the call on to an attribute,
//! whose callers never see the attribute. Its insiders are its own body and
//! methods, its subclasses, and the things in its tangle. A leading
//! underscore plays no part.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::{Diagnostic, Lint, Location, Picture, clickable, counted, files_where, listed};
use crate::graph::{Graph, ThingId, Use};
use crate::limits::Limit;
use crate::model::{ItemId, ItemKind, Model, NodeId};

pub(super) fn check(model: &Model, graph: &Graph) -> Vec<Diagnostic> {
    let mut fields: BTreeMap<ThingId, Vec<ItemId>> = BTreeMap::new();
    for (index, item) in model.items.iter().enumerate() {
        if item.kind == ItemKind::Field {
            fields.entry(graph.thing_of[index]).or_default().push(ItemId::new(index));
        }
    }
    let (outside, guarded) = outside_and_guarded(model, graph);
    let mut diagnostics = Vec::new();
    for (thing, fields) in fields {
        if fields.iter().all(|field| outside.contains_key(field)) {
            continue;
        }
        for &field in fields.iter().filter(|field| guarded.contains(field)) {
            let uses: Vec<&Use> = outside
                .get(&field)
                .into_iter()
                .flatten()
                .copied()
                .filter(|usage| !usage.copies)
                .collect();
            if !uses.is_empty() && model.in_scope(graph.things[thing.index()].home) {
                let others = others(model, field, &fields, &outside);
                diagnostics.push(diagnostic(model, graph, thing, field, &uses, others));
            }
        }
    }
    diagnostics
}

/// The uses of each attribute by outsiders, and the attributes that the
/// working methods of their own class use.
fn outside_and_guarded<'g>(
    model: &Model,
    graph: &'g Graph,
) -> (HashMap<ItemId, Vec<&'g Use>>, HashSet<ItemId>) {
    let mut outside: HashMap<ItemId, Vec<&Use>> = HashMap::new();
    let mut guarded: HashSet<ItemId> = HashSet::new();
    for usage in &graph.uses {
        if model.items[usage.item.index()].kind != ItemKind::Field {
            continue;
        }
        let owner = graph.thing_of[usage.item.index()];
        let tangle = graph.tangle_of[owner.index()];
        let insider = usage.user.is_some_and(|user| {
            user == owner
                || (tangle.is_some() && graph.tangle_of[user.index()] == tangle)
                || inherits(
                    model,
                    graph.things[user.index()].item,
                    graph.things[owner.index()].item,
                )
        });
        if !insider {
            outside.entry(usage.item).or_default().push(usage);
        } else if usage.user == Some(owner) && works(model, usage) {
            guarded.insert(usage.item);
        }
    }
    (outside, guarded)
}

/// Whether `class` is `base` or a subclass of it, through the project's classes.
fn inherits(model: &Model, class: ItemId, base: ItemId) -> bool {
    let mut seen = HashSet::new();
    let mut work = vec![class];
    while let Some(at) = work.pop() {
        if at == base {
            return true;
        }
        if seen.insert(at) {
            work.extend(model.bases.get(&at).into_iter().flatten());
        }
    }
    false
}

/// Whether `usage` is by a method that works on an instance, and so on its
/// class's attributes.
fn works(model: &Model, usage: &Use) -> bool {
    model.references[usage.reference]
        .holder
        .map(|holder| &model.items[holder.index()])
        .is_some_and(|holder| holder.kind == ItemKind::Function && holder.takes_self)
}

/// What a picture of a leak of `field` says of the other `fields` of its
/// type: those that are known outside too, and those it keeps.
fn others(
    model: &Model,
    field: ItemId,
    fields: &[ItemId],
    outside: &HashMap<ItemId, Vec<&Use>>,
) -> Vec<String> {
    let (mut known, mut kept) = (Vec::new(), Vec::new());
    for &other in fields.iter().filter(|&&other| other != field) {
        match outside.get(&other) {
            None => kept.push(bare_name(model, other)),
            Some(uses) if uses.iter().any(|usage| !usage.copies) => {
                known.push(bare_name(model, other));
            }
            Some(_) => {}
        }
    }
    let mut others = Vec::new();
    if !known.is_empty() {
        others.push(format!("also known outside: {}", listed(&known)));
    }
    if !kept.is_empty() {
        others.push(format!("kept: {}", listed(&kept)));
    }
    others
}

/// `items` for `RunQueue.items`.
fn bare_name(model: &Model, field: ItemId) -> String {
    let name = &model.items[field.index()].name;
    name.rsplit('.').next().unwrap_or(name).to_owned()
}

fn diagnostic(
    model: &Model,
    graph: &Graph,
    thing: ThingId,
    field: ItemId,
    uses: &[&Use],
    others: Vec<String>,
) -> Diagnostic {
    let tree = &model.tree;
    // By whether it is outside the scope, and where: each site, and its user.
    let mut sites: BTreeMap<(bool, Location), String> = BTreeMap::new();
    let home = graph.things[thing.index()].home;
    let mut files = files_where(model, |file| file.module == home);
    let mut places: BTreeMap<NodeId, BTreeSet<Location>> = BTreeMap::new();
    for usage in uses {
        let reference = &model.references[usage.reference];
        let who = match reference.holder {
            Some(holder) => model.qualified(holder),
            None => tree.display(reference.from),
        };
        let through = usage.through.map_or(String::new(), |wrapper| {
            format!(", through `{}`", model.items[wrapper.index()].name)
        });
        let at = Location {
            file: model.files[reference.file.index()].path.clone(),
            line: reference.line,
        };
        places.entry(reference.from).or_default().insert(at.clone());
        files.insert(reference.file);
        let outside = !model.in_scope(reference.from);
        sites.entry((outside, at)).or_insert(format!("`{who}`{through}"));
    }
    let owner = &graph.things[thing.index()];
    let type_name = &model.items[owner.item.index()].name;
    let field_name = &model.items[field.index()].name;
    let mut notes: Vec<String> = sites
        .iter()
        .take(Limit::HeldInMind.get())
        .map(|((_, at), user)| format!("{}: {user}", clickable(at)))
        .collect();
    if sites.len() > Limit::HeldInMind.get() {
        notes.push(format!("and {}", counted(sites.len() - Limit::HeldInMind.get(), "more place")));
    }
    let mut modules: Vec<(usize, String)> =
        places.iter().map(|(&module, places)| (places.len(), tree.display(module))).collect();
    modules.sort_by(|(a, name_a), (b, name_b)| b.cmp(a).then_with(|| name_a.cmp(name_b)));
    let module_count = modules.len();
    if module_count > Limit::HeldInMind.get() {
        let more = modules.split_off(Limit::HeldInMind.get());
        let count = more.iter().map(|(places, _)| places).sum();
        modules.push((count, format!("in {}", counted(more.len(), "more module"))));
    }
    Diagnostic {
        lint: Lint::FieldLeak,
        key: format!("{}.{field_name}", tree.display(owner.home)),
        message: format!(
            "`{field_name}` is known outside `{type_name}`: {} in {}",
            counted(sites.len(), "place"),
            counted(module_count, "module")
        ),
        location: sites.keys().next().map(|(_, at)| at.clone()),
        notes,
        picture: Picture::Spread {
            owner: format!("{}.{type_name}", tree.display(owner.home)),
            field: bare_name(model, field),
            modules,
            others,
        },
        size: sites.len(),
        files,
        weight: 0,
    }
}
