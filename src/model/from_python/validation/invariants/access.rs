//! Match actual uses by definition. A reference to a class in an annotation is no construction.
use super::Record;
use crate::model::from_python::{
    Origin, Resolver,
    definitions::{decorated, receiver},
    inherit,
};
use crate::model::{Finding, ItemId, Model, Smell};
use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor, TraversalSignal};
use ruff_python_ast::{AnyNodeRef, Expr, ExprCall, Stmt, StmtFunctionDef};
use ruff_text_size::Ranged;
use std::collections::{HashMap, HashSet};
use ty_python_semantic::types::Type;

const MUTATIONS: &[&str] = &[
    "append",
    "extend",
    "insert",
    "pop",
    "clear",
    "remove",
    "reverse",
    "sort",
    "update",
    "popitem",
    "setdefault",
    "add",
    "discard",
    "difference_update",
    "intersection_update",
    "symmetric_difference_update",
];

struct Rule {
    record: usize,
    smell: Smell,
    allowed: HashSet<ItemId>,
}

/// Limit type lookups to the field names and operations the project protects.
#[derive(Default)]
pub(super) struct Targets {
    rules: HashMap<ItemId, Vec<Rule>>,
    fields: HashMap<String, HashMap<ItemId, ItemId>>,
    calls: bool,
}

impl Targets {
    pub(super) fn add(
        &mut self,
        model: &Model,
        index: usize,
        item: ItemId,
        smell: Smell,
        allowed: HashSet<ItemId>,
    ) {
        let target = &model.items[item.index()];
        if matches!(smell, Smell::ForbiddenCall | Smell::InvariantConstruction) {
            self.calls = true;
        } else if let Some(class) = target.parent {
            self.fields
                .entry(inherit::bare(&target.name).to_owned())
                .or_default()
                .insert(class, item);
        }
        let checks = self.rules.entry(item).or_default();
        if matches!(smell, Smell::InvariantWrite | Smell::ImmutableField) {
            checks.push(Rule {
                record: index,
                smell: Smell::InvariantEscape,
                allowed: HashSet::new(),
            });
        }
        checks.push(Rule { record: index, smell, allowed });
    }

    pub(super) fn check(
        &self,
        records: &[Record],
        origin: &Origin,
        body: &[Stmt],
        resolver: &Resolver<'_, '_>,
        model: &Model,
    ) -> Vec<Finding> {
        let mut scan = Scan {
            targets: self,
            records,
            origin,
            resolver,
            model,
            parents: Vec::new(),
            hits: Vec::new(),
        };
        scan.visit_body(body);
        scan.hits
    }
}

struct Scan<'a, 's, 'w, 'db> {
    targets: &'a Targets,
    records: &'a [Record],
    hits: Vec<Finding>,
    origin: &'a Origin,
    resolver: &'a Resolver<'w, 'db>,
    model: &'a Model,
    parents: Vec<AnyNodeRef<'s>>,
}

#[derive(Clone, Copy)]
enum Use {
    Call,
    Read,
    Write,
    Return,
}

impl Use {
    fn action(self, smell: Smell) -> Option<&'static str> {
        match (self, smell) {
            (Self::Call, Smell::InvariantConstruction) => Some("constructs"),
            (Self::Call, Smell::ForbiddenCall) => Some("calls"),
            (Self::Write, Smell::InvariantWrite | Smell::ImmutableField) => Some("changes"),
            (Self::Return, Smell::InvariantEscape) => Some("returns"),
            (Self::Read | Self::Return, Smell::InvariantRead) => Some("reads"),
            _ => None,
        }
    }
}

impl<'s> SourceOrderVisitor<'s> for Scan<'_, 's, '_, '_> {
    fn enter_node(&mut self, node: AnyNodeRef<'s>) -> TraversalSignal {
        self.parents.push(node);
        TraversalSignal::Traverse
    }

    fn leave_node(&mut self, _: AnyNodeRef<'s>) {
        self.parents.pop();
    }

    fn visit_expr(&mut self, expr: &'s Expr) {
        match expr {
            Expr::Call(call) => {
                if self.targets.calls
                    && let Some(id) = self.callee(&call.func)
                {
                    self.check(id, Use::Call, expr, None);
                }
                if let Some((id, usage, base)) = self.dynamic(call) {
                    self.check(id, usage, expr, Some(base));
                }
            }
            Expr::Attribute(attr) if self.targets.fields.contains_key(attr.attr.as_str()) => {
                if let Some(id) = self
                    .resolver
                    .defined(attr.attr.start())
                    .or_else(|| self.resolver.single(expr))
                    .or_else(|| self.field(&attr.value, &attr.attr))
                    && self.targets.rules.contains_key(&id)
                {
                    let usage = self.access(expr, attr.ctx.is_load());
                    self.check(id, usage, expr, Some(&attr.value));
                }
            }
            Expr::Name(name)
                if name.ctx.is_store() && self.targets.fields.contains_key(name.id.as_str()) =>
            {
                if let Some(id) = self.resolver.defined(name.start()) {
                    self.check(id, Use::Write, expr, None);
                }
            }
            _ => {}
        }
        source_order::walk_expr(self, expr);
    }
}

impl<'s> Scan<'_, 's, '_, '_> {
    // Defaults and decorators execute in the enclosing scope.
    fn function(&self, expr: &Expr) -> Option<&'s StmtFunctionDef> {
        self.parents
            .iter()
            .rev()
            .filter_map(|node| node.as_stmt_function_def().copied())
            .find(|f| f.body.first().is_some_and(|s| s.start() <= expr.start()))
    }

    fn callee(&self, expr: &Expr) -> Option<ItemId> {
        if matches!(self.resolver.type_of(expr), Some(Type::ClassLiteral(_))) {
            return self.resolver.class_of(expr);
        }
        if let Some(id) = self.resolver.function_of(expr).or_else(|| self.resolver.single(expr)) {
            return Some(id);
        }
        let name = expr.as_name_expr()?;
        let f = self.function(expr)?;
        if decorated(&f.decorator_list, "classmethod")
            && self.resolver.bound_at(name, receiver(f)?.name.start())
        {
            return self.model.items[self.resolver.defined(f.name.start())?.index()].parent;
        }
        None
    }

    fn field(&self, base: &Expr, name: &str) -> Option<ItemId> {
        let owners = self.targets.fields.get(name)?;
        let class = self.resolver.class_of(base)?;
        let member = |class| owners.get(&class).copied();
        member(class).or_else(|| inherit::nearest(&self.model.bases, class, member))
    }

    fn dynamic<'a>(&self, call: &'a ExprCall) -> Option<(ItemId, Use, &'a Expr)> {
        let [base, Expr::StringLiteral(key), ..] = &call.arguments.args[..] else { return None };
        let name = call.func.as_name_expr()?.id.as_str();
        let usage = match name {
            "setattr" | "delattr" => Use::Write,
            "getattr" => Use::Read,
            _ => return None,
        };
        if !self.resolver.standard(&call.func, "builtins.pyi", name) {
            return None;
        }
        Some((self.field(base, key.value.to_str())?, usage, base))
    }

    fn access(&self, expr: &Expr, load: bool) -> Use {
        if !load {
            return Use::Write;
        }
        let container = || {
            ["list", "dict", "set", "bytearray"]
                .iter()
                .any(|name| self.resolver.standard(expr, "builtins.pyi", name))
        };
        match self.parents.as_slice() {
            [.., AnyNodeRef::StmtReturn(_)] if container() => Use::Return,
            [.., AnyNodeRef::ExprSubscript(sub)]
                if !sub.ctx.is_load() && sub.value.range() == expr.range() =>
            {
                Use::Write
            }
            [.., AnyNodeRef::ExprCall(call), AnyNodeRef::ExprAttribute(method)]
                if call.func.range() == method.range()
                    && MUTATIONS.contains(&method.attr.as_str())
                    && container() =>
            {
                Use::Write
            }
            _ => Use::Read,
        }
    }

    fn declaration(&self, expr: &Expr) -> bool {
        let Some(AnyNodeRef::StmtAnnAssign(a)) = self.parents.last() else { return false };
        a.target.range() == expr.range()
            && a.value.as_deref().is_none_or(|v| {
                v.as_call_expr()
                    .is_some_and(|c| self.resolver.standard(&c.func, "dataclasses.pyi", "field"))
            })
    }

    fn check(&mut self, id: ItemId, usage: Use, expr: &Expr, base: Option<&Expr>) {
        let Some(rules) = self.targets.rules.get(&id) else { return };
        if self.declaration(expr) {
            return;
        }
        let function = self.function(expr);
        let caller = function.and_then(|f| self.resolver.defined(f.name.start()));
        for Rule { record, smell, allowed } in rules {
            let Some(verb) = usage.action(*smell) else { continue };
            let record = &self.records[*record];
            if caller.is_some_and(|item| allowed.contains(&item))
                || (*smell == Smell::ImmutableField && self.initializes(function, caller, id, base))
                || (*smell == Smell::ForbiddenCall
                    && !self.model.files[self.origin.file.index()]
                        .path
                        .starts_with(&record.directory))
            {
                continue;
            }
            let who =
                caller.map_or_else(|| self.origin.name.clone(), |item| self.model.qualified(item));
            let what = self.model.qualified(id);
            let invariant = &record.origin.name;
            let mut hit = self.origin.finding(
                *smell,
                "",
                format!("{invariant}: `{who}` {verb} `{what}`"),
                [(self.resolver.line(expr), self.resolver.quote(expr))],
            );
            hit.key = format!("{invariant} {who} {what}");
            hit.notes.push(format!(
                "{}:{}: {}",
                self.model.files[record.origin.file.index()].path,
                record.line,
                record.statement
            ));
            if !allowed.is_empty() {
                let mut names: Vec<_> =
                    allowed.iter().map(|&item| self.model.qualified(item)).collect();
                names.sort_unstable();
                hit.notes.push(format!("permitted in {}", names.join(", ")));
            }
            if let Some(reason) = &record.simplification {
                hit.notes.push(reason.clone());
            }
            self.hits.push(hit);
        }
    }

    fn initializes(
        &self,
        function: Option<&StmtFunctionDef>,
        caller: Option<ItemId>,
        id: ItemId,
        base: Option<&Expr>,
    ) -> bool {
        let (Some(function), Some(caller), Some(Expr::Name(base))) = (function, caller, base)
        else {
            return false;
        };
        function.name.as_str() == "__init__"
            && self.model.items[id.index()].parent == self.model.items[caller.index()].parent
            && receiver(function).is_some_and(|p| self.resolver.bound_at(base, p.name.start()))
    }
}
