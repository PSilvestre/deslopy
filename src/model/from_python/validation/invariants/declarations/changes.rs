//! Compare declared permissions without running Python or checking out another tree.
use super::{Declaration, FileId, Origin, Tree};
use crate::Error;
use crate::model::{Finding, Smell};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use toml::Spanned;

pub(super) fn compare(
    root: &Path,
    path: &str,
    file: FileId,
    current: &BTreeMap<Spanned<String>, Declaration>,
    metadata: &toml::Table,
    text: &str,
) -> Result<Vec<Finding>, Error> {
    let base = crate::setting(metadata, "invariant-base")
        .map(|v| {
            v.as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| Error::new("tool.deslopy.invariant-base needs a Git revision"))
        })
        .transpose()?;
    let git = |args: &[&str]| {
        Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .map_err(|e| Error::new(format!("invariant-weakening: git: {e}")))
    };
    let revision = if let Some(name) = base {
        let output =
            git(&["rev-parse", "--verify", "--end-of-options", &format!("{name}^{{commit}}")])?;
        if !output.status.success() {
            return Err(Error::new(format!(
                "invariant-base: cannot resolve Git revision `{name}`"
            )));
        }
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    } else {
        "HEAD".to_owned()
    };
    let old = git(&["show", "--no-textconv", &format!("{revision}:./{path}")])?;
    if !old.status.success() {
        return Ok(Vec::new());
    }
    let previous: BTreeMap<String, Declaration> =
        toml::from_str(&String::from_utf8_lossy(&old.stdout))
            .map_err(|e| Error::new(format!("{revision}:{path}: {e}")))?;
    let mut hits = Vec::new();
    for (name, before) in previous {
        let (line, change) = match current.iter().find(|(key, _)| key.get_ref() == &name) {
            None => (1, vec!["removed the record".to_owned()]),
            Some((key, after)) => (super::line(text, key), before.relaxations(after)),
        };
        if !change.is_empty() {
            let origin = Origin { name, file, node: Tree::root() };
            hits.push(origin.finding(
                Smell::InvariantWeakening,
                &format!(" {path}"),
                format!(
                    "{} compared with {}: {}",
                    origin.name,
                    base.unwrap_or("HEAD"),
                    change.join(", ")
                ),
                [(line, format!("[{}]", origin.name))],
            ));
        }
    }
    Ok(hits)
}
