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

use super::environment::Required;
use super::{Origin, Source};
use crate::model::{Finding, NodeId};

/// What the syntax of the modules shows, read one module at a time.
pub(super) struct Syntax {
    findings: Vec<Finding>,
    /// By module, its comment and docstring lines.
    lines: Vec<(Origin, Vec<comments::Line>)>,
    /// By module and name, the methods that override a method of a base class.
    overriding: HashSet<(NodeId, String)>,
}

impl Syntax {
    pub(super) fn new(overriding: HashSet<(NodeId, String)>) -> Syntax {
        Syntax { findings: Vec::new(), lines: Vec::new(), overriding }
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
        self.lines.push((origin, found));
    }

    /// The findings of all the modules read. A comment can use a label that
    /// another module defines.
    pub(super) fn settle(mut self) -> Vec<Finding> {
        let lines = self.lines.iter().flat_map(|(_, found)| found);
        let defined: HashSet<String> = lines.filter_map(comments::defined).collect();
        for (origin, found) in &self.lines {
            self.findings.extend(comments::noise(found, &defined, origin));
        }
        self.findings
    }
}
