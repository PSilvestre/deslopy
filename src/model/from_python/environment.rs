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

use pep508_rs::{
    MarkerEnvironment, MarkerTree, MarkerValue, MarkerValueString, MarkerValueVersion, PackageName,
    Requirement,
};
use ruff_db::system::SystemPathBuf;
use ty_python_semantic::{PythonEnvironment, SysPrefixPathOrigin};

use crate::words::{agreeing, counted, listed};
use crate::{Error, TOOL};

/// The environment that the user names, and where they name it.
pub(super) fn named(
    root: &Path,
    project: &toml::Table,
    flag: Option<&Path>,
) -> Result<Option<(SystemPathBuf, SysPrefixPathOrigin)>, Error> {
    if let Some(path) = flag {
        return Ok(Some((utf8(path)?, SysPrefixPathOrigin::PythonCliFlag)));
    }
    let pyproject = root.join("pyproject.toml");
    let set = crate::setting(project, "environment");
    let Some(set) = set.and_then(|environment| environment.get("python")) else {
        return Ok(None);
    };
    let path = set.as_str().ok_or_else(|| {
        Error::new(format!("{}: `tool.deslopy.environment.python` is no path", pyproject.display()))
    })?;
    let origin = SysPrefixPathOrigin::ConfigFileSetting(Arc::new(utf8(&pyproject)?), None);
    Ok(Some((utf8(&root.join(path))?, origin)))
}

/// `path` as ty takes it.
pub(super) fn utf8(path: &Path) -> Result<SystemPathBuf, Error> {
    SystemPathBuf::from_path_buf(path.to_path_buf())
        .map_err(|path| Error::new(format!("{}: not a UTF-8 path", path.display())))
}

/// Unconditional imports and the distributions missing from the selected environment.
pub(super) struct Required {
    why: HashMap<String, String>,
    missing: Vec<String>,
}

impl Required {
    /// The requirements of `project`, a parsed `pyproject.toml`, with the
    /// modules that the distributions in `site_packages` hold.
    pub(super) fn new(
        project: &toml::Table,
        site_packages: &[SystemPathBuf],
        version: &ty_python_semantic::PythonVersionWithSource,
    ) -> Result<Required, Error> {
        let dependencies = project.get("project").and_then(|project| project.get("dependencies"));
        let requirements = dependencies.and_then(|d| d.as_array()).into_iter().flatten();
        let held = held(site_packages);
        let (mut why, mut missing) = (HashMap::new(), Vec::new());
        let target = target(version);
        for text in requirements.filter_map(toml::Value::as_str) {
            let requirement = text
                .parse::<Requirement>()
                .map_err(|error| Error::new(format!("invalid project dependency: {error}")))?;
            if requirement.marker.as_ref().is_some_and(|marker| !applies(marker, &target)) {
                continue;
            }
            let name = requirement.name;
            let modules = held.get(&name).cloned().unwrap_or_else(|| {
                missing.push(name.to_string());
                vec![name.to_string().replace('-', "_")]
            });
            // A conditional dependency can be absent on another supported platform.
            if requirement.marker.is_none() {
                for module in modules {
                    why.entry(module)
                        .or_insert_with(|| format!("`{text}` is in `[project] dependencies`"));
                }
            }
        }
        Ok(Required { why, missing })
    }

    /// Why the project always has `module`, if it does.
    pub(super) fn why(&self, module: &str) -> Option<&str> {
        let top = module.split('.').next().unwrap_or(module);
        self.why.get(top).map(String::as_str)
    }
}

/// Reports missing requirements and returns whether the environment holds them all.
pub(super) fn available(required: &Required, environment: Option<&PythonEnvironment>) -> bool {
    let missing = &required.missing;
    if missing.is_empty() {
        return true;
    }
    let names: Vec<String> = missing.iter().map(|name| format!("`{name}`")).collect();
    let count = counted(missing.len(), "distribution");
    let verb = agreeing(missing.len(), "is", "are");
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
    let names = listed(&names);
    eprintln!(
        "{TOOL}: {count} that `[project] dependencies` requires {verb} not installed: {names}"
    );
    eprintln!(
        "{TOOL}: {read}: install the project's dependencies there, or name another with `--python`"
    );
    false
}

/// What a distribution installs beside its modules: its metadata, its data
/// and its path files.
const NO_MODULE: [&str; 3] = ["data", "dist-info", "pth"];

/// By the normalized name of each distribution in `site_packages`, the
/// top-level modules its `RECORD` lists.
fn held(site_packages: &[SystemPathBuf]) -> HashMap<PackageName, Vec<String>> {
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
        if let Ok(name) = name.parse() {
            held.insert(name, modules);
        }
    }
    held
}

/// A marker can depend on details that ty does not read, such as the Python patch version.
/// Keep these requirements unless another condition rules them out.
fn applies(marker: &MarkerTree, target: &MarkerEnvironment) -> bool {
    let known = |value: &MarkerValue| {
        matches!(
            value,
            MarkerValue::QuotedString(_)
                | MarkerValue::Extra
                | MarkerValue::MarkerEnvVersion(MarkerValueVersion::PythonVersion)
                | MarkerValue::MarkerEnvString(
                    MarkerValueString::SysPlatform
                        | MarkerValueString::PlatformSystem
                        | MarkerValueString::OsName
                        | MarkerValueString::PlatformMachine
                )
        )
    };
    match marker {
        MarkerTree::And(parts) => parts.iter().all(|m| applies(m, target)),
        MarkerTree::Or(parts) => parts.iter().any(|m| applies(m, target)),
        MarkerTree::Expression(e) => {
            !known(&e.l_value) || !known(&e.r_value) || marker.evaluate(target, &[])
        }
    }
}

fn target(version: &ty_python_semantic::PythonVersionWithSource) -> MarkerEnvironment {
    let (platform, system) = match std::env::consts::OS {
        "macos" => ("darwin", "Darwin"),
        "windows" => ("win32", "Windows"),
        "linux" => ("linux", "Linux"),
        other => (other, other),
    };
    let machine = match (platform, std::env::consts::ARCH) {
        ("win32", "x86_64") => "AMD64",
        ("darwin" | "win32", "aarch64") => "arm64",
        (_, arch) => arch,
    };
    let python = version
        .version
        .to_string()
        .parse::<pep508_rs::StringVersion>()
        .expect("valid Python version");
    MarkerEnvironment {
        python_full_version: python.clone(),
        implementation_version: python.clone(),
        python_version: python,
        sys_platform: platform.to_owned(),
        platform_system: system.to_owned(),
        platform_machine: machine.to_owned(),
        os_name: (if cfg!(windows) { "nt" } else { "posix" }).to_owned(),
        implementation_name: String::new(),
        platform_python_implementation: String::new(),
        platform_release: String::new(),
        platform_version: String::new(),
    }
}
