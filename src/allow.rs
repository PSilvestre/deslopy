//! Plain-text allowlist for existing architectural debt.
//! One `<lint> <key>` per line, with comments. Fixing an allowed entry never fails the check.

use std::collections::BTreeSet;
use std::path::Path;

use crate::lint::{Diagnostic, Lint};
use crate::{Error, TOOL};

/// A lint, and the key of a finding of it.
type Entry = (Lint, String);

pub(crate) struct AllowList {
    entries: BTreeSet<Entry>,
}

/// What `--update-allow` changed, as `<lint> <key>` lines.
pub(crate) struct Changes {
    pub(crate) entries: usize,
    pub(crate) removed: Vec<String>,
    pub(crate) added: Vec<String>,
}

impl AllowList {
    pub(crate) fn read(path: &Path) -> Result<AllowList, Error> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error::new(format!("{}: {e}", path.display())))?;
        let entries = lines(&text, path)?.into_iter().filter_map(|(_, entry)| entry).collect();
        Ok(AllowList { entries })
    }

    pub(crate) fn is_allowed(&self, diagnostic: &Diagnostic) -> bool {
        self.entries.iter().any(|(lint, key)| covers(*lint, key, diagnostic))
    }

    /// Allowed entries that are no longer present in `diagnostics`, as `<lint> <key>` lines.
    pub(crate) fn fixed(&self, diagnostics: &[Diagnostic]) -> Vec<String> {
        (self.entries.iter())
            .filter(|(lint, key)| !diagnostics.iter().any(|d| covers(*lint, key, d)))
            .map(|(lint, key)| format!("{} {key}", lint.name()))
            .collect()
    }
}

/// Makes the allowlist at `path` allow `diagnostics` and no more. It keeps
/// each comment and each entry that a diagnostic has as its key, in place;
/// it removes the other entries, and adds the new keys at the end.
pub(crate) fn update(path: &Path, diagnostics: &[Diagnostic]) -> Result<Changes, Error> {
    let failed = |e: std::io::Error| Error::new(format!("{}: {e}", path.display()));
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => format!(
            "# Existing architectural debt suppressed by `{TOOL} --allow`.\n\
             # Fixing an entry here never fails CI; new issues not listed here fail.\n",
        ),
        Err(e) => return Err(failed(e)),
    };
    let mut found: BTreeSet<Entry> = diagnostics.iter().map(|d| (d.lint, d.key.clone())).collect();
    let (mut kept, mut removed, mut entries) = (Vec::new(), Vec::new(), 0);
    // Whether the last line kept is an entry: the new ones then come after a blank line.
    let mut after_entry = false;
    for (line, entry) in lines(&text, path)? {
        match entry {
            Some(entry) if !found.remove(&entry) => removed.push(line.trim().to_owned()),
            _ => {
                after_entry = entry.is_some();
                entries += usize::from(after_entry);
                kept.push(line);
            }
        }
    }
    let added: Vec<String> =
        found.iter().map(|(lint, key)| format!("{} {key}", lint.name())).collect();
    if after_entry && !added.is_empty() {
        kept.push("");
    }
    kept.extend(added.iter().map(String::as_str));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    std::fs::write(path, kept.join("\n") + "\n").map_err(failed)?;
    Ok(Changes { entries: entries + added.len(), removed, added })
}

/// The lines of `text`, the allowlist at `path`, each with its entry if it is one.
fn lines<'t>(text: &'t str, path: &Path) -> Result<Vec<(&'t str, Option<Entry>)>, Error> {
    let invalid =
        |at: usize| Error::new(format!("{}:{at}: invalid allowlist entry", path.display()));
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            lines.push((line, None));
            continue;
        }
        let (lint, key) = trimmed.split_once(' ').ok_or_else(|| invalid(index + 1))?;
        let lint = Lint::parse(lint).ok_or_else(|| invalid(index + 1))?;
        if key.trim().is_empty() {
            return Err(invalid(index + 1));
        }
        lines.push((line, Some((lint, key.trim().to_owned()))));
    }
    Ok(lines)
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
