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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Limit {
    /// What a reader can hold in mind at once. The members of a tangle cannot
    /// be learned one at a time, so a tangle of more is too much anywhere. An
    /// interface of up to this many things, each with up to this many
    /// functions, is small enough to need no justification. A note or a
    /// picture lists no more than this either. Miller found seven, plus or
    /// minus two ("The Magical Number Seven, Plus or Minus Two", 1956); later
    /// work finds about four chunks (Cowan, "The magical number 4 in
    /// short-term memory", 2001). Five, and from three to nine.
    HeldInMind,
    /// How many ranked text reports to show. A field group takes one place.
    /// `--full` shows them all.
    Shown,
    /// The most files and directories one directory holds. Past fifteen
    /// names, a listing is searched rather than read, and its files want
    /// directories of their own, by what they are about.
    DirectoryMembers,
    /// The most lines one file has. Past 2,000, a file holds parts that want
    /// files of their own.
    FileLines,
    /// How many times what a package shows it must hide, at least, to be
    /// deep. A package that hides no more than it shows is a pass-through.
    BreakEven,
    /// The most attributes that `__init__`, with the methods it calls, sets
    /// up: three times what a reader holds in mind.
    ClassAttributes,
    /// The fewest statements, with those they hold, that two sibling
    /// overrides repeat at the start or the end, to be a copy.
    SharedStatements,
    /// The fewest functions that switch on the same kinds, apart: the methods
    /// of one class, and the functions of the module that defines the kinds,
    /// count once.
    SwitchFunctions,
    /// The share of an enum's members, in percent, that a switch tests at
    /// least. A test of one or two members of many is a filter: a new member
    /// changes nothing in it.
    SwitchCoverage,
    /// The fewest classes that a switch on types tests.
    SwitchClasses,
    /// The fewest enum members or strings that a switch tests, and the fewest
    /// strings that two switches share to be the same switch.
    SwitchValues,
    /// The fewest kinds that the subclasses of two classes share, to be
    /// parallel hierarchies.
    ParallelPairs,
    /// The fewest functions in a row that hand a parameter on without a use.
    /// One is a helper, and two are a layer over a helper; past that, each
    /// of them knows of a value that only the last one needs.
    PassThroughFunctions,
    /// How far back the history counts the commits that changed a finding's
    /// code, from the last commit.
    HistoryMonths,
    /// The most words in a paragraph of the README. Style guides give three to
    /// seven lines, about 85 to 110 words; no paragraph of 26 good READMEs has
    /// more than 79.
    ParagraphWords,
    /// The most sentences in a paragraph of the README (ASD-STE100: six;
    /// Google: about seven).
    ParagraphSentences,
    /// The most words in a paragraph of a comment or a docstring. At 80, the
    /// README's limit, 112 classes, functions and modules of the standard
    /// library of Python 3.14 hold a longer one; at 120, 16.
    CommentWords,
    /// The most words of paragraphs and long list items with nothing to scan
    /// between them: no heading, code, table, picture or short list item.
    StretchWords,
    /// A list item of one sentence and this many words or fewer is something
    /// to scan.
    ShortItemWords,
    /// A list item of this many sentences is a paragraph.
    ItemSentences,
    /// A list with this many items that are paragraphs is a list of
    /// paragraphs.
    LongItems,
    /// The most words in a table cell.
    CellWords,
    /// The most sentences in a table cell. Google: a cell of more than two
    /// sentences belongs in another format.
    CellSentences,
    /// A heading with this many commas outside parentheses lists things.
    HeadingCommas,
    PitchWords,
    ShortSections,
    SectionWords,
    IntroWords,
    Badges,
}

/// From one to as many as there are.
const ANY: RangeInclusive<usize> = 1..=usize::MAX;

impl Limit {
    const ALL: [Limit; 29] = [
        Limit::HeldInMind,
        Limit::Shown,
        Limit::DirectoryMembers,
        Limit::FileLines,
        Limit::BreakEven,
        Limit::ClassAttributes,
        Limit::SharedStatements,
        Limit::SwitchFunctions,
        Limit::SwitchCoverage,
        Limit::SwitchClasses,
        Limit::SwitchValues,
        Limit::ParallelPairs,
        Limit::PassThroughFunctions,
        Limit::HistoryMonths,
        Limit::ParagraphWords,
        Limit::ParagraphSentences,
        Limit::CommentWords,
        Limit::StretchWords,
        Limit::ShortItemWords,
        Limit::ItemSentences,
        Limit::LongItems,
        Limit::CellWords,
        Limit::CellSentences,
        Limit::HeadingCommas,
        Limit::PitchWords,
        Limit::ShortSections,
        Limit::SectionWords,
        Limit::IntroWords,
        Limit::Badges,
    ];

    /// Its key in `[tool.deslopy.limits]`, its default, and what a project can set.
    fn spec(self) -> (&'static str, usize, RangeInclusive<usize>) {
        match self {
            Limit::HeldInMind => ("held-in-mind", 5, 3..=9),
            Limit::Shown => ("shown", 5, ANY),
            Limit::DirectoryMembers => ("wide-directory.members", 15, ANY),
            Limit::FileLines => ("long-file.lines", 2_000, ANY),
            Limit::BreakEven => ("shallow-module.break-even", 1, ANY),
            Limit::ClassAttributes => ("wide-class.attributes", 15, ANY),
            Limit::SharedStatements => ("copied-override.statements", 3, ANY),
            Limit::SwitchFunctions => ("repeated-switch.functions", 2, 2..=usize::MAX),
            Limit::SwitchCoverage => ("repeated-switch.coverage", 50, 1..=100),
            Limit::SwitchClasses => ("repeated-switch.classes", 3, 2..=usize::MAX),
            Limit::SwitchValues => ("repeated-switch.values", 2, 2..=usize::MAX),
            Limit::ParallelPairs => ("parallel-hierarchy.pairs", 3, 2..=usize::MAX),
            Limit::PassThroughFunctions => ("pass-through-parameter.functions", 3, ANY),
            Limit::HistoryMonths => ("history.months", 12, ANY),
            Limit::ParagraphWords => ("wall-of-text.paragraph-words", 80, ANY),
            Limit::ParagraphSentences => ("wall-of-text.paragraph-sentences", 6, ANY),
            Limit::CommentWords => ("wall-of-text.comment-words", 120, ANY),
            Limit::StretchWords => ("wall-of-text.stretch-words", 200, ANY),
            Limit::ShortItemWords => ("wall-of-text.short-item-words", 25, ANY),
            Limit::ItemSentences => ("wall-of-text.item-sentences", 3, ANY),
            Limit::LongItems => ("wall-of-text.long-items", 3, ANY),
            Limit::CellWords => ("wall-of-text.cell-words", 40, ANY),
            Limit::CellSentences => ("wall-of-text.cell-sentences", 2, ANY),
            Limit::HeadingCommas => ("wall-of-text.heading-commas", 3, ANY),
            Limit::PitchWords => ("repeated-pitch.words", 12, ANY),
            Limit::ShortSections => ("section-bloat.sections", 5, 2..=usize::MAX),
            Limit::SectionWords => ("section-bloat.words", 15, ANY),
            Limit::IntroWords => ("buried-quickstart.words", 250, ANY),
            Limit::Badges => ("badge-soup.badges", 6, ANY),
        }
    }

    /// Its value in this run.
    pub(crate) fn get(self) -> usize {
        let set = SET.get().and_then(|set| set.get(&self));
        set.copied().unwrap_or_else(|| self.spec().1)
    }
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
        let limit = Limit::ALL.into_iter().find(|limit| limit.spec().0 == key);
        let limit = limit.ok_or_else(|| format!("`tool.deslopy.limits`: no limit `{key}`"))?;
        let (_, _, allowed) = limit.spec();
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
