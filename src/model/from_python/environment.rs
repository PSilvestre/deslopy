//! The Python environment that imports resolve from, and whether it holds
//! what the project requires. Without the project's dependencies, ty knows
//! none of their types, and the lints miss what goes through them.
//!
//! As in ty, `--python` names the environment, else `python` in
//! `[tool.deslopy.environment]`, relative to the project, else ty finds it:
//! `VIRTUAL_ENV`, Conda, the project's `.venv`, or `python3`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use ruff_db::system::SystemPathBuf;
use ty_python_semantic::{PythonEnvironment, SysPrefixPathOrigin};

use crate::limits::Limit;
use crate::{Error, TOOL};

/// The environment that the user names, and where they name it.
pub(super) fn named(
    root: &Path,
    project: &toml::Table,
    flag: Option<&Path>,
) -> Result<Option<(SystemPathBuf, SysPrefixPathOrigin)>, Error> {
    let utf8 = |path: &Path| {
        SystemPathBuf::from_path_buf(path.to_path_buf())
            .map_err(|path| Error::new(format!("{}: not a UTF-8 path", path.display())))
    };
    if let Some(path) = flag {
        return Ok(Some((utf8(path)?, SysPrefixPathOrigin::PythonCliFlag)));
    }
    let pyproject = root.join("pyproject.toml");
    let set = project.get("tool").and_then(|tool| tool.get("deslopy")?.get("environment"));
    let Some(set) = set.and_then(|environment| environment.get("python")) else {
        return Ok(None);
    };
    let path = set.as_str().ok_or_else(|| {
        Error::new(format!("{}: `tool.deslopy.environment.python` is no path", pyproject.display()))
    })?;
    let origin = SysPrefixPathOrigin::ConfigFileSetting(Arc::new(utf8(&pyproject)?), None);
    Ok(Some((utf8(&root.join(path))?, origin)))
}

/// What `[project] dependencies` requires on all platforms, with no marker
/// after `;`: the top-level modules of the distributions, each with why the
/// project has it, and the requirements that no distribution holds.
pub(super) struct Required {
    why: HashMap<String, String>,
    missing: Vec<String>,
}

impl Required {
    /// The requirements of `project`, a parsed `pyproject.toml`, with the
    /// modules that the distributions in `site_packages` hold.
    pub(super) fn new(project: &toml::Table, site_packages: &[SystemPathBuf]) -> Required {
        let dependencies = project.get("project").and_then(|project| project.get("dependencies"));
        let requirements = dependencies.and_then(|d| d.as_array()).into_iter().flatten();
        let held = held(site_packages);
        let (mut why, mut missing) = (HashMap::new(), Vec::new());
        for requirement in requirements.filter_map(|r| r.as_str()).filter(|r| !r.contains(';')) {
            let name = normalized(requirement);
            let modules = held.get(&name).cloned().unwrap_or_else(|| {
                missing.push(name.clone());
                vec![name.replace('-', "_")]
            });
            let because = format!("`{requirement}` is in `[project] dependencies`");
            for module in modules {
                why.entry(module).or_insert_with(|| because.clone());
            }
        }
        Required { why, missing }
    }

    /// Why the project always has `module`, if it does.
    pub(super) fn why(&self, module: &str) -> Option<&str> {
        let top = module.split('.').next().unwrap_or(module);
        self.why.get(top).map(String::as_str)
    }
}

/// Tells the user when `environment` does not hold what `required` requires.
pub(super) fn warn(required: &Required, environment: Option<&PythonEnvironment>) {
    let missing = &required.missing;
    if missing.is_empty() {
        return;
    }
    let shown = Limit::HeldInMind.get();
    let mut names: Vec<String> =
        missing.iter().take(shown).map(|name| format!("`{name}`")).collect();
    if missing.len() > shown {
        names.push(format!("+{} more", missing.len() - shown));
    }
    let (count, verb) = match missing.len() {
        1 => ("1 distribution".to_owned(), "is"),
        count => (format!("{count} distributions"), "are"),
    };
    let read = match environment {
        Some(environment) => {
            format!(
                "it reads the environment at {}, from the {}",
                environment.sys_prefix().as_str(),
                environment.origin()
            )
        }
        None => "it found no Python environment".to_owned(),
    };
    let names = names.join(", ");
    eprintln!(
        "{TOOL}: {count} that `[project] dependencies` requires {verb} not installed: {names}"
    );
    eprintln!(
        "{TOOL}: {read}: install the project's dependencies there, or name another with `--python`"
    );
}

/// What a distribution installs beside its modules: its metadata, its data
/// and its path files.
const NO_MODULE: [&str; 3] = ["data", "dist-info", "pth"];

/// By the normalized name of each distribution in `site_packages`, the
/// top-level modules its `RECORD` lists.
fn held(site_packages: &[SystemPathBuf]) -> HashMap<String, Vec<String>> {
    let mut held = HashMap::new();
    let entries = site_packages.iter().filter_map(|dir| std::fs::read_dir(dir.as_std_path()).ok());
    for entry in entries.flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "dist-info") {
            continue;
        }
        let read = |file: &str| std::fs::read_to_string(path.join(file)).unwrap_or_default();
        let metadata = read("METADATA");
        let Some(name) = metadata.lines().find_map(|line| line.strip_prefix("Name: ")) else {
            continue;
        };
        let mut modules: Vec<String> = read("RECORD")
            .lines()
            .filter_map(|line| line.split(',').next()?.split('/').next())
            .filter(|top| !matches!(*top, ".." | "__pycache__"))
            .filter(|top| {
                let extension = Path::new(top).extension();
                !extension.is_some_and(|extension| NO_MODULE.iter().any(|no| extension == *no))
            })
            .map(|top| top.split('.').next().unwrap_or(top).to_owned())
            .collect();
        modules.sort();
        modules.dedup();
        held.insert(normalized(name), modules);
    }
    held
}

/// The name of the distribution that `requirement` requires, as PEP 503
/// compares names: in lower case, with `-` for each run of `-`, `_` and `.`.
fn normalized(requirement: &str) -> String {
    let end = requirement
        .find(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c)))
        .unwrap_or(requirement.len());
    let parts: Vec<&str> =
        requirement[..end].split(['-', '_', '.']).filter(|part| !part.is_empty()).collect();
    parts.join("-").to_lowercase()
}
