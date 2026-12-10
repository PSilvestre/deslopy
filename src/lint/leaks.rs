//! `field-leak`: code that works on an attribute of a class it is not part
//! of. A class guards the attributes that a method of its own uses together
//! with one that the class keeps to itself, itself or through the methods of
//! the class that it calls: the method keeps them in step.
//! The method works on an instance: it is no wrapper or constructor. An
//! attribute that no such method uses is the class's interface, whatever
//! else the class keeps. Each guarded attribute that an outsider
//! writes, or uses while its value can change, directly or through a getter
//! or setter, is known outside it. An attribute that only construction sets
//! and no method uses, a collaborator that a context object hands out, is
//! the class's interface. A run on a scope reports the classes in it, and
//! names the sites in it first. Reading an immutable
//! value is no leak, with or without a getter: a number, text, `None`, a
//! function, an instance of a value class, a tuple of these, or a copy.
//! Nor is reading a value through a read-only type, as `Mapping`: the type
//! checker stops a write. Whoever reads a value depends on what it is, not
//! on how the class keeps it. Neither is calling a method that passes the
//! call on to an attribute, whose callers never see the attribute. Its
//! insiders are the code of the module that defines it, of each module that
//! defines a subclass of it, and the things in its tangle: a module hides
//! what it defines. A leading underscore plays no part.
//!
//! `navigation`: code outside a class that only reaches through a guarded
//! attribute, an object of a class of the project, to that object's own
//! members, `holder.part.method()`, or hands the object to a call,
//! `f(holder.part)`. What happens to the part is the part's business, as its
//! own class guards it, so it is no leak; but the code depends on how the
//! holder is put together, and it can take the part as its parameter.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::{Diagnostic, Lint, Location, Picture, clickable, counted, files_where, listed};
use crate::graph::{Graph, ThingId, Use};
use crate::limits::Limit;
use crate::model::{ItemId, ItemKind, Model, NodeId, Read};

pub(super) fn check(model: &Model, graph: &Graph) -> Vec<Diagnostic> {
    let mut fields: BTreeMap<ThingId, Vec<ItemId>> = BTreeMap::new();
    for (index, item) in model.items.iter().enumerate() {
        if item.kind == ItemKind::Field {
            fields.entry(graph.thing_of[index]).or_default().push(ItemId::new(index));
        }
    }
    let Outsiders { outside, guarded } = outsiders(model, graph);
    let mut diagnostics = Vec::new();
    for (thing, fields) in fields {
        if !model.in_scope(graph.things[thing.index()].home) {
            continue;
        }
        for &field in fields.iter().filter(|field| guarded.contains(field)) {
            let uses = |read: Read| {
                let uses = outside.get(&field).into_iter().flatten().copied();
                uses.filter(|usage| usage.read == read).collect::<Vec<&Use>>()
            };
            // Work on the attribute is the leak; a reader that only reaches through it
            // navigates.
            let (lint, uses) = match uses(Read::Works) {
                work if work.is_empty() => (Lint::Navigation, uses(Read::Navigates)),
                work => (Lint::FieldLeak, work),
            };
            if !uses.is_empty() {
                let others = others(model, field, &fields, &outside);
                diagnostics.push(diagnostic(model, graph, (lint, thing, field), &uses, others));
            }
        }
    }
    diagnostics
}

struct Outsiders<'g> {
    /// The uses of each attribute by code outside the modules of its class.
    outside: HashMap<ItemId, Vec<&'g Use>>,
    /// The attributes that a working method of their own class uses together with one that
    /// the class keeps to itself.
    guarded: HashSet<ItemId>,
}

fn outsiders<'g>(model: &Model, graph: &'g Graph) -> Outsiders<'g> {
    let family = family(model, graph);
    let mut outside: HashMap<ItemId, Vec<&Use>> = HashMap::new();
    // The attributes that code outside the class and its subclasses uses, in any module, and
    // those that each working method of the class uses.
    let mut shown = HashSet::new();
    let mut methods = Methods::default();
    for usage in &graph.uses {
        if model.items[usage.item.index()].kind == ItemKind::Function {
            methods.call(model, graph, usage);
            continue;
        }
        if model.items[usage.item.index()].kind != ItemKind::Field {
            continue;
        }
        let owner = graph.thing_of[usage.item.index()];
        let tangle = graph.tangle_of[owner.index()];
        let members = &family[&owner];
        let member = usage.user.is_some_and(|user| {
            members.contains(&user) || (tangle.is_some() && graph.tangle_of[user.index()] == tangle)
        });
        let from = model.references[usage.reference].from;
        let at_home = members.iter().any(|member| graph.things[member.index()].home == from);
        if !member {
            shown.insert(usage.item);
        }
        if !member && !at_home {
            outside.entry(usage.item).or_default().push(usage);
        } else if usage.user == Some(owner)
            && let Some(method) = working(model, usage)
        {
            methods.used.entry(method).or_default().insert(usage.item);
        }
    }
    Outsiders { outside, guarded: methods.guarded(&shown) }
}

/// What the working methods of each class use of it.
#[derive(Default)]
struct Methods {
    /// By method, the attributes of its class that it uses.
    used: HashMap<ItemId, HashSet<ItemId>>,
    /// By method, the methods of its class that it calls.
    calls: HashMap<ItemId, Vec<ItemId>>,
}

impl Methods {
    /// Notes `usage` of a function if it is a call by a working method of the same class.
    fn call(&mut self, model: &Model, graph: &Graph, usage: &Use) {
        if usage.user == Some(graph.thing_of[usage.item.index()])
            && let Some(method) = working(model, usage)
        {
            self.calls.entry(method).or_default().push(usage.item);
        }
    }

    /// The attributes that a method uses whose calls reach an attribute that is not `shown`.
    fn guarded(self, shown: &HashSet<ItemId>) -> HashSet<ItemId> {
        let mut keeping: HashSet<ItemId> = (self.used.iter())
            .filter(|(_, used)| used.iter().any(|field| !shown.contains(field)))
            .map(|(&method, _)| method)
            .collect();
        loop {
            let reaches = |(method, called): (&ItemId, &Vec<ItemId>)| {
                (!keeping.contains(method) && called.iter().any(|callee| keeping.contains(callee)))
                    .then_some(*method)
            };
            let more: Vec<ItemId> = self.calls.iter().filter_map(reaches).collect();
            if more.is_empty() {
                break;
            }
            keeping.extend(more);
        }
        let used = self.used.into_iter().filter(|(method, _)| keeping.contains(method));
        used.flat_map(|(_, fields)| fields).collect()
    }
}

/// By thing: itself and its subclasses, through the project's classes.
fn family(model: &Model, graph: &Graph) -> HashMap<ThingId, HashSet<ThingId>> {
    let mut family: HashMap<ThingId, HashSet<ThingId>> = HashMap::new();
    for (index, thing) in graph.things.iter().enumerate() {
        let mut work = vec![thing.item];
        while let Some(class) = work.pop() {
            if family.entry(graph.thing_of[class.index()]).or_default().insert(ThingId::new(index))
            {
                work.extend(model.bases.get(&class).into_iter().flatten());
            }
        }
    }
    family
}

/// The method that makes `usage`, if it works on an instance, and so on its class's attributes.
fn working(model: &Model, usage: &Use) -> Option<ItemId> {
    let holder = model.references[usage.reference].holder?;
    let item = &model.items[holder.index()];
    (item.kind == ItemKind::Function && item.takes_self).then_some(holder)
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
            Some(uses) if uses.iter().any(|usage| usage.read != Read::Copies) => {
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
    (lint, thing, field): (Lint, ThingId, ItemId),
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
    let spread =
        format!("{} in {}", counted(sites.len(), "place"), counted(module_count, "module"));
    let message = if lint == Lint::Navigation {
        notes.push("take the part as the parameter".to_owned());
        format!("code outside `{type_name}` reaches through `{field_name}`: {spread}")
    } else {
        format!("`{field_name}` is known outside `{type_name}`: {spread}")
    };
    Diagnostic {
        lint,
        key: format!("{}.{field_name}", tree.display(owner.home)),
        message,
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
