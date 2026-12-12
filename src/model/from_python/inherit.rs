//! What a class inherits. A subclass has the attributes of its base classes:
//! an attribute that a subclass assigns again is the base's attribute, not
//! one of its own. Python keeps both in one `__dict__`. A name that a class
//! body binds to a function, `ones = staticmethod(ones)`, `t = transpose =
//! ops.transpose`, is that function.

use std::collections::{HashMap, HashSet, VecDeque};

use ruff_python_ast::{Expr, Stmt};
use ruff_text_size::Ranged;

use super::definitions::{Defined, base_class, last_name, statements};
use super::resolve::{Resolver, Sites};
use crate::model::{Item, ItemId, ItemKind, Model, NodeId};

/// By class: the project's classes it inherits from directly.
pub(super) type Bases = HashMap<ItemId, Vec<ItemId>>;

/// What the classes of the project inherit, and the functions that names
/// in their bodies stand for.
#[derive(Default)]
pub(super) struct Inherited {
    bases: Bases,
    /// Each name a class body binds to a function, and the function.
    aliases: Vec<(ItemId, ItemId)>,
}

/// Adds to `inherited` what each class that `body` defines inherits.
pub(super) fn read(
    resolver: &Resolver<'_, '_>,
    items: &[Item],
    body: &[Stmt],
    inherited: &mut Inherited,
) {
    for class in statements(body).into_iter().filter_map(Stmt::as_class_def_stmt) {
        let Some(item) = resolver.defined(class.name.start()) else { continue };
        let bases = class
            .bases()
            .iter()
            .map(base_class)
            .flat_map(|base| resolver.items(base))
            .filter(|base| items[base.index()].kind == ItemKind::Type)
            .collect();
        inherited.bases.insert(item, bases);
        for (names, value) in class.body.iter().filter_map(bound) {
            let Some(function) = resolver.function_of(value) else { continue };
            for name in names {
                if let Some(alias) = resolver.defined(name.start())
                    && alias != function
                {
                    inherited.aliases.push((alias, function));
                }
            }
        }
    }
}

/// Merges each attribute into the attribute of the same name of its nearest
/// base class that has one, and each alias into its function. Gives every
/// item its new id, and returns the bases.
pub(super) fn merge(
    items: &mut Vec<Item>,
    sites: &mut Sites,
    functions: &mut HashMap<ItemId, Defined>,
    inherited: Inherited,
) -> Bases {
    let Inherited { bases, aliases } = inherited;
    let fields: HashMap<(ItemId, &str), usize> = (items.iter().enumerate())
        .filter(|(_, item)| item.kind == ItemKind::Field)
        .filter_map(|(index, item)| Some(((item.parent?, bare(&item.name)), index)))
        .collect();
    // Each item's representative: the attribute of the farthest base it merges into.
    let mut root: Vec<usize> = (0..items.len()).collect();
    for (&(class, field), &index) in &fields {
        if let Some(&inherited) = nearest(&bases, class, |base| fields.get(&(base, field))) {
            join(&mut root, index, inherited);
        }
    }
    for (alias, function) in aliases {
        join(&mut root, alias.index(), function.index());
    }
    let mut new = vec![ItemId::new(0); items.len()];
    for (index, item) in std::mem::take(items).into_iter().enumerate() {
        if find(&mut root, index) == index {
            new[index] = ItemId::new(items.len());
            items.push(item);
        }
    }
    for index in 0..new.len() {
        new[index] = new[find(&mut root, index)];
    }
    let id = |item: ItemId| new[item.index()];
    for item in items.iter_mut() {
        item.parent = item.parent.map(id);
    }
    for item in sites.values_mut() {
        *item = id(*item);
    }
    *functions = functions.drain().map(|(function, defined)| (id(function), defined)).collect();
    bases.into_iter().map(|(class, of)| (id(class), of.into_iter().map(id).collect())).collect()
}

/// The names that a statement of a class body binds, and what it binds
/// them to, unwrapped from `staticmethod` or `classmethod`.
fn bound(stmt: &Stmt) -> Option<(Vec<&Expr>, &Expr)> {
    let assign = stmt.as_assign_stmt()?;
    let names = assign.targets.iter().filter(|target| target.is_name_expr()).collect();
    let value = match &*assign.value {
        Expr::Call(call)
            if matches!(last_name(&call.func), Some("staticmethod" | "classmethod")) =>
        {
            let [function] = &call.arguments.args[..] else { return None };
            function
        }
        value => value,
    };
    Some((names, value))
}

/// The methods that override a method of a base class, by module and by how
/// it writes them, `Timer.on_step_start`: a base class of the project
/// defines a method of the name, or `@override` marks it.
pub(super) fn overriding(model: &Model) -> HashSet<(NodeId, String)> {
    let methods = || model.items.iter().filter(|item| item.kind == ItemKind::Function);
    let defined: HashSet<(ItemId, &str)> =
        methods().filter_map(|item| Some((item.parent?, bare(&item.name)))).collect();
    let overrides = |item: &Item| {
        let bases = item.parent.map_or_else(Vec::new, |class| reached(&model.bases, class));
        item.protocol || bases.into_iter().any(|base| defined.contains(&(base, bare(&item.name))))
    };
    methods().filter(|item| overrides(item)).map(|item| (item.owner, item.name.clone())).collect()
}

/// The name of a member in its class: `CODING` for `HolderKind.CODING`.
pub(super) fn bare(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// By class: the project's classes that inherit from it directly.
pub(super) fn below(bases: &Bases) -> Bases {
    let mut below: Bases = HashMap::new();
    for (&class, of) in bases {
        for &base in of {
            below.entry(base).or_default().push(class);
        }
    }
    for children in below.values_mut() {
        children.sort_unstable();
        children.dedup();
    }
    below
}

/// The classes that `next` leads to from `class`, each once, nearest first:
/// those below it when `next` is [`below`], those above it when `next` is the bases.
pub(super) fn reached(next: &Bases, class: ItemId) -> Vec<ItemId> {
    let mut seen = HashSet::from([class]);
    let mut work = VecDeque::from([class]);
    let mut found = Vec::new();
    while let Some(at) = work.pop_front() {
        for &other in next.get(&at).into_iter().flatten() {
            if seen.insert(other) {
                found.push(other);
                work.push_back(other);
            }
        }
    }
    found
}

/// The first of `found` for the base classes of `class`, nearest first.
pub(super) fn nearest<T>(
    bases: &Bases,
    class: ItemId,
    found: impl Fn(ItemId) -> Option<T>,
) -> Option<T> {
    reached(bases, class).into_iter().find_map(found)
}

/// Joins the set of `from` to the set of `to`.
fn join(root: &mut [usize], from: usize, to: usize) {
    let (from, to) = (find(root, from), find(root, to));
    root[from] = to;
}

/// The representative of the set of `at`.
fn find(root: &mut [usize], mut at: usize) -> usize {
    while root[at] != at {
        root[at] = root[root[at]];
        at = root[at];
    }
    at
}
