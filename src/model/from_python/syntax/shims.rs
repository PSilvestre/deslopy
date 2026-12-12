//! `compat-shim`: code kept only for old callers. Such code says so: a comment
//! or a docstring calls it deprecated, legacy, a shim, or there for backward
//! compatibility; it warns of its own deprecation; or `@deprecated` marks it.
//! A comment that names whose legacy it is speaks of other code: "JAX's
//! legacy spelling", "the legacy `DLPack` capsule". So does a name:
//! `JAX_LEGACY_PRNG`.
//! A finding is about the innermost definition that holds the place, with the
//! comments over it: a function, a class, or a name a module or class binds.

use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor};
use ruff_python_ast::{Expr, Stmt};
use ruff_text_size::Ranged;

use super::comments::Line;
use crate::model::from_python::definitions::last_name;
use crate::model::from_python::{Origin, Source};
use crate::model::{Finding, Smell};

/// Words by which a comment says code is kept for old callers.
const SAYS: [&str; 6] =
    ["backward compat", "backwards compat", "deprecated", "legacy", "shim", "shims"];

/// The word of [`SAYS`] that `comment` says of the code it is about. Part
/// of a name, `JAX_LEGACY_PRNG`, is no word. It says it of other code when
/// it names its owner: with a possessive before the word, or a name after
/// it, a word in capitals and small letters.
fn says(comment: &str) -> Option<&'static str> {
    let lower = comment.to_ascii_lowercase().replace('-', " ");
    let compatibility = [
        "compat",
        "legacy api",
        "for legacy",
        "for callers",
        "legacy callers",
        "for old ",
        "for older ",
        "alias",
        "retained",
        "will be removed",
        "for removal",
    ]
    .iter()
    .any(|clue| lower.contains(clue));
    SAYS.into_iter().find(|says| {
        if matches!(*says, "legacy" | "shim" | "shims") && !compatibility {
            return false;
        }
        lower.match_indices(says).any(|(at, _)| {
            let identifier = |c: char| c.is_alphanumeric() || c == '_';
            // The stem covers "compat", "compatible" and "compatibility".
            let suffix = &lower[at + says.len()..];
            let stem = says.ends_with("compat") && suffix.starts_with('i');
            let joined =
                comment[..at].ends_with(identifier) || (!stem && suffix.starts_with(identifier));
            let before = comment[..at].split_whitespace().next_back();
            let owned = before.is_some_and(|word| word.ends_with("'s") || word.ends_with("’s"));
            let (word, after) = comment[at..].split_once(char::is_whitespace).unwrap_or_default();
            let named = after.split_whitespace().next().is_some_and(|next| {
                next.starts_with(char::is_uppercase) && next.contains(char::is_lowercase)
            });
            let negated = before.is_some_and(|word| word.eq_ignore_ascii_case("not"));
            let other = negated || owned || (named && word.ends_with(char::is_alphanumeric));
            !(joined || other)
        })
    })
}

/// The warnings by which code says it will go.
const WARNINGS: [&str; 3] = ["DeprecationWarning", "FutureWarning", "PendingDeprecationWarning"];

/// A finding for each definition in `body` that is kept for old callers.
pub(super) fn find(
    source: &Source,
    body: &[Stmt],
    comments: &[Line],
    origin: &Origin,
) -> Vec<Finding> {
    let mut definitions =
        Definitions { source, names: Vec::new(), found: Vec::new(), marks: Vec::new() };
    definitions.visit_body(body);
    let mut marks = definitions.marks;
    // Parameter descriptions and change notes can describe a different API.
    let mut detail = None;
    for comment in comments {
        let text = comment.text.trim_start();
        let indent = comment.text.len() - text.len();
        if text.starts_with(":param ")
            || text.starts_with("deprecated:")
            || text.starts_with("shim:")
            || text.starts_with(".. versionchanged::")
            || text.starts_with(".. versionadded::")
        {
            detail = Some(indent);
            continue;
        }
        if detail.is_some_and(|start| indent > start) && !text.starts_with('#') {
            continue;
        }
        detail = None;
        if let Some(says) = says(&comment.text) {
            marks.push((comment.at, format!("a comment says \"{says}\"")));
        }
    }
    marks.sort();
    let mut found = Vec::new();
    for (at, why) in marks {
        let holds = |span: &&Span| (span.first..=span.last).contains(&at);
        let name = definitions.found.iter().filter(holds).max_by_key(|span| span.first);
        let (key, about) = match name {
            Some(span) => (format!(".{}", span.name), format!("`{}.{}`", origin.name, span.name)),
            None => (String::new(), format!("`{}`", origin.name)),
        };
        let quote = source.text_of(at).trim().to_owned();
        let message = format!("{about} is kept for old callers: {why}");
        found.push((key, message, (at, quote)));
    }
    origin.findings(Smell::CompatShim, found)
}

/// A definition's lines, with the comments and decorators over it.
struct Span {
    first: u32,
    last: u32,
    name: String,
}

struct Definitions<'a> {
    source: &'a Source<'a>,
    /// The names of the classes and functions that hold the code being read,
    /// each with whether it is a function.
    names: Vec<(&'a str, bool)>,
    found: Vec<Span>,
    /// The lines that warn of a deprecation, or mark it, and how.
    marks: Vec<(u32, String)>,
}

impl Definitions<'_> {
    fn define(&mut self, name: &str, stmt: &Stmt) {
        let mut first = self.source.line(stmt.start());
        while first > 1 && self.source.text_of(first - 1).trim_start().starts_with(['#', '@']) {
            first -= 1;
        }
        let outer = self.names.iter().map(|(name, _)| *name);
        let name = outer.chain([name]).collect::<Vec<_>>().join(".");
        self.found.push(Span { first, last: self.source.line(stmt.end()), name });
    }
}

impl<'a> SourceOrderVisitor<'a> for Definitions<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        let decorators = match stmt {
            Stmt::FunctionDef(function) => {
                Some((function.name.as_str(), &function.decorator_list, true))
            }
            Stmt::ClassDef(class) => Some((class.name.as_str(), &class.decorator_list, false)),
            _ => None,
        };
        if let Some((name, decorators, function)) = decorators {
            self.define(name, stmt);
            for decorator in
                decorators.iter().filter(|d| last_name(&d.expression) == Some("deprecated"))
            {
                self.marks.push((
                    self.source.line(decorator.start()),
                    "`@deprecated` marks it".to_owned(),
                ));
            }
            self.names.push((name, function));
            source_order::walk_stmt(self, stmt);
            self.names.pop();
            return;
        }
        let target = match stmt {
            Stmt::Assign(assign) => assign.targets.first(),
            Stmt::AnnAssign(assign) => Some(&*assign.target),
            _ => None,
        };
        let in_function = self.names.last().is_some_and(|(_, function)| *function);
        if let Some(Expr::Name(name)) = target
            && !in_function
        {
            self.define(&name.id, stmt);
        }
        source_order::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Call(call) = expr
            && last_name(&call.func) == Some("warn")
        {
            let (args, keywords) = (&call.arguments.args, &call.arguments.keywords);
            let values = args.iter().chain(keywords.iter().map(|keyword| &keyword.value));
            if let Some(warning) = values.filter_map(last_name).find(|name| WARNINGS.contains(name))
            {
                self.marks
                    .push((self.source.line(call.start()), format!("it warns with `{warning}`")));
            }
        }
        source_order::walk_expr(self, expr);
    }
}
