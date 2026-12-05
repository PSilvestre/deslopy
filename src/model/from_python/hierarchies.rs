//! `parallel-hierarchy`: two classes of the project whose subclasses come in
//! pairs, one in each for each kind: `JsonReader` and `JsonWriter`,
//! `CsvReader` and `CsvWriter`. Each new kind then needs a class in each
//! hierarchy. A subclass's kind is its name, less the last word that most
//! classes of its hierarchy end with: `Json`, less `Reader`. Two classes are
//! parallel when neither is below the other, and the classes below them
//! share at least three kinds, and most kinds of each. Of two such that are
//! above and below each other, the one that shares more kinds is reported,
//! or the lower one if they share the same.
//!
//! A pair whose classes' code names the other class is bridged already: a
//! factory, `from_config(config: plan.Snapshot)`, builds one from the other.
//! It does not count.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::inherit::{bare, below, reached};
use super::interfaces::Class;
use crate::limits::Limit;
use crate::model::{Finding, ItemId, Model, Smell};

/// A kind, and the class of it in each of two hierarchies.
type Pair<'m> = (&'m str, ItemId, ItemId);

/// A finding for each two of `classes` whose subclasses come in pairs.
pub(super) fn find(classes: &[Class], model: &Model) -> Vec<Finding> {
    let written: HashMap<ItemId, &Class> =
        classes.iter().map(|class| (class.item, class)).collect();
    let below = below(&model.bases);
    let mut bases: Vec<ItemId> = written.keys().copied().collect();
    bases.sort();
    // By class, the classes below it, by kind.
    let kinds: Vec<(ItemId, BTreeMap<&str, ItemId>)> = (bases.into_iter())
        .map(|base| (base, by_kind(model, reached(&below, base))))
        .filter(|(_, of)| of.len() >= Limit::ParallelPairs.get())
        .collect();
    // Each class, and a class that its code names.
    let knows: HashSet<(ItemId, ItemId)> = (model.references.iter())
        .filter_map(|reference| {
            let holder = reference.holder?;
            let class = model.items[holder.index()].parent.unwrap_or(holder);
            Some((class, reference.item))
        })
        .collect();
    let bridged = |one, other| knows.contains(&(one, other)) || knows.contains(&(other, one));
    let mut parallel: BTreeMap<(ItemId, ItemId), Vec<Pair>> = BTreeMap::new();
    for (at, (first, of_first)) in kinds.iter().enumerate() {
        for (second, of_second) in &kinds[at + 1..] {
            let pairs: Vec<Pair> = (of_first.iter())
                .filter_map(|(&kind, &one)| {
                    let &other = of_second.get(kind)?;
                    (one != other && !bridged(one, other)).then_some((kind, one, other))
                })
                .collect();
            let related = reached(&below, *first).contains(second)
                || reached(&below, *second).contains(first);
            let most = |of: &BTreeMap<&str, ItemId>| pairs.len() * 2 > of.len();
            let enough = pairs.len() >= Limit::ParallelPairs.get();
            if !related && enough && most(of_first) && most(of_second) {
                parallel.insert((*first, *second), pairs);
            }
        }
    }
    let up = |class: ItemId| -> BTreeSet<ItemId> {
        std::iter::once(class).chain(reached(&model.bases, class)).collect()
    };
    // Whether `upper` is above `lower`, or the same, on both sides.
    let over = |upper: (ItemId, ItemId), lower: (ItemId, ItemId)| {
        let (first, second) = (up(lower.0), up(lower.1));
        (first.contains(&upper.0) && second.contains(&upper.1))
            || (first.contains(&upper.1) && second.contains(&upper.0))
    };
    let reported = |&bases: &(ItemId, ItemId), pairs: &[Pair]| {
        let kinds = kinds_of(pairs);
        !parallel.iter().any(|(&other, more)| {
            let more = kinds_of(more);
            other != bases
                && ((over(other, bases) && more.is_superset(&kinds) && more.len() > kinds.len())
                    || (over(bases, other) && more == kinds))
        })
    };
    (parallel.iter())
        .filter(|(bases, pairs)| reported(bases, pairs))
        .map(|(&(first, second), pairs)| finding([first, second], pairs, &written, model))
        .collect()
}

/// The kinds of `pairs`.
fn kinds_of<'m>(pairs: &[Pair<'m>]) -> BTreeSet<&'m str> {
    pairs.iter().map(|(kind, ..)| *kind).collect()
}

/// `classes` by kind: by name, less the last word that most of them end
/// with. The first class of a kind stands for it.
fn by_kind(model: &Model, mut classes: Vec<ItemId>) -> BTreeMap<&str, ItemId> {
    classes.sort();
    let names: Vec<(&str, ItemId)> =
        classes.iter().map(|&class| (bare(&model.items[class.index()].name), class)).collect();
    let mut ends: BTreeMap<&str, usize> = BTreeMap::new();
    for (name, _) in &names {
        *ends.entry(last_word(name)).or_default() += 1;
    }
    let role = ends.into_iter().filter(|&(_, count)| count * 2 > names.len()).map(|(end, _)| end);
    let role = role.max_by_key(|end| end.len()).unwrap_or_default();
    let mut kinds = BTreeMap::new();
    for (name, class) in names {
        let kind = name.strip_suffix(role).filter(|kind| !kind.is_empty()).unwrap_or(name);
        kinds.entry(kind).or_insert(class);
    }
    kinds
}

/// The last word of a class's name: `Reader` for `JsonReader` and
/// `HTTPReader`, and the whole name if it has one word.
fn last_word(name: &str) -> &str {
    let chars: Vec<(usize, char)> = name.char_indices().collect();
    let starts_word = |at: usize| {
        let (letter, before) = (chars[at].1, chars[at - 1].1);
        let after = chars.get(at + 1).map(|&(_, after)| after);
        letter.is_uppercase()
            && (before.is_lowercase()
                || before.is_ascii_digit()
                || (before.is_uppercase() && after.is_some_and(char::is_lowercase)))
    };
    (1..chars.len()).rev().find(|&at| starts_word(at)).map_or(name, |at| &name[chars[at].0..])
}

/// The finding of the classes `bases`, whose subclasses come in `pairs`.
fn finding(
    bases: [ItemId; 2],
    pairs: &[Pair],
    written: &HashMap<ItemId, &Class>,
    model: &Model,
) -> Finding {
    let [first, second] = bases.map(|base| model.qualified(base));
    let shown = Limit::HeldInMind.get();
    let mut kinds: Vec<String> =
        pairs.iter().take(shown).map(|(kind, ..)| format!("`{kind}`")).collect();
    if pairs.len() > shown {
        kinds.push(format!("+{} more", pairs.len() - shown));
    }
    let class = written[&bases[0]];
    let subclasses = pairs.iter().flat_map(|&(_, one, other)| [one, other]);
    let others = std::iter::once(bases[1]).chain(subclasses);
    Finding {
        smell: Smell::ParallelHierarchy,
        key: format!("{first},{second}"),
        message: format!(
            "The subclasses of `{first}` and `{second}` come in pairs: {} kinds have a class in each, {}",
            pairs.len(),
            kinds.join(", ")
        ),
        module: model.items[bases[0].index()].owner,
        at: class.at,
        quote: class.quote.clone(),
        also: others.filter_map(|item| written.get(&item)).map(|class| class.at).collect(),
        notes: Vec::new(),
        kinds: Vec::new(),
    }
}
