//! Functions that add nothing of their own. A forwarder's body is one call to
//! a project function that passes its parameters on, each once, as they are;
//! it calls on one of its parameters, or on an attribute of `self`. A longer
//! path, `self.shared.pool.take()`, knows what another object holds.
//! A lambda that a module or a class body binds to a name may be one.
//! A function that passes an attribute of `self` decides something its
//! callers do not, and is no forwarder. An accessor is a method that only
//! returns attributes of `self`, or only assigns its parameters to them. A
//! property with a setter is an accessor when both are.

use std::collections::{BTreeMap, HashMap};

use ruff_python_ast::{Expr, ExprCall, ExprLambda, Parameters, Stmt, StmtFunctionDef};

use super::definitions::Defined;
use super::resolve::Resolver;
use crate::model::{Item, ItemId, ItemKind, Wrapper};

/// What one definition of a function is, if it is a wrapper.
pub(super) enum Candidate {
    /// `operands`: how many values the call passes, its receiver included.
    Forwarder {
        target: ItemId,
        fields: Vec<ItemId>,
        operands: usize,
    },
    Accessor {
        lent: Vec<ItemId>,
        copied: Vec<ItemId>,
        to_read: bool,
    },
}

pub(super) fn candidate(
    function: &StmtFunctionDef,
    item: ItemId,
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<Candidate> {
    let body = match &function.body[..] {
        [Stmt::Expr(docstring), rest @ ..] if docstring.value.is_string_literal_expr() => rest,
        body => body,
    };
    let names = names(&function.parameters);
    let receiver = names.first().copied().filter(|_| items[item.index()].parent.is_some());
    let call = match body {
        [Stmt::Return(returned)] => returned.value.as_deref().and_then(Expr::as_call_expr),
        [Stmt::Expr(statement)] => statement.value.as_call_expr(),
        _ => None,
    };
    call.and_then(|call| forwarder(call, item, &names, receiver, items, resolver)).or_else(|| {
        let item = &items[item.index()];
        let receiver = receiver.filter(|_| item.takes_self)?;
        accessor(body, item.parent?, receiver, &names, items, resolver)
    })
}

/// What `lambda`, the function `item`, is, if it is a forwarder.
pub(super) fn lambda(
    lambda: &ExprLambda,
    item: ItemId,
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<Candidate> {
    (items[item.index()].kind == ItemKind::Function).then_some(())?;
    let names = lambda.parameters.as_deref().map_or_default(names);
    let receiver = names.first().copied().filter(|_| items[item.index()].parent.is_some());
    forwarder(lambda.body.as_call_expr()?, item, &names, receiver, items, resolver)
}

fn names(parameters: &Parameters) -> Vec<&str> {
    parameters.iter().map(|parameter| parameter.name().as_str()).collect()
}

/// The wrappers among the functions that `candidates` describe, each
/// defined as `functions` says. A forwarder's call passes as many values as
/// its target takes, and no chain of forwarders loops.
pub(super) fn settle(
    candidates: Vec<(ItemId, Candidate)>,
    functions: &HashMap<ItemId, Defined>,
) -> HashMap<ItemId, Wrapper> {
    let mut by_function: BTreeMap<ItemId, Vec<Candidate>> = BTreeMap::new();
    for (function, candidate) in candidates {
        by_function.entry(function).or_default().push(candidate);
    }
    let mut wrappers = HashMap::new();
    for (function, candidates) in by_function {
        // Each definition of the function is a wrapper.
        if candidates.len() != functions.get(&function).map_or(0, |defined| defined.times) {
            continue;
        }
        let wrapper = match &candidates[..] {
            [Candidate::Forwarder { target, fields, operands }] => {
                // The target has one definition, which takes what the forwarder passes.
                let target_fits = functions
                    .get(target)
                    .is_some_and(|defined| defined.times == 1 && defined.parameters == *operands);
                (target_fits && !reaches(&wrappers, *target, function))
                    .then(|| Wrapper::Forwarder { target: *target, fields: fields.clone() })
            }
            _ => merged(candidates),
        };
        if let Some(wrapper) = wrapper {
            wrappers.insert(function, wrapper);
        }
    }
    wrappers
}

fn forwarder(
    call: &ExprCall,
    itself: ItemId,
    parameters: &[&str],
    receiver: Option<&str>,
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<Candidate> {
    let mut passed = passed(call)?;
    let mut fields = Vec::new();
    match &*call.func {
        Expr::Name(_) => {}
        Expr::Attribute(method) => {
            let (root, path) = path(&method.value)?;
            // If the root is not a parameter, the name is qualified, as `module.function` is.
            if parameters.contains(&root) {
                if path.len() > usize::from(Some(root) == receiver) {
                    return None;
                }
                for attribute in path {
                    let [field] = resolver.items(attribute)[..] else { return None };
                    (items[field.index()].kind == ItemKind::Field).then_some(())?;
                    fields.push(field);
                }
                passed.push(root);
            }
        }
        _ => return None,
    }
    let operands = passed.len();
    passed.sort_unstable();
    let mut expected = parameters.to_vec();
    expected.sort_unstable();
    let [target] = resolver.items(&call.func)[..] else { return None };
    let forwards = passed == expected && target != itself;
    (forwards && items[target.index()].kind == ItemKind::Function).then_some(Candidate::Forwarder {
        target,
        fields,
        operands,
    })
}

/// The names a call passes, if it passes only names, each by its own name:
/// `f(a, *b, c=c, **d)`.
fn passed(call: &ExprCall) -> Option<Vec<&str>> {
    let mut passed = Vec::new();
    for argument in &call.arguments.args {
        let argument = match argument {
            Expr::Starred(starred) => &starred.value,
            argument => argument,
        };
        passed.push(argument.as_name_expr()?.id.as_str());
    }
    for keyword in &call.arguments.keywords {
        let value = keyword.value.as_name_expr()?.id.as_str();
        if keyword.arg.as_ref().is_some_and(|name| name.as_str() != value) {
            return None;
        }
        passed.push(value);
    }
    Some(passed)
}

/// `self` and `[self.a, self.a.b]` for `self.a.b`.
fn path(expr: &Expr) -> Option<(&str, Vec<&Expr>)> {
    match expr {
        Expr::Name(name) => Some((name.id.as_str(), Vec::new())),
        Expr::Attribute(attribute) => {
            let (root, mut path) = path(&attribute.value)?;
            path.push(expr);
            Some((root, path))
        }
        _ => None,
    }
}

fn accessor(
    body: &[Stmt],
    class: ItemId,
    receiver: &str,
    parameters: &[&str],
    items: &[Item],
    resolver: &Resolver<'_, '_>,
) -> Option<Candidate> {
    let own = |expr: &Expr| -> Option<ItemId> {
        let attribute = expr.as_attribute_expr()?;
        attribute.value.as_name_expr().filter(|name| name.id == receiver)?;
        let [field] = resolver.items(expr)[..] else { return None };
        let field_item = &items[field.index()];
        (field_item.kind == ItemKind::Field && field_item.parent == Some(class)).then_some(field)
    };
    if let [Stmt::Return(returned)] = body {
        let returned = returned.value.as_deref()?;
        let values = match returned {
            Expr::Tuple(tuple) => tuple.elts.iter().collect(),
            value => vec![value],
        };
        let (mut lent, mut copied) = (Vec::new(), Vec::new());
        for value in values {
            let field = own(value)?;
            if resolver.immutable(value.into()) { copied.push(field) } else { lent.push(field) }
        }
        return Some(Candidate::Accessor { lent, copied, to_read: true });
    }
    let mut lent = Vec::new();
    for statement in body {
        let Stmt::Assign(assign) = statement else { return None };
        let [target] = &assign.targets[..] else { return None };
        let value = assign.value.as_name_expr()?.id.as_str();
        (value != receiver && parameters.contains(&value)).then_some(())?;
        lent.push(own(target)?);
    }
    (!lent.is_empty()).then_some(Candidate::Accessor { lent, copied: Vec::new(), to_read: false })
}

/// The accessor that `candidates`, each one definition of a function, make
/// together, if each is one.
fn merged(candidates: Vec<Candidate>) -> Option<Wrapper> {
    let (mut all_lent, mut all_copied, mut all_to_read) = (Vec::new(), Vec::new(), true);
    for candidate in candidates {
        let Candidate::Accessor { lent, copied, to_read } = candidate else { return None };
        all_lent.extend(lent);
        all_copied.extend(copied);
        all_to_read &= to_read;
    }
    all_copied.retain(|field| !all_lent.contains(field));
    for fields in [&mut all_lent, &mut all_copied] {
        fields.sort();
        fields.dedup();
    }
    Some(Wrapper::Accessor { lent: all_lent, copied: all_copied, to_read: all_to_read })
}

/// Whether the chain of forwarders from `from` passes `to`.
fn reaches(wrappers: &HashMap<ItemId, Wrapper>, from: ItemId, to: ItemId) -> bool {
    let mut at = from;
    loop {
        if at == to {
            return true;
        }
        match wrappers.get(&at) {
            Some(Wrapper::Forwarder { target, .. }) => at = *target,
            _ => return false,
        }
    }
}
