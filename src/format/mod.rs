//! `rustc`/`clippy`-style diagnostic formatting, in color when stdout is a
//! terminal, with a picture under each report.

mod picture;
mod sarif;

use std::fmt::Write;
use std::io::IsTerminal;

use serde_json::{Value, json};

use crate::TOOL;
use crate::levels::{Level, Levels};
use crate::lint::{Diagnostic, counted};

/// The first `shown` of `diagnostics`, and a count of them all.
pub(crate) fn render(
    diagnostics: &[Diagnostic],
    shown: usize,
    levels: &Levels,
    fixed_allowed: &[String],
    allow_path: Option<&str>,
) -> String {
    let paint = Paint(stdout_has_color());
    let mut out = String::new();
    for diag in diagnostics.iter().take(shown) {
        let level = levels.of(diag.lint);
        let _ = writeln!(
            out,
            "{}{}",
            paint.level(level, &format!("{}[{}]", level.name(), diag.lint.name())),
            paint.bold(&format!(": {}", diag.message))
        );
        if let Some(loc) = &diag.location {
            // rustc shape (`file:line:column`) so IDE terminals link-navigate.
            let _ = writeln!(out, "  {} {}:{}:1", paint.gutter("-->"), loc.file, loc.line);
        }
        for note in &diag.notes {
            let _ = writeln!(out, "  {} {} {note}", paint.gutter("="), paint.bold("note:"));
        }
        for line in picture::draw(&diag.picture, &paint) {
            let _ = writeln!(out, "{line}");
        }
        out.push('\n');
    }

    if !fixed_allowed.is_empty()
        && let Some(path) = allow_path
    {
        let count = fixed_allowed.len();
        let (noun, are) = if count == 1 { ("entry", "is") } else { ("entries", "are") };
        let _ = writeln!(
            out,
            "{} {count} allowed {noun} in {path} {are} now fixed (run `{TOOL} --update-allow {path}` to tighten it):",
            paint.bold("note:")
        );
        out.extend(fixed_allowed.iter().map(|entry| format!("  - {entry}\n")));
    }

    if diagnostics.len() > shown {
        let count = diagnostics.len();
        let _ = writeln!(
            out,
            "{} these are the {shown} of {count} reports that matter most: `--full` shows all",
            paint.bold("note:")
        );
    }

    let errors = diagnostics.iter().filter(|d| levels.of(d.lint) == Level::Error).count();
    let warnings = match diagnostics.len() - errors {
        0 => String::new(),
        count => format!(", {}", paint.level(Level::Warn, &counted(count, "warning"))),
    };
    if errors == 0 {
        let _ = writeln!(out, "{TOOL}: {}{warnings}", paint.ok("ok"));
    } else {
        let count = paint.error(&counted(errors, "error"));
        let _ = writeln!(out, "{TOOL}: {count}{warnings}, well done!");
    }
    out
}

/// Like cargo: `CARGO_TERM_COLOR=always|never` decides, then `NO_COLOR`, then
/// whether stdout is a terminal.
fn stdout_has_color() -> bool {
    match std::env::var("CARGO_TERM_COLOR").as_deref() {
        Ok("always") => true,
        Ok("never") => false,
        _ => {
            std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
                && std::io::stdout().is_terminal()
        }
    }
}

pub(crate) fn render_json(
    diagnostics: &[Diagnostic],
    levels: &Levels,
    fixed_allowed: &[String],
    allow_path: Option<&str>,
) -> String {
    let ok = diagnostics.iter().all(|d| levels.of(d.lint) != Level::Error);
    let diagnostics: Vec<Value> =
        diagnostics.iter().map(|diagnostic| diagnostic_json(diagnostic, levels)).collect();
    let mut out = json!({
        "ok": ok,
        "count": diagnostics.len(),
        "fixed_allowed": fixed_allowed.len(),
        "fixed_entries": fixed_allowed,
        "diagnostics": diagnostics,
    });
    if let Some(path) = allow_path {
        out["allow_path"] = json!(path);
    }
    serde_json::to_string_pretty(&out).expect("diagnostics serialize to JSON") + "\n"
}

fn diagnostic_json(diagnostic: &Diagnostic, levels: &Levels) -> Value {
    let mut out = json!({
        "lint": diagnostic.lint.name(),
        "level": levels.of(diagnostic.lint).name(),
        "key": diagnostic.key,
        "message": diagnostic.message,
        "notes": diagnostic.notes,
    });
    if let Some(location) = &diagnostic.location {
        out["file"] = json!(location.file);
        out["line"] = json!(location.line);
    } else {
        out["file"] = Value::Null;
        out["line"] = Value::Null;
    }
    out
}

pub(crate) fn render_sarif(diagnostics: &[Diagnostic], levels: &Levels) -> String {
    sarif::render(diagnostics, levels)
}

/// rustc's colors: bold red errors, bold yellow warnings, bold blue gutter,
/// bold green success.
struct Paint(bool);

impl Paint {
    fn error(&self, text: &str) -> String {
        self.sgr("1;31", text)
    }

    fn level(&self, level: Level, text: &str) -> String {
        match level {
            Level::Warn => self.sgr("1;33", text),
            _ => self.error(text),
        }
    }

    fn gutter(&self, text: &str) -> String {
        self.sgr("1;34", text)
    }

    fn ok(&self, text: &str) -> String {
        self.sgr("1;32", text)
    }

    fn bold(&self, text: &str) -> String {
        self.sgr("1", text)
    }

    fn sgr(&self, code: &str, text: &str) -> String {
        if self.0 { format!("\x1b[{code}m{text}\x1b[0m") } else { text.to_owned() }
    }
}
