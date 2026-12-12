//! A wrapper must preserve the arguments and add no behavior.

use ruff_python_ast::helpers::body_without_leading_docstring;
use ruff_python_ast::{CmpOp, Expr, Number, Stmt, StmtFunctionDef};
use ruff_text_size::Ranged;
use ty_python_semantic::types::Type;

use super::{
    Call, Finding, HashMap, HashSet, ItemId, ItemKind, Model, Resolver, Seen, Signature, Smell,
};
use crate::model::from_python::Origin;

impl Seen {
    pub(super) fn delegations(
        &self,
        delegates: Vec<(Finding, Vec<ItemId>)>,
        model: &Model,
        calls: &HashMap<ItemId, Vec<&Call>>,
        fixed: &HashSet<ItemId>,
    ) -> Vec<Finding> {
        let mut findings = Vec::new();
        for (mut hit, functions) in delegates {
            if model.complete
                && functions.iter().all(|&id| {
                    calls.contains_key(&id)
                        && !fixed.contains(&id)
                        && !self.exported(model, id)
                        && !self.public_api(model, id)
                })
            {
                if let [factory] = functions[..] {
                    hit.also = calls[&factory].iter().map(|call| call.site).collect();
                }
                findings.push(hit);
            }
        }
        findings
    }

    pub(in crate::model::from_python) fn delegates(
        &mut self,
        body: &[Stmt],
        resolver: &Resolver<'_, '_>,
        origin: &Origin,
        model: &Model,
        package: bool,
    ) {
        let mut layer = self.checks.contains(&Smell::PassThroughLayer);
        let factories = self.checks.contains(&Smell::UnnecessaryFactory);
        if package || (!layer && !factories) {
            return;
        }
        let mut functions = Vec::new();
        let mut places = Vec::new();
        let mut destination = None;
        for stmt in body_without_leading_docstring(body) {
            if matches!(stmt, Stmt::Import(_) | Stmt::ImportFrom(_)) {
                continue;
            }
            let Some((function, id, target)) = forwarder(stmt, resolver) else {
                layer = false;
                continue;
            };
            let target = &model.items[target.index()];
            let at = (resolver.line(&function.name), resolver.quote(&function.name));
            layer &= target.kind == ItemKind::Function
                && target.owner != origin.node
                && *destination.get_or_insert(target.owner) == target.owner;
            if factories
                && target.kind == ItemKind::Type
                && function.name.starts_with('_')
                && !function.name.ends_with("__")
            {
                let name = &function.name;
                let message = format!("`{name}` only calls the `{}` constructor", target.name);
                let hit =
                    origin.finding(Smell::UnnecessaryFactory, &format!(".{name}"), message, [at]);
                self.delegates.push((hit, vec![id]));
            } else {
                functions.push(id);
                places.push(at);
            }
        }
        if layer
            && functions.len() >= 2
            && let Some(module) = destination
        {
            let message = format!(
                "all {} functions in `{}` delegate to `{}`",
                functions.len(),
                origin.name,
                model.tree.display(module)
            );
            self.delegates
                .push((origin.finding(Smell::PassThroughLayer, "", message, places), functions));
        }
    }
}

fn forwarder<'a>(
    stmt: &'a Stmt,
    resolver: &Resolver<'_, '_>,
) -> Option<(&'a StmtFunctionDef, ItemId, ItemId)> {
    let f = stmt.as_function_def_stmt()?;
    let [Stmt::Return(ret)] = body_without_leading_docstring(&f.body) else { return None };
    let call = ret.value.as_ref()?.as_call_expr()?;
    let params = &f.parameters;
    if f.is_async
        || !f.decorator_list.is_empty()
        || !call.arguments.keywords.is_empty()
        || params.len() != call.arguments.args.len()
        || !params.kwonlyargs.is_empty()
        || params.vararg.is_some()
        || params.kwarg.is_some()
    {
        return None;
    }
    for (param, arg) in params.iter_non_variadic_params().zip(&call.arguments.args) {
        if param.default.is_some()
            || param.parameter.name.as_str() != arg.as_name_expr()?.id.as_str()
        {
            return None;
        }
    }
    let target = match resolver.type_of(call.func.as_ref())? {
        Type::ClassLiteral(_) => resolver.class_of(&call.func)?,
        Type::FunctionLiteral(_) => resolver.single(&call.func)?,
        _ => return None,
    };
    Some((f, resolver.defined(f.name.start())?, target))
}

pub(super) fn literal(expr: &Expr) -> Option<String> {
    match expr {
        Expr::StringLiteral(s) => Some(format!("{:?}", s.value.to_str())),
        Expr::NumberLiteral(n) if let Number::Int(value) = &n.value => Some(value.to_string()),
        _ => None,
    }
}

pub(super) fn selector(function: &StmtFunctionDef) -> Option<(&str, String)> {
    if !function.name.starts_with('_')
        || function.name.ends_with("__")
        || !function.decorator_list.is_empty()
    {
        return None;
    }
    let branch = body_without_leading_docstring(&function.body).first()?.as_if_stmt()?;
    let test = branch.test.as_compare_expr()?;
    if test.ops.as_ref() != [CmpOp::Eq] || branch.elif_else_clauses.is_empty() {
        return None;
    }
    Some((test.first_operand().as_name_expr()?.id.as_str(), literal(test.second_operand())?))
}

impl Signature {
    pub(super) fn single_choice(&self, qualified: &str, seen: &[&Call]) -> Option<Finding> {
        if let Some((parameter, value)) = &self.selector
            && seen.len() >= 2
            && seen
                .iter()
                .all(|call| call.passes(parameter).and_then(|a| a.choice.as_ref()) == Some(value))
        {
            let message = format!(
                "all {} calls to `{qualified}` select `{} = {value}`",
                seen.len(),
                parameter.name
            );
            return Some(self.finding(
                Smell::SpeculativeGenerality,
                qualified,
                parameter,
                message,
                seen.iter().map(|call| call.site).collect(),
            ));
        }
        None
    }
}
