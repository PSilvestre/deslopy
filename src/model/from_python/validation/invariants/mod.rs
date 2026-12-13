//! Resolve a project's declarations once. A package can own a field used anywhere.
mod access;
mod declarations;
mod properties;
mod review;
pub(in crate::model::from_python) use declarations::load;

use crate::model::from_python::{Origin, Resolver};
use crate::model::{Finding, ItemId, Model, Smell};
use ruff_python_ast::token::{TokenKind, Tokens};
use ruff_python_ast::{Stmt, StmtFunctionDef};
use std::collections::{BTreeMap, HashMap, HashSet};

struct Record {
    origin: Origin,
    line: u32,
    statement: String,
    simplification: Option<String>,
    directory: String,
    tests: Vec<String>,
    properties: Vec<properties::Property>,
    dependents: HashSet<ItemId>,
    subjects: HashSet<ItemId>,
}

impl Record {
    fn issue(&self, smell: Smell, detail: &str, message: &str) -> Finding {
        let id = &self.origin.name;
        self.origin.finding(
            smell,
            &format!(" {detail}"),
            format!("{id}: {message}"),
            [(self.line, format!("[{id}]"))],
        )
    }
}

#[derive(Default)]
pub(in crate::model::from_python) struct Contracts {
    records: Vec<Record>,
    ids: HashMap<String, usize>,
    targets: access::Targets,
    tests: HashSet<String>,
    issues: Vec<Finding>,
    review: review::Review,
    violations: BTreeMap<(Smell, String), Finding>,
}

impl Contracts {
    fn register(
        &mut self,
        record: Record,
        model: &Model,
        rules: Vec<(ItemId, Smell, HashSet<ItemId>)>,
    ) {
        let index = self.records.len();
        let id = &record.origin.name;
        if let Some(&old) = self.ids.get(id) {
            self.review.block(old);
            self.review.block(index);
            let other = &self.records[old];
            let file = &model.files[other.origin.file.index()].path;
            let here = &model.files[record.origin.file.index()].path;
            self.issues.push(record.issue(
                Smell::DuplicateInvariant,
                here,
                &format!("also declared at {file}:{}", other.line),
            ));
        }
        self.ids.insert(id.clone(), index);
        for (item, smell, allowed) in rules {
            self.review.permit(index, smell, &allowed);
            self.targets.add(model, index, item, smell, allowed);
        }
        self.records.push(record);
    }

    pub(in crate::model::from_python) fn check(
        &mut self,
        origin: &Origin,
        body: &[Stmt],
        tokens: &Tokens,
        resolver: &Resolver<'_, '_>,
        model: &Model,
    ) {
        if self.records.is_empty() || !model.in_scope(origin.node) {
            return;
        }
        for token in tokens.iter().filter(|t| t.kind() == TokenKind::Comment) {
            let text = resolver.written_as(token);
            let Some(mark) =
                text.strip_prefix('#').and_then(|s| s.trim_start().strip_prefix("relies on "))
            else {
                continue;
            };
            let id = mark.split_once(':').map_or(mark, |(id, _)| id).trim_end_matches('.');
            if id.contains(' ') {
                continue;
            }
            if !id.is_empty() && !self.ids.contains_key(id) {
                self.report(origin.finding(
                    Smell::UnknownInvariant,
                    &format!(" relies on {id}"),
                    format!("no invariant declares `{id}`"),
                    [(resolver.line(token), text)],
                ));
            }
        }
        for hit in
            self.targets.check(&self.records, origin, body, resolver, model, &mut self.review)
        {
            self.report(hit);
        }
    }

    fn report(&mut self, hit: Finding) {
        self.violations
            .entry((hit.smell, hit.key.clone()))
            .and_modify(|first| {
                if first.at != hit.at && first.also.last() != Some(&hit.at) {
                    first.also.push(hit.at);
                }
            })
            .or_insert(hit);
    }

    pub(in crate::model::from_python) fn tests(&mut self, path: &str, body: &[Stmt]) {
        if self.records.is_empty() {
            return;
        }
        let mut add = |parent: &str, function: &StmtFunctionDef| {
            if function.name.starts_with("test") {
                self.tests.insert(format!("{path}::{parent}{}", function.name));
            }
        };
        for stmt in body {
            match stmt {
                Stmt::FunctionDef(function) => add("", function),
                Stmt::ClassDef(class) => {
                    for method in class.body.iter().filter_map(Stmt::as_function_def_stmt) {
                        add(&format!("{}::", class.name), method);
                    }
                }
                _ => {}
            }
        }
    }

    pub(in crate::model::from_python) fn finish(mut self, model: &Model) -> Vec<Finding> {
        for hit in std::mem::take(&mut self.review).finish(&self.records, model) {
            self.report(hit);
        }
        for record in self.records {
            if record.tests.is_empty() {
                self.issues.push(record.issue(
                    Smell::UncheckedInvariant,
                    "tests",
                    "no test is listed",
                ));
            }
            for test in &record.tests {
                if !self.tests.contains(test) {
                    self.issues.push(record.issue(
                        Smell::UncheckedInvariant,
                        test,
                        &format!("no test definition matches `{test}`"),
                    ));
                }
            }
        }
        self.issues.extend(self.violations.into_values());
        self.issues
    }
}
