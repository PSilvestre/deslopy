//! `rustc`/`clippy`-style diagnostic formatting, in color when stdout is a
//! terminal, with a picture under each report.

mod fields;
mod picture;
mod sarif;

use std::fmt::Write;
use std::io::IsTerminal;

use serde_json::{Value, json};

use crate::TOOL;
use crate::allow::Sifted;
use crate::levels::{Level, Levels};
use crate::limits::Limit;
use crate::lint::{Diagnostic, Lint};
use crate::words::{agreeing, counted};

/// What the allow file and the baseline passed.
pub(crate) struct Passed {
    pub(crate) complete: bool,
    pub(crate) allowed: Option<Sifted>,
    pub(crate) debt: Option<Sifted>,
}

impl Passed {
    /// The baseline entries whose finding is gone: each fails the check.
    fn paid(&self) -> &[String] {
        self.debt.as_ref().map_or(&[], |debt| &debt.fixed)
    }
}

/// Whether the check passes: no error, and no baseline entry whose finding is gone.
pub(crate) fn passes(diagnostics: &[Diagnostic], levels: &Levels, passed: &Passed) -> bool {
    passed.complete
        && passed.paid().is_empty()
        && diagnostics.iter().all(|d| levels.of(d.lint) != Level::Error)
}

/// Ranked text reports, followed by a count of all findings.
pub(crate) fn render(
    diagnostics: &[Diagnostic],
    full: bool,
    levels: &Levels,
    passed: &Passed,
) -> String {
    let paint = Paint(stdout_has_color());
    let mut out = String::new();
    let reports = fields::reports(diagnostics);
    let shown = if full { reports.len() } else { Limit::Shown.get() };
    for report in reports.iter().take(shown) {
        match report.as_slice() {
            [diag] => write_diagnostic(&mut out, diag, levels, &paint, full),
            group => fields::write_group(&mut out, group, levels, &paint, full),
        }
        out.push('\n');
    }

    out.push_str(&fixed(passed, &paint));

    if reports.len() > shown {
        let count = reports.len();
        let _ = writeln!(
            out,
            "{} showing {shown} of {count} ranked reports. Use `--full` to see all.",
            paint.bold("note:")
        );
    }

    let errors = diagnostics.iter().filter(|d| levels.of(d.lint) == Level::Error).count();
    let warnings = match diagnostics.len() - errors {
        0 => String::new(),
        count => format!(", {}", paint.level(Level::Warn, &counted(count, "warning"))),
    };
    let lists: String = [(&passed.debt, "in the baseline"), (&passed.allowed, "allowed")]
        .into_iter()
        .filter_map(|(list, what)| Some(format!("; {} {what}", list.as_ref()?.covered)))
        .collect();
    let errors = errors + passed.paid().len();
    if !passed.complete {
        let _ =
            writeln!(out, "{TOOL}: incomplete scan, {}{warnings}{lists}", counted(errors, "error"));
    } else if errors == 0 {
        let _ = writeln!(out, "{TOOL}: {}{warnings}{lists}", paint.ok("ok"));
    } else {
        let count = paint.error(&counted(errors, "error"));
        let _ = writeln!(out, "{TOOL}: {count}{warnings}{lists}, well done!");
    }
    out
}

fn write_diagnostic(
    out: &mut String,
    diag: &Diagnostic,
    levels: &Levels,
    paint: &Paint,
    full: bool,
) {
    let level = levels.of(diag.lint);
    let _ = writeln!(out, "{}", paint.heading(level, diag.lint, &diag.message));
    if let Some(loc) = &diag.location {
        // rustc shape (`file:line:column`) so IDE terminals link-navigate.
        let _ = writeln!(out, "  {} {}:{}:1", paint.gutter("-->"), loc.file, loc.line);
    }
    for note in fields::notes(diag, full).iter() {
        let _ = writeln!(out, "  {} {} {note}", paint.gutter("="), paint.bold("note:"));
    }
    for line in picture::draw(&diag.picture, paint) {
        let _ = writeln!(out, "{line}");
    }
}

/// The entries of the lists whose finding is gone: a note for the allow file, and an error for
/// the baseline, which only shrinks.
fn fixed(passed: &Passed, paint: &Paint) -> String {
    let mut out = String::new();
    // The allow file is a note: no command writes it. The baseline fails until it shrinks.
    let lists = [
        (&passed.allowed, paint.bold("note:"), "allowed", None),
        (&passed.debt, paint.error("error:"), "baseline", Some("--update-baseline")),
    ];
    for (list, level, what, update) in lists {
        let Some(list) = list.as_ref().filter(|list| !list.fixed.is_empty()) else { continue };
        let (count, path) = (list.fixed.len(), &list.path);
        let (noun, are) = (agreeing(count, "entry", "entries"), agreeing(count, "is", "are"));
        let update =
            update.map_or(String::new(), |flag| format!(", or run `{TOOL} {flag} {path}`"));
        let _ = writeln!(
            out,
            "{level} {count} {what} {noun} in {path} {are} now fixed: remove the lines{update}"
        );
        out.extend(list.fixed.iter().map(|entry| format!("  - {entry}\n")));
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

pub(crate) fn render_json(diagnostics: &[Diagnostic], levels: &Levels, passed: &Passed) -> String {
    let ok = passes(diagnostics, levels, passed);
    let diagnostics: Vec<Value> =
        diagnostics.iter().map(|diagnostic| diagnostic_json(diagnostic, levels)).collect();
    let list = |list: &Option<Sifted>| {
        list.as_ref().map_or(
            Value::Null,
            |list| json!({ "path": list.path, "covered": list.covered, "fixed": list.fixed }),
        )
    };
    let out = json!({
        "ok": ok,
        "complete": passed.complete,
        "count": diagnostics.len(),
        "allow": list(&passed.allowed),
        "baseline": list(&passed.debt),
        "diagnostics": diagnostics,
    });
    serde_json::to_string_pretty(&out).expect("diagnostics serialize to JSON") + "\n"
}

fn diagnostic_json(diagnostic: &Diagnostic, levels: &Levels) -> Value {
    let mut out = json!({
        "lint": diagnostic.lint.name(),
        "level": levels.of(diagnostic.lint).name(),
        "key": diagnostic.key,
        "message": diagnostic.message,
        "notes": fields::notes(diagnostic, false).as_ref(),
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

pub(crate) use sarif::render as render_sarif;

/// rustc's colors: bold red errors, bold yellow warnings, bold blue gutter,
/// bold green success.
struct Paint(bool);

impl Paint {
    fn heading(&self, level: Level, lint: Lint, message: &str) -> String {
        let label = self.level(level, &format!("{}[{}]", level.name(), lint.name()));
        format!("{label}{}", self.bold(&format!(": {message}")))
    }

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
