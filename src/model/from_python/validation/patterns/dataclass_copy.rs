//! Adjacent calls to the generated constructor of a plain dataclass.

use std::collections::{BTreeMap, HashMap};

use ruff_python_ast::comparable::{ComparableExpr, ComparableStmt};
use ruff_python_ast::helpers::{any_over_expr, body_without_leading_docstring};
use ruff_python_ast::{Expr, ExprCall, Stmt, StmtClassDef, StmtFunctionDef};
use ruff_text_size::Ranged;

use super::plain;
use crate::model::from_python::{Origin, Resolver};
use crate::model::{Finding, ItemId, Smell};

pub(super) fn find(body: &[Stmt], resolver: &Resolver<'_, '_>, origin: &Origin) -> Vec<Finding> {
    let classes = classes(body, resolver, true);
    if classes.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for stmt in body {
        let (scope, members) = stmt
            .as_class_def_stmt()
            .map_or(("", std::slice::from_ref(stmt)), |c| (c.name.as_str(), c.body.as_slice()));
        for function in members.iter().filter_map(Stmt::as_function_def_stmt) {
            for pair in function.body.windows(2) {
                if let Some((class, field)) = changed(function, pair, &classes, resolver) {
                    let function = &function.name;
                    let key = format!(
                        ".{}{function} {class}.{field}",
                        if scope.is_empty() { String::new() } else { format!("{scope}.") }
                    );
                    hits.push((
                        key,
                        format!("a second `{class}` constructor changes only `{field}`"),
                        (resolver.line(&pair[1]), resolver.quote(&pair[1])),
                    ));
                }
            }
        }
    }
    origin.findings(Smell::DataclassCopy, hits)
}

fn fields<'a>(
    class: &'a StmtClassDef,
    resolver: &Resolver<'_, '_>,
    frozen: bool,
) -> Option<Vec<&'a str>> {
    let [decorator] = &class.decorator_list[..] else { return None };
    let decorator = match &decorator.expression {
        Expr::Call(call) => {
            let [option] = &call.arguments.keywords[..] else { return None };
            if !call.arguments.args.is_empty()
                || option.arg.as_deref()? != "frozen"
                || !option.value.as_boolean_literal_expr()?.value
            {
                return None;
            }
            call.func.as_ref()
        }
        bare if !frozen => bare,
        _ => return None,
    };
    if class.arguments.is_some() || !resolver.standard(decorator, "dataclasses.pyi", "dataclass") {
        return None;
    }
    body_without_leading_docstring(&class.body)
        .iter()
        .map(|stmt| {
            let field = stmt.as_ann_assign_stmt()?;
            let base = field
                .annotation
                .as_subscript_expr()
                .map_or(field.annotation.as_ref(), |sub| sub.value.as_ref());
            let name = base.as_name_expr()?.id.as_str();
            if !resolver.standard(base, "builtins.pyi", name)
                || field
                    .value
                    .as_deref()
                    .is_some_and(|v| !plain(v) && !matches!(v, Expr::Tuple(t) if t.elts.is_empty()))
            {
                return None;
            }
            Some(field.target.as_name_expr()?.id.as_str())
        })
        .collect()
}

type Classes<'a> = HashMap<ItemId, (&'a StmtClassDef, Vec<&'a str>)>;

fn classes<'a>(body: &'a [Stmt], resolver: &Resolver<'_, '_>, frozen: bool) -> Classes<'a> {
    body.iter()
        .filter_map(Stmt::as_class_def_stmt)
        .filter_map(|class| {
            Some((resolver.defined(class.name.start())?, (class, fields(class, resolver, frozen)?)))
        })
        .collect()
}

fn changed<'a>(
    function: &StmtFunctionDef,
    pair: &[Stmt],
    classes: &'a Classes<'_>,
    resolver: &Resolver<'_, '_>,
) -> Option<(&'a str, &'a str)> {
    let [Stmt::Assign(first), Stmt::Return(second)] = pair else { return None };
    let [target] = &first.targets[..] else { return None };
    let saved = target.as_name_expr()?.id.as_str();
    let first = first.value.as_call_expr()?;
    let second = second.value.as_ref()?.as_call_expr()?;
    let id = resolver.single(&first.func)?;
    let (class, fields) = classes.get(&id)?;
    if resolver.items(&second.func) != [id] || fields.len() < 3 {
        return None;
    }
    let previous = arguments(first, fields)?;
    let next = arguments(second, fields)?;
    let mut different = Vec::new();
    for (&field, &before) in &previous {
        if !plain(before)
            || before.as_name_expr().is_some_and(|n| !resolver.local(n, function) || n.id == saved)
        {
            return None;
        }
        let after = next[field];
        if ComparableExpr::from(before) != ComparableExpr::from(after) {
            different.push(field);
        }
    }
    let [field] = different[..] else { return None };
    if any_over_expr(next[field], |e| {
        e.is_named_expr() || e.is_await_expr() || e.is_yield_expr() || e.is_yield_from_expr()
    }) {
        return None;
    }
    any_over_expr(next[field], |expr| {
        expr.as_name_expr().is_some_and(|n| n.id == saved && resolver.bound_at(n, target.start()))
    })
    .then_some((class.name.as_str(), field))
}

fn arguments<'a, 'f>(
    call: &'a ExprCall,
    fields: &[&'f str],
) -> Option<BTreeMap<&'f str, &'a Expr>> {
    if call.arguments.len() != fields.len() {
        return None;
    }
    let mut args: BTreeMap<_, _> = fields.iter().copied().zip(call.arguments.args.iter()).collect();
    if call.arguments.args.iter().any(Expr::is_starred_expr) {
        return None;
    }
    for key in &call.arguments.keywords {
        let field = fields.iter().copied().find(|&f| Some(f) == key.arg.as_deref())?;
        args.insert(field, &key.value);
    }
    (args.len() == fields.len()).then_some(args)
}

/// Matching fields alone do not show a cost. Require a complete conversion with no other work.
pub(super) fn conversions(
    body: &[Stmt],
    resolver: &Resolver<'_, '_>,
    origin: &Origin,
) -> Vec<Finding> {
    let classes = classes(body, resolver, false);
    if classes.len() < 2 {
        return Vec::new();
    }
    let hits = body.iter().filter_map(Stmt::as_function_def_stmt).filter_map(|function| {
        if !function.decorator_list.is_empty()
            || function.is_async
            || function.parameters.len() != 1
        {
            return None;
        }
        let input = &function.parameters.iter_non_variadic_params().next()?.parameter;
        let call = super::returned(body_without_leading_docstring(&function.body))?;
        let (a, _) = classes.get(&resolver.single(input.annotation.as_deref()?)?)?;
        let (b, fields) = classes.get(&resolver.single(&call.func)?)?;
        let first = body_without_leading_docstring(&a.body);
        let second = body_without_leading_docstring(&b.body);
        if a.name == b.name
            || fields.len() < 3
            || !first.iter().map(ComparableStmt::from).eq(second.iter().map(ComparableStmt::from))
            || a.decorator_list[0].expression.is_call_expr()
                != b.decorator_list[0].expression.is_call_expr()
        {
            return None;
        }
        for (field, arg) in arguments(call, fields)? {
            let attr = arg.as_attribute_expr()?;
            if attr.attr.as_str() != field || super::name(&attr.value)? != input.name.as_str() {
                return None;
            }
        }
        Some((
            format!(".{} {} -> {}", function.name, a.name, b.name),
            format!(
                "`{}` copies all {} fields from `{}` to `{}`",
                function.name,
                fields.len(),
                a.name,
                b.name
            ),
            (resolver.line(call), resolver.quote(call)),
        ))
    });
    origin.findings(Smell::RedundantModel, hits)
}
