//! Every reference from a module's code to an item: each name it reads and
//! each attribute it names that ty resolves to one, outside `import`
//! statements and string annotations included. A reference is held by the
//! innermost item whose definition holds it.

use std::collections::HashMap;

use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor, TraversalSignal};
use ruff_python_ast::{AnyNodeRef, Expr, ExprCall, ExprContext, ExprRef, Stmt, UnaryOp};
use ruff_text_size::{Ranged, TextRange, TextSize};

use super::definitions::{called, receiver};
use super::interfaces::{Class, Instances};
use super::overrides::Overrides;
use super::resolve::Resolver;
use super::switches::Switches;
use super::validation::Seen;
use super::wrappers::{self, Candidate};
use crate::model::{FileId, Item, ItemId, ItemKind, NodeId, Read, Reference};

/// Functions that make a new container of what they are given.
const COPIES: [&str; 8] =
    ["copy", "deepcopy", "dict", "frozenset", "list", "set", "sorted", "tuple"];

/// The references of the modules, their functions that may be wrappers,
/// and what they show of calls.
#[derive(Default)]
pub(super) struct Found<'db> {
    pub(super) references: Vec<Reference>,
    /// Private methods that only constructors call on their own instance.
    setup: HashMap<ItemId, bool>,
    pub(super) candidates: Vec<(ItemId, Candidate)>,
    pub(super) seen: Seen,
    pub(super) classes: Vec<Class>,
    pub(super) instances: Instances<'db>,
    pub(super) switches: Switches,
    pub(super) overrides: Overrides,
}

impl Found<'_> {
    pub(super) fn new(checks: crate::model::Checks) -> Self {
        Self { seen: Seen::new(checks), ..Self::default() }
    }

    pub(super) fn mark_setup(&self, items: &mut [Item]) {
        for (&method, &only_setup) in &self.setup {
            if only_setup {
                items[method.index()].takes_self = false;
            }
        }
    }
}

/// A module being read, and the items of the project.
#[derive(Clone, Copy)]
pub(super) struct Module<'m> {
    pub(super) id: FileId,
    pub(super) node: NodeId,
    /// It is a package's `__init__`: what it imports is the package's interface.
    pub(super) package: bool,
    pub(super) items: &'m [Item],
}

/// Adds to `found` the references `body`, the code of `module`, makes.
pub(super) fn read<'db>(
    found: &mut Found<'db>,
    module: Module<'_>,
    resolver: &Resolver<'_, 'db>,
    body: &[Stmt],
) {
    let mut walk =
        Walk { resolver, module, found, holder: None, receiver: None, parents: Vec::new() };
    walk.visit_body(body);
}

struct Walk<'a, 'w, 'db> {
    resolver: &'w Resolver<'w, 'db>,
    module: Module<'w>,
    found: &'w mut Found<'db>,
    holder: Option<ItemId>,
    /// In a method: its first parameter, `self` or `cls`, and its class.
    receiver: Option<(&'a str, ItemId)>,
    /// The nodes that hold the one being read, the innermost last.
    parents: Vec<AnyNodeRef<'a>>,
}

impl<'a> SourceOrderVisitor<'a> for Walk<'a, '_, '_> {
    fn enter_node(&mut self, node: AnyNodeRef<'a>) -> TraversalSignal {
        self.parents.push(node);
        TraversalSignal::Traverse
    }

    fn leave_node(&mut self, _node: AnyNodeRef<'a>) {
        self.parents.pop();
    }

    fn visit_body(&mut self, body: &'a [Stmt]) {
        for (at, stmt) in body.iter().enumerate() {
            self.found.switches.branched(stmt, &body[at + 1..], self.function());
            self.visit_stmt(stmt);
        }
    }

    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if let Stmt::Match(switch) = stmt {
            let place = (self.module.id, self.module.node);
            self.found.switches.matched(switch, self.function(), place, self.resolver);
        }
        let holder = match stmt {
            Stmt::ImportFrom(import) if self.module.package || self.holder.is_none() => {
                let package = self.module.package;
                self.found.seen.export(self.resolver.imported(import, package), package);
                return;
            }
            Stmt::Import(_) | Stmt::ImportFrom(_) => return,
            Stmt::ClassDef(class) => {
                let item = self.definition(&class.name);
                if let Some(item) = item {
                    self.found.seen.initialized(&class.body, self.resolver);
                    self.found.classes.push(Class::new(class, item, self.module.id, self.resolver));
                    self.found.overrides.class(class, item, self.module.id, self.resolver);
                }
                item
            }
            Stmt::FunctionDef(function) => {
                let item = self.definition(&function.name);
                if let Some(item) = item {
                    if let Some(candidate) =
                        wrappers::candidate(function, item, self.module.items, self.resolver)
                    {
                        self.found.candidates.push((item, candidate));
                    }
                    let at = (self.module.id, self.module.node);
                    self.found.seen.signature(
                        function,
                        (item, self.module.items),
                        at,
                        self.resolver,
                    );
                }
                item
            }
            Stmt::Assign(assign) if self.outside_functions() => {
                let item = assign.targets.iter().find_map(|target| self.bound(target));
                if let (Some(item), Expr::Lambda(lambda)) = (item, &*assign.value)
                    && let Some(candidate) =
                        wrappers::lambda(lambda, item, self.module.items, self.resolver)
                {
                    self.found.candidates.push((item, candidate));
                }
                item
            }
            Stmt::AnnAssign(assign) if self.outside_functions() => self.bound(&assign.target),
            _ => None,
        };
        let receiver = self.receiver_in(stmt, holder);
        let outer = (self.holder, self.receiver);
        self.holder = holder.or(outer.0);
        self.receiver = receiver;
        source_order::walk_stmt(self, stmt);
        (self.holder, self.receiver) = outer;
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        let place = (self.module.id, self.module.node);
        self.found.seen.check((expr, &self.parents), self.holder, place, self.resolver);
        let test = (expr, self.condition(expr));
        // `not isinstance(x, A)` is a guard: it holds each kind that it does not name.
        if !matches!(self.parents.last(), Some(AnyNodeRef::ExprUnaryOp(not)) if not.op == UnaryOp::Not)
        {
            self.found.switches.test(test, self.function(), place, self.resolver);
        }
        if let Expr::If(choice) = expr {
            self.found.switches.chosen(choice, self.function());
        }
        match expr {
            Expr::Name(name) if name.ctx != ExprContext::Store => self.refer(expr),
            Expr::Attribute(_) => self.refer(expr),
            Expr::Call(call) => {
                let (receiver, resolver) = (self.receiver, self.resolver);
                let class = |x: &Expr| match (x, receiver) {
                    (Expr::Name(name), Some((own, class))) if name.id.as_str() == own => {
                        Some(class)
                    }
                    _ => resolver.class_of(x),
                };
                self.found.seen.probe((call, self.parents.last()), class, place, resolver);
            }
            Expr::StringLiteral(string) => {
                self.found.seen.outside_use(string.value.to_str());
                if let Some((annotation, model)) = self.resolver.annotation(string) {
                    let resolver = self.resolver.within(&model);
                    let mut walk = Walk {
                        resolver: &resolver,
                        module: self.module,
                        found: &mut *self.found,
                        holder: self.holder,
                        receiver: self.receiver,
                        parents: Vec::new(),
                    };
                    walk.visit_expr(&annotation);
                    return;
                }
            }
            _ => {}
        }
        source_order::walk_expr(self, expr);
    }
}

impl<'a> Walk<'a, '_, '_> {
    fn definition(&mut self, name: &ruff_python_ast::Identifier) -> Option<ItemId> {
        let item = self.resolver.defined(name.start())?;
        if self.holder.is_none() && self.resolver.public(name) {
            self.found.seen.export([item], false);
        }
        Some(item)
    }

    /// The receiver of the code in `stmt`, whose item is `holder`. In a
    /// method, ty's type of `self` is one of its class's instances.
    fn receiver_in(&mut self, stmt: &'a Stmt, holder: Option<ItemId>) -> Option<(&'a str, ItemId)> {
        match stmt {
            Stmt::FunctionDef(function) => {
                match holder.map(|item| self.module.items[item.index()].parent) {
                    Some(Some(class)) => {
                        let first = receiver(function)?;
                        if let Some(ty) = self.resolver.type_of(first) {
                            self.found.instances.note(class, ty);
                        }
                        Some((first.name.as_str(), class))
                    }
                    Some(None) => None,
                    // A function in a function sees the receiver of the one it is in.
                    None => self.receiver,
                }
            }
            Stmt::ClassDef(_) => None,
            _ => self.receiver,
        }
    }

    fn refer(&mut self, expr: &Expr) {
        let items = self.resolver.items(expr);
        if items.is_empty() {
            self.found.seen.unresolved(expr, &self.parents, self.resolver);
        }
        for item in items {
            let reference = Reference {
                file: self.module.id,
                line: self.resolver.line(expr),
                from: self.module.node,
                holder: self.holder,
                item,
                read: self.read(expr, item),
            };
            let target = &self.module.items[item.index()];
            let kind = target.kind;
            if target.takes_self
                && !target.protocol
                && super::inherit::bare(&target.name).starts_with('_')
            {
                let setup = self.holder.is_some_and(|id| {
                    let caller = &self.module.items[id.index()];
                    caller.parent == target.parent
                        && super::definitions::CONSTRUCTORS
                            .contains(&super::inherit::bare(&caller.name))
                        && called(expr, &self.parents).is_some()
                        && self.receiver.is_some_and(|(own, _)| {
                            expr.as_attribute_expr()
                                .and_then(|a| a.value.as_name_expr())
                                .is_some_and(|name| name.id == own)
                        })
                });
                *self.found.setup.entry(item).or_insert(true) &= setup;
            }
            if kind == ItemKind::Type {
                self.instance(item, expr);
            }
            let site = (reference.file, reference.line);
            self.found.seen.reference((item, kind), expr, &self.parents, self.resolver, site);
            self.found.references.push(reference);
        }
    }

    /// Notes what ty says an instance of `class` is, if `expr`, which names
    /// it, is an annotation or is called.
    fn instance(&mut self, class: ItemId, expr: &Expr) {
        let call = called(expr, &self.parents);
        let types =
            [self.resolver.type_of(expr), call.and_then(|call| self.resolver.type_of(call))];
        for ty in types.into_iter().flatten() {
            self.found.instances.note(class, ty);
        }
    }

    /// What the code at `expr`, which names `item`, does with the
    /// attribute's value, or with what calling the method hands out.
    fn read(&self, expr: &Expr, item: ItemId) -> Read {
        let item = &self.module.items[item.index()];
        let writes =
            matches!(expr, Expr::Attribute(attribute) if attribute.ctx != ExprContext::Load);
        if writes || item.parent.is_none() {
            return Read::Works;
        }
        // A value class's fields are its value: nothing can change them.
        if item.kind == ItemKind::Field
            && item.parent.is_some_and(|class| self.resolver.value_class(class))
        {
            return Read::Copies;
        }
        let mut above = self.parents.len();
        let mut held = ExprRef::from(expr);
        if item.kind == ItemKind::Function
            && let Some(call) = called(expr, &self.parents)
        {
            held = ExprRef::Call(call);
            above -= 1;
        }
        match around(held.range(), &self.parents[..above]) {
            Around::Copies => Read::Copies,
            _ if self.resolver.immutable(held) => {
                if item.kind == ItemKind::Field && self.returns_field(expr, item) {
                    Read::Returns
                } else {
                    Read::Copies
                }
            }
            Around::Reaches | Around::Hands if self.resolver.project_object(held) => {
                Read::Navigates
            }
            _ => Read::Works,
        }
    }

    /// The method puts its field directly in a returned row or a new instance of its class.
    fn returns_field(&self, expr: &Expr, item: &Item) -> bool {
        use AnyNodeRef::{Arguments, ExprCall, ExprDict, Keyword, StmtReturn};

        let Some((receiver, class)) = self.receiver else { return false };
        let Some(attribute) = expr.as_attribute_expr() else { return false };
        if item.parent != Some(class)
            || attribute.value.as_name_expr().is_none_or(|name| name.id != receiver)
        {
            return false;
        }
        let Some(function) = self.parents.iter().rev().find_map(|node| node.as_stmt_function_def())
        else {
            return false;
        };
        let body = ruff_python_ast::helpers::body_without_leading_docstring(&function.body);
        let [setup @ .., Stmt::Return(_)] = body else { return false };
        if !setup.iter().all(|stmt| matches!(stmt, Stmt::Assign(a) if matches!(a.targets.as_slice(), [Expr::Name(_)]) && a.value.is_attribute_expr())) {
            return false;
        }
        match self.parents.as_slice() {
            [.., StmtReturn(_), ExprDict(row)] => row
                .items
                .iter()
                .any(|entry| entry.key.is_some() && entry.value.range() == expr.range()),
            [.., StmtReturn(_), ExprCall(call), Arguments(_)] => {
                self.resolver.items(&call.func) == [class]
            }
            [.., StmtReturn(_), ExprCall(call), Arguments(_), Keyword(keyword)] => {
                keyword.arg.is_some() && self.resolver.items(&call.func) == [class]
            }
            _ => false,
        }
    }

    /// Where the condition that holds `expr` starts: `and` and `or` join
    /// tests into one.
    fn condition(&self, expr: &Expr) -> TextSize {
        let mut start = expr.start();
        for parent in self.parents.iter().rev() {
            let AnyNodeRef::ExprBoolOp(joined) = parent else { break };
            start = joined.start();
        }
        start
    }

    /// The function whose code is being read.
    fn function(&self) -> Option<ItemId> {
        self.holder.filter(|holder| self.module.items[holder.index()].kind == ItemKind::Function)
    }

    /// Whether the code being read is a module's or a class body's.
    fn outside_functions(&self) -> bool {
        self.holder.is_none_or(|holder| self.module.items[holder.index()].kind == ItemKind::Type)
    }

    /// The first item that an assignment to `target` binds, if it binds
    /// one: `__le__ = less = less` binds `less`.
    fn bound(&self, target: &Expr) -> Option<ItemId> {
        match target {
            Expr::Name(name) => self.resolver.defined(name.start()),
            Expr::Tuple(tuple) => tuple.elts.iter().find_map(|element| self.bound(element)),
            _ => None,
        }
    }
}

/// What the code around a value does with it.
enum Around {
    /// It takes a copy: `x.copy()`, `list(x)`.
    Copies,
    /// It reaches one of the value's members: `x.method()`.
    Reaches,
    /// It hands the value to a call: `f(x)`.
    Hands,
    Other,
}

/// What the code around `held`, which `parents` hold, does with its value.
fn around(held: TextRange, parents: &[AnyNodeRef<'_>]) -> Around {
    let parent = |up: usize| parents.len().checked_sub(up).map(|at| parents[at]);
    match parent(1) {
        Some(AnyNodeRef::ExprAttribute(attribute)) if attribute.value.range() == held => {
            if attribute.attr.as_str() == "copy" {
                Around::Copies
            } else {
                Around::Reaches
            }
        }
        Some(AnyNodeRef::Arguments(_)) if matches!(parent(2), Some(AnyNodeRef::ExprCall(call)) if copies_its_argument(call, held)) => {
            Around::Copies
        }
        Some(AnyNodeRef::Arguments(_) | AnyNodeRef::Keyword(_)) => Around::Hands,
        _ => Around::Other,
    }
}

/// Whether `call` takes a copy of its one argument, at `argument`:
/// `tuple(queue.items)`, `copy.deepcopy(queue.items)`.
fn copies_its_argument(call: &ExprCall, argument: TextRange) -> bool {
    let function = match &*call.func {
        Expr::Name(name) => name.id.as_str(),
        Expr::Attribute(attribute) => attribute.attr.as_str(),
        _ => return false,
    };
    matches!(&call.arguments.args[..], [only] if only.range() == argument)
        && call.arguments.keywords.is_empty()
        && COPIES.contains(&function)
}
