//! Who knows what. A thing is a class with everything written in it (its
//! attributes, methods and nested classes), a module's function, or a
//! module's variable. A use is a reference to an item, seen through wrappers:
//! a use of a forwarder is a use of the function at the end of its chain and
//! a read of the attributes of `self` the chain calls on, a use of an
//! accessor is a use of its attributes, and what a wrapper's own item names
//! is no one's use. A thing knows another if its code uses one of the
//! other's items; things that know each other in a circle are a tangle.

mod components;

pub(crate) use components::circles;

use crate::model::{ItemId, Model, NodeId, Read, Reference, Wrapper};

pub(crate) struct Graph {
    /// By [`ThingId`].
    pub things: Vec<Thing>,
    /// By [`ItemId`]: the thing each item is part of.
    pub thing_of: Vec<ThingId>,
    pub uses: Vec<Use>,
    /// Each set of two or more things that know each other in a circle,
    /// sorted, by [`TangleId`].
    pub tangles: Vec<Vec<ThingId>>,
    /// By [`ThingId`]: the tangle each thing is in.
    pub tangle_of: Vec<Option<TangleId>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ThingId(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct TangleId(u32);

#[derive(Debug)]
pub(crate) struct Thing {
    /// The type, function, or constant.
    pub item: ItemId,
    /// The module it is defined in, which is also its methods' home.
    pub home: NodeId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Use {
    /// The reference, by its place in the model's.
    pub reference: usize,
    /// The thing whose code holds the reference: the function, class,
    /// attribute or variable it is in, or that one's class.
    pub user: Option<ThingId>,
    /// What is used, past wrappers.
    pub item: ItemId,
    /// The wrapper the reference names, if it names one.
    pub through: Option<ItemId>,
    /// For an attribute: what the user does with its value, directly or
    /// through wrappers that hand out nothing else.
    pub read: Read,
}

impl Graph {
    pub(crate) fn new(model: &Model) -> Graph {
        let (things, thing_of) = things(model);
        let uses = uses(model, &thing_of);
        let mut edges: Vec<Vec<usize>> = vec![Vec::new(); things.len()];
        for usage in &uses {
            let known = thing_of[usage.item.index()];
            if let Some(user) = usage.user
                && user != known
            {
                edges[user.index()].push(known.index());
            }
        }
        let tangles: Vec<Vec<ThingId>> = components::circles(&edges)
            .into_iter()
            .map(|members| members.into_iter().map(ThingId::new).collect())
            .collect();
        let mut tangle_of = vec![None; things.len()];
        for (index, members) in tangles.iter().enumerate() {
            for member in members {
                tangle_of[member.index()] = Some(TangleId::new(index));
            }
        }
        Graph { things, thing_of, uses, tangles, tangle_of }
    }
}

/// Each thing, and the thing each item is part of: the item at the top of
/// its chain of parents.
fn things(model: &Model) -> (Vec<Thing>, Vec<ThingId>) {
    let mut things = Vec::new();
    let mut of_root: Vec<Option<ThingId>> = vec![None; model.items.len()];
    let thing_of = (0..model.items.len())
        .map(|index| {
            let mut root = ItemId::new(index);
            while let Some(parent) = model.items[root.index()].parent {
                root = parent;
            }
            *of_root[root.index()].get_or_insert_with(|| {
                things.push(Thing { item: root, home: model.items[root.index()].owner });
                ThingId::new(things.len() - 1)
            })
        })
        .collect();
    (things, thing_of)
}

/// The uses, seen through wrappers.
fn uses(model: &Model, thing_of: &[ThingId]) -> Vec<Use> {
    let is_wrapper = |id: ItemId| model.wrappers.contains_key(&id);
    let mut found = Vec::new();
    for (index, reference) in model.references.iter().enumerate() {
        if reference.holder.is_some_and(is_wrapper) {
            continue;
        }
        let user = reference.holder.map(|holder| thing_of[holder.index()]);
        let through = Some(reference.item).filter(|&item| is_wrapper(item));
        for (item, read) in behind(model, reference) {
            found.push(Use { reference: index, user, item, through, read });
        }
    }
    found
}

/// What `reference` uses, and what it does with each: the item it
/// names, or what is behind that if it is a wrapper. A forwarder only reads
/// the fields it calls on: its callers call the function behind it and never
/// see them. What an accessor lends is only read where it overwrites nothing
/// and the code that calls it only reads what it hands out.
fn behind(model: &Model, reference: &Reference) -> Vec<(ItemId, Read)> {
    let mut used = Vec::new();
    let mut at = reference.item;
    loop {
        match model.wrappers.get(&at) {
            Some(Wrapper::Forwarder { target, fields }) => {
                used.extend(fields.iter().map(|&field| (field, Read::Copies)));
                at = *target;
            }
            Some(Wrapper::Accessor { lent, copied, to_read }) => {
                let read = if *to_read { reference.read } else { Read::Works };
                used.extend(lent.iter().map(|&field| (field, read)));
                used.extend(copied.iter().map(|&field| (field, Read::Copies)));
                return used;
            }
            None => {
                let direct = at == reference.item;
                used.push((at, if direct { reference.read } else { Read::Works }));
                return used;
            }
        }
    }
}

impl ThingId {
    pub(crate) fn new(index: usize) -> ThingId {
        ThingId(u32::try_from(index).expect("fewer than 2^32 things"))
    }

    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

impl TangleId {
    fn new(index: usize) -> TangleId {
        TangleId(u32::try_from(index).expect("fewer than 2^32 tangles"))
    }

    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}
