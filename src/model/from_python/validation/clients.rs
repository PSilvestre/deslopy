//! Operations that clients repeat on one receiver, with the same arguments and operators.

use std::collections::{BTreeMap, BTreeSet};

use ruff_python_ast::helpers::any_over_expr;
use ruff_python_ast::statement_visitor::{self, StatementVisitor};
use ruff_python_ast::visitor::transformer::{self, Transformer};
use ruff_python_ast::{Expr, Stmt, StmtFunctionDef};
use ruff_python_codegen::{Generator, Indentation};
use ruff_source_file::LineEnding;

use super::Resolver;
use crate::model::{FileId, Finding, ItemId, Model, Smell};

struct Site {
    caller: ItemId,
    at: (FileId, u32),
    quote: String,
}

#[derive(Default)]
pub(super) struct Clients {
    pairs: BTreeMap<(ItemId, ItemId, String), Vec<Site>>,
}

impl Clients {
    pub(super) fn read(
        &mut self,
        function: &StmtFunctionDef,
        caller: ItemId,
        file: FileId,
        resolver: &Resolver<'_, '_>,
    ) {
        Read { clients: self, names: Parameters::new(function), caller, file, resolver }
            .visit_body(&function.body);
    }

    pub(super) fn findings(self, model: &Model) -> Vec<Finding> {
        let owner = |method: ItemId| model.items[method.index()].parent;
        let module = |item: ItemId| model.items[item.index()].owner;
        let mut findings = Vec::new();
        for ((first, second, operation), mut sites) in self.pairs {
            let Some(class) = owner(first) else { continue };
            if owner(second) != Some(class) {
                continue;
            }
            sites.retain(|s| module(s.caller) != module(class));
            let modules: BTreeSet<_> = sites.iter().map(|s| module(s.caller)).collect();
            let count = modules.len();
            if count < 2 {
                continue;
            }
            sites.sort_by_key(|s| !model.in_scope(module(s.caller)));
            let (first, second) = (model.qualified(first), model.qualified(second));
            let (site, rest) = sites.split_first().expect("two client modules");
            findings.push(Finding {
                smell: Smell::RepeatedOperation,
                key: format!("{first} then {second}: {operation}"),
                message: format!("{count} client modules repeat the same calls to `{first}` and `{second}` on one receiver"),
                module: if model.in_scope(module(class)) {module(class)} else {module(site.caller)}, at: site.at, quote: site.quote.clone(),
                also: rest.iter().map(|s| s.at).collect(), notes: Vec::new(), kinds: Vec::new(),
            });
        }
        findings
    }
}

/// Match parameter positions across callers with different local names.
pub(super) struct Parameters<'a>(Vec<&'a str>);

impl<'a> Parameters<'a> {
    pub(super) fn new(function: &'a StmtFunctionDef) -> Self {
        Self(
            function
                .parameters
                .iter_non_variadic_params()
                .map(|p| p.parameter.name.as_str())
                .collect(),
        )
    }

    pub(super) fn normalized(&self, expr: &Expr) -> String {
        let mut normalized = expr.clone();
        self.visit_expr(&mut normalized);
        render(&normalized)
    }
}

pub(super) fn render(expr: &Expr) -> String {
    Generator::new(&Indentation::default(), LineEnding::default())
        .expr(expr)
        .escape_debug()
        .to_string()
}

impl Transformer for Parameters<'_> {
    fn visit_expr(&self, expr: &mut Expr) {
        if let Expr::Name(name) = expr
            && let Some(at) = self.0.iter().position(|&p| p == name.id.as_str())
        {
            name.id = format!("p{at}").into();
        } else {
            transformer::walk_expr(self, expr);
        }
    }
}

struct Read<'a, 'w, 'db> {
    clients: &'w mut Clients,
    names: Parameters<'a>,
    caller: ItemId,
    file: FileId,
    resolver: &'w Resolver<'w, 'db>,
}

struct Calls {
    receiver: String,
    methods: Vec<ItemId>,
    shape: String,
}

impl Read<'_, '_, '_> {
    fn calls(&self, stmt: &Stmt) -> Option<Calls> {
        let expr = stmt.as_expr_stmt()?.value.as_ref();
        expr.as_call_expr()?;
        let mut methods = Vec::new();
        let mut receiver = None;
        let invalid = any_over_expr(expr, |part| {
            if matches!(
                part,
                Expr::Lambda(_)
                    | Expr::If(_)
                    | Expr::BoolOp(_)
                    | Expr::ListComp(_)
                    | Expr::SetComp(_)
                    | Expr::DictComp(_)
                    | Expr::Generator(_)
                    | Expr::Named(_)
            ) {
                return true;
            }
            if let Expr::Name(name) = part {
                return !self.names.0.contains(&name.id.as_str());
            }
            let Expr::Call(call) = part else { return false };
            let Some(attr) = call.func.as_attribute_expr() else { return true };
            let Some(name) = attr.value.as_name_expr() else { return true };
            if !self.resolver.bound(&call.func) {
                return true;
            }
            let Some(target) = self.resolver.single(&call.func) else { return true };
            methods.push(target);
            receiver.replace(name.id.to_string()).is_some_and(|r| r != name.id.as_str())
        });
        if invalid {
            return None;
        }
        Some(Calls { receiver: receiver?, methods, shape: self.names.normalized(expr) })
    }

    fn record(&mut self, first: ItemId, second: ItemId, shape: String, stmt: &Stmt) {
        if first != second {
            let site = Site {
                caller: self.caller,
                at: (self.file, self.resolver.line(stmt)),
                quote: self.resolver.quote(stmt),
            };
            self.clients.pairs.entry((first, second, shape)).or_default().push(site);
        }
    }
}

impl<'a> StatementVisitor<'a> for Read<'_, '_, '_> {
    fn visit_body(&mut self, body: &'a [Stmt]) {
        let mut previous: Option<(&Stmt, Calls)> = None;
        for stmt in body {
            let calls = self.calls(stmt);
            if let Some(call) = &calls {
                match call.methods[..] {
                    [outer, inner] => self.record(inner, outer, call.shape.clone(), stmt),
                    [second] => {
                        if let Some((first_stmt, Calls { methods, receiver, shape: first_shape })) =
                            &previous
                            && let [first] = methods[..]
                            && *receiver == call.receiver
                        {
                            self.record(
                                first,
                                second,
                                format!("{first_shape}; {}", call.shape),
                                first_stmt,
                            );
                        }
                    }
                    _ => {}
                }
            }
            previous = calls.map(|call| (stmt, call));
            if !matches!(stmt, Stmt::FunctionDef(_) | Stmt::ClassDef(_)) {
                statement_visitor::walk_stmt(self, stmt);
            }
        }
    }
}
