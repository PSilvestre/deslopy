//! The items a module defines: its classes, functions and variables, and each
//! class's methods, nested classes and attributes. An attribute is a name its
//! body assigns, or one a method assigns on `self` (or on `cls`). A lambda
//! that a module or a class body binds to one name is a function. What a
//! function defines inside its body is its own code, not an item.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use ruff_db::files::File;
use ruff_python_ast::statement_visitor::{self, StatementVisitor};
use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor};
use ruff_python_ast::{
    AnyNodeRef, Decorator, Expr, ExprCall, ExprContext, ExprLambda, ExprName, Parameter, Stmt,
    StmtClassDef, StmtFunctionDef,
};
use ruff_text_size::{Ranged, TextSize};

use super::resolve::{Sites, Values};
use crate::model::{Item, ItemId, ItemKind, NodeId};

/// Bases whose subclasses' instances are values: enums and named tuples.
const VALUE_BASES: [&str; 7] =
    ["Enum", "Flag", "IntEnum", "IntFlag", "NamedTuple", "ReprEnum", "StrEnum"];

/// Methods that set an instance up rather than work on it.
pub(super) const CONSTRUCTORS: [&str; 3] = ["__init__", "__new__", "__post_init__"];

/// How a function is defined: how many times, and with how many parameters
/// the last time.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Defined {
    pub(super) times: usize,
    pub(super) parameters: usize,
}

/// The items of the modules, where ty says each is defined, and how each
/// function is defined.
#[derive(Default)]
pub(super) struct Found {
    pub(super) items: Vec<Item>,
    pub(super) sites: Sites,
    pub(super) functions: HashMap<ItemId, Defined>,
    pub(super) values: Values,
}

/// Adds to `found` the items `body`, the code of `node` in `file`, defines.
pub(super) fn read(found: &mut Found, file: File, node: NodeId, body: &[Stmt]) {
    Definitions { found, file, node, named: HashMap::new(), class: None, methods: Vec::new() }
        .visit_body(body);
}

struct Definitions<'a, 'm> {
    found: &'m mut Found,
    file: File,
    node: NodeId,
    /// By the class it is written in and its name: an item, for a name bound more than once.
    named: HashMap<(Option<ItemId>, String), ItemId>,
    class: Option<ItemId>,
    /// For each class being read, its methods and the name of each one's first parameter.
    methods: Vec<Vec<(&'a StmtFunctionDef, &'a str)>>,
}

impl<'a> SourceOrderVisitor<'a> for Definitions<'a, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::ClassDef(class) => self.class(class),
            Stmt::FunctionDef(function) => self.function(function),
            Stmt::Assign(assign) => match (&assign.targets[..], &*assign.value) {
                ([Expr::Name(name)], Expr::Lambda(lambda)) => self.lambda(name, lambda),
                (targets, _) => targets.iter().for_each(|target| self.target(target)),
            },
            Stmt::AnnAssign(assign) => self.target(&assign.target),
            Stmt::TypeAlias(alias) => {
                if let Expr::Name(name) = &*alias.name {
                    self.bind(&name.id, ItemKind::Type, &[name.start()]);
                }
            }
            _ => source_order::walk_stmt(self, stmt),
        }
    }
}

impl<'a> Definitions<'a, '_> {
    fn class(&mut self, class: &'a StmtClassDef) {
        let id = self.bind(&class.name, ItemKind::Type, &[class.name.start()]);
        let value = value_class(class);
        if value {
            self.found.values.insert((self.file, class.name.start()));
        }
        let outer = self.class.replace(id);
        self.methods.push(Vec::new());
        self.visit_body(&class.body);
        for (method, receiver) in self.methods.pop().expect("pushed above") {
            // A property of a value derives a view of attributes that nothing changes.
            let property = decorated(&method.decorator_list, "property");
            if value
                && property
                && let Some(&item) = self.named.get(&(Some(id), method.name.to_string()))
            {
                self.found.items[item.index()].takes_self = false;
            }
            let mut assigned = Assigned { receiver, found: Vec::new() };
            assigned.visit_body(&method.body);
            for (name, at) in assigned.found {
                let taken = self.named.get(&(Some(id), name.to_owned()));
                let method_or_class = taken
                    .is_some_and(|&item| self.found.items[item.index()].kind != ItemKind::Field);
                if !method_or_class && !dunder(name) {
                    self.bind(name, ItemKind::Field, &at);
                }
            }
        }
        self.class = outer;
    }

    fn function(&mut self, function: &'a StmtFunctionDef) {
        let name = function.name.as_str();
        let id = self.define(name, function.name.start(), function.parameters.len());
        if let (Some(methods), Some(receiver)) = (self.methods.last_mut(), receiver(function)) {
            methods.push((function, receiver.name.as_str()));
            let decorators: Vec<&str> =
                function.decorator_list.iter().filter_map(|d| last_name(&d.expression)).collect();
            let item = &mut self.found.items[id.index()];
            item.protocol = dunder(name) || decorators.contains(&"override");
            item.takes_self = !decorators.contains(&"classmethod") && !CONSTRUCTORS.contains(&name);
        }
    }

    /// `name = lambda ...`: a function, a method in a class body.
    fn lambda(&mut self, name: &ExprName, lambda: &ExprLambda) {
        let parameters = lambda.parameters.as_ref().map_or(0, |parameters| parameters.len());
        let id = self.define(&name.id, name.start(), parameters);
        if self.class.is_some() && parameters > 0 {
            let item = &mut self.found.items[id.index()];
            item.protocol = dunder(&name.id);
            item.takes_self = true;
        }
    }

    /// The function `name`, defined at `at` once more, now with `parameters`.
    fn define(&mut self, name: &str, at: TextSize, parameters: usize) -> ItemId {
        let id = self.bind(name, ItemKind::Function, &[at]);
        let defined = self.found.functions.entry(id).or_default();
        defined.times += 1;
        defined.parameters = parameters;
        id
    }

    /// Binds the names an assignment to `target` binds, in a module or a class body.
    fn target(&mut self, target: &Expr) {
        match target {
            Expr::Name(name) if !dunder(&name.id) => {
                let kind = if self.class.is_some() { ItemKind::Field } else { ItemKind::Constant };
                self.bind(&name.id, kind, &[name.start()]);
            }
            Expr::Tuple(tuple) => tuple.elts.iter().for_each(|element| self.target(element)),
            Expr::List(list) => list.elts.iter().for_each(|element| self.target(element)),
            Expr::Starred(starred) => self.target(&starred.value),
            _ => {}
        }
    }

    /// The item `name` is in the class being read, made if it is new, and
    /// found at each of `sites` from now on.
    fn bind(&mut self, name: &str, kind: ItemKind, sites: &[TextSize]) -> ItemId {
        let found = &mut *self.found;
        let id = *self.named.entry((self.class, name.to_owned())).or_insert_with(|| {
            let full = match self.class {
                Some(class) => format!("{}.{name}", found.items[class.index()].name),
                None => name.to_owned(),
            };
            found.items.push(Item {
                name: full,
                owner: self.node,
                kind,
                parent: self.class,
                protocol: false,
                takes_self: false,
            });
            ItemId::new(found.items.len() - 1)
        });
        for &at in sites {
            found.sites.insert((self.file, at), id);
        }
        id
    }
}

/// The attributes a method's code assigns on its first parameter, each with
/// where ty may say it is defined: `self.name` and `name` in it.
struct Assigned<'a> {
    receiver: &'a str,
    found: Vec<(&'a str, [TextSize; 2])>,
}

impl<'a> SourceOrderVisitor<'a> for Assigned<'a> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Attribute(attribute) = expr
            && attribute.ctx == ExprContext::Store
            && attribute.value.as_name_expr().is_some_and(|name| name.id == self.receiver)
        {
            self.found.push((attribute.attr.as_str(), [attribute.start(), attribute.attr.start()]));
        }
        source_order::walk_expr(self, expr);
    }
}

/// Whether a class's instances are values that nothing can change: a frozen
/// dataclass (a decorator called with `frozen=True`, or `@frozen`), an enum,
/// or a named tuple.
fn value_class(class: &StmtClassDef) -> bool {
    let frozen = class.decorator_list.iter().any(|decorator| match &decorator.expression {
        Expr::Call(call) => call.arguments.keywords.iter().any(|keyword| {
            keyword.arg.as_ref().is_some_and(|name| name.as_str() == "frozen")
                && keyword.value.as_boolean_literal_expr().is_some_and(|literal| literal.value)
        }),
        expression => last_name(expression) == Some("frozen"),
    });
    frozen
        || class
            .bases()
            .iter()
            .any(|base| last_name(base).is_some_and(|name| VALUE_BASES.contains(&name)))
}

/// The first parameter of a method, unless it is static.
pub(super) fn receiver(method: &StmtFunctionDef) -> Option<&Parameter> {
    if decorated(&method.decorator_list, "staticmethod") {
        return None;
    }
    let parameters = &method.parameters;
    parameters.posonlyargs.iter().chain(&parameters.args).next().map(|first| &first.parameter)
}

/// Whether one of `decorators` is `name`: `property` for `@property`, `cache` for
/// `@functools.cache()`.
pub(super) fn decorated(decorators: &[Decorator], name: &str) -> bool {
    decorators.iter().any(|decorator| last_name(&decorator.expression) == Some(name))
}

/// The class that a base names: `Generic` for `Generic[T]`.
pub(super) fn base_class(base: &Expr) -> &Expr {
    base.as_subscript_expr().map_or(base, |generic| &generic.value)
}

/// `override` for `@typing.override`, `cache` for `@functools.cache()`.
pub(super) fn last_name(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Name(name) => Some(&name.id),
        Expr::Attribute(attribute) => Some(&attribute.attr),
        Expr::Call(call) => last_name(&call.func),
        _ => None,
    }
}

/// The call that `parents`, the nodes above `expr`, end in, if `expr` is what it calls.
pub(super) fn called<'a>(expr: &Expr, parents: &[AnyNodeRef<'a>]) -> Option<&'a ExprCall> {
    match parents.last() {
        Some(AnyNodeRef::ExprCall(call)) if call.func.range() == expr.range() => Some(call),
        _ => None,
    }
}

/// The shape of `code`, a `ComparableExpr` or a `ComparableStmt`: the same wherever the code is
/// written.
pub(super) fn shape(code: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    code.hash(&mut hasher);
    hasher.finish()
}

/// The statements of `body` and those they hold, in the order they are written.
pub(super) fn statements(body: &[Stmt]) -> Vec<&Stmt> {
    let mut all = All(Vec::new());
    all.visit_body(body);
    all.0
}

struct All<'a>(Vec<&'a Stmt>);

impl<'a> StatementVisitor<'a> for All<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        self.0.push(stmt);
        statement_visitor::walk_stmt(self, stmt);
    }
}

pub(super) fn dunder(name: &str) -> bool {
    name.len() > 4 && name.starts_with("__") && name.ends_with("__")
}
