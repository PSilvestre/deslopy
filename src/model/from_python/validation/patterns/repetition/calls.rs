//! Preserve argument slots, even when the names of local inputs differ.

use super::{Item, ItemId, Pattern, Resolver, name};
use crate::model::ItemKind;
use crate::model::from_python::validation::{Slot, clients::Parameters};
use ruff_python_ast::{Expr, ExprCall, StmtFunctionDef};
use std::collections::{BTreeMap, BTreeSet};

fn arguments(call: &ExprCall) -> impl Iterator<Item = &Expr> {
    call.arguments.args.iter().chain(call.arguments.keywords.iter().map(|kw| &kw.value))
}

pub(super) fn unpacked(
    call: &ExprCall,
    resolver: &Resolver<'_, '_>,
    items: &[Item],
) -> Vec<Pattern> {
    if arguments(call).filter(|a| a.is_attribute_expr()).take(3).count() < 3
        || call.arguments.args.iter().any(Expr::is_starred_expr)
        || call.arguments.keywords.iter().any(|kw| kw.arg.is_none())
    {
        return Vec::new();
    }
    let Some(target) = resolver.single(&call.func) else { return Vec::new() };
    if !matches!(items[target.index()].kind, ItemKind::Function | ItemKind::Type) {
        return Vec::new();
    }
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (i, arg) in arguments(call).enumerate() {
        let Some(attr) = arg.as_attribute_expr() else { continue };
        let Some(object) = name(&attr.value) else { continue };
        let Some(id) = resolver.single(arg) else { continue };
        let field = &items[id.index()];
        if let Some(class) = field.parent
            && class != target
            && field.kind == ItemKind::Field
        {
            let slot = i
                .checked_sub(call.arguments.args.len())
                .and_then(|n| call.arguments.keywords[n].arg.as_deref())
                .map_or_else(|| Slot::At(i), |key| Slot::Named(key.to_owned()));
            groups.entry((object, class)).or_default().push((slot, attr.attr.to_string()));
        }
    }
    groups
        .into_iter()
        .filter_map(|((_, class), mut fields)| {
            let distinct = fields.iter().map(|(_, f)| f).collect::<BTreeSet<_>>().len();
            fields.sort_unstable();
            (distinct >= 3).then_some(Pattern::Unpacked(target, class, fields))
        })
        .collect()
}

pub(super) fn construction(
    expr: &Expr,
    function: &StmtFunctionDef,
    resolver: &Resolver<'_, '_>,
    items: &[Item],
) -> Option<Pattern> {
    let call = expr.as_call_expr()?;
    if !arguments(call).any(Expr::is_call_expr) {
        return None;
    }
    let mut classes = Vec::new();
    constructors(expr, function, resolver, items, &mut classes)?;
    Some(Pattern::Construction(classes, Parameters::new(function).normalized(expr)))
}

fn constructors(
    expr: &Expr,
    function: &StmtFunctionDef,
    resolver: &Resolver<'_, '_>,
    items: &[Item],
    classes: &mut Vec<ItemId>,
) -> Option<()> {
    if let Expr::Call(call) = expr {
        let class = resolver.single(&call.func)?;
        if items[class.index()].kind != ItemKind::Type
            || call.arguments.keywords.iter().any(|kw| kw.arg.is_none())
        {
            return None;
        }
        classes.push(class);
        for arg in arguments(call) {
            constructors(arg, function, resolver, items, classes)?;
        }
    } else if !expr.is_literal_expr()
        && !function.parameters.iter().any(|p| Some(p.name().as_str()) == name(expr))
    {
        return None;
    }
    Some(())
}
