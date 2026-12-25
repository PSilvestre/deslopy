//! `wall-of-text`: text in the README that a reader cannot scan. Readers scan
//! a page by its headings, lists, tables, code and pictures, and skip long
//! text that has none of them. The limits are those of style guides, just
//! above what the READMEs of well-known projects hold.
//!
//! In the code, a paragraph of a comment or a docstring that is longer than
//! `wall-of-text.comment-words`: a reader of code skims the comments for what
//! the code means. A comment holds more than a README's paragraph, so the
//! limit is higher.

mod readme;

use std::collections::BTreeSet;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use super::{Diagnostic, Lint, Location, Picture, clickable, listed};
use crate::limits::Limit;
use crate::model::{Document, Model, Paragraph};

/// Words that end with a period but end no sentence.
const ABBREVIATIONS: [&str; 13] =
    ["e.g", "i.e", "etc", "vs", "cf", "inc", "ltd", "approx", "mr", "ms", "dr", "no", "al"];

pub(super) fn check(model: &Model, enabled: &dyn Fn(Lint) -> bool) -> Vec<Diagnostic> {
    // The README concerns the whole project, not one package of it.
    let mut found = match &model.readme {
        Some(readme) if model.scope.is_none() => report(readme, enabled),
        _ => Vec::new(),
    };
    if !enabled(Lint::WallOfText) {
        return found;
    }
    let long = |paragraph: &&Paragraph| {
        model.in_scope(paragraph.module) && words(&paragraph.text) > Limit::CommentWords.get()
    };
    let mut by_owner: Vec<Vec<&Paragraph>> = Vec::new();
    for paragraph in model.paragraphs.iter().filter(long) {
        match by_owner.iter_mut().find(|owned| owned[0].owner == paragraph.owner) {
            Some(owned) => owned.push(paragraph),
            None => by_owner.push(vec![paragraph]),
        }
    }
    found.extend(by_owner.into_iter().map(|owned| in_code(model, &owned)));
    found
}

/// A report of the long paragraphs of the comments and docstrings of one owner.
fn in_code(model: &Model, owned: &[&Paragraph]) -> Diagnostic {
    let first = owned[0];
    let file = &model.files[first.file.index()];
    let location = |line| Location { file: file.path.clone(), line };
    let (words, sentences) = (words(&first.text), sentences(&first.text));
    let mut notes = Vec::new();
    if owned.len() > 1 {
        let also: Vec<String> =
            owned[1..].iter().map(|other| clickable(&location(other.lines.0))).collect();
        notes.push(format!("also at {}", listed(&also)));
    }
    notes.push(
        "say what the code means or why it is so, in a few sentences; make parallel points a list, and move the background to docs/".to_owned(),
    );
    Diagnostic {
        lint: Lint::WallOfText,
        key: format!("{}:comment", first.owner),
        message: format!(
            "a paragraph of {words} words in {sentences} sentences in `{}`: readers skip a wall of text",
            first.owner
        ),
        location: Some(location(first.lines.0)),
        notes,
        picture: Picture::Quote(first.quote.lines().map(|line| line.trim().to_owned()).collect()),
        size: owned.len(),
        files: BTreeSet::from([first.file]),
        weight: 0,
    }
}

/// What a reader meets in a document, in order.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Paragraph,
    Item,
    Cell,
    Heading(HeadingLevel),
    /// Code, a table, a picture, a line: something to scan, with no text to read.
    Other,
}

/// A block of the document: the lines it is on, and its text, with each code
/// span as one word.
struct Block {
    kind: Kind,
    lines: (u32, u32),
    text: String,
    /// For an item: the list it is in, nested lists in their outermost.
    list: usize,
    /// For an item: whether it starts with a code span.
    keyed: bool,
    quoted: bool,
    linked: bool,
}

impl Block {
    fn words(&self) -> usize {
        words(&self.text)
    }

    fn sentences(&self) -> usize {
        sentences(&self.text)
    }

    /// Whether a reader must read it, not scan it: a paragraph, or an item of
    /// more than one short sentence.
    fn prose(&self) -> bool {
        match self.kind {
            Kind::Paragraph => true,
            Kind::Item => self.sentences() > 1 || self.words() > Limit::ShortItemWords.get(),
            _ => false,
        }
    }
}

/// Where the text of an open element goes.
enum Sink {
    Block(usize),
    /// Nowhere: the text of code, HTML and pictures is not read.
    Nowhere,
    /// Where the text of the element around it goes.
    Outer,
}

/// The blocks of a Markdown document, from its events.
#[derive(Default)]
struct Reader {
    blocks: Vec<Block>,
    open: Vec<Sink>,
    /// The outermost lists begun, and how deep the reader is in lists.
    lists: usize,
    depth: usize,
    features: readme::Features,
    quotes: usize,
}

impl Reader {
    fn read(text: &str, enabled: &dyn Fn(Lint) -> bool) -> (Vec<Block>, readme::Features) {
        let starts: Vec<usize> =
            std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
        let line = |offset: usize| {
            u32::try_from(starts.partition_point(|&start| start <= offset))
                .expect("fewer than 2^32 lines")
        };
        let mut reader = Reader::default();
        let observe = enabled(Lint::BadgeSoup) || enabled(Lint::BuriedQuickstart);
        for (event, range) in Parser::new_ext(text, Options::ENABLE_TABLES).into_offset_iter() {
            let lines = (line(range.start), line(range.end.max(range.start + 1) - 1));
            if observe
                && reader.quotes == 0
                && !reader.sink().is_some_and(|i| reader.blocks[i].kind == Kind::Cell)
            {
                reader.features.observe(&event, lines.0, &text[range]);
            }
            match event {
                Event::Start(tag) => reader.start(&tag, lines),
                Event::End(tag) => reader.end(tag),
                Event::Text(text) => reader.text(&text, false),
                Event::Code(_) => reader.text("", true),
                Event::SoftBreak | Event::HardBreak => reader.text(" ", false),
                Event::Rule => {
                    reader.block(Kind::Other, lines);
                }
                _ => {}
            }
        }
        (reader.blocks, reader.features)
    }

    fn start(&mut self, tag: &Tag, lines: (u32, u32)) {
        let sink = match tag {
            // A paragraph in a list item is part of the item.
            Tag::Paragraph if self.sink().is_some_and(|at| self.blocks[at].kind == Kind::Item) => {
                Sink::Outer
            }
            Tag::Paragraph => self.block(Kind::Paragraph, lines),
            Tag::Item => self.block(Kind::Item, lines),
            Tag::TableCell => self.block(Kind::Cell, lines),
            Tag::Heading { level, .. } => self.block(Kind::Heading(*level), lines),
            Tag::BlockQuote(_) => {
                self.quotes += 1;
                Sink::Outer
            }
            Tag::Link { .. } => {
                if let Some(at) = self.sink() {
                    self.blocks[at].linked = true;
                }
                Sink::Outer
            }
            Tag::Table(_) => {
                self.block(Kind::Other, lines);
                Sink::Outer
            }
            Tag::CodeBlock(_) | Tag::HtmlBlock => {
                self.block(Kind::Other, lines);
                Sink::Nowhere
            }
            Tag::Image { .. } => Sink::Nowhere,
            Tag::List(_) => {
                self.lists += usize::from(self.depth == 0);
                self.depth += 1;
                Sink::Outer
            }
            _ => Sink::Outer,
        };
        self.open.push(sink);
    }

    fn end(&mut self, tag: TagEnd) {
        self.quotes -= usize::from(matches!(tag, TagEnd::BlockQuote(_)));
        self.depth -= usize::from(matches!(tag, TagEnd::List(_)));
        // A paragraph with no words holds only pictures or badges.
        if let Some(Sink::Block(at)) = self.open.pop()
            && self.blocks[at].kind == Kind::Paragraph
            && self.blocks[at].words() == 0
        {
            self.blocks[at].kind = Kind::Other;
        }
    }

    /// Adds `text`, or a code span when `code`, to the block it goes to.
    fn text(&mut self, text: &str, code: bool) {
        let Some(at) = self.sink() else { return };
        let block = &mut self.blocks[at];
        if code {
            block.keyed |= block.text.trim().is_empty();
            block.text.push_str(" `code` ");
        } else {
            block.text.push_str(text);
        }
    }

    /// The block that text goes to now, if any.
    fn sink(&self) -> Option<usize> {
        for sink in self.open.iter().rev() {
            match sink {
                Sink::Block(at) => return Some(*at),
                Sink::Nowhere => return None,
                Sink::Outer => {}
            }
        }
        None
    }

    fn block(&mut self, kind: Kind, lines: (u32, u32)) -> Sink {
        let (text, list, keyed) = (String::new(), self.lists, false);
        self.blocks.push(Block {
            kind,
            lines,
            text,
            list,
            keyed,
            quoted: self.quotes > 0,
            linked: false,
        });
        Sink::Block(self.blocks.len() - 1)
    }
}

/// The words of `text`: each run between spaces that holds a letter or a digit.
fn words(text: &str) -> usize {
    text.split_whitespace().filter(|word| word.chars().any(char::is_alphanumeric)).count()
}

/// The sentences of `text`. A sentence ends at a word that ends with `.`, `!`
/// or `?`, maybe before a bracket or a quote, when the next word starts one.
fn sentences(text: &str) -> usize {
    if words(text) == 0 {
        return 0;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    1 + words.windows(2).filter(|pair| ends(pair[0]) && begins(pair[1])).count()
}

/// Whether `word` can end a sentence: it is no abbreviation such as `e.g.`.
fn ends(word: &str) -> bool {
    let word = word.trim_end_matches([')', ']', '"', '\'', '*', '_']);
    let Some(stop) = word.chars().last().filter(|last| matches!(last, '.' | '!' | '?')) else {
        return false;
    };
    let bare = word.trim_start_matches(|c: char| !c.is_alphanumeric()).trim_end_matches('.');
    stop != '.' || !ABBREVIATIONS.iter().any(|abbreviation| abbreviation.eq_ignore_ascii_case(bare))
}

/// Whether `word` can begin a sentence.
fn begins(word: &str) -> bool {
    word.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit() || "([\"'`".contains(c))
}

/// What a check finds, and where.
#[derive(Clone, Copy)]
enum Check {
    Paragraph,
    List,
    Stretch,
    Cell,
    Heading,
    Advice(Lint, &'static str),
}

impl Check {
    /// Its name in a key.
    fn name(self) -> &'static str {
        match self {
            Check::Paragraph => "paragraph",
            Check::List => "list",
            Check::Stretch => "stretch",
            Check::Cell => "cell",
            Check::Heading => "heading",
            Check::Advice(lint, _) => lint.name(),
        }
    }

    fn help(self) -> &'static str {
        match self {
            Check::Paragraph => {
                "keep one topic in a paragraph: make parallel points a list, and move the explanation to docs/ with a link to it"
            }
            Check::List => {
                "give each item one sentence; when the items have the same parts, make them a table"
            }
            Check::Stretch => {
                "give the reader something to scan, such as an example, a list or a table, and move the explanation to docs/ with a link to it"
            }
            Check::Cell => {
                "keep one sentence in the cell, and move the details to a note or to docs/"
            }
            Check::Heading => "name one thing in the heading, and list the others under it",
            Check::Advice(_, help) => help,
        }
    }
}

/// A place that a reader cannot scan: the first check that finds it, and
/// what the others say.
struct Found {
    check: Check,
    lines: (u32, u32),
    message: String,
    notes: Vec<String>,
}

impl Found {
    fn new(check: Check, lines: (u32, u32), message: String) -> Found {
        Found { check, lines, message, notes: Vec::new() }
    }
}

fn report(readme: &Document, enabled: &dyn Fn(Lint) -> bool) -> Vec<Diagnostic> {
    let (blocks, features) = Reader::read(&readme.text, enabled);
    let mut found = Vec::new();
    if enabled(Lint::WallOfText) {
        found.extend(blocks.iter().filter_map(block));
        found.extend(lists(&blocks));
        found.extend(stretches(&blocks));
    }
    let mut found = merged(found);
    readme::check(&blocks, &features, enabled, &mut found);
    let lines: Vec<&str> = readme.text.lines().collect();
    // By key, the first place, and the lines of the others.
    let mut places: Vec<(String, Found, Vec<u32>)> = Vec::new();
    for place in found {
        let key = format!(
            "{}#{}:{}",
            readme.path,
            section(&blocks, &lines, place.lines.0),
            place.check.name()
        );
        match places.iter_mut().find(|(other, ..)| *other == key) {
            Some((_, _, also)) => also.push(place.lines.0),
            None => places.push((key, place, Vec::new())),
        }
    }
    let location = |line| Location { file: readme.path.clone(), line };
    places
        .into_iter()
        .map(|(key, place, also)| {
            let size = 1 + also.len();
            let mut notes = Vec::new();
            if !also.is_empty() {
                let also: Vec<String> =
                    also.into_iter().map(|line| clickable(&location(line))).collect();
                notes.push(format!("also at {}", listed(&also)));
            }
            notes.extend(place.notes);
            notes.push(place.check.help().to_owned());
            let (first, last) = place.lines;
            let quoted =
                lines.iter().skip(first as usize - 1).take((last - first + 1).min(6) as usize);
            Diagnostic {
                lint: match place.check {
                    Check::Advice(lint, _) => lint,
                    _ => Lint::WallOfText,
                },
                key,
                message: place.message,
                location: Some(location(first)),
                notes,
                picture: Picture::Quote(quoted.map(|line| (*line).to_owned()).collect()),
                size,
                files: BTreeSet::new(),
                weight: 0,
            }
        })
        .collect()
}

/// What the checks of one block find: a long paragraph or cell, or a heading that lists.
fn block(block: &Block) -> Option<Found> {
    let (words, sentences) = (block.words(), block.sentences());
    match block.kind {
        Kind::Paragraph
            if words > Limit::ParagraphWords.get()
                || sentences > Limit::ParagraphSentences.get() =>
        {
            let message = format!(
                "a paragraph of {words} words in {sentences} sentences: readers skip a wall of text"
            );
            Some(Found::new(Check::Paragraph, block.lines, message))
        }
        Kind::Cell if words > Limit::CellWords.get() || sentences > Limit::CellSentences.get() => {
            let message = format!(
                "a table cell of {words} words in {sentences} sentences: a cell holds one fact"
            );
            Some(Found::new(Check::Cell, block.lines, message))
        }
        Kind::Heading(_) => {
            let commas = outside_parentheses(&block.text).matches(',').count();
            let message =
                format!("a heading that lists {} things: a heading names one", commas + 1);
            (commas >= Limit::HeadingCommas.get())
                .then(|| Found::new(Check::Heading, block.lines, message))
        }
        _ => None,
    }
}

/// `text` without what it holds in parentheses.
fn outside_parentheses(text: &str) -> String {
    let mut depth = 0usize;
    let mut outside = String::new();
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => outside.push(c),
            _ => {}
        }
    }
    outside
}

/// Each list whose items are paragraphs.
fn lists(blocks: &[Block]) -> Vec<Found> {
    let items = blocks.iter().filter(|block| block.kind == Kind::Item);
    let mut lists: Vec<Vec<&Block>> = Vec::new();
    for item in items {
        match lists.last_mut() {
            Some(list) if list[0].list == item.list => list.push(item),
            _ => lists.push(vec![item]),
        }
    }
    lists.into_iter().filter_map(|list| paragraphs(&list)).collect()
}

/// What the check of `list` finds, if its items are paragraphs.
fn paragraphs(list: &[&Block]) -> Option<Found> {
    let long = list.iter().filter(|item| item.sentences() >= Limit::ItemSentences.get()).count();
    if long < Limit::LongItems.get() {
        return None;
    }
    let lines = (list[0].lines.0, list[list.len() - 1].lines.1);
    let message = format!(
        "{long} of the {} items of a list hold {} sentences or more: readers skip a wall of text",
        list.len(),
        Limit::ItemSentences.get()
    );
    let mut found = Found::new(Check::List, lines, message);
    let keyed = list.iter().filter(|item| item.keyed).count();
    if keyed >= Limit::LongItems.get() && 2 * keyed >= list.len() {
        let note = format!(
            "{keyed} of its {} items start with a code span: a table keyed by it reads faster",
            list.len()
        );
        found.notes.push(note);
    }
    Some(found)
}

/// Each stretch of prose with nothing to scan in it, if it is too long.
fn stretches(blocks: &[Block]) -> Vec<Found> {
    let mut found = Vec::new();
    for stretch in blocks.split(|block| !block.prose()) {
        let words: usize = stretch.iter().map(Block::words).sum();
        if words > Limit::StretchWords.get() {
            let lines = (stretch[0].lines.0, stretch[stretch.len() - 1].lines.1);
            let message = format!(
                "{words} words with no heading, short list, table, code or picture between them: readers skip a wall of text"
            );
            found.push(Found::new(Check::Stretch, lines, message));
        }
    }
    found
}

/// `found` with each place once: what overlaps another place is a note of it.
fn merged(mut found: Vec<Found>) -> Vec<Found> {
    found.sort_by_key(|found| found.lines);
    let mut places: Vec<Found> = Vec::new();
    for one in found {
        match places.last_mut() {
            Some(place) if one.lines.0 <= place.lines.1 => {
                place.lines.1 = place.lines.1.max(one.lines.1);
                place.notes.push(one.message);
                place.notes.extend(one.notes);
            }
            _ => places.push(one),
        }
    }
    places
}

/// The anchor that GitHub gives the heading over `line`: empty before the first heading.
fn section(blocks: &[Block], lines: &[&str], line: u32) -> String {
    let heading = blocks
        .iter()
        .rev()
        .find(|block| matches!(block.kind, Kind::Heading(_)) && block.lines.0 <= line);
    let Some(heading) = heading else { return String::new() };
    let text = lines[heading.lines.0 as usize - 1].trim_start_matches('#').trim();
    let lower = text.to_lowercase();
    let anchor = lower.chars().filter_map(|c| match c {
        ' ' => Some('-'),
        c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
        _ => None,
    });
    anchor.collect()
}
