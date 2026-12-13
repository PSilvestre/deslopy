//! Match actual uses by definition. A reference to a class in an annotation is no construction.
use super::{Record, properties, review::Review};
use crate::model::from_python::{
    Origin, Resolver,
    definitions::{decorated, receiver},
    inherit,
};
use crate::model::{Finding, ItemId, Model, Smell};
use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor, TraversalSignal};
use ruff_python_ast::{AnyNodeRef, Expr, ExprCall, Stmt, StmtFunctionDef};
use ruff_text_size::{Ranged, TextSize};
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
        self.rules.entry(item).or_default().push(Rule { record: index, smell, allowed });
    }

    pub(super) fn check(
        &self,
        records: &[Record],
        origin: &Origin,
        body: &[Stmt],
        resolver: &Resolver<'_, '_>,
        model: &Model,
        review: &mut Review,
    ) -> Vec<Finding> {
        let mut scan = Scan {
            targets: self,
            review,
            aliases: HashMap::new(),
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
    review: &'a mut Review,
    aliases: HashMap<String, Vec<(TextSize, ItemId)>>,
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
    AliasWrite,
    AliasReturn,
    Allocate,
}

impl Rule {
    fn writer(&self) -> bool {
        matches!(self.smell, Smell::InvariantWrite | Smell::ImmutableField)
    }

    fn operation(&self, usage: Use) -> Option<(Smell, &'static str)> {
        let rule = self.smell;
        Some(match (usage, rule) {
            (Use::Call, Smell::InvariantConstruction) => (rule, "constructs"),
            (Use::Call, Smell::ForbiddenCall) => (rule, "calls"),
            (Use::Write, _) if self.writer() => (rule, "changes"),
            (Use::Read | Use::Return, Smell::InvariantRead) => (rule, "reads"),
            (Use::Return, _) if self.writer() => (Smell::InvariantEscape, "returns"),
            (Use::AliasReturn, _) if self.writer() => {
                (Smell::InvariantBypass, "returns a mutable alias of")
            }
            (Use::AliasWrite, _) if self.writer() => {
                (Smell::InvariantBypass, "changes an alias of")
            }
            (Use::Allocate, Smell::InvariantConstruction) => {
                (Smell::UnprotectedConstruction, "allocates directly with __new__ for")
            }
            _ => return None,
        })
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
            Expr::Call(call) => self.call(call, expr),
            Expr::Attribute(attr) if self.targets.fields.contains_key(attr.attr.as_str()) => {
                if let Some(id) = self
                    .resolver
                    .defined(attr.attr.start())
                    .or_else(|| self.resolver.single(expr))
                    .or_else(|| self.field(&attr.value, &attr.attr))
                    && self.targets.rules.contains_key(&id)
                {
                    let usage = self.access(expr, attr.ctx.is_load());
                    if matches!(usage, Use::Read) {
                        self.alias(expr, id);
                    }
                    self.check(id, usage, expr, Some(&attr.value));
                }
            }
            Expr::Name(name) if name.ctx.is_load() && !self.aliases.is_empty() => {
                self.check_alias(name, expr);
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

    fn call(&mut self, call: &ExprCall, expr: &Expr) {
        if self.targets.calls {
            if let Some(id) = self.callee(&call.func) {
                self.check(id, Use::Call, expr, None);
            }
            if call.func.as_attribute_expr().is_some_and(|a| a.attr.as_str() == "__new__")
                && let Some(class) = call.arguments.args.first().and_then(|e| self.callee(e))
            {
                self.check(class, Use::Allocate, expr, None);
            }
        }
        if let Some((id, usage, base)) = self.dynamic(call) {
            self.check(id, usage, expr, Some(base));
        }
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

    fn check_alias(&mut self, name: &ruff_python_ast::ExprName, expr: &Expr) {
        if let Some(aliases) = self.aliases.get(name.id.as_str())
            && let Some(&(_, id)) = aliases.iter().find(|(at, _)| self.resolver.bound_at(name, *at))
        {
            match self.access(expr, true) {
                Use::Return => self.check(id, Use::AliasReturn, expr, None),
                Use::Write => self.check(id, Use::AliasWrite, expr, None),
                _ => {}
            }
        }
    }

    fn alias(&mut self, expr: &Expr, id: ItemId) {
        let target = match self.parents.last() {
            Some(AnyNodeRef::StmtAssign(a))
                if a.value.range() == expr.range() && a.targets.len() == 1 =>
            {
                &a.targets[0]
            }
            Some(AnyNodeRef::StmtAnnAssign(a))
                if a.value.as_ref().is_some_and(|v| v.range() == expr.range()) =>
            {
                &*a.target
            }
            _ => return,
        };
        if let Expr::Name(name) = target
            && self.container(expr)
        {
            self.aliases.entry(name.id.to_string()).or_default().push((name.start(), id));
        }
    }

    fn container(&self, expr: &Expr) -> bool {
        ["list", "dict", "set", "bytearray"]
            .iter()
            .any(|name| self.resolver.standard(expr, "builtins.pyi", name))
    }

    fn access(&self, expr: &Expr, load: bool) -> Use {
        if !load {
            return Use::Write;
        }
        let container = || self.container(expr);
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
        for rule in rules {
            let index = rule.record;
            let record = &self.records[index];
            let permitted = caller.filter(|item| rule.allowed.contains(item));
            if rule.smell == Smell::ImmutableField && self.initializes(function, caller, id, base) {
                continue;
            }
            if rule.smell == Smell::ForbiddenCall
                && !self.model.files[self.origin.file.index()].path.starts_with(&record.directory)
            {
                continue;
            }
            if let Some(operation) = rule.operation(usage) {
                if let Some(user) = permitted
                    && !matches!(usage, Use::AliasReturn)
                    && operation.0 != Smell::InvariantEscape
                {
                    self.review.used(index, rule.smell, user);
                } else {
                    if rule.writer() {
                        self.review.block(index);
                    }
                    self.hits.push(self.diagnostic(id, caller, expr, rule, operation));
                }
            } else if matches!(usage, Use::Read)
                && rule.writer()
                && permitted.is_none()
                && !record.properties.is_empty()
                && let Some(operation) =
                    properties::repeated(&record.properties, expr, &self.parents, self.resolver)
            {
                self.review.suggest(index, self.diagnostic(id, caller, expr, rule, operation));
            }
        }
    }

    fn diagnostic(
        &self,
        id: ItemId,
        caller: Option<ItemId>,
        expr: &Expr,
        rule: &Rule,
        (kind, verb): (Smell, &str),
    ) -> Finding {
        let record = &self.records[rule.record];
        let who =
            caller.map_or_else(|| self.origin.name.clone(), |item| self.model.qualified(item));
        let what = self.model.qualified(id);
        let invariant = &record.origin.name;
        let mut hit = self.origin.finding(
            kind,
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
        if !rule.allowed.is_empty() && rule.smell == kind {
            let mut names: Vec<_> =
                rule.allowed.iter().map(|&item| self.model.qualified(item)).collect();
            names.sort_unstable();
            hit.notes.push(format!("permitted in {}", names.join(", ")));
        }
        if let Some(reason) = &record.simplification {
            hit.notes.push(reason.clone());
        }
        hit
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
