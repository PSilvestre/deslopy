//! Parse strictly. An omitted permission leaves access open. An empty list denies it.
use super::{Contracts, Record};
use crate::Error;
use crate::model::from_python::Origin;
use crate::model::{File, FileId, ItemId, ItemKind, Model, Smell, Tree};
use ruff_db::system::{SystemPath, SystemPathBuf};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use toml::Spanned;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Declaration {
    statement: String,
    simplification: Option<String>,
    #[serde(default)]
    protects: Vec<String>,
    writers: Option<Vec<String>>,
    readers: Option<Vec<String>>,
    constructors: Option<Vec<String>>,
    immutable_after: Option<String>,
    #[serde(default)]
    forbidden_calls: Vec<String>,
    #[serde(default)]
    dependents: Vec<String>,
    #[serde(default)]
    tests: Vec<String>,
}

impl Declaration {
    fn validate(&self) -> Result<(), &'static str> {
        if self.statement.trim().is_empty()
            || self.simplification.as_ref().is_some_and(|s| s.trim().is_empty())
        {
            return Err("use nonempty text for statement and simplification");
        }
        if let Some(phase) = &self.immutable_after
            && (phase != "__init__" || self.writers.is_some())
        {
            return Err("immutable_after accepts only \"__init__\" and excludes writers");
        }
        let fields =
            self.writers.is_some() || self.readers.is_some() || self.immutable_after.is_some();
        if fields && self.constructors.is_some() {
            return Err("declare field permissions and class construction in separate records");
        }
        if (fields || self.constructors.is_some()) == self.protects.is_empty() {
            return Err("use protects with writers, readers, constructors or immutable_after");
        }
        if self.protects.is_empty() && self.forbidden_calls.is_empty() {
            return Err("declare a protected symbol or a forbidden call");
        }
        Ok(())
    }
}

/// Fully qualified names take precedence. Short names must be unique in the project.
#[derive(Default)]
struct Names {
    full: HashMap<String, Option<ItemId>>,
    short: HashMap<String, Option<ItemId>>,
}

impl Names {
    fn new(model: &Model) -> Self {
        let mut names = Self::default();
        for (i, item) in model.items.iter().enumerate() {
            let id = ItemId::new(i);
            names.full.entry(model.qualified(id)).and_modify(|v| *v = None).or_insert(Some(id));
            names.short.entry(item.name.clone()).and_modify(|v| *v = None).or_insert(Some(id));
        }
        names
    }

    fn get(&self, name: &str) -> Option<ItemId> {
        self.full.get(name).or_else(|| self.short.get(name)).copied().flatten()
    }
}

pub(in crate::model::from_python) fn load(
    paths: &[SystemPathBuf],
    root: &SystemPath,
    model: &mut Model,
) -> Result<Contracts, Error> {
    if paths.is_empty() {
        return Ok(Contracts::default());
    }
    let mut contracts = Contracts::default();
    let names = Names::new(model);
    for path in paths {
        let relative =
            path.strip_prefix(root).expect("walked below root").as_str().replace('\\', "/");
        let failed = |message| Error::new(format!("{relative}: {message}"));
        let text =
            std::fs::read_to_string(path.as_std_path()).map_err(|e| failed(e.to_string()))?;
        let records: BTreeMap<Spanned<String>, Declaration> =
            toml::from_str(&text).map_err(|e| failed(e.to_string()))?;
        let directory =
            relative.strip_suffix("invariants.toml").expect("invariant file").to_owned();
        let file = FileId::new(model.files.len());
        let node = Tree::root();
        model.files.push(File { path: relative.clone(), module: node, lines: 0 });
        for (key, declaration) in records {
            let line = u32::try_from(text[..key.span().start].matches('\n').count() + 1)
                .unwrap_or(u32::MAX);
            let name = key.into_inner();
            if name.is_empty()
                || !name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            {
                return Err(failed(format!("invalid invariant ID `{name}`")));
            }
            declaration.validate().map_err(|why| failed(format!("[{name}] {why}")))?;
            let origin = Origin { name, node, file };
            let record = Record {
                origin,
                line,
                statement: declaration.statement.clone(),
                simplification: declaration.simplification.clone(),
                directory: directory.clone(),
                tests: declaration.tests.clone(),
            };
            declaration.register(record, &mut contracts, &names, model);
        }
    }
    Ok(contracts)
}

impl Declaration {
    fn register(&self, record: Record, contracts: &mut Contracts, names: &Names, model: &Model) {
        let mut restrictions = Vec::new();
        let mut resolve = |field: &str, entries: &[String], kinds: &[ItemKind]| {
            let mut ids = HashSet::new();
            for name in entries {
                if let Some(item) = names.get(name)
                    && kinds.contains(&model.items[item.index()].kind)
                {
                    ids.insert(item);
                } else {
                    contracts.report(record.issue(
                        Smell::StaleInvariant,
                        &format!("{field} {name}"),
                        &format!(
                            "cannot resolve `{name}` in `{field}` to one suitable project symbol"
                        ),
                    ));
                }
            }
            ids
        };
        let callable = [ItemKind::Function, ItemKind::Type];
        resolve("dependents", &self.dependents, &callable);
        for item in resolve("forbidden_calls", &self.forbidden_calls, &callable) {
            restrictions.push((item, Smell::ForbiddenCall, HashSet::new()));
        }
        let kind = if self.constructors.is_some() { ItemKind::Type } else { ItemKind::Field };
        let targets = resolve("protects", &self.protects, &[kind]);
        if self.immutable_after.is_some() {
            for &target in &targets {
                restrictions.push((target, Smell::ImmutableField, HashSet::new()));
            }
        }
        for (field, list, smell) in [
            ("writers", &self.writers, Smell::InvariantWrite),
            ("readers", &self.readers, Smell::InvariantRead),
            ("constructors", &self.constructors, Smell::InvariantConstruction),
        ] {
            let Some(list) = list else { continue };
            let allowed = resolve(field, list, &[ItemKind::Function]);
            for &item in &targets {
                restrictions.push((item, smell, allowed.clone()));
            }
        }
        contracts.register(record, model, restrictions);
    }
}
