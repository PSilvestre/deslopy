//! Match operations inside one function. Nested definitions have their own scope.

mod calls;
mod guards;

use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor};
use ruff_python_ast::{Expr, Stmt, StmtFunctionDef};
use ruff_text_size::{Ranged, TextRange};

use super::{Checks, FileId, Item, ItemId, Pattern, Resolver, Smell, name};
use crate::model::from_python::definitions::receiver;

struct Scan<'a, 'w, 'db> {
    matches: Vec<(Pattern, TextRange)>,
    rules: &'a Checks,
    caller: ItemId,
    items: &'a [Item],
    file: FileId,
    function: &'a StmtFunctionDef,
    resolver: &'a Resolver<'w, 'db>,
}

pub(super) fn read(
    rules: &Checks,
    function: &StmtFunctionDef,
    (caller, items): (ItemId, &[Item]),
    file: FileId,
    resolver: &Resolver<'_, '_>,
) -> Vec<(Pattern, TextRange)> {
    use Smell::{
        RepeatedCleanup, RepeatedConstruction, RepeatedDefault, RepeatedErrorTranslation,
        RepeatedTransaction, ScatteredInvariant, UnpackedObject,
    };
    if ![
        RepeatedCleanup,
        RepeatedErrorTranslation,
        UnpackedObject,
        RepeatedDefault,
        ScatteredInvariant,
        RepeatedTransaction,
        RepeatedConstruction,
    ]
    .iter()
    .any(|rule| rules.contains(rule))
    {
        return Vec::new();
    }
    let mut scan = Scan { matches: Vec::new(), rules, caller, items, file, function, resolver };
    scan.visit_body(&function.body);
    scan.matches
}

impl<'ast> SourceOrderVisitor<'ast> for Scan<'_, '_, '_> {
    fn visit_stmt(&mut self, stmt: &'ast Stmt) {
        if matches!(stmt, Stmt::FunctionDef(_) | Stmt::ClassDef(_)) {
            return;
        }
        if let Stmt::If(branch) = stmt {
            if self.rules.contains(&Smell::RepeatedCleanup)
                && let Some(class) = self.items[self.caller.index()].parent
                && let Some(owner) = receiver(self.function)
                && let Some(pattern) = guards::cleanup(branch, class, owner.name.as_str())
            {
                self.matches.push((pattern, stmt.range()));
            }
            if self.rules.contains(&Smell::ScatteredInvariant)
                && let Some(pattern) = guards::invariant(branch, self.resolver, self.items)
            {
                self.matches.push((pattern, stmt.range()));
            }
        }
        if let Stmt::Try(block) = stmt
            && !block.is_star
        {
            if self.rules.contains(&Smell::RepeatedErrorTranslation)
                && let Some((pattern, at)) = guards::translation(block, self.file)
            {
                self.matches.push((pattern, at.range()));
            }
            if self.rules.contains(&Smell::RepeatedTransaction)
                && let Some(pattern) = guards::transaction(block, self.resolver)
            {
                self.matches.push((pattern, stmt.range()));
            }
        }
        source_order::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        if expr.is_lambda_expr() {
            return;
        }
        if let Expr::Call(call) = expr {
            if self.rules.contains(&Smell::UnpackedObject) {
                for hit in calls::unpacked(call, self.resolver, self.items) {
                    self.matches.push((hit, expr.range()));
                }
            }
            if self.rules.contains(&Smell::RepeatedConstruction)
                && let Some(hit) =
                    calls::construction(expr, self.function, self.resolver, self.items)
            {
                self.matches.push((hit, expr.range()));
            }
        }
        if let Expr::If(choice) = expr
            && self.rules.contains(&Smell::RepeatedDefault)
            && let Some(hit) = guards::fallback(choice, self.resolver, self.items)
        {
            self.matches.push((hit, expr.range()));
        }
        source_order::walk_expr(self, expr);
    }
}
