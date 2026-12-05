//! `time-in-test`: a test that waits for real time to pass, or reads the real
//! clock. A test that waits a while for something to happen is slow when it
//! passes, and fails when the machine is busy. One that reads the clock checks
//! something else on each run. Either way, the test guesses at a timing that
//! the code under test does not tell it. The fix is for the code to tell it:
//! by something the test can wait on, which says the work is done, or by a
//! clock passed in, which the test sets.
//!
//! A test is the outermost function that holds the calls, with the classes
//! around it, or its module: a function written in a test is part of it. ty
//! says what a call calls, however the code imports it. It asks ty only of
//! the calls of a name that a clock has, or that an import of a clock's
//! package binds, in a module that imports one.
//! A wait of zero only yields, and is no use of the clock. A fake clock
//! (`freeze_time`, `travel`) in a test, on it, or in its module covers the
//! calls in it.

use std::collections::HashSet;

use ruff_db::files::File;
use ruff_db::source::source_text;
use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor};
use ruff_python_ast::{Expr, ExprCall, Number, Stmt};
use ruff_text_size::Ranged;
use ty_python_semantic::{HasType, SemanticModel};

use super::definitions::statements;
use super::{Origin, Source};
use crate::model::{Finding, Smell};

/// What keeps time, by the package that defines it and its name: `time.sleep`,
/// `datetime.datetime.now`. A fake clock is `false`.
const CLOCKS: [(&str, &str, bool); 13] = [
    ("time", "sleep", true),
    ("time", "time", true),
    ("time", "time_ns", true),
    ("time", "monotonic", true),
    ("time", "monotonic_ns", true),
    ("time", "perf_counter", true),
    ("time", "perf_counter_ns", true),
    ("asyncio", "sleep", true),
    ("datetime", "now", true),
    ("datetime", "utcnow", true),
    ("datetime", "today", true),
    ("freezegun", "freeze_time", false),
    ("time_machine", "travel", false),
];

/// A finding for each test of the module of `origin`, whose syntax is `body`,
/// that uses the real clock. `project` holds the files of the project.
pub(super) fn find(
    model: &SemanticModel<'_>,
    project: &HashSet<File>,
    body: &[Stmt],
    origin: &Origin,
) -> Vec<Finding> {
    let Some(names) = names(body) else { return Vec::new() };
    let mut calls =
        Calls { model, project, names, holder: Vec::new(), in_function: false, found: Vec::new() };
    calls.visit_body(body);
    let text = source_text(model.db(), model.file());
    let index = model.line_index();
    let source = Source::new(&text, &index);
    let found = calls.found;
    let faked: Vec<&Vec<String>> =
        found.iter().filter(|call| !call.real).map(|call| &call.holder).collect();
    let real = found
        .iter()
        .filter(|call| call.real && !faked.iter().any(|fake| call.holder.starts_with(fake)));
    let mut tests: Vec<(&Vec<String>, Vec<&Call>)> = Vec::new();
    for call in real {
        match tests.iter_mut().find(|(holder, _)| *holder == &call.holder) {
            Some((_, calls)) => calls.push(call),
            None => tests.push((&call.holder, vec![call])),
        }
    }
    let findings = tests.into_iter().map(|(holder, calls)| {
        let what: String = holder.iter().flat_map(|name| [".", name.as_str()]).collect();
        let mut written: Vec<&str> = calls.iter().map(|call| call.written.as_str()).collect();
        written.dedup();
        let message =
            format!("`{}{what}` uses the real clock: `{}`", origin.name, written.join("`, `"));
        let places = calls.iter().map(|call| {
            let line = source.line(call.at);
            (line, source.quote(line, line))
        });
        origin.finding(Smell::TimeInTest, &what, message, places)
    });
    findings.collect()
}

/// The names by which `body` can call what keeps time: the clocks' own, and
/// those that its imports of the clocks' packages bind. `None` when it imports
/// none of the packages.
fn names(body: &[Stmt]) -> Option<HashSet<&str>> {
    let clock = |module: &str| {
        let top = module.split('.').next().unwrap_or(module);
        CLOCKS.iter().any(|(package, ..)| *package == top)
    };
    let mut imported = false;
    let mut names: HashSet<&str> = CLOCKS.iter().map(|(_, name, _)| *name).collect();
    for stmt in statements(body) {
        match stmt {
            Stmt::Import(import) => {
                imported |= import.names.iter().any(|alias| clock(alias.name.as_str()));
            }
            Stmt::ImportFrom(import)
                if import.module.as_ref().is_some_and(|module| clock(module)) =>
            {
                imported = true;
                let bound =
                    import.names.iter().map(|alias| alias.asname.as_ref().unwrap_or(&alias.name));
                names.extend(bound.map(ruff_python_ast::Identifier::as_str));
            }
            _ => {}
        }
    }
    imported.then_some(names)
}

/// A call of what keeps time.
struct Call {
    /// The names of the functions and classes that hold it, the outer first.
    holder: Vec<String>,
    at: ruff_text_size::TextSize,
    /// The function it calls, as the code writes it.
    written: String,
    /// Whether it uses the real clock; else, it puts a fake one in place.
    real: bool,
}

struct Calls<'a, 'db> {
    model: &'a SemanticModel<'db>,
    project: &'a HashSet<File>,
    /// The names that a call of what keeps time ends in.
    names: HashSet<&'a str>,
    holder: Vec<String>,
    /// Whether the visit is in a function: one written in it is part of it.
    in_function: bool,
    found: Vec<Call>,
}

impl Calls<'_, '_> {
    /// Notes `call` if it calls what keeps time, and it is no wait of zero.
    fn note(&mut self, call: &ExprCall) {
        let name = match &*call.func {
            Expr::Name(name) => name.id.as_str(),
            Expr::Attribute(attribute) => attribute.attr.as_str(),
            _ => return,
        };
        if !self.names.contains(name) {
            return;
        }
        let db = self.model.db();
        let environment = self.model.program_environment();
        let Some(ty) = call.func.inferred_type(self.model) else { return };
        let Some(range) = ty.definition(db, &environment).and_then(|found| found.focus_range(db))
        else {
            return;
        };
        if self.project.contains(&range.file()) {
            return;
        }
        let path = range.file().path(db).as_str();
        let packages: Vec<&str> =
            path.split('/').filter_map(|part| part.split('.').next()).collect();
        let name = &source_text(db, range.file())[range.range()];
        let Some(&(_, _, real)) = (CLOCKS.iter())
            .find(|(package, clock, _)| *clock == name && packages.contains(package))
        else {
            return;
        };
        let zero = call.arguments.args.first().is_some_and(|first| match first {
            Expr::NumberLiteral(number) => match &number.value {
                Number::Int(int) => int.as_u64() == Some(0),
                Number::Float(float) => *float == 0.0,
                Number::Complex { .. } => false,
            },
            _ => false,
        });
        if !zero {
            let source = source_text(db, self.model.file());
            let written = source[call.func.range()].to_owned();
            let holder = self.holder.clone();
            self.found.push(Call { holder, at: call.start(), written, real });
        }
    }
}

impl<'a> SourceOrderVisitor<'a> for Calls<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        // A decorator, such as `@freeze_time(...)`, is part of what it decorates.
        let (name, decorators, body, function) = match stmt {
            Stmt::FunctionDef(function) => {
                (&function.name, &function.decorator_list, &function.body, true)
            }
            Stmt::ClassDef(class) => (&class.name, &class.decorator_list, &class.body, false),
            _ => return source_order::walk_stmt(self, stmt),
        };
        if self.in_function {
            return source_order::walk_stmt(self, stmt);
        }
        self.holder.push(name.to_string());
        self.in_function = function;
        for decorator in decorators {
            self.visit_decorator(decorator);
        }
        self.visit_body(body);
        self.in_function = false;
        self.holder.pop();
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Call(call) = expr {
            self.note(call);
        }
        source_order::walk_expr(self, expr);
    }
}
