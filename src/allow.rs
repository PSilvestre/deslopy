//! Two plain-text lists of findings that the check passes, one `<lint> <key>` per line, with
//! comments.
//!
//! - An allow file holds exceptions: findings where the lint is wrong for the code. Each entry
//!   needs a reason: a comment above its block, which holds until the next blank line. No
//!   command writes it: a person checks each finding.
//! - A baseline holds known debt. `--update-baseline` writes it. Debt only shrinks: an entry
//!   whose finding is gone fails the check until its line is removed.

use std::collections::BTreeSet;
use std::path::Path;

use crate::lint::{Diagnostic, Lint};
use crate::{Error, TOOL};

/// A lint, and the key of a finding of it.
type Entry = (Lint, String);

pub(crate) struct List {
    path: String,
    entries: BTreeSet<Entry>,
}

/// What a list took out of a run's findings.
pub(crate) struct Sifted {
    pub(crate) path: String,
    /// How many findings it covers.
    pub(crate) covered: usize,
    /// Its entries whose finding is gone, as `<lint> <key>` lines.
    pub(crate) fixed: Vec<String>,
}

impl List {
    /// The exceptions at `path`. An entry with no reason is an error.
    pub(crate) fn allow(path: &Path) -> Result<List, Error> {
        List::read(path, true)
    }

    /// The known debt at `path`.
    pub(crate) fn baseline(path: &Path) -> Result<List, Error> {
        List::read(path, false)
    }

    fn read(path: &Path, reasons: bool) -> Result<List, Error> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
        let entries = entries(&text, path, reasons)?;
        Ok(List { path: path.display().to_string(), entries })
    }

    pub(crate) fn covers(&self, diagnostic: &Diagnostic) -> bool {
        self.entries.iter().any(|(lint, key)| covers(*lint, key, diagnostic))
    }

    /// Takes the findings that it covers out of `diagnostics`. Only the findings of the `whole`
    /// project tell which entries are fixed.
    pub(crate) fn sift(&self, diagnostics: &mut Vec<Diagnostic>, whole: bool) -> Sifted {
        let fixed = (self.entries.iter())
            .filter(|(lint, key)| whole && !diagnostics.iter().any(|d| covers(*lint, key, d)))
            .map(|(lint, key)| format!("{} {key}", lint.name()))
            .collect();
        let before = diagnostics.len();
        diagnostics.retain(|diagnostic| !self.covers(diagnostic));
        Sifted { path: self.path.clone(), covered: before - diagnostics.len(), fixed }
    }
}

/// Writes `diagnostics` to the baseline at `path`, sorted, and gives how many it wrote.
pub(crate) fn write_baseline(path: &Path, diagnostics: &[&Diagnostic]) -> Result<usize, Error> {
    let failed = |e: std::io::Error| Error::new(format!("{}: {e}", path.display()));
    let entries: BTreeSet<String> =
        diagnostics.iter().map(|d| format!("{} {}\n", d.lint.name(), d.key)).collect();
    let text = format!(
        "# Known debt for `{TOOL} --baseline`, written by `{TOOL} --update-baseline`.\n\
         # Fix an entry, then remove its line: the check fails until it is gone.\n{}",
        entries.iter().map(String::as_str).collect::<String>()
    );
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    std::fs::write(path, text).map_err(failed)?;
    Ok(entries.len())
}

/// The entries of `text`, the list at `path`. With `reasons`, each needs a comment above its
/// block.
fn entries(text: &str, path: &Path, reasons: bool) -> Result<BTreeSet<Entry>, Error> {
    let invalid = |at: usize, why: &str| Error::new(format!("{}:{at}: {why}", path.display()));
    let mut entries = BTreeSet::new();
    let mut reason = false;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            reason = !trimmed.is_empty();
            continue;
        }
        let entry = trimmed.split_once(' ').and_then(|(lint, key)| {
            let lint = Lint::parse(lint)?;
            let key = key.trim();
            (!key.is_empty()).then(|| (lint, entry_key(lint, key)))
        });
        let entry = entry.ok_or_else(|| invalid(index + 1, "invalid entry"))?;
        if reasons && !reason {
            return Err(invalid(
                index + 1,
                "an allowed entry needs a reason: a comment above its block; put known debt in a baseline",
            ));
        }
        entries.insert(entry);
    }
    Ok(entries)
}

/// A pattern identifies its functions as a set. Lists can name them in source order.
fn entry_key(lint: Lint, key: &str) -> String {
    if matches!(
        lint,
        Lint::RepeatedTraversal
            | Lint::RepeatedAdapter
            | Lint::ConstructorFamily
            | Lint::RepeatedBackend
            | Lint::RepeatedHandlerChain
    ) && let Some((functions, detail)) = key.split_once(": ")
    {
        let mut names: Vec<_> = functions.split(", ").collect();
        names.sort_unstable();
        return format!("{}: {detail}", names.join(", "));
    }
    key.to_owned()
}

/// Whether the entry `lint key` allows `diagnostic`. Shrinking an allowed
/// circle is an improvement, never a new error, so an entry allows every
/// tangle or module cycle whose members, split at commas, are among its own.
fn covers(lint: Lint, key: &str, diagnostic: &Diagnostic) -> bool {
    if diagnostic.lint != lint {
        return false;
    }
    if diagnostic.key == key {
        return true;
    }
    let allowed: Vec<&str> = key.split(',').collect();
    matches!(lint, Lint::Tangle | Lint::ModuleCycle)
        && diagnostic.key.split(',').all(|member| allowed.contains(&member))
}
