//! Groups of typed properties that expose keys in one backing mapping.

use std::collections::BTreeMap;

use ruff_python_ast::comparable::ComparableExpr;
use ruff_python_ast::helpers::body_without_leading_docstring;
use ruff_python_ast::{Expr, Stmt, StmtFunctionDef};

use crate::model::from_python::{Origin, Resolver};
use crate::model::{Finding, Smell};

pub(super) fn find(body: &[Stmt], resolver: &Resolver<'_, '_>, origin: &Origin) -> Vec<Finding> {
    let mut hits = Vec::new();
    for class in body.iter().filter_map(Stmt::as_class_def_stmt) {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        let mut definitions = BTreeMap::new();
        for method in class.body.iter().filter_map(Stmt::as_function_def_stmt) {
            *definitions.entry(method.name.as_str()).or_insert(0) += 1;
        }
        for pair in class.body.windows(2) {
            let [Stmt::FunctionDef(get), Stmt::FunctionDef(set)] = pair else { continue };
            if definitions[get.name.as_str()] == 2
                && let Some(store) = backing(get, set, resolver)
            {
                groups.entry(store).or_default().push(get);
            }
        }
        for ((store, _), getters) in groups.into_iter().filter(|(_, g)| g.len() >= 3) {
            let mut names: Vec<_> = getters.iter().map(|g| g.name.as_str()).collect();
            names.sort_unstable();
            let names = names.join(", ");
            hits.push(origin.finding(
                Smell::RepeatedProperty,
                &format!(".{}.{store} ({names})", class.name),
                format!(
                    "{} properties read and write their own keys in `{store}`: {names}",
                    getters.len()
                ),
                getters.iter().map(|g| (resolver.line(&g.name), resolver.quote(&g.name))),
            ));
        }
    }
    hits
}

fn backing<'a>(
    get: &'a StmtFunctionDef,
    set: &StmtFunctionDef,
    resolver: &Resolver<'_, '_>,
) -> Option<(&'a str, String)> {
    let ([property], [setter]) = (&get.decorator_list[..], &set.decorator_list[..]) else {
        return None;
    };
    let decorator = setter.expression.as_attribute_expr()?;
    if get.name.as_str() != set.name.as_str()
        || decorator.attr.as_str() != "setter"
        || decorator.value.as_name_expr()?.id != get.name.as_str()
        || !resolver.standard(&property.expression, "builtins.pyi", "property")
        || get.is_async
        || set.is_async
    {
        return None;
    }
    let (getter, setter) =
        (body_without_leading_docstring(&get.body), body_without_leading_docstring(&set.body));
    let ([Stmt::Return(read)], [Stmt::Assign(write)]) = (getter, setter) else { return None };
    let (read, [write_to]) = (read.value.as_deref()?, &write.targets[..]) else { return None };
    let mut args = set.parameters.iter();
    let owner = args.next()?.name();
    let value = args.next()?;
    let annotation = get.returns.as_deref()?;
    if args.next().is_some()
        || get.parameters.len() != 1
        || write.value.as_name_expr()?.id != value.name().as_str()
        || ComparableExpr::from(annotation) != ComparableExpr::from(value.annotation()?)
    {
        return None;
    }
    let name = get.name.as_str();
    let store = storage(read, get.parameters.iter().next()?.name(), name)?;
    (storage(write_to, owner, name)? == store).then(|| (store, resolver.written_as(annotation)))
}

fn storage<'a>(expr: &'a Expr, owner: &str, name: &str) -> Option<&'a str> {
    let sub = expr.as_subscript_expr()?;
    let attr = sub.value.as_attribute_expr()?;
    (sub.slice.as_string_literal_expr()?.value.to_str() == name
        && attr.value.as_name_expr()?.id == owner)
        .then_some(attr.attr.as_str())
}
