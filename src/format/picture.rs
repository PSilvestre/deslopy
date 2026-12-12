//! The picture under each report, in box-drawing characters. What the report
//! is about is drawn heavy, and in red when there is color, so it reads the
//! same without.

use super::Paint;
use crate::limits::Limit;
use crate::lint::{ClientSites, Picture, Step};
use crate::words::counted;

/// The longest bar, in cells: with a list's name and length, a line fits in
/// 80 columns. A longer list's bar ends in `⋯`. The line at the most is no
/// further than halfway along it.
const BAR: usize = 40;

/// The lines of `picture`, indented to sit under a report's notes.
pub(super) fn draw(picture: &Picture, paint: &Paint) -> Vec<String> {
    let lines = match picture {
        Picture::Circle { steps, rest } => circle(steps, rest.as_deref(), paint),
        Picture::Spread { owner, field, clients, others } => {
            spread(owner, field, clients, others, paint)
        }
        Picture::Lists { shown, hidden, lists } => {
            let mut rows = vec![("shows", *shown, true), ("hides", *hidden, false)];
            rows.extend(lists.iter().map(|(name, length)| (name.as_str(), *length, true)));
            bars(&rows, Limit::HeldInMind.get(), paint)
        }
        Picture::Bar { label, length, most } => bars(&[(label, *length, true)], *most, paint),
        Picture::Quote(lines) => lines.iter().map(|line| format!("│ {line}")).collect(),
    };
    lines.into_iter().map(|line| format!("    {line}")).collect()
}

/// Each member under the last, the tie to the next between them, and the
/// last tie back up to the first. A heavy line marks the suggested cut.
fn circle(steps: &[Step], rest: Option<&str>, paint: &Paint) -> Vec<String> {
    let sites = short_sites(steps);
    let width = sites.iter().map(String::len).max().unwrap_or(0);
    let mut lines = Vec::new();
    for (index, (step, site)) in steps.iter().zip(&sites).enumerate() {
        let first = index == 0;
        let heavy = |light: &str, heavy: &str| {
            if first { paint.error(heavy) } else { light.to_owned() }
        };
        let into = if first { "┌─▶ " } else { "│   " };
        lines.push(format!("{into}{}", paint.bold(&step.member)));
        lines.push(format!("│     {} {site:<width$}  {}", heavy("│", "┃"), step.uses));
        if index + 1 < steps.len() {
            lines.push(format!("│     {}", heavy("▼", "▼")));
        }
    }
    lines.push("└─────┘".to_owned());
    lines.extend(rest.map(str::to_owned));
    lines
}

/// `kinds.rs:10` for `src/kinds.rs:10`: each step's site, from the directory
/// all of them are in.
fn short_sites(steps: &[Step]) -> Vec<String> {
    fn directory(step: &Step) -> Vec<&str> {
        let mut parts: Vec<&str> = step.site.file.split('/').collect();
        parts.pop();
        parts
    }
    let mut common = steps.first().map_or_else(Vec::new, directory);
    for step in steps {
        let same = common.iter().zip(directory(step)).take_while(|(a, b)| **a == *b).count();
        common.truncate(same);
    }
    let skip: usize = common.iter().map(|part| part.len() + 1).sum();
    steps.iter().map(|step| format!("{}:{}", &step.site.file[skip..], step.site.line)).collect()
}

/// The type, then the field with an arm from each module that works on it,
/// then its other fields.
fn spread(
    owner: &str,
    field: &str,
    clients: &ClientSites,
    others: &[String],
    paint: &Paint,
) -> Vec<String> {
    let mut modules: Vec<_> =
        clients.iter().map(|((_, name), sites)| (sites.len(), name.clone())).collect();
    modules.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.cmp(y)));
    if modules.len() > Limit::HeldInMind.get() {
        let more = modules.split_off(Limit::HeldInMind.get());
        modules.push((
            more.iter().map(|(count, _)| count).sum(),
            format!("in {}", counted(more.len(), "more module")),
        ));
    }
    let mut lines = vec![owner.to_owned()];
    let digits = modules.iter().map(|(count, _)| count.to_string().len()).max().unwrap_or(0);
    let under = " ".repeat(field.chars().count() + 3);
    for (index, (count, module)) in modules.iter().enumerate() {
        let (lead, arm) = match index {
            0 => (
                format!("  {} ", paint.bold(field)),
                if modules.len() == 1 { "◀━━━" } else { "◀━┳━" },
            ),
            _ if index + 1 == modules.len() => (under.clone(), "  ┗━"),
            _ => (under.clone(), "  ┣━"),
        };
        lines.push(format!("{lead}{} {count:>digits$}  {module}", paint.error(arm)));
    }
    lines.extend(others.iter().map(|other| format!("  {other}")));
    lines
}

/// A bar for each of `rows`, by its name and length, with a line at `most`;
/// past it, a judged row's bar is heavy. A cell is one, or as many as put the
/// line halfway along the longest bar, and part of one fills one.
fn bars(rows: &[(&str, usize, bool)], most: usize, paint: &Paint) -> Vec<String> {
    let unit = most.div_ceil(BAR / 2).max(1);
    let line = most.div_ceil(unit);
    let width = rows.iter().map(|(name, ..)| name.chars().count()).max().unwrap_or(0);
    let at = line + 1;
    let mut lines = vec![format!("{:width$}  {most:>at$}", "")];
    for &(name, length, judged) in rows {
        let cells = length.div_ceil(unit);
        let inside = cells.min(line);
        let past = cells - inside;
        let mut beyond = "█".repeat(past.min(BAR - line));
        if past > BAR - line {
            beyond.push('⋯');
        }
        if judged && past > 0 {
            beyond = paint.error(&beyond);
        }
        let (full, empty) = ("█".repeat(inside), " ".repeat(line - inside));
        lines.push(format!("{name:width$}  {full}{empty}│{beyond} {length}"));
    }
    lines
}
