//! The smells that one module's syntax shows by itself, with no types and no
//! references to other modules: what its comments say, its compat shims, its
//! guards of imports, and what the methods of its classes do with their state.
//! Of other modules, it knows only which methods override a base's.

mod comments;
mod guards;
mod shims;
mod state;

use std::collections::HashSet;

use ruff_python_ast::Stmt;
use ruff_python_ast::token::Tokens;
use ruff_text_size::Ranged;

use super::environment::Required;
use super::{Origin, Source};
use crate::model::{Finding, NodeId, Paragraph};

/// What the syntax of the modules shows, read one module at a time.
pub(super) struct Syntax {
    findings: Vec<Finding>,
    /// By module, its comment and docstring lines.
    lines: Vec<(Origin, Vec<comments::Line>)>,
    paragraphs: Vec<Paragraph>,
    /// By module and name, the methods that override a method of a base class.
    overriding: HashSet<(NodeId, String)>,
}

impl Syntax {
    pub(super) fn new(overriding: HashSet<(NodeId, String)>) -> Syntax {
        Syntax { findings: Vec::new(), lines: Vec::new(), paragraphs: Vec::new(), overriding }
    }

    /// Reads the module of `origin`: its `source`, `tokens` and `body`. `required` is what the
    /// project always has.
    pub(super) fn read(
        &mut self,
        source: &Source,
        tokens: &Tokens,
        body: &[Stmt],
        required: &Required,
        origin: Origin,
    ) {
        let found = comments::read(source, tokens, body);
        self.findings.extend(shims::find(source, body, &found, &origin));
        self.findings.extend(guards::find(body, required, source, &origin));
        self.findings.extend(state::find(body, source, &origin, &self.overriding));
        let owners = owners(body, source, &origin.name);
        // The comments above the first statement are the file's header: a license, a change log.
        let start = body.first().map_or(u32::MAX, |first| source.line(first.start()));
        let paragraphs =
            comments::paragraphs(&found).into_iter().filter(|(lines, _)| lines.0 > start);
        for (lines, text) in paragraphs {
            // The innermost class or function that holds it, or the module.
            let owner =
                owners.iter().rev().find(|(first, last, _)| (*first..=*last).contains(&lines.0));
            let owner = owner.map_or(&origin.name, |(_, _, name)| name).clone();
            let (module, file) = (origin.node, origin.file);
            let quote = source.quote(lines.0, lines.1);
            self.paragraphs.push(Paragraph { owner, module, file, lines, text, quote });
        }
        self.lines.push((origin, found));
    }

    /// The findings of all the modules read, and the paragraphs of their
    /// comments and docstrings. A comment can use a label that another module
    /// defines.
    pub(super) fn settle(mut self) -> (Vec<Finding>, Vec<Paragraph>) {
        let lines = self.lines.iter().flat_map(|(_, found)| found);
        let defined: HashSet<String> = lines.filter_map(comments::defined).collect();
        for (origin, found) in &self.lines {
            self.findings.extend(comments::noise(found, &defined, origin));
        }
        (self.findings, self.paragraphs)
    }
}

/// The classes and functions of `body`, each with its first and last line and
/// its name under `module`, the outer ones first.
fn owners(body: &[Stmt], source: &Source, module: &str) -> Vec<(u32, u32, String)> {
    let mut found = Vec::new();
    for stmt in body {
        let (name, inner) = match stmt {
            Stmt::ClassDef(class) => (&class.name, &class.body),
            Stmt::FunctionDef(function) => (&function.name, &function.body),
            _ => continue,
        };
        let name = format!("{module}.{name}");
        let lines = (source.line(stmt.start()), source.line(stmt.end()));
        found.push((lines.0, lines.1, name.clone()));
        found.extend(owners(inner, source, &name));
    }
    found
}
