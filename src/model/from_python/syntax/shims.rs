//! Separate explicit deprecation from compatibility notes attached to a declaration.

use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor};
use ruff_python_ast::{Expr, Stmt};
use ruff_text_size::Ranged;

use super::comments::Line;
use crate::model::from_python::definitions::last_name;
use crate::model::from_python::{Origin, Source};
use crate::model::{Finding, Smell};

pub(super) fn find(
    source: &Source,
    body: &[Stmt],
    comments: &[Line],
    origin: &Origin,
) -> Vec<Finding> {
    let mut scan = Deprecations {
        source,
        names: Vec::new(),
        explicit: Vec::new(),
        notes: Vec::new(),
        comments,
    };
    scan.docstring(body);
    scan.visit_body(body);
    let mut hits = origin.findings(Smell::CompatShim, scan.explicit);
    let mut notes = origin.findings(Smell::CompatComment, scan.notes);
    notes.retain(|note| !hits.iter().any(|hit| hit.key == note.key));
    hits.extend(notes);
    hits
}

type Mark = (String, String, (u32, String));

struct Deprecations<'a> {
    source: &'a Source<'a>,
    names: Vec<(&'a str, bool)>,
    explicit: Vec<Mark>,
    notes: Vec<Mark>,
    comments: &'a [Line],
}

impl Deprecations<'_> {
    fn mark(&self, at: u32, message: &str) -> Mark {
        let key = self.names.iter().flat_map(|&(name, _)| [".", name]).collect();
        (key, message.to_owned(), (at, self.source.text_of(at).trim().to_owned()))
    }

    fn note(&mut self, at: u32, text: &str) {
        let text = text.to_ascii_lowercase().replace('-', " ");
        if text.contains("backward compat")
            || text.contains("backwards compat")
            || (["legacy", "shim", "alias"].iter().any(|word| text.contains(word))
                && (text.contains("for old ") || text.contains("for callers")))
        {
            self.notes.push(self.mark(at, "a note mentions compatibility with old callers"));
        }
    }

    fn docstring(&mut self, body: &[Stmt]) {
        let Some(Stmt::Expr(stmt)) = body.first() else { return };
        let Some(doc) = stmt.value.as_string_literal_expr() else { return };
        let text = doc.value.to_str().trim_start();
        let first = text.lines().next().unwrap_or_default();
        let at = self.source.line(stmt.start());
        let label =
            first.trim_start_matches("> ").split(['.', ':', ',']).next().unwrap_or_default();
        if label.eq_ignore_ascii_case("deprecated")
            || label.eq_ignore_ascii_case("soft-deprecated")
            || text.lines().any(|line| line.trim_start().starts_with(".. deprecated::"))
        {
            self.explicit.push(self.mark(at, "the docstring marks this API as deprecated"));
        } else {
            self.note(at, first);
        }
    }
}

fn deprecated(expr: &Expr) -> bool {
    last_name(expr) == Some("deprecated")
        || expr.as_call_expr().is_some_and(|call| {
            call.arguments.keywords.iter().any(|kw| {
                kw.arg.as_deref() == Some("deprecated")
                    && kw.value.as_boolean_literal_expr().is_some_and(|flag| flag.value)
            })
        })
}

impl<'a> SourceOrderVisitor<'a> for Deprecations<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        let (name, function) = match stmt {
            Stmt::FunctionDef(f) => (f.name.as_str(), true),
            Stmt::ClassDef(c) => (c.name.as_str(), false),
            Stmt::Assign(a)
                if !self.names.last().is_some_and(|(_, f)| *f)
                    && let [Expr::Name(n)] = a.targets.as_slice() =>
            {
                (n.id.as_str(), false)
            }
            Stmt::AnnAssign(a)
                if !self.names.last().is_some_and(|(_, f)| *f)
                    && let Expr::Name(n) = a.target.as_ref() =>
            {
                (n.id.as_str(), false)
            }
            _ => return source_order::walk_stmt(self, stmt),
        };
        self.names.push((name, function));
        let at = self.source.line(stmt.start());
        if let Ok(i) = self.comments.binary_search_by_key(&(at - 1), |line| line.at) {
            let line = &self.comments[i];
            if self.source.text_of(line.at).trim_start().starts_with('#') {
                self.note(line.at, &line.text);
            }
        }
        let definition = match stmt {
            Stmt::FunctionDef(f) => Some((&f.decorator_list, &f.body)),
            Stmt::ClassDef(c) => Some((&c.decorator_list, &c.body)),
            _ => None,
        };
        if let Some((decorators, body)) = definition {
            for decorator in decorators.iter().filter(|d| deprecated(&d.expression)) {
                self.explicit.push(self.mark(
                    self.source.line(decorator.start()),
                    "a decorator marks this API as deprecated",
                ));
            }
            self.docstring(body);
        }
        source_order::walk_stmt(self, stmt);
        self.names.pop();
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Call(call) = expr
            && last_name(&call.func) == Some("warn")
        {
            let category = call
                .arguments
                .find_argument("category", 1)
                .and_then(|arg| last_name(arg.value()))
                .or_else(|| {
                    let message =
                        call.arguments.find_argument("message", 0)?.value().as_call_expr()?;
                    last_name(&message.func)
                });
            if let Some(
                warning @ ("DeprecationWarning" | "FutureWarning" | "PendingDeprecationWarning"),
            ) = category
            {
                self.explicit.push(
                    self.mark(
                        self.source.line(call.start()),
                        &format!("this code emits `{warning}`"),
                    ),
                );
            }
        }
        source_order::walk_expr(self, expr);
    }
}
