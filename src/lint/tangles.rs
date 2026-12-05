//! `tangle`: things that know each other in a circle, written in more than one
//! module, or more of them than a reader holds in mind. Where a tangle is
//! written is its members' homes and the modules of the references that tie
//! it. A run on a scope reports the tangles whose members are all in it.

use std::collections::{BTreeMap, BTreeSet};

use super::{Diagnostic, Lint, Tie, circle_report, counted, files_where, full_name, listed};
use crate::graph::{Graph, ThingId};
use crate::limits::Limit;
use crate::model::{Model, NodeId};

#[derive(Default)]
struct Written {
    modules: BTreeSet<NodeId>,
    ties: BTreeMap<(ThingId, ThingId), Tie>,
}

pub(super) fn check(model: &Model, graph: &Graph) -> Vec<Diagnostic> {
    let mut written: Vec<Written> = graph
        .tangles
        .iter()
        .map(|members| Written {
            modules: members.iter().map(|&member| graph.things[member.index()].home).collect(),
            ties: BTreeMap::new(),
        })
        .collect();
    let tangle_of = |thing: ThingId| graph.tangle_of[thing.index()];
    for usage in &graph.uses {
        let Some(user) = usage.user else { continue };
        let known = graph.thing_of[usage.item.index()];
        let Some(tangle) =
            tangle_of(user).filter(|&t| user != known && tangle_of(known) == Some(t))
        else {
            continue;
        };
        let reference = &model.references[usage.reference];
        let written = &mut written[tangle.index()];
        written.modules.insert(reference.from);
        let tie = written.ties.entry((user, known)).or_default();
        tie.add(model, usage.item, reference, reference.from);
    }
    let mut diagnostics = Vec::new();
    for (index, written) in written.into_iter().enumerate() {
        let members = &graph.tangles[index];
        let concerned =
            members.iter().all(|&member| model.in_scope(graph.things[member.index()].home));
        let modules = written.modules.len();
        if concerned && (modules > 1 || members.len() > Limit::HeldInMind.get()) {
            diagnostics.push(diagnostic(model, graph, members, &written));
        }
    }
    diagnostics
}

fn diagnostic(model: &Model, graph: &Graph, members: &[ThingId], written: &Written) -> Diagnostic {
    let mut names: Vec<String> =
        members.iter().map(|&member| full_name(model, graph, member)).collect();
    names.sort();
    let ties = written
        .ties
        .iter()
        .map(|(&(user, used), tie)| {
            let names = (full_name(model, graph, user), full_name(model, graph, used));
            (names, tie)
        })
        .collect();
    let (location, ties, picture) = circle_report(model, "knows", "thing", members.len(), ties);
    let mut notes = vec![format!("members: {}", listed(&names))];
    if written.modules.len() > 1 {
        let mut modules: Vec<String> =
            written.modules.iter().map(|&module| model.tree.display(module)).collect();
        modules.sort();
        notes.push(format!("written in: {}", listed(&modules)));
    }
    notes.extend(ties);
    let count = names.len();
    let message = match written.modules.iter().collect::<Vec<_>>()[..] {
        [only] => format!(
            "{count} things know each other in a circle, all in `{}`",
            model.tree.display(*only)
        ),
        _ => format!(
            "{count} things know each other in a circle, across {}",
            counted(written.modules.len(), "module")
        ),
    };
    let (lint, key, size) = (Lint::Tangle, names.join(","), members.len());
    let files = files_where(model, |file| written.modules.contains(&file.module));
    Diagnostic { lint, key, message, location, notes, picture, size, files, weight: 0 }
}
