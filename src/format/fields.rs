//! Text reports keep the rank of their first finding. Field findings share one report per owner and lint.

use std::collections::BTreeMap;
use std::fmt::Write;

use super::Paint;
use crate::levels::Levels;
use crate::limits::Limit;
use crate::lint::{Diagnostic, Lint, Location, Picture};
use crate::words::counted;

/// Single-field reports show the calls in source order, after any history note.
pub(super) fn notes(diag: &Diagnostic, full: bool) -> std::borrow::Cow<'_, [String]> {
    let Picture::Spread { clients, .. } = &diag.picture else { return (&diag.notes[..]).into() };
    let mut places: Vec<_> = clients
        .iter()
        .flat_map(|((outside, _), sites)| {
            sites.iter().map(move |(at, caller)| (outside, at, caller))
        })
        .collect();
    places.sort_unstable();
    let limit = if full { places.len() } else { Limit::HeldInMind.get() };
    let mut notes = diag.notes.clone();
    notes.extend(
        places
            .iter()
            .take(limit)
            .map(|(_, at, caller)| format!("{}: {caller}", crate::lint::clickable(at))),
    );
    if places.len() > limit {
        notes.push(format!("and {}", counted(places.len() - limit, "more place")));
    }
    if diag.lint == Lint::Navigation {
        notes.push("take the part as the parameter".to_owned());
    }
    notes.into()
}

pub(super) fn reports(diagnostics: &[Diagnostic]) -> Vec<Vec<&Diagnostic>> {
    let mut reports = Vec::new();
    let mut owners = BTreeMap::new();
    for diag in diagnostics {
        if let Picture::Spread { owner, .. } = &diag.picture {
            let index = *owners.entry((diag.lint, owner)).or_insert_with(|| {
                reports.push(Vec::new());
                reports.len() - 1
            });
            reports[index].push(diag);
        } else {
            reports.push(vec![diag]);
        }
    }
    reports
}

pub(super) fn write_group(
    out: &mut String,
    group: &[&Diagnostic],
    levels: &Levels,
    paint: &Paint,
    full: bool,
) {
    let first = group[0];
    let Picture::Spread { owner, .. } = &first.picture else { unreachable!("field group") };
    let mut clients = BTreeMap::<_, Vec<_>>::new();
    for diag in group {
        let Picture::Spread { field, clients: sites, .. } = &diag.picture else {
            unreachable!("field group")
        };
        for (index, (client, places)) in sites.iter().enumerate() {
            let history = (index == 0 && diag.weight > 0).then(|| diag.notes[0].as_str());
            clients.entry(client).or_default().push((field, places, diag.size, history));
        }
    }
    let message = format!(
        "{} of `{owner}` used by {}",
        counted(group.len(), "field"),
        counted(clients.len(), "client module")
    );
    let _ = writeln!(out, "{}", paint.heading(levels.of(first.lint), first.lint, &message));
    let limit = if full { usize::MAX } else { Limit::HeldInMind.get() };
    for ((_, client), fields) in clients {
        let _ = writeln!(out, "  {}", paint.bold(client));
        for (field, sites, total, history) in fields {
            write_field(out, field, sites, total, limit, paint);
            if let Some(note) = history {
                let _ = writeln!(out, "      {} {} {note}", paint.gutter("="), paint.bold("note:"));
            }
        }
    }
    if first.lint == Lint::Navigation {
        let _ = writeln!(
            out,
            "  {} {} take the part as the parameter",
            paint.gutter("="),
            paint.bold("note:")
        );
    }
}

fn write_field(
    out: &mut String,
    field: &str,
    sites: &[(Location, String)],
    total: usize,
    limit: usize,
    paint: &Paint,
) {
    let count = counted(total, "access site");
    let count = if sites.len() == total { count } else { format!("{} of {count}", sites.len()) };
    let _ = writeln!(out, "    {field} — {count}");
    for (at, caller) in sites.iter().take(limit) {
        let _ = writeln!(out, "      {} {}:{}:1 {caller}", paint.gutter("-->"), at.file, at.line);
    }
    if sites.len() > limit {
        let _ = writeln!(out, "      and {}", counted(sites.len() - limit, "more place"));
    }
}
