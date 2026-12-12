//! Optional checks for the introduction and the organization of a README.

use std::collections::HashMap;

use pulldown_cmark::{CodeBlockKind, Event, Tag};

use super::{Block, Check, Found, Kind, Limit, Lint};

#[derive(Default)]
pub(super) struct Features {
    first: Option<u32>,
    badges: Vec<u32>,
}

impl Features {
    pub(super) fn observe(&mut self, event: &Event<'_>, line: u32, source: &str) {
        match event {
            Event::Start(Tag::Image { dest_url, .. }) if badge(dest_url) => {
                self.badges.push(line);
            }
            Event::Html(html) | Event::InlineHtml(html)
                if !html.trim_start().starts_with("<!--") =>
            {
                let html = html.to_ascii_lowercase();
                for tag in html.split("<img ").skip(1) {
                    if let Some((attrs, _)) = tag.split_once('>')
                        && badge(attrs)
                    {
                        self.badges.push(line);
                    }
                }
            }
            _ => {}
        }
        if self.first.is_none() && example(event, source) {
            self.first = Some(line);
        }
    }
}

fn example(event: &Event<'_>, source: &str) -> bool {
    const LANGUAGES: [&str; 9] =
        ["sh", "bash", "shell", "console", "python", "py", "pycon", "zsh", "powershell"];
    match event {
        Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
            let lang = info.split_whitespace().next().unwrap_or_default();
            let body = source.lines().skip(1).map(str::trim).find(|line| {
                !line.is_empty() && !line.starts_with("```") && !line.starts_with("~~~")
            });
            body.is_some_and(|line| LANGUAGES.contains(&lang) || command(line))
        }
        Event::Start(Tag::CodeBlock(CodeBlockKind::Indented)) => command(source.trim()),
        Event::Code(code) => command(code),
        _ => false,
    }
}

fn command(text: &str) -> bool {
    ["$ ", ">>> ", "pip ", "pipx ", "python ", "python3 ", "uv ", "uvx ", "import ", "from "]
        .iter()
        .any(|prefix| text.starts_with(prefix))
}

fn badge(url: &str) -> bool {
    ["shields.io/", "/badge/", "/badges/", "badge.svg", "badge.png", "badgen.net/"]
        .iter()
        .any(|part| url.contains(part))
}

pub(super) fn check(
    blocks: &[Block],
    features: &Features,
    enabled: &dyn Fn(Lint) -> bool,
    found: &mut Vec<Found>,
) {
    if enabled(Lint::EmptyClaim) {
        found.extend(blocks.iter().filter(|b| !b.linked && !b.quoted).filter_map(|block| {
            let claim = claim(&block.text)?;
            Some(Found::new(
                Check::Advice(
                    Lint::EmptyClaim,
                    "give a measurement, link to evidence, or remove the claim",
                ),
                block.lines,
                format!("the README says “{claim}” without a measurement or link"),
            ))
        }));
    }
    if enabled(Lint::RepeatedPitch) {
        pitches(blocks, found);
    }
    if enabled(Lint::SectionBloat) {
        sections(blocks, found);
    }
    if enabled(Lint::BuriedQuickstart)
        && let Some(line) = features.first
    {
        let intro: usize =
            blocks.iter().filter(|b| narrative(b) && b.lines.1 < line).map(Block::words).sum();
        if intro > Limit::IntroWords.get() {
            found.push(Found::new(
                Check::Advice(Lint::BuriedQuickstart, "move a short working example near the top"),
                (line, line),
                format!("{intro} words precede the first command or example"),
            ));
        }
    }
    if enabled(Lint::BadgeSoup) {
        for cluster in features.badges.chunk_by(|a, b| b.saturating_sub(*a) <= 3) {
            if cluster.len() > Limit::Badges.get() {
                found.push(Found::new(
                    Check::Advice(
                        Lint::BadgeSoup,
                        "keep the most useful badges and link to the rest",
                    ),
                    (cluster[0], cluster[cluster.len() - 1]),
                    format!("the README groups {} badges together", cluster.len()),
                ));
            }
        }
    }
}

fn narrative(block: &Block) -> bool {
    !block.quoted && matches!(block.kind, Kind::Paragraph | Kind::Item)
}

/// Only the introduction supplies descriptions. Later sections often repeat instructions or release notes.
fn pitches(blocks: &[Block], found: &mut Vec<Found>) {
    let mut first = HashMap::new();
    let (mut section, mut words) = (0, 0);
    for block in blocks {
        if matches!(block.kind, Kind::Heading(_)) && !block.quoted {
            section = block.lines.0;
        }
        if !narrative(block) {
            continue;
        }
        for sentence in block.text.split(['.', '!', '?']) {
            let count = super::words(sentence);
            words += count;
            if count < Limit::PitchWords.get() || sentence.contains("`code`") {
                continue;
            }
            let phrase = sentence.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
            if let Some(&(original, line)) = first.get(&phrase) {
                if section != original {
                    found.push(Found::new(
                        Check::Advice(
                            Lint::RepeatedPitch,
                            "keep the description once and use this section for details",
                        ),
                        block.lines,
                        format!("this section repeats an introductory sentence from line {line}"),
                    ));
                    break;
                }
            } else if words <= 100 {
                first.insert(phrase, (section, block.lines.0));
            }
        }
    }
}

fn claim(text: &str) -> Option<&'static str> {
    const CLAIMS: [&str; 5] = [
        "blazing fast",
        "blazingly fast",
        "production ready",
        "seamless integration",
        "lightning fast",
    ];
    let lower = text.to_lowercase().replace('’', "'").replace("n't", " not");
    for sentence in lower.split(['.', '!', '?']) {
        if sentence.chars().any(|c| c.is_ascii_digit()) || sentence.contains('"') {
            continue;
        }
        let words: Vec<_> =
            sentence.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        if words.iter().any(|word| matches!(*word, "not" | "never" | "non")) {
            continue;
        }
        if let Some(phrase) = CLAIMS.into_iter().find(|phrase| {
            words.windows(2).any(|pair| pair.iter().copied().eq(phrase.split_whitespace()))
        }) {
            return Some(phrase);
        }
    }
    None
}

/// A run ends at a different heading level or a section with something else to scan.
fn sections(blocks: &[Block], found: &mut Vec<Found>) {
    let mut run = 0;
    let mut start = 0;
    let mut previous = None;
    let mut rest = blocks;
    while let Some((heading, tail)) = rest.split_first() {
        let end =
            tail.iter().position(|b| matches!(b.kind, Kind::Heading(_))).unwrap_or(tail.len());
        let (body, next) = tail.split_at(end);
        rest = next;
        let Kind::Heading(level) = heading.kind else { continue };
        if previous != Some(level) {
            run = 0;
        }
        previous = Some(level);
        if heading.quoted
            || heading.text.ends_with('?')
            || !matches!(body, [] | [Block { kind: Kind::Paragraph, .. }])
            || body.iter().any(|b| b.words() > Limit::SectionWords.get() || b.linked || b.quoted)
        {
            run = 0;
            continue;
        }
        if run == 0 {
            start = heading.lines.0;
        }
        run += 1;
        if run == Limit::ShortSections.get() {
            found.push(Found::new(
                Check::Advice(Lint::SectionBloat, "combine short sections into a list or table"),
                (start, heading.lines.0),
                format!("at least {run} consecutive headings introduce very short sections"),
            ));
        }
    }
}
