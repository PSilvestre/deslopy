//! What the front end finds in the code itself. Each is reported where it is
//! first written, with the line there.

use super::{Diagnostic, Lint, Location, Picture, clickable, listed};
use crate::model::{FileId, Model, Smell};

pub(crate) fn experiments(enabled: impl Fn(Lint) -> bool) -> crate::model::Experiments {
    Smell::EXPERIMENTS.iter().copied().filter(|smell| enabled(smell.report().0)).collect()
}

/// A report of each finding in scope.
pub(super) fn check(model: &Model) -> Vec<Diagnostic> {
    let location = |(file, line): (FileId, u32)| Location {
        file: model.files[file.index()].path.clone(),
        line,
    };
    model
        .findings
        .iter()
        .filter(|finding| model.in_scope(finding.module))
        .map(|finding| {
            let (lint, places, help) = finding.smell.report();
            let also: Vec<String> =
                finding.also.iter().map(|&place| clickable(&location(place))).collect();
            let mut notes = Vec::new();
            if !also.is_empty() {
                notes.push(format!("{places} {}", listed(&also)));
            }
            notes.extend(finding.notes.iter().cloned());
            notes.push(help.to_owned());
            Diagnostic {
                lint,
                key: finding.key.clone(),
                message: finding.message.clone(),
                location: Some(location(finding.at)),
                notes,
                picture: Picture::Quote(finding.quote.lines().map(str::to_owned).collect()),
                size: 1 + finding.also.len(),
                files: [finding.at].iter().chain(&finding.also).map(|&(file, _)| file).collect(),
                weight: 0,
            }
        })
        .collect()
}
