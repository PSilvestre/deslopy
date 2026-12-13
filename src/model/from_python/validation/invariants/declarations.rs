//! Parse strictly. An omitted permission leaves access open. An empty list denies it.
mod changes;
use super::{Contracts, Record, properties::Property, review::Review};
use crate::Error;
use crate::model::from_python::Origin;
use crate::model::{Checks, File, FileId, ItemId, ItemKind, Model, Smell, Tree};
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
    #[serde(default)]
    properties: Vec<Property>,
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
        if !self.properties.is_empty() && self.writers.is_none() && self.immutable_after.is_none() {
            return Err("properties require writers or immutable_after");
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

    fn suggest<'a>(&'a self, name: &str, kinds: &[ItemKind], model: &Model) -> Option<&'a str> {
        let mut candidates = self.full.iter().filter_map(|(full, id)| {
            let item = &model.items[id.as_ref()?.index()];
            (kinds.contains(&item.kind) && (near(name, full) || near(name, &item.name)))
                .then_some(full.as_str())
        });
        let first = candidates.next()?;
        candidates.next().is_none().then_some(first)
    }

    fn get(&self, name: &str) -> Option<ItemId> {
        self.full.get(name).or_else(|| self.short.get(name)).copied().flatten()
    }
}

pub(in crate::model::from_python) fn load(
    paths: &[SystemPathBuf],
    root: &SystemPath,
    model: &mut Model,
    checks: &Checks,
    metadata: &toml::Table,
) -> Result<Contracts, Error> {
    if paths.is_empty() {
        return Ok(Contracts::default());
    }
    let mut contracts = Contracts { review: Review::new(checks), ..Contracts::default() };
    let compare = checks.contains(&Smell::InvariantWeakening)
        && model.scope.is_none()
        && crate::setting(metadata, "history").and_then(toml::Value::as_bool) != Some(false);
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
        if compare {
            for hit in
                changes::compare(root.as_std_path(), &relative, file, &records, metadata, &text)?
            {
                contracts.report(hit);
            }
        }
        for (key, declaration) in records {
            let line = line(&text, &key);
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
                properties: declaration.properties.clone(),
                subjects: HashSet::new(),
                dependents: HashSet::new(),
            };
            declaration.register(record, &mut contracts, &names, model);
        }
    }
    Ok(contracts)
}

impl Declaration {
    fn register(
        &self,
        mut record: Record,
        contracts: &mut Contracts,
        names: &Names,
        model: &Model,
    ) {
        let mut restrictions = Vec::new();
        let mut invalid = false;
        let mut resolve = |field: &str, entries: &[String], kinds: &[ItemKind]| {
            let mut ids = HashSet::new();
            for name in entries {
                if let Some(item) = names.get(name)
                    && kinds.contains(&model.items[item.index()].kind)
                {
                    ids.insert(item);
                } else {
                    invalid = true;
                    let mut issue = record.issue(
                        Smell::StaleInvariant,
                        &format!("{field} {name}"),
                        &format!(
                            "cannot resolve `{name}` in `{field}` to one suitable project symbol"
                        ),
                    );
                    if let Some(suggestion) = names.suggest(name, kinds, model) {
                        issue.notes.push(format!("did you mean `{suggestion}`?"));
                    }
                    contracts.report(issue);
                }
            }
            ids
        };
        let callable = [ItemKind::Function, ItemKind::Type];
        let dependents = resolve("dependents", &self.dependents, &callable);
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
        if invalid {
            record.properties.clear();
        } else {
            record.dependents = dependents;
        }
        record.subjects = restrictions.iter().map(|r| r.0).collect();
        contracts.register(record, model, restrictions);
    }
}

// One insertion, deletion, substitution or adjacent transposition.
fn near(a: &str, b: &str) -> bool {
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let (a, b) = if a.len() >= b.len() {
        (a.as_bytes(), b.as_bytes())
    } else {
        (b.as_bytes(), a.as_bytes())
    };
    let i = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    if a.len() != b.len() {
        return a[i + 1..] == b[i..];
    }
    i < a.len()
        && (a[i + 1..] == b[i + 1..]
            || (i + 1 < a.len()
                && a[i] == b[i + 1]
                && a[i + 1] == b[i]
                && a[i + 2..] == b[i + 2..]))
}

impl Declaration {
    fn relaxations(&self, after: &Self) -> Vec<String> {
        let mut changes = Vec::new();
        for (label, old, new) in [
            ("writers", &self.writers, &after.writers),
            ("readers", &self.readers, &after.readers),
            ("constructors", &self.constructors, &after.constructors),
        ] {
            let Some(old) = old else { continue };
            if let Some(new) = new {
                for name in new.iter().filter(|id| !old.contains(id)) {
                    changes.push(format!("added `{name}` to {label}"));
                }
            } else if label != "writers" || after.immutable_after.is_none() {
                changes.push(format!("removed {label} restriction"));
            }
        }
        for (label, old, new) in [
            ("protects", &self.protects, &after.protects),
            ("forbidden_calls", &self.forbidden_calls, &after.forbidden_calls),
        ] {
            for name in old.iter().filter(|id| !new.contains(id)) {
                changes.push(format!("removed `{name}` from {label}"));
            }
        }
        if self.immutable_after.is_some()
            && after.immutable_after.is_none()
            && after.writers.as_ref().is_none_or(|v| !v.is_empty())
        {
            changes.push("removed immutable_after".to_owned());
        }
        if self.properties.iter().any(|p| !after.properties.contains(p)) {
            changes.push("removed a declared property".to_owned());
        }
        changes
    }
}

fn line(text: &str, key: &Spanned<String>) -> u32 {
    u32::try_from(text[..key.span().start].matches('\n').count() + 1).unwrap_or(u32::MAX)
}
