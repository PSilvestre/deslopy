//! Import guards: `try: import x` with `except ImportError`, where the
//! project always has `x`: it holds the modules of each distribution that
//! `[project] dependencies` requires on all platforms, with no marker after
//! `;`. Then the `except` branch never runs, and what checks its result
//! checks nothing. A guard is reported when the project always has all that
//! it imports: an extra or a system library may be absent, and a module of
//! the project may import one of them.

use ruff_python_ast::{ExceptHandler, Expr, Stmt};
use ruff_text_size::Ranged;

use crate::model::from_python::definitions::{last_name, statements};
use crate::model::from_python::environment::Required;
use crate::model::from_python::{Origin, Source};
use crate::model::{Finding, Smell};
use crate::words::agreeing;

/// The errors a failed import raises.
const ERRORS: [&str; 2] = ["ImportError", "ModuleNotFoundError"];

/// A finding for each guard in `body` of imports that the project always
/// has, with the other guards of the same imports.
pub(super) fn find(
    body: &[Stmt],
    required: &Required,
    source: &Source,
    origin: &Origin,
) -> Vec<Finding> {
    let guards = statements(body).into_iter().filter_map(Stmt::as_try_stmt);
    let mut found = Vec::new();
    for guard in guards.filter(|guard| guard.handlers.iter().any(catches)) {
        let modules: Vec<String> = guard.body.iter().flat_map(imported).collect();
        let whys: Option<Vec<&str>> = modules.iter().map(|module| required.why(module)).collect();
        let Some(mut whys) = whys.filter(|_| !modules.is_empty()) else { continue };
        whys.dedup();
        let names = modules.join("`, `");
        let it = agreeing(modules.len(), "it", "them");
        let message = format!(
            "`{}` guards the import of `{names}` against `ImportError`, but the project always has {it}: {}",
            origin.name,
            whys.join("; ")
        );
        let handler = guard.handlers.iter().find(|handler| catches(handler));
        let last = handler.map_or(guard.start(), Ranged::end);
        let first = source.line(guard.start());
        let place = (first, source.quote(first, source.line(last)));
        let key = format!(" import {}", modules.join(","));
        found.push((key, message, place));
    }
    origin.findings(Smell::ImportGuard, found)
}

/// The modules `stmt` imports, as written. A relative import is of the
/// project's own code, which may import a module that is absent.
fn imported(stmt: &Stmt) -> Vec<String> {
    match stmt {
        Stmt::Import(import) => import.names.iter().map(|alias| alias.name.to_string()).collect(),
        Stmt::ImportFrom(import) => {
            let module = import.module.as_ref().map_or("", |module| module.as_str());
            vec![format!("{}{module}", ".".repeat(import.level as usize))]
        }
        _ => Vec::new(),
    }
}

fn catches(handler: &ExceptHandler) -> bool {
    let ExceptHandler::ExceptHandler(handler) = handler;
    let named = |error: &Expr| last_name(error).is_some_and(|name| ERRORS.contains(&name));
    match handler.type_.as_deref() {
        Some(Expr::Tuple(errors)) => errors.elts.iter().any(named),
        Some(error) => named(error),
        None => false,
    }
}
