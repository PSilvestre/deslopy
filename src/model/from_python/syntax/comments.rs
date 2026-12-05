//! What comments and docstrings say. A comment that a reader cannot use is
//! noise: a label in parentheses that points into a document and that no
//! source defines (`(S7)`, `(failure_model.md §7)`), the history of a
//! decision (who decided, when, what was proposed), or the words of the line
//! under it. A label is defined where a line starts with it: `P1. Order ...`,
//! `- **O1**: ...`, `| H1 | ...`. A paper's section is a citation, not a label.
//!
//! Their paragraphs, for `wall-of-text`: runs of lines of one comment or one
//! docstring, between blank lines, that are prose. A run with a list item, a
//! doctest, a field, a table, a line under a heading, or a deeper indent is
//! laid out to scan, and is no paragraph. A comment after code is no prose.

use std::collections::HashSet;

use ruff_python_ast::Stmt;
use ruff_python_ast::token::{TokenKind, Tokens};
use ruff_text_size::Ranged;

use crate::model::from_python::definitions::statements;
use crate::model::from_python::{Origin, Source};
use crate::model::{Finding, Smell};

/// Words that say a decision's history.
const HISTORY: [&str; 8] = [
    "decided by",
    "formerly",
    "proposed:",
    "renamed from",
    "used to be",
    "user decided",
    "was renamed",
    "we decided",
];

/// Words that say nothing of what a line does.
const PLAIN: [&str; 33] = [
    "a", "all", "an", "and", "any", "are", "as", "at", "be", "by", "each", "every", "for", "from",
    "here", "in", "into", "is", "it", "its", "now", "of", "on", "one", "or", "our", "so", "that",
    "the", "then", "this", "to", "we",
];

/// A line of a comment or of a docstring.
pub(super) struct Line {
    pub(super) at: u32,
    pub(super) text: String,
    /// For a comment alone between lines of code: the line under it.
    under: Option<String>,
    /// A comment, with no code before it on its line.
    alone: bool,
    /// A line of a docstring.
    docstring: bool,
}

/// The comment and docstring lines of a module.
pub(super) fn read(source: &Source, tokens: &Tokens, body: &[Stmt]) -> Vec<Line> {
    let comment = |at: u32| source.text_of(at).trim_start().starts_with('#');
    let mut found: Vec<Line> = tokens
        .iter()
        .filter(|token| token.kind() == TokenKind::Comment)
        .map(|token| {
            let at = source.line(token.start());
            let between = comment(at) && !comment(at + 1) && (at == 1 || !comment(at - 1));
            let under =
                Some(source.text_of(at + 1)).filter(|next| between && !next.trim().is_empty());
            Line {
                at,
                text: source.slice(token.range()).to_owned(),
                under: under.map(str::to_owned),
                alone: comment(at),
                docstring: false,
            }
        })
        .collect();
    // The bodies of the module, its classes and its functions.
    let bodies = statements(body).into_iter().filter_map(|stmt| match stmt {
        Stmt::ClassDef(class) => Some(&class.body[..]),
        Stmt::FunctionDef(function) => Some(&function.body[..]),
        _ => None,
    });
    let docstrings = std::iter::once(body).chain(bodies).filter_map(|body| match body.first() {
        Some(Stmt::Expr(first)) if first.value.is_string_literal_expr() => Some(&first.value),
        _ => None,
    });
    for string in docstrings {
        for (at, text) in source.lines_in(string.range()) {
            found.push(Line {
                at,
                text: text.to_owned(),
                under: None,
                alone: false,
                docstring: true,
            });
        }
    }
    found.sort_by_key(|found| found.at);
    found
}

/// The paragraphs of `lines`, each with its first and last line, and its
/// text on one line.
pub(super) fn paragraphs(lines: &[Line]) -> Vec<((u32, u32), String)> {
    let mut runs: Vec<Vec<(u32, usize, &str)>> = Vec::new();
    let mut last: Option<&Line> = None;
    for line in lines {
        // The line without the quotes, or the `#`, with its indent.
        let content = match (line.docstring, line.alone) {
            (true, _) => line.text.as_str(),
            (false, true) => line.text.trim_start().trim_start_matches('#'),
            (false, false) => "",
        };
        let indent = content.len() - content.trim_start().len();
        let content = content.trim_start();
        // A string's prefix, as `r` in `r"""`.
        let unprefixed = content.trim_start_matches(|c: char| "rRbBuUfF".contains(c));
        let content = if unprefixed.starts_with(['"', '\'']) { unprefixed } else { content };
        let content =
            content.trim_start_matches(['"', '\'']).trim_end().trim_end_matches(['"', '\'']);
        let joined = last.is_some_and(|last| {
            last.at + 1 == line.at && last.docstring == line.docstring && last.alone == line.alone
        });
        last = Some(line);
        if content.trim().is_empty() {
            continue;
        }
        match runs.last_mut() {
            Some(run) if joined && run.last().is_some_and(|&(at, ..)| at + 1 == line.at) => {
                run.push((line.at, indent, content.trim()));
            }
            _ => runs.push(vec![(line.at, indent, content.trim())]),
        }
    }
    (runs.into_iter())
        .filter(|run| run.iter().all(|&(_, indent, text)| indent == run[0].1 && !laid_out(text)))
        .map(|run| {
            let text: Vec<&str> = run.iter().map(|&(_, _, text)| text).collect();
            ((run[0].0, run[run.len() - 1].0), text.join(" "))
        })
        .collect()
}

/// Whether `text`, a line of a comment or a docstring, is laid out to be
/// scanned, not read: a list item, a doctest, a field, a table row, columns,
/// or the line under a heading.
fn laid_out(text: &str) -> bool {
    let numbered = text.split_once(['.', ')', ':']).is_some_and(|(number, _)| {
        !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())
    });
    ["- ", "* ", "+ ", ">>>", "...", "..", ":", "|", "@"].iter().any(|start| text.starts_with(start))
        || numbered
        || text.chars().all(|c| "-=~^*#".contains(c))
        // Columns, aligned with spaces.
        || text.contains("   ")
}

/// The label that `line` defines, if it starts with one.
pub(super) fn defined(line: &Line) -> Option<String> {
    let start = line.text.trim_start_matches(|c: char| "#\"'-*|> \t".contains(c));
    let word = words(start).next()?;
    label(word).then(|| word.to_owned())
}

/// A finding for each label no source in `defined` defines, each piece of
/// history, and each line a comment repeats, once per module.
pub(super) fn noise(lines: &[Line], defined: &HashSet<String>, origin: &Origin) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut add = |what: String, message: String, place| {
        found.push((format!(": {what}"), message, place));
    };
    for line in lines {
        let quote = line.text.trim();
        for label in labels(&line.text).into_iter().filter(|label| !defined.contains(label)) {
            let message = format!("A comment uses the label `{label}`, which no source defines");
            add(label, message, (line.at, quote.to_owned()));
        }
        if let Some(history) = history(&line.text) {
            let message = format!("A comment keeps history: `{history}`");
            add(history, message, (line.at, quote.to_owned()));
        }
        if let Some((words, under)) = repeats(line) {
            let message = "A comment repeats the line under it".to_owned();
            add(words, message, (line.at, format!("{quote}\n{}", under.trim())));
        }
    }
    origin.findings(Smell::CommentNoise, found)
}

/// The labels in parentheses in `text`, outside code.
fn labels(text: &str) -> Vec<String> {
    let prose = prose(text);
    let mut found = Vec::new();
    for group in prose.split('(').skip(1) {
        let group = group.split(')').next().unwrap_or(group);
        if cites(group) {
            continue;
        }
        found.extend(words(group).filter(|word| label(word)).map(str::to_owned));
    }
    found
}

/// The words of `text`, between spaces and punctuation: `DeepSeek-V2/V3` is one word.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || "(),;:*|".contains(c))
        .map(|word| word.trim_end_matches(['.', '?', '!']))
        .filter(|word| !word.is_empty())
}

/// `S7`, `B21`, `§8.4`: one capital and a number, or a section.
fn label(word: &str) -> bool {
    let number = |digits: &str, most| {
        (1..=most).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit())
    };
    match word.strip_prefix('§') {
        Some(section) => section.split('.').all(|part| number(part, 3)),
        None => word.starts_with(|c: char| c.is_ascii_uppercase()) && number(&word[1..], 2),
    }
}

/// Whether a group in parentheses cites a paper: `SOSP'23 §5`, `the paper's §3.2`.
fn cites(group: &str) -> bool {
    let venue = group
        .split(['\'', '’'])
        .skip(1)
        .any(|after| after.len() >= 2 && after.bytes().take(2).all(|byte| byte.is_ascii_digit()));
    venue || group.contains("paper") || group.contains("et al")
}

/// `text` with its code, between backticks, left out.
fn prose(text: &str) -> String {
    let mut prose = String::new();
    let mut fence = 0;
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let ticks = rest[start..].len() - rest[start..].trim_start_matches('`').len();
        if fence == 0 {
            prose.push_str(&rest[..start]);
            fence = ticks;
        } else if ticks == fence {
            fence = 0;
        }
        rest = &rest[start + ticks..];
    }
    if fence == 0 {
        prose.push_str(rest);
    }
    prose
}

/// The history `text` keeps: words of a decision, or who said it and when, `(Ana, 2026-11-13`.
fn history(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let start = lower.trim_start_matches(|c: char| "#\"' (".contains(c));
    if start.starts_with("proposed") {
        return Some("proposed".to_owned());
    }
    if let Some(words) = HISTORY.iter().find(|words| contains_words(&lower, words)) {
        return Some((*words).to_owned());
    }
    text.split('(').skip(1).find_map(|group| {
        let (who, rest) = group.split_once(", ")?;
        let name =
            who.starts_with(|c: char| c.is_uppercase()) && who.chars().all(char::is_alphabetic);
        let date = rest.get(..10).filter(|date| {
            date.bytes().enumerate().all(|(at, byte)| match at {
                4 | 7 => byte == b'-',
                _ => byte.is_ascii_digit(),
            })
        })?;
        name.then(|| format!("({who}, {date}"))
    })
}

/// Whether `text` holds `words` between word boundaries.
fn contains_words(text: &str, words: &str) -> bool {
    text.match_indices(words).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + words.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

/// The words of a comment alone over a line of code, and the line, when the
/// words are all parts of its names: `# Create the queue` over `queue = create_queue()`.
fn repeats(line: &Line) -> Option<(String, &str)> {
    let under = line.under.as_deref()?;
    if ["---", "===", "***"].iter().any(|rule| line.text.contains(rule)) {
        return None;
    }
    let words: Vec<String> = line
        .text
        .split(|c: char| !c.is_alphabetic())
        .map(str::to_lowercase)
        .filter(|word| !word.is_empty() && !PLAIN.contains(&word.as_str()))
        .collect();
    let named: HashSet<String> = under
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .flat_map(parts)
        .map(|part| stem(&part))
        .collect();
    let repeated = words.len() >= 2 && words.iter().all(|word| named.contains(&stem(word)));
    repeated.then(|| (words.join(" "), under))
}

/// The words of a name, lowercase: `run`, `queue` for `RunQueue` and `run_queue`.
fn parts(name: &str) -> Vec<String> {
    let mut parts = Vec::new();
    for piece in name.split('_') {
        let mut part = String::new();
        for c in piece.chars() {
            if c.is_uppercase() && part.chars().next_back().is_some_and(char::is_lowercase) {
                parts.push(std::mem::take(&mut part));
            }
            part.extend(c.to_lowercase());
        }
        parts.push(part);
    }
    parts.retain(|part| !part.is_empty());
    parts
}

/// `queue` for `queues`, `queued` and `queueing`: the same word, written one way.
fn stem(word: &str) -> String {
    ["ing", "ed", "s"]
        .iter()
        .find_map(|suffix| word.strip_suffix(suffix).filter(|stem| stem.len() >= 3))
        .unwrap_or(word)
        .to_owned()
}
