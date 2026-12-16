//! The numbers that the lints and the report count against. Each has a
//! default. A project sets its own in its `pyproject.toml`:
//!
//! ```toml
//! [tool.deslopy.limits]
//! held-in-mind = 7
//! long-file.lines = 3000
//! ```

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::OnceLock;

macro_rules! limits {
    ($($limit:ident, $key:literal, $default:literal, $range:expr;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub(crate) enum Limit { $($limit,)* }

        impl Limit {
            fn parse(key: &str) -> Option<(Self, RangeInclusive<usize>)> {
                match key { $($key => Some((Self::$limit, $range)),)* _ => None }
            }

            pub(crate) fn get(self) -> usize {
                let default = match self { $(Self::$limit => $default,)* };
                SET.get().and_then(|set| set.get(&self)).copied().unwrap_or(default)
            }
        }
    };
}

const ANY: RangeInclusive<usize> = 1..=usize::MAX;

limits! {
    // Miller estimated seven chunks, Cowan about four. The report uses the same limit as the lints.
    HeldInMind, "held-in-mind", 5, 3..=9;
    Shown, "shown", 5, ANY;
    DirectoryMembers, "wide-directory.members", 15, ANY;
    FileLines, "long-file.lines", 2_000, ANY;
    BreakEven, "shallow-module.break-even", 1, ANY;
    ClassAttributes, "wide-class.attributes", 15, ANY;
    SharedStatements, "copied-override.statements", 3, ANY;
    SwitchFunctions, "repeated-switch.functions", 2, 2..=usize::MAX;
    SwitchCoverage, "repeated-switch.coverage", 50, 1..=100;
    SwitchClasses, "repeated-switch.classes", 3, 2..=usize::MAX;
    SwitchValues, "repeated-switch.values", 2, 2..=usize::MAX;
    ParallelPairs, "parallel-hierarchy.pairs", 3, 2..=usize::MAX;
    PassThroughFunctions, "pass-through-parameter.functions", 3, ANY;
    CouplingCommits, "coupling.min-commits", 3, ANY;
    CouplingFiles, "coupling.max-files", 12, ANY;
    HistoryMonths, "history.months", 12, ANY;
    ParagraphWords, "wall-of-text.paragraph-words", 80, ANY;
    ParagraphSentences, "wall-of-text.paragraph-sentences", 6, ANY;
    CommentWords, "wall-of-text.comment-words", 120, ANY;
    StretchWords, "wall-of-text.stretch-words", 200, ANY;
    ShortItemWords, "wall-of-text.short-item-words", 25, ANY;
    ItemSentences, "wall-of-text.item-sentences", 3, ANY;
    LongItems, "wall-of-text.long-items", 3, ANY;
    CellWords, "wall-of-text.cell-words", 40, ANY;
    CellSentences, "wall-of-text.cell-sentences", 2, ANY;
    HeadingCommas, "wall-of-text.heading-commas", 3, ANY;
    PitchWords, "repeated-pitch.words", 12, ANY;
    ShortSections, "section-bloat.sections", 5, 2..=usize::MAX;
    SectionWords, "section-bloat.words", 15, ANY;
    IntroWords, "buried-quickstart.words", 250, ANY;
    Badges, "badge-soup.badges", 6, ANY;
}

static SET: OnceLock<BTreeMap<Limit, usize>> = OnceLock::new();

/// Holds, for the rest of the run, the limits that `project`, a parsed
/// `pyproject.toml`, sets. Call it before the model is built.
pub(crate) fn read(project: &toml::Table) -> Result<(), String> {
    let limits = crate::setting(project, "limits");
    let Some(limits) = limits else { return Ok(()) };
    let limits = limits.as_table().ok_or("`tool.deslopy.limits` is no table")?;
    let mut set = BTreeMap::new();
    for (key, value) in flattened(limits) {
        let (limit, allowed) =
            Limit::parse(&key).ok_or_else(|| format!("`tool.deslopy.limits`: no limit `{key}`"))?;
        let number = value.as_integer().and_then(|number| usize::try_from(number).ok());
        let number = number.filter(|number| allowed.contains(number)).ok_or_else(|| {
            let (least, most) = (allowed.start(), allowed.end());
            match *most {
                usize::MAX => {
                    format!("`tool.deslopy.limits.{key}`: a whole number of {least} or more")
                }
                _ => format!("`tool.deslopy.limits.{key}`: a whole number from {least} to {most}"),
            }
        })?;
        set.insert(limit, number);
    }
    SET.get_or_init(|| set);
    Ok(())
}

/// Each value of `table`, by its dotted key: `long-file.lines` for
/// `long-file = { lines = 3000 }`.
fn flattened(table: &toml::Table) -> Vec<(String, &toml::Value)> {
    let mut found = Vec::new();
    for (key, value) in table {
        match value.as_table() {
            Some(inner) => {
                found.extend(inner.iter().map(|(name, value)| (format!("{key}.{name}"), value)));
            }
            None => found.push((key.clone(), value)),
        }
    }
    found
}
