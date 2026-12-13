//! Collect signatures and calls before deciding which interfaces the project controls.
//! Calls through unknown receivers, protocols and callbacks can hide other arguments.
//! The same evidence supports checks of types, flags, results and parameter chains.

use std::collections::{BTreeMap, HashMap, HashSet};

use ruff_python_ast::comparable::ComparableExpr;
use ruff_python_ast::helpers::{any_over_body, any_over_expr};
use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor};
use ruff_python_ast::{
    AnyNodeRef, CmpOp, Comprehension, Expr, ExprCall, ExprContext, Stmt, StmtFunctionDef, UnaryOp,
};
use ruff_text_size::{Ranged, TextSize};

mod clients;
mod delegation;
mod documentation;
pub(super) mod invariants;
mod ownership;
mod paths;
mod patterns;
mod reductions;
pub(super) use patterns::field_checks;
mod transfers;

use super::definitions::{called, last_name};
use super::inherit::{Bases, bare, nearest, reached};
use super::interfaces::Class;
use super::resolve::Resolver;
use crate::model::{Checks, FileId, Finding, ItemId, ItemKind, Model, NodeId, Smell, Wrapper};
use crate::words::{agreeing, counted};
use clients::Clients;
use transfers::{Chains, Legs, clumps};

/// Decorators that leave a function's parameters as they are.
const PLAIN: [&str; 5] = ["cache", "classmethod", "lru_cache", "override", "staticmethod"];

/// Each scope collects the evidence of the preceding scopes.
#[derive(Default, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
enum PathScope {
    #[default]
    Off,
    Names,
    Literals,
    Methods,
}

impl PathScope {
    fn for_checks(checks: &Checks) -> Self {
        checks
            .iter()
            .map(|check| match check {
                Smell::UnusedPublicMethod | Smell::TestOnlyMethod => Self::Methods,
                Smell::TestOnlyFunction | Smell::UnreachableSubsystem => Self::Literals,
                Smell::CollapsibleAbstraction
                | Smell::DeletionCandidate
                | Smell::ForwardingChain => Self::Names,
                _ => Self::Off,
            })
            .max()
            .unwrap_or_default()
    }
}

/// What the references pass sees of functions and their calls.
#[derive(Default)]
pub(super) struct Seen {
    checks: Checks,
    review_calls: bool,
    scope: PathScope,
    paths: paths::Paths,
    tested: HashSet<String>,
    ownership: ownership::Ownership,
    clients: Clients,
    delegates: Vec<(Finding, Vec<ItemId>)>,
    patterns: patterns::Patterns,
    outside_uses: HashSet<String>,
    signatures: HashMap<ItemId, Signature>,
    calls: Vec<Call>,
    test_arguments: Vec<Call>,
    /// Functions the code hands around, and classes it hands around: who calls them is unknown.
    escaped: HashSet<ItemId>,
    /// Classes passed as values, excluding annotations and built-in type checks.
    class_values: HashSet<ItemId>,
    /// The names of methods called on what ty does not know.
    unknown: HashSet<String>,
    unresolved_attributes: HashSet<String>,
    /// What packages import in their `__init__`: their interface, which code outside the project calls.
    exported: HashSet<ItemId>,
    /// Public exports, documented interfaces and application entry points.
    public: HashSet<ItemId>,
    initialized: HashSet<ItemId>,
    dynamic: HashSet<(ItemId, String)>,
    probes: Vec<Probe>,
    decisions: Vec<Check>,
}

/// A check whose answer the types give.
struct Check {
    /// The function or class whose code holds it.
    holder: Option<ItemId>,
    answer: bool,
    /// The name that it checks for `None`, if it checks a name.
    subject: Option<String>,
    module: NodeId,
    at: (FileId, u32),
    /// The check, and its line, as written.
    written: String,
    quote: String,
}

/// Classes whose members the project does not show all of.
struct Kinds {
    /// With a base outside the project.
    foreign: HashSet<ItemId>,
    /// `Protocol` classes: any class of their shape is one of them, unnamed.
    protocols: HashSet<ItemId>,
}

/// A check of whether a class of the project has an attribute.
struct Probe {
    fallback_none: bool,
    class: ItemId,
    attribute: String,
    module: NodeId,
    at: (FileId, u32),
    quote: String,
}

struct Signature {
    file: FileId,
    module: NodeId,
    params: Vec<Parameter>,
    result: Option<(Parameter, usize)>,
    private_result: Option<Parameter>,
    helper: Option<(Parameter, ruff_text_size::TextRange)>,
    review: bool,
}

impl Signature {
    fn parameter(&self, name: &str) -> Option<&Parameter> {
        self.params.iter().find(|p| p.name == name)
    }

    fn at(&self, slot: &Slot, bound: bool) -> Option<&Parameter> {
        self.params.iter().find(|p| match slot {
            Slot::At(at) => p.at == Some(at + usize::from(bound)),
            Slot::Named(name) => p.name == *name,
        })
    }

    fn handed(&self) -> impl Iterator<Item = (&Parameter, &(TextSize, Slot))> {
        self.params.iter().filter_map(|p| Some((p, p.handoff.as_ref()?)))
    }
}

/// Where a call passes a value: at a place among its positional arguments, or by name.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    At(usize),
    Named(String),
}

enum DefaultValue {
    Flag(bool),
    Other,
}

#[derive(Default)]
struct Parameter {
    optional: bool,
    unused: bool,
    condition: Option<u32>,
    default: Option<DefaultValue>,
    selector: Option<String>,
    handoff: Option<(TextSize, Slot)>,
    consumed: bool,
    name: String,
    /// Its place among the positional parameters, if it is one.
    at: Option<usize>,
    line: u32,
    quote: String,
}

/// What a call passes for one parameter.
struct Argument {
    choice: Option<String>,
    /// It may be `None`.
    none: bool,
    /// It is `True` or `False`, written so.
    literal: Option<bool>,
}

struct Call {
    /// A function, or a class whose constructor it calls.
    target: ItemId,
    discarded: bool,
    positional: Vec<Argument>,
    keywords: Vec<(String, Argument)>,
    /// It unpacks `*args` or `**kwargs`: what it passes is unknown.
    spread: bool,
    /// The receiver is passed for it: `queue.push(x)`, `Queue(x)`.
    bound: bool,
    site: (FileId, u32),
    /// Where the call starts in its file.
    start: TextSize,
}

impl Seen {
    pub(super) fn new(checks: Checks) -> Self {
        use Smell::{ConstantArgument, DeadBranch, SingleUseAbstraction, UnusedParameter};
        let review_calls = [ConstantArgument, DeadBranch, SingleUseAbstraction, UnusedParameter]
            .iter()
            .any(|s| checks.contains(s));
        Self { scope: PathScope::for_checks(&checks), checks, review_calls, ..Self::default() }
    }

    pub(super) fn signature(
        &mut self,
        function: &StmtFunctionDef,
        (item, items): (ItemId, &[crate::model::Item]),
        (file, module): (FileId, NodeId),
        resolver: &Resolver<'_, '_>,
    ) {
        self.patterns.read(&self.checks, function, (item, items), file, resolver);
        let plain = function.decorator_list.iter().all(|decorator| {
            last_name(&decorator.expression).is_some_and(|name| PLAIN.contains(&name))
        });
        if !plain {
            return;
        }
        if self.checks.contains(&Smell::RepeatedOperation) {
            self.clients.read(function, item, file, resolver);
        }
        let params = Uses::parameters(function, resolver, &self.checks);
        let annotation = function.returns.as_deref().filter(|ty| resolver.optional_annotation(ty));
        let private = self.checks.contains(&Smell::UnusedReturn)
            && function.name.starts_with('_')
            && !function.name.ends_with("__")
            && !function.is_async
            && function.decorator_list.is_empty();
        let returns = (private || annotation.is_some())
            .then(|| resolver.non_none_returns(function))
            .flatten();
        let result_at = |at: &dyn Ranged| Parameter {
            name: "return".to_owned(),
            line: resolver.line(at.range()),
            quote: resolver.quote(at.range()),
            ..Parameter::default()
        };
        let result = annotation.zip(returns).map(|(ty, count)| (result_at(ty), count));
        let private_result = (private && returns.is_some()).then(|| result_at(&function.name));
        let review = self.review_calls
            && reductions::eligible(function)
            && !self.signatures.contains_key(&item);
        let helper = (review
            && self.checks.contains(&Smell::SingleUseAbstraction)
            && items[item.index()].parent.is_none()
            && reductions::simple(function))
        .then(|| (result_at(&function.name), function.range()));
        let signature = Signature { file, module, params, result, private_result, helper, review };
        self.signatures.insert(item, signature);
    }

    /// Notes a reference to `item` at `expr`, which `parents` hold, the innermost last.
    pub(super) fn reference(
        &mut self,
        (item, kind): (ItemId, ItemKind),
        expr: &Expr,
        parents: &[AnyNodeRef<'_>],
        resolver: &Resolver<'_, '_>,
        site: (FileId, u32),
    ) {
        if kind == ItemKind::Type && self.checks.contains(&Smell::CallableClass) {
            self.ownership.reference(item, parents);
        }
        let Some(call) = called(expr, parents) else {
            if kind == ItemKind::Function || (kind == ItemKind::Type && handed(expr, parents)) {
                self.escaped.insert(item);
                if kind == ItemKind::Type
                    && self.checks.contains(&Smell::TestOnlyMethod)
                    && !type_use(expr, parents, resolver)
                {
                    self.class_values.insert(item);
                }
            }
            return;
        };
        if !matches!(kind, ItemKind::Function | ItemKind::Type) {
            return;
        }
        let choices = self.review_calls || self.checks.contains(&Smell::SpeculativeGenerality);
        let discarded = matches!(parents, [.., AnyNodeRef::StmtExpr(_), AnyNodeRef::ExprCall(_)]);
        self.calls.push(Call::read((item, kind), call, resolver, site, choices, discarded));
    }

    /// An annotation or a write in a later method does not establish a field on every instance.
    pub(super) fn initialized(&mut self, body: &[Stmt], resolver: &Resolver<'_, '_>) {
        for stmt in body {
            let targets = match stmt {
                Stmt::FunctionDef(f) if f.name.as_str() == "__init__" => {
                    self.initialized(&f.body, resolver);
                    continue;
                }
                Stmt::Assign(a) => a.targets.as_slice(),
                Stmt::AnnAssign(a) if a.value.is_some() => std::slice::from_ref(a.target.as_ref()),
                _ => continue,
            };
            self.initialized.extend(targets.iter().filter_map(|t| resolver.defined(t.start())));
        }
    }

    pub(super) fn probe(
        &mut self,
        (call, parent): (&ExprCall, Option<&AnyNodeRef<'_>>),
        class: impl FnOnce(&Expr) -> Option<ItemId>,
        (file, module): (FileId, NodeId),
        resolver: &Resolver<'_, '_>,
    ) {
        if self.checks.contains(&Smell::CollapsibleAbstraction) {
            self.temporary_call(call, resolver);
        }
        let [object, key, rest @ ..] = &call.arguments.args[..] else {
            return;
        };
        let Some(name) = last_name(&call.func) else { return };
        let Expr::StringLiteral(key) = key else {
            if (self.checks.contains(&Smell::DeletionCandidate) || self.scope == PathScope::Methods)
                && matches!(name, "getattr" | "setattr" | "delattr" | "hasattr")
            {
                let object = lookup_receiver(object, resolver);
                if let Some(id) = class(object) {
                    self.paths.uncertain_classes.insert(id);
                } else {
                    self.paths.uncertain_classes.extend(resolver.union_classes(object));
                }
            }
            return;
        };
        if !matches!((name, rest.len()), ("hasattr" | "delattr", 0) | ("getattr" | "setattr", 1)) {
            return;
        }
        let attribute = key.value.to_str();
        if !call.arguments.keywords.is_empty()
            || super::definitions::dunder(attribute)
            || !resolver.standard(&call.func, "builtins.pyi", name)
        {
            return;
        }
        if let Some(AnyNodeRef::StmtIf(branch)) = parent
            && branch.test.start() == call.start()
            && any_over_body(&branch.body, |expr| {
                let Some(method) = expr.as_call_expr().and_then(|c| c.func.as_attribute_expr())
                else {
                    return false;
                };
                method.attr.as_str() == attribute
                    && ComparableExpr::from(method.value.as_ref()) == ComparableExpr::from(object)
            })
        {
            return;
        }
        let Some(class) = class(object) else { return };
        if matches!(name, "setattr" | "delattr") {
            self.dynamic.insert((class, attribute.to_owned()));
        } else {
            self.probes.push(Probe {
                fallback_none: rest.first().is_some_and(Expr::is_none_literal_expr),
                class,
                attribute: attribute.to_owned(),
                module,
                at: (file, resolver.line(call)),
                quote: resolver.quote(call),
            });
        }
    }

    /// Notes `expr`, in the code of `holder`, if it is a check whose answer the types give.
    pub(super) fn check(
        &mut self,
        (expr, parents): (&Expr, &[AnyNodeRef<'_>]),
        holder: Option<ItemId>,
        (file, module): (FileId, NodeId),
        resolver: &Resolver<'_, '_>,
    ) {
        let operands: &[Expr] = match expr {
            Expr::Attribute(attr)
                if attr.ctx.is_store() && self.checks.contains(&Smell::ScatteredInvariant) =>
            {
                if let Some(function) = holder
                    && !matches!(parents.last(), Some(AnyNodeRef::StmtAnnAssign(a)) if a.value.is_none())
                    && let Some(field) =
                        resolver.defined(attr.attr.start()).or_else(|| resolver.single(expr))
                {
                    self.patterns.assignment(field, function);
                }
                return;
            }
            // An identity is no fact of the types, but `is None` is.
            Expr::Compare(compare)
                if compare.ops.iter().any(|op| matches!(op, CmpOp::Is | CmpOp::IsNot))
                    && !compare.operands.iter().any(Expr::is_none_literal_expr) =>
            {
                return;
            }
            Expr::Compare(compare) => &compare.operands,
            Expr::Call(call)
                if matches!(
                    last_name(&call.func),
                    Some("isinstance" | "issubclass" | "callable")
                ) =>
            {
                &call.arguments.args
            }
            _ => return,
        };
        // Types can give a fixed answer for unreachable code or a failed assignment.
        if operands.iter().any(|operand| {
            (matches!(operand, Expr::Name(_) | Expr::Attribute(_)) && resolver.constant(operand))
                || resolver.unreachable(operand)
                || operand.as_name_expr().is_some_and(|n| after_failure(n.id.as_str(), parents))
        }) {
            return;
        }
        let Some(answer) = resolver.answer(expr) else { return };
        // A check can have a different answer on another supported interpreter.
        if any_over_expr(expr, |part| {
            let Expr::Attribute(attr) = part else { return false };
            matches!(attr.attr.as_str(), "version_info" | "platform" | "implementation")
                && resolver.module_name(&attr.value) == Some("sys")
        }) {
            return;
        }
        let subject =
            operands.iter().find_map(|operand| operand.as_name_expr()).map(|n| n.id.to_string());
        // A decorated entry point may validate inputs. Its local values are still checkable.
        if holder.is_some_and(|id| !self.signatures.contains_key(&id))
            && let Some(name) = &subject
            && parents
                .iter()
                .filter_map(|node| node.as_stmt_function_def())
                .any(|f| f.parameters.iter().any(|p| p.name().as_str() == name))
        {
            return;
        }
        let (at, written) = ((file, resolver.line(expr)), resolver.written_as(expr));
        let quote = resolver.quote(expr);
        self.decisions.push(Check { holder, answer, subject, module, at, written, quote });
    }

    pub(super) fn export(
        &mut self,
        items: impl IntoIterator<Item = ItemId>,
        package: Option<&str>,
    ) {
        let public = package.is_none_or(|path| !path.split('.').any(|part| part.starts_with('_')));
        for id in items {
            if package.is_some() {
                self.exported.insert(id);
            }
            if public {
                self.public.insert(id);
            }
        }
    }

    fn tracks_names(&self) -> bool {
        self.review_calls
            || self.scope != PathScope::Off
            || self.checks.contains(&Smell::UnusedReturn)
    }

    /// Notes `expr`, which ty resolves to no item: a method called on what ty does not know may be the project's.
    pub(super) fn unresolved(
        &mut self,
        expr: &Expr,
        parents: &[AnyNodeRef<'_>],
        resolver: &Resolver<'_, '_>,
    ) {
        let Expr::Attribute(attribute) = expr else { return };
        let name = attribute.attr.as_str();
        if self.scope == PathScope::Methods {
            self.unresolved_attributes.insert(name.to_owned());
        }
        if self.checks.contains(&Smell::DeletionCandidate) && name.starts_with('_') {
            self.paths.mention(name);
        }
        let direct = called(expr, parents).is_some();
        if (direct || (self.tracks_names() && name.starts_with('_')))
            && resolver.unknown(&attribute.value)
        {
            self.outside_use(name);
            if direct {
                self.unknown.insert(name.to_owned());
            }
        }
    }

    pub(super) fn settle(
        mut self,
        model: &Model,
        classes: &[Class],
        below: &Bases,
    ) -> Vec<Finding> {
        let kinds = Kinds {
            foreign: classes.iter().filter(|class| class.foreign).map(|class| class.item).collect(),
            protocols: classes
                .iter()
                .filter(|class| class.protocol)
                .map(|class| class.item)
                .collect(),
        };
        let mut findings = self.parameters(model, &kinds, below);
        findings.extend(self.probes(model, &kinds, below));
        findings.extend(self.ownership_findings(model, below));
        findings.extend(self.clients.findings(model));
        findings
    }

    /// A finding for each check whose answer the types give, outside the package's interface.
    /// A check for `None` of a parameter that lets it in is honest: a default of `None` under
    /// a type without it is a fault of the type, not of the check.
    fn decided(
        &self,
        model: &Model,
        calls: &HashMap<ItemId, Vec<&Call>>,
        fixed: &HashSet<ItemId>,
    ) -> Vec<Finding> {
        let boundary = |check: &Check| {
            let Some(id) = check.holder else { return false };
            if self.exposed(model, id) {
                return true;
            }
            let Some(name) = check.subject.as_deref() else { return false };
            let Some(signature) = self.signatures.get(&id) else { return false };
            let Some(param) = signature.parameter(name) else { return false };
            if fixed.contains(&id) || param.optional {
                return true;
            }
            let Some(seen) = calls.get(&id) else {
                let name = bare(&model.items[id.index()].name);
                return !name.starts_with('_') || super::definitions::dunder(name);
            };
            seen.iter().any(|call| call.passes(param).is_some_and(|arg| arg.none))
        };
        let mut by_key: BTreeMap<(String, &str), Vec<&Check>> = BTreeMap::new();
        for check in self.decisions.iter().filter(|check| !boundary(check)) {
            let holder = check
                .holder
                .map_or_else(|| model.tree.display(check.module), |item| model.qualified(item));
            by_key.entry((holder, &check.written)).or_default().push(check);
        }
        by_key
            .into_iter()
            .map(|((holder, written), checks)| {
                let first = checks[0];
                let answer = if first.answer { "True" } else { "False" };
                Finding {
                    smell: Smell::DecidedCheck,
                    message: format!(
                        "`{holder}` checks `{written}`, which the types say is always {answer}"
                    ),
                    key: format!("{holder}: {written}"),
                    module: first.module,
                    at: first.at,
                    quote: first.quote.clone(),
                    also: checks[1..].iter().map(|check| check.at).collect(),
                    notes: Vec::new(),
                    kinds: Vec::new(),
                }
            })
            .collect()
    }

    /// A finding for each attribute that checks ask a class for, at the first check.
    fn probes(&self, model: &Model, kinds: &Kinds, below: &Bases) -> Vec<Finding> {
        let members: HashMap<_, _> = model
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                Some(((item.parent?, bare(&item.name)), (ItemId::new(i), item.kind)))
            })
            .collect();
        let dynamic: HashSet<_> =
            self.dynamic.iter().map(|(id, name)| (*id, name.as_str())).collect();
        let has = |class, attribute| members.contains_key(&(class, attribute));
        let mut asked: BTreeMap<(ItemId, &str), Vec<&Probe>> = BTreeMap::new();
        for probe in &self.probes {
            asked.entry((probe.class, probe.attribute.as_str())).or_default().push(probe);
        }
        let mut findings = Vec::new();
        for ((class, attribute), probes) in asked {
            // The class and the classes above it.
            let mut lineage = reached(&model.bases, class);
            lineage.push(class);
            let inherits = |attribute| lineage.iter().any(|&class| has(class, attribute));
            let open = |class| kinds.foreign.contains(class) || kinds.protocols.contains(class);
            let descendants = reached(below, class);
            let optional = |&id| {
                let key = (id, attribute);
                dynamic.contains(&key)
                    || match members.get(&key) {
                        Some((field, ItemKind::Field)) => !self.initialized.contains(field),
                        Some((_, ItemKind::Function)) => !inherits(attribute),
                        _ => false,
                    }
            };
            if lineage.iter().any(open)
                || inherits("__getattr__")
                || inherits("__getattribute__")
                || lineage.iter().chain(&descendants).any(optional)
            {
                continue;
            }
            let answer = if inherits(attribute) {
                "which it has".to_owned()
            } else {
                let mut having: Vec<String> = descendants
                    .into_iter()
                    .filter(|&sub| has(sub, attribute))
                    .map(|class| model.qualified(class))
                    .collect();
                having.sort();
                match &having[..] {
                    [] if probes.iter().all(|p| p.fallback_none) => continue,
                    [] => "which no class of the project has".to_owned(),
                    _ => format!("which only classes below it have: `{}`", having.join("`, `")),
                }
            };
            let first = probes[0];
            let class = model.qualified(class);
            findings.push(Finding {
                smell: Smell::AttributeCheck,
                key: format!("{class}.{attribute}"),
                message: format!("A check asks whether `{class}` has `{attribute}`, {answer}"),
                module: first.module,
                at: first.at,
                quote: first.quote.clone(),
                also: probes[1..]
                    .iter()
                    .map(|probe| probe.at)
                    .filter(|&at| at != first.at)
                    .collect(),
                notes: Vec::new(),
                kinds: Vec::new(),
            });
        }
        findings
    }

    /// Whether `item`, or its class, is in the package's interface: callers outside the project
    /// can call it.
    fn exposed(&self, model: &Model, item: ItemId) -> bool {
        self.public_api(model, item)
            || self.exported.contains(&item)
            || model.items[item.index()].parent.is_some_and(|class| self.exported.contains(&class))
    }

    fn public_api(&self, model: &Model, item: ItemId) -> bool {
        let definition = &model.items[item.index()];
        let name = bare(&definition.name);
        self.public.contains(&item)
            || ((!name.starts_with('_') || super::definitions::dunder(name))
                && definition.parent.is_some_and(|class| self.public.contains(&class)))
    }

    /// The findings of each function's signature: a parameter that lets in `None` that no call
    /// passes, a literal flag, a result that is never `None`, and a pass-through.
    fn parameters(&mut self, model: &Model, kinds: &Kinds, below: &Bases) -> Vec<Finding> {
        let items = &model.items;
        let methods: HashMap<(ItemId, &str), ItemId> = (items.iter().enumerate())
            .filter(|(_, item)| item.kind == ItemKind::Function)
            .filter_map(|(index, item)| {
                Some(((item.parent?, bare(&item.name)), ItemId::new(index)))
            })
            .collect();
        let constructor = |class: ItemId| {
            let own = |class| methods.get(&(class, "__init__")).copied();
            own(class).or_else(|| nearest(&model.bases, class, own))
        };
        let signature_of = |target: ItemId| match items[target.index()].kind {
            ItemKind::Type => constructor(target),
            _ => Some(target),
        };
        let mut escaped = self.escaped.clone();
        escaped.extend(self.escaped.iter().copied().filter_map(signature_of));
        let callee = |call: &Call| signature_of(call.target);
        // A call through a protocol is one of each method of its name.
        let protocol_methods: HashSet<&str> = (items.iter())
            .filter(|item| item.parent.is_some_and(|class| kinds.protocols.contains(&class)))
            .map(|item| bare(&item.name))
            .collect();
        // The functions whose signature the code that calls them does not choose.
        let fixed: HashSet<ItemId> = (self.signatures.keys().copied())
            .filter(|&function| {
                let item = &items[function.index()];
                let name = bare(&item.name);
                let stands_in = item.parent.is_some_and(|class| {
                    let same = |class| methods.get(&(class, name)).copied();
                    name != "__init__"
                        && (item.protocol
                            || self.unknown.contains(name)
                            || protocol_methods.contains(name)
                            || kinds.foreign.contains(&class)
                            || nearest(&model.bases, class, same).is_some()
                            || nearest(below, class, same).is_some())
                });
                escaped.contains(&function) || stands_in
            })
            .collect();
        let delegates = std::mem::take(&mut self.delegates);
        let mut findings = self.paths(model, &fixed, below);
        let calls = Call::by_target(&self.calls, callee);
        let tests = Call::by_target(&self.test_arguments, callee);
        let patterns = std::mem::take(&mut self.patterns);
        findings.extend(patterns.findings(model, |target, fields| {
            let function = signature_of(target)?;
            let signature = self.signatures.get(&function)?;
            let seen = calls.get(&function)?;
            let bound = seen.first()?.bound;
            (model.complete
                && !fixed.contains(&function)
                && !self.exposed(model, target)
                && seen.iter().all(|call| call.bound == bound)
                && fields.iter().all(|(slot, _)| {
                    signature.at(slot, bound).is_some_and(|p| p.default.is_none())
                }))
            .then_some(seen.len())
        }));
        findings.extend(self.delegations(delegates, model, &calls, &fixed));
        for (&function, signature) in &self.signatures {
            let item = &items[function.index()];
            let Some(seen) = calls.get(&function) else { continue };
            if fixed.contains(&function) || self.exposed(model, function) {
                continue;
            }
            let tracked = model.complete && !self.outside_uses.contains(bare(&item.name));
            let calls = Calls { name: &model.qualified(function), signature, seen };
            findings.extend(calls.findings(
                model.complete,
                tracked,
                tests.get(&function).map_or(&[], Vec::as_slice),
            ));
            if tracked && signature.review && !self.tested.contains(bare(&item.name)) {
                findings.extend(calls.reductions(&self.checks));
            }
        }
        findings.extend(self.decided(model, &calls, &fixed));
        findings.extend(self.pass_throughs(model, &fixed, callee));
        findings
    }

    /// A finding for each parameter that more than `pass-through-parameter.functions`
    /// functions in a row hand on without a use, at the first of them.
    fn pass_throughs(
        &self,
        model: &Model,
        fixed: &HashSet<ItemId>,
        callee: impl Fn(&Call) -> Option<ItemId>,
    ) -> Vec<Finding> {
        let mut calls: HashMap<(FileId, TextSize), Vec<&Call>> = HashMap::new();
        for call in &self.calls {
            calls.entry((call.site.0, call.start)).or_default().push(call);
        }
        // Each parameter that a function only hands on, to the parameters it is handed to.
        let mut legs: Legs<'_> = HashMap::new();
        for (&function, signature) in &self.signatures {
            let item = &model.items[function.index()];
            if fixed.contains(&function)
                || (item.parent.is_some() && bare(&item.name) == "__init__")
            {
                continue;
            }
            for (parameter, (start, slot)) in signature.handed() {
                let Some(made) = calls.get(&(signature.file, *start)) else { continue };
                // Every possible target must accept the parameter in the same slot.
                let destination = |call: &&Call| {
                    let target = callee(call).filter(|_| !call.spread)?;
                    let other = self.signatures.get(&target)?;
                    let param = other.at(slot, call.bound)?;
                    Some(((target, param.name.as_str()), call.site, call.start))
                };
                if let Some(to) = made.iter().map(destination).collect::<Option<_>>() {
                    legs.insert((function, parameter.name.as_str()), to);
                }
            }
        }
        let forwarders: HashSet<ItemId> = (model.wrappers.iter())
            .filter(|(_, wrapper)| matches!(wrapper, Wrapper::Forwarder { .. }))
            .map(|(&function, _)| function)
            .collect();
        let mut findings = Vec::new();
        if self.checks.contains(&Smell::DataClump) {
            findings = clumps(&legs, model, &self.signatures, fixed);
            // The pass-through rule leaves out the first parameter the function works on.
            legs.retain(|&(function, name), _| {
                let params = &self.signatures[&function].params;
                let receiver =
                    params.first().is_some_and(|p| matches!(p.name.as_str(), "self" | "cls"));
                params.get(usize::from(receiver)).is_none_or(|p| p.name != name)
            });
        }
        let chains = Chains::new(legs, forwarders);
        findings.extend(chains.findings(model, &self.signatures));
        findings
    }
}

impl Call {
    fn read(
        (target, kind): (ItemId, ItemKind),
        call: &ExprCall,
        resolver: &Resolver<'_, '_>,
        site: (FileId, u32),
        choices: bool,
        discarded: bool,
    ) -> Self {
        let arguments = &call.arguments;
        let passed = |value: &Expr| Argument {
            choice: choices.then(|| delegation::literal(value)).flatten(),
            none: resolver.may_be_none(value),
            literal: value.as_boolean_literal_expr().map(|literal| literal.value),
        };
        Self {
            target,
            discarded,
            positional: arguments.args.iter().map(passed).collect(),
            keywords: (arguments.keywords.iter())
                .filter_map(|keyword| {
                    Some((keyword.arg.as_ref()?.to_string(), passed(&keyword.value)))
                })
                .collect(),
            spread: arguments.args.iter().any(Expr::is_starred_expr)
                || arguments.keywords.iter().any(|keyword| keyword.arg.is_none()),
            bound: kind == ItemKind::Type || resolver.bound(&call.func),
            site,
            start: call.start(),
        }
    }

    fn by_target(
        calls: &[Self],
        callee: impl Fn(&Self) -> Option<ItemId>,
    ) -> HashMap<ItemId, Vec<&Self>> {
        let mut grouped = HashMap::<_, Vec<_>>::new();
        for call in calls {
            if let Some(target) = callee(call) {
                grouped.entry(target).or_default().push(call);
            }
        }
        grouped
    }

    /// What the call passes for `parameter`: nothing, if its default holds.
    fn passes(&self, parameter: &Parameter) -> Option<&Argument> {
        if self.spread {
            // It may pass anything: `None`, or a value that is not written.
            return Some(&Argument { none: true, literal: None, choice: None });
        }
        self.keywords
            .iter()
            .find(|(name, _)| name == &parameter.name)
            .map(|(_, arg)| arg)
            .or_else(|| self.positional.get(parameter.at?.checked_sub(usize::from(self.bound))?))
    }
}

/// One resolved signature and all its known production calls.
struct Calls<'a> {
    name: &'a str,
    signature: &'a Signature,
    seen: &'a [&'a Call],
}

impl Calls<'_> {
    fn report(&self, smell: Smell, param: &Parameter, message: String) -> Finding {
        let sites = self.seen.iter().map(|call| call.site).collect();
        self.signature.finding(smell, self.name, param, message, sites)
    }

    fn findings(&self, internal: bool, tracked: bool, tests: &[&Call]) -> Vec<Finding> {
        let mut hits = Vec::new();
        let (name, n) = (self.name, self.seen.len());
        if tracked
            && let Some(result) = &self.signature.private_result
            && self.seen.iter().all(|call| call.discarded)
        {
            let calls = counted(n, "known call");
            hits.push(self.report(
                Smell::UnusedReturn,
                result,
                format!("all {calls} of `{name}` discard its return value"),
            ));
        }
        if internal && let Some((result, returns)) = &self.signature.result {
            let (count, give) = (counted(*returns, "return"), agreeing(*returns, "gives", "give"));
            let message =
                format!("`{name}` lets its result be None, but its {count} never {give} None");
            hits.push(self.report(Smell::OverValidation, result, message));
        }
        for p in &self.signature.params {
            hits.extend(self.literal_flag(p));
            if !internal {
                continue;
            }
            if p.optional
                && self.seen.iter().all(|call| call.passes(p).is_some_and(|a| !a.none))
                && !tests.iter().any(|call| call.passes(p).is_some_and(|a| a.none))
            {
                let (count, pass) = (counted(n, "call"), agreeing(n, "passes", "pass"));
                let message = format!(
                    "`{name}` lets `{}` be None, but its {count} never {pass} None",
                    p.name
                );
                hits.push(self.report(Smell::OverValidation, p, message));
            }
            if let Some(value) = &p.selector
                && self.constant(p) == Some(value.as_str())
            {
                let message = format!("all {n} calls to `{name}` select `{} = {value}`", p.name);
                hits.push(self.report(Smell::SpeculativeGenerality, p, message));
            }
        }
        hits
    }

    fn constant(&self, p: &Parameter) -> Option<&str> {
        let [first, rest @ ..] = self.seen else { return None };
        let value = first.passes(p)?.choice.as_deref()?;
        (!rest.is_empty()
            && rest.iter().all(|c| c.passes(p).and_then(|a| a.choice.as_deref()) == Some(value)))
        .then_some(value)
    }

    fn literal_flag(&self, flag: &Parameter) -> Option<Finding> {
        let DefaultValue::Flag(default) = flag.default.as_ref()? else { return None };
        let default = *default;
        let mut set = Vec::new();
        for call in self.seen {
            let value = call.passes(flag).map_or(Some(default), |argument| argument.literal)?;
            if value != default {
                set.push(call.site);
            }
        }
        let other = if default { "False" } else { "True" };
        let message = format!(
            "`{}` branches on `{}`, but each of its calls writes it as a literal: {} of {} set it to {other}",
            self.name,
            flag.name,
            set.len(),
            self.seen.len()
        );
        Some(self.signature.finding(Smell::LiteralFlag, self.name, flag, message, set))
    }
}

impl Signature {
    /// A finding on `parameter` of `function`, with the calls at `also`.
    fn finding(
        &self,
        smell: Smell,
        function: &str,
        parameter: &Parameter,
        message: String,
        mut also: Vec<(FileId, u32)>,
    ) -> Finding {
        also.sort();
        also.dedup();
        Finding {
            smell,
            key: format!("{function}({})", parameter.name),
            message,
            module: self.module,
            at: (self.file, parameter.line),
            quote: parameter.quote.clone(),
            also,
            notes: Vec::new(),
            kinds: Vec::new(),
        }
    }
}

#[derive(Default)]
struct Usage {
    definition: TextSize,
    references: usize,
    branch: bool,
    condition: Option<u32>,
    rebound: bool,
    consumed: bool,
    handoff: Option<(TextSize, Slot)>,
}

/// A direct argument counts as a reference. A nested use cannot form a forwarding chain.
struct Uses<'a, 'r, 'db> {
    resolver: &'r Resolver<'r, 'db>,
    clumps: bool,
    branches: bool,
    params: HashMap<&'a str, Usage>,
    nested: usize,
}

impl<'a, 'r, 'db> Uses<'a, 'r, 'db> {
    fn parameters(
        function: &'a StmtFunctionDef,
        resolver: &'r Resolver<'r, 'db>,
        checks: &Checks,
    ) -> Vec<Parameter> {
        let clumps = checks.contains(&Smell::DataClump);
        let params = function
            .parameters
            .iter_non_variadic_params()
            .map(|p| {
                let name = &p.parameter.name;
                (name.as_str(), Usage { definition: name.start(), ..Usage::default() })
            })
            .collect();
        let branches = checks.contains(&Smell::DeadBranch);
        let mut uses = Self { params, resolver, clumps, branches, nested: 0 };
        uses.visit_body(&function.body);
        let selector = checks
            .contains(&Smell::SpeculativeGenerality)
            .then(|| delegation::selector(function))
            .flatten();
        let parameters = &function.parameters;
        let positional = parameters.posonlyargs.len() + parameters.args.len();
        let mut skip = usize::from(!clumps);
        parameters
            .iter_non_variadic_params()
            .enumerate()
            .map(|(index, param)| {
                let name = param.parameter.name.as_str();
                if index == 0 && matches!(name, "self" | "cls") {
                    skip += 1;
                }
                let default = param.default.as_deref();
                let usage = uses.params.remove(name).unwrap_or_default();
                Parameter {
                    name: name.to_owned(),
                    at: (index < positional).then_some(index),
                    line: resolver.line(param),
                    quote: resolver.quote(param),
                    optional: default.is_some_and(Expr::is_none_literal_expr)
                        || param
                            .parameter
                            .annotation
                            .as_deref()
                            .is_some_and(|ty| resolver.optional_annotation(ty)),
                    default: default.map(|expr| match expr {
                        Expr::BooleanLiteral(b) if usage.branch => DefaultValue::Flag(b.value),
                        _ => DefaultValue::Other,
                    }),
                    selector: selector
                        .as_ref()
                        .filter(|(subject, _)| *subject == name)
                        .map(|(_, value)| value.clone()),
                    unused: usage.references == 0
                        || (usage.rebound
                            && checks.contains(&Smell::UnusedParameter)
                            && reductions::overwritten(function, name)),
                    condition: usage.condition.filter(|_| !usage.rebound),
                    consumed: usage.consumed,
                    handoff: usage.handoff.filter(|_| index >= skip && usage.references == 1),
                }
            })
            .collect()
    }

    fn argument(&mut self, call: &ExprCall, expr: &'a Expr, slot: Option<Slot>) {
        if let Some(name) = expr.as_name_expr()
            && let Some(usage) = self.params.get_mut(name.id.as_str())
            && let Some(slot) = slot
        {
            usage.references += 1;
            usage.handoff = Some((call.start(), slot));
        } else {
            self.visit_expr(expr);
        }
    }

    fn test(&mut self, test: &'a Expr, condition: bool) {
        match test {
            Expr::Name(name) => {
                if let Some(usage) = self.params.get_mut(name.id.as_str()) {
                    usage.branch = true;
                    if condition
                        && self.branches
                        && self.nested == 0
                        && self.resolver.bound_at(name, usage.definition)
                    {
                        usage.condition.get_or_insert(self.resolver.line(test));
                    }
                }
            }
            Expr::UnaryOp(not) if not.op == UnaryOp::Not => self.test(&not.operand, condition),
            _ => {}
        }
    }
}

impl<'a> SourceOrderVisitor<'a> for Uses<'a, '_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::If(check) => {
                self.test(&check.test, true);
                let clauses = check.elif_else_clauses.iter();
                clauses
                    .filter_map(|clause| clause.test.as_ref())
                    .for_each(|test| self.test(test, false));
            }
            Stmt::While(check) => self.test(&check.test, false),
            Stmt::Assert(check) => self.test(&check.test, false),
            _ => {}
        }
        let nested = matches!(stmt, Stmt::FunctionDef(_) | Stmt::ClassDef(_));
        self.nested += usize::from(nested);
        source_order::walk_stmt(self, stmt);
        self.nested -= usize::from(nested);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::If(choice) => self.test(&choice.test, true),
            Expr::BoolOp(both) => both.values.iter().for_each(|value| self.test(value, false)),
            Expr::Name(name) => {
                if let Some(usage) = self.params.get_mut(name.id.as_str()) {
                    usage.references += 1;
                    usage.rebound |= name.ctx != ExprContext::Load;
                    if self.nested == 0 && name.ctx == ExprContext::Load && !usage.consumed {
                        usage.consumed =
                            self.clumps && self.resolver.bound_at(name, usage.definition);
                    }
                }
            }
            Expr::Call(call) if self.nested == 0 => {
                self.visit_expr(&call.func);
                for (at, arg) in call.arguments.args.iter().enumerate() {
                    self.argument(call, arg, Some(Slot::At(at)));
                }
                for keyword in &call.arguments.keywords {
                    self.argument(
                        call,
                        &keyword.value,
                        keyword.arg.as_ref().map(|n| Slot::Named(n.to_string())),
                    );
                }
                return;
            }
            _ => {}
        }
        let nested = usize::from(expr.is_lambda_expr());
        self.nested += nested;
        source_order::walk_expr(self, expr);
        self.nested -= nested;
    }

    fn visit_comprehension(&mut self, comprehension: &'a Comprehension) {
        comprehension.ifs.iter().for_each(|test| self.test(test, false));
        source_order::walk_comprehension(self, comprehension);
    }
}

/// A lookup on an instance's class can select any of its methods.
fn lookup_receiver<'a>(object: &'a Expr, resolver: &Resolver<'_, '_>) -> &'a Expr {
    match object {
        Expr::Attribute(attr) if attr.attr.as_str() == "__class__" => &attr.value,
        Expr::Call(call)
            if call.arguments.args.len() == 1
                && resolver.standard(&call.func, "builtins.pyi", "type") =>
        {
            &call.arguments.args[0]
        }
        _ => object,
    }
}

fn type_use(expr: &Expr, parents: &[AnyNodeRef<'_>], resolver: &Resolver<'_, '_>) -> bool {
    match parents {
        [.., AnyNodeRef::ExprCall(call), AnyNodeRef::Arguments(args)] => {
            args.args.get(1).is_some_and(|arg| arg.range() == expr.range())
                && last_name(&call.func).is_some_and(|name| {
                    matches!(name, "isinstance" | "issubclass")
                        && resolver.standard(&call.func, "builtins.pyi", name)
                })
        }
        // In an annotation such as Union[A, B], the tuple contains types.
        [.., AnyNodeRef::ExprSubscript(_), AnyNodeRef::ExprTuple(_)] => {
            parents.iter().any(|node| match node {
                AnyNodeRef::Parameter(_) => true,
                AnyNodeRef::StmtFunctionDef(f) => {
                    f.returns.as_deref().is_some_and(|ty| ty.range().contains_range(expr.range()))
                }
                AnyNodeRef::StmtAnnAssign(a) => a.annotation.range().contains_range(expr.range()),
                _ => false,
            })
        }
        _ => false,
    }
}

/// Whether the code hands on the class `expr` names as a value, to be called anywhere.
fn handed(expr: &Expr, parents: &[AnyNodeRef<'_>]) -> bool {
    match parents {
        // A base of a class.
        [.., AnyNodeRef::StmtClassDef(_), AnyNodeRef::Arguments(_)] => false,
        [.., AnyNodeRef::StmtAnnAssign(assign)] => {
            assign.value.as_deref().is_some_and(|value| value.range() == expr.range())
        }
        [
            ..,
            AnyNodeRef::Arguments(_)
            | AnyNodeRef::Keyword(_)
            | AnyNodeRef::ExprList(_)
            | AnyNodeRef::ExprTuple(_)
            | AnyNodeRef::ExprSet(_)
            | AnyNodeRef::ExprDict(_)
            | AnyNodeRef::ExprIf(_)
            | AnyNodeRef::ExprBoolOp(_)
            | AnyNodeRef::ExprNamed(_)
            | AnyNodeRef::ExprLambda(_)
            | AnyNodeRef::ExprYield(_)
            | AnyNodeRef::ExprStarred(_)
            | AnyNodeRef::StmtAssign(_)
            | AnyNodeRef::StmtReturn(_),
        ] => true,
        _ => false,
    }
}

/// Whether `parents` hold an `except` or a `finally` clause of a `try` whose body assigns
/// `name`. ty finds `name` there as the body leaves it at its end, but an exception can stop
/// the body before the assignment.
fn after_failure(name: &str, parents: &[AnyNodeRef<'_>]) -> bool {
    parents.windows(2).any(|pair| {
        let [AnyNodeRef::StmtTry(attempt), inner] = pair else { return false };
        let cleanup = matches!(inner, AnyNodeRef::ExceptHandlerExceptHandler(_))
            || attempt.finalbody.iter().any(|stmt| stmt.range() == inner.range());
        cleanup && any_over_body(&attempt.body, |expr| {
            matches!(expr, Expr::Name(bound) if bound.ctx == ExprContext::Store && bound.id.as_str() == name)
        })
    })
}
