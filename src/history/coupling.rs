//! Count edits to named top-level functions, then intersect them along current references.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::lint::{Diagnostic, Location, Picture};
use crate::model::{FileId, ItemId, ItemKind, Model, Smell};

use super::Change;

pub(super) fn find(
    model: &Model,
    changes: &[Change<'_>],
    named: &[Vec<Option<FileId>>],
    since: i64,
) -> Vec<Diagnostic> {
    let definitions: HashMap<_, _> = model
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.kind == ItemKind::Function && item.parent.is_none())
        .map(|(i, item)| ((item.owner, item.name.as_str()), ItemId::new(i)))
        .collect();
    let mut edits = HashMap::<_, BTreeSet<_>>::new();
    let mut sources = HashMap::new();
    for (commit, (change, files)) in changes.iter().zip(named).enumerate() {
        if change.time < since || files.len() > 5 {
            continue;
        }
        for &(index, name) in &change.functions {
            let Some(file) = files[index] else { continue };
            let module = model.files[file.index()].module;
            if let Some(&id) = definitions.get(&(module, name)) {
                edits.entry(id).or_default().insert(commit);
                sources.insert(id, file);
            }
        }
    }
    let mut pairs = BTreeMap::new();
    for r in &model.references {
        let Some(caller) = r.holder else { continue };
        let target = model.items[r.item.index()].owner;
        if r.from == target || !(model.in_scope(r.from) || model.in_scope(target)) {
            continue;
        }
        let (Some(a), Some(b)) = (edits.get(&caller), edits.get(&r.item)) else { continue };
        let pair = (caller.min(r.item), caller.max(r.item));
        pairs.entry(pair).or_insert_with(|| {
            let both = a.intersection(b).count();
            if both < 3 || both * 4 < 3 * a.len().max(b.len()) {
                return None;
            }
            let (lint, _, help) = Smell::ChangeCoupling.report();
            let (left, right) = (model.qualified(caller), model.qualified(r.item));
            let mut key = [left.as_str(), right.as_str()];
            key.sort_unstable();
            Some(Diagnostic {
                lint,
                key: key.join(", "),
                message: format!(
                    "Git identifies edits to `{left}` and `{right}` together in {both} commits"
                ),
                notes: vec![
                    format!(
                        "named edits in small commits: {} to `{left}`, {} to `{right}`",
                        a.len(),
                        b.len()
                    ),
                    help.to_owned(),
                ],
                location: Some(Location {
                    file: model.files[r.file.index()].path.clone(),
                    line: r.line,
                }),
                picture: Picture::Quote(vec![format!("{left} → {right}")]),
                files: [r.file, sources[&r.item]].into_iter().collect(),
                size: both,
                weight: 0,
            })
        });
    }
    pairs.into_values().flatten().collect()
}
