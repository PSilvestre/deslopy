//! Paths of parameters through resolved calls.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::{Signature, finding};
use crate::limits::Limit;
use crate::model::{FileId, Finding, ItemId, Model, Smell};
use ruff_text_size::TextSize;

/// Groups of at least three parameters that follow the same calls until a function uses them.
pub(super) fn clumps(
    legs: &Legs<'_>,
    model: &Model,
    signatures: &HashMap<ItemId, Signature>,
    fixed: &HashSet<ItemId>,
) -> Vec<Finding> {
    // Calls that already receive the whole group from one caller.
    let mut incoming = HashMap::new();
    for (&(caller, _), edges) in legs {
        if let [(target, _, start)] = edges[..] {
            incoming
                .entry(target.0)
                .or_insert_with(HashMap::new)
                .entry((caller, start))
                .or_insert_with(HashSet::new)
                .insert(target.1);
        }
    }
    let mut findings = Vec::new();
    for (&origin, signature) in signatures.iter().filter(|(_, s)| s.handed.len() >= 3) {
        let mut groups = BTreeMap::new();
        for (parameter, _) in &signature.handed {
            let mut hand = (origin, parameter.name.as_str());
            let mut seen = HashSet::from([origin]);
            let mut route = Vec::new();
            while let Some(next) = legs.get(&hand) {
                let [(target, site, start)] = next[..] else { break };
                if fixed.contains(&target.0) || !seen.insert(target.0) {
                    break;
                }
                hand = target;
                route.push((hand.0, site, start));
            }
            if route.len() >= 2
                && signatures[&hand.0].consumed.contains(hand.1)
                && seen.iter().any(|id| model.items[id.index()].owner != signature.module)
            {
                groups.entry(route).or_insert_with(Vec::new).push(parameter);
            }
        }
        for (route, group) in groups.into_iter().filter(|(_, group)| group.len() >= 3) {
            let earlier = incoming.get(&origin).is_some_and(|calls| {
                calls.iter().any(|((caller, _), passed)| {
                    *caller != origin
                        && !route.iter().any(|(id, ..)| id == caller)
                        && group.iter().all(|param| passed.contains(param.name.as_str()))
                })
            });
            if earlier {
                continue;
            }
            let origin = model.qualified(origin);
            let names = group.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
            let path =
                route.iter().map(|(id, ..)| model.qualified(*id)).collect::<Vec<_>>().join(" → ");
            let message = format!(
                "`{origin}` passes `{names}` together through `{path}`. The last function uses all of them"
            );
            let sites = route.into_iter().map(|(_, at, _)| at).collect();
            let mut found = finding(Smell::DataClump, &origin, signature, group[0], message, sites);
            found.key = format!("{origin}({names})");
            findings.push(found);
        }
    }
    findings
}

/// The parameters that functions only hand on, and where to.
pub(super) struct Chains<'a> {
    legs: Legs<'a>,
    forwarders: HashSet<ItemId>,
    /// How many functions in a row, from each parameter's, hand its value on
    /// without a use, forwarders not counted.
    depths: HashMap<Hand<'a>, usize>,
}

impl<'a> Chains<'a> {
    pub(super) fn new(legs: Legs<'a>, forwarders: HashSet<ItemId>) -> Self {
        Self { legs, forwarders, depths: HashMap::new() }
    }

    /// A finding for each function that starts chains of more than
    /// `pass-through-parameter.functions`, with the longest chain.
    pub(super) fn findings(
        mut self,
        model: &Model,
        signatures: &HashMap<ItemId, Signature>,
    ) -> Vec<Finding> {
        for hand in self.legs.keys().copied().collect::<Vec<_>>() {
            self.depth(hand, &mut HashSet::new());
        }
        // What a function that counts hands on starts no chain of its own.
        let landed: HashSet<Hand<'_>> = (self.legs.iter())
            .filter(|((function, _), _)| !self.forwarders.contains(function))
            .flat_map(|(_, to)| to.iter().map(|&(to, ..)| to))
            .collect();
        let mut heads: BTreeMap<ItemId, Vec<(usize, &str)>> = BTreeMap::new();
        for (&hand, &count) in &self.depths {
            let starts = !landed.contains(&hand) && !self.forwarders.contains(&hand.0);
            if starts && count >= Limit::PassThroughFunctions.get() {
                heads.entry(hand.0).or_default().push((count, hand.1));
            }
        }
        // The helpers of one module are its own: no other module's interface carries the value.
        let module = |function: &ItemId| model.items[function.index()].owner;
        let crosses = |path: &[ItemId]| path.iter().any(|f| module(f) != module(&path[0]));
        let mut findings = Vec::new();
        for (function, handed) in heads {
            let mut handed: Vec<_> = (handed.into_iter())
                .map(|(count, name)| (count, name, self.longest((function, name))))
                .filter(|(_, _, (path, _))| crosses(path))
                .collect();
            handed.sort_by_key(|&(count, name, _)| (std::cmp::Reverse(count), name));
            let Some((count, name, (path, also))) = handed.first().cloned() else { continue };
            let names: Vec<String> =
                path.iter().map(|&function| model.qualified(function)).collect();
            let signature = &signatures[&function];
            let parameter = (signature.handed.iter())
                .find(|(parameter, _)| parameter.name == name)
                .map(|(parameter, _)| parameter)
                .expect("a chain starts at a handed parameter");
            let message = format!(
                "`{}` takes `{name}` only to hand it on: {count} functions in a row pass it without a use, to `{}`",
                names[0],
                names[names.len() - 1]
            );
            let mut found =
                finding(Smell::PassThrough, &names[0], signature, parameter, message, also);
            found.notes.push(format!("the path: `{}`", names.join("` → `")));
            if handed.len() > 1 {
                let others: Vec<&str> = handed[1..].iter().map(|&(_, name, _)| name).collect();
                found.notes.push(format!("it hands on `{}` the same way", others.join("`, `")));
            }
            findings.push(found);
        }
        findings
    }

    /// The functions of the longest chain from `hand`, each once, and the calls between them.
    fn longest(&self, mut hand: Hand<'a>) -> (Vec<ItemId>, Vec<(FileId, u32)>) {
        let (mut path, mut also, mut passed) = (vec![hand.0], Vec::new(), HashSet::from([hand]));
        while let Some(next) = self.legs.get(&hand) {
            let fresh = next.iter().filter(|(to, ..)| !passed.contains(to));
            let deepest = fresh.max_by_key(|(to, ..)| self.depths.get(to).copied().unwrap_or(0));
            let Some(&(to, site, _)) = deepest else { break };
            (hand, _) = (to, passed.insert(to));
            path.push(to.0);
            also.push(site);
        }
        (path, also)
    }

    fn depth(&mut self, hand: Hand<'a>, open: &mut HashSet<Hand<'a>>) -> usize {
        if let Some(&known) = self.depths.get(&hand) {
            return known;
        }
        let Some(to) = self.legs.get(&hand).cloned() else { return 0 };
        if !open.insert(hand) {
            // A function that hands it to itself: the chain goes no further.
            return 0;
        }
        let deepest = to.iter().map(|&(next, ..)| self.depth(next, open)).max();
        open.remove(&hand);
        let own = usize::from(!self.forwarders.contains(&hand.0));
        let found = own + deepest.unwrap_or(0);
        self.depths.insert(hand, found);
        found
    }
}

/// A parameter of a function, by its name.
type Hand<'a> = (ItemId, &'a str);

/// Each parameter that a function only hands on, to the parameter it is handed to, and where.
pub(super) type Legs<'a> = HashMap<Hand<'a>, Vec<(Hand<'a>, (FileId, u32), TextSize)>>;
