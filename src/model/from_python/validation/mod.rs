//! Collect signatures and calls before deciding which interfaces the project controls.
//! Calls through unknown receivers, protocols and callbacks can hide other arguments.
//! The same evidence supports checks of types, flags, results and parameter chains.

use std::collections::{BTreeMap, HashMap, HashSet};

use ruff_python_ast::comparable::ComparableExpr;
use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor};
use ruff_python_ast::{
    AnyNodeRef, CmpOp, Comprehension, Expr, ExprCall, ExprContext, Stmt, StmtFunctionDef, UnaryOp,
};
use ruff_text_size::{Ranged, TextSize};

mod clients;
mod delegation;
mod patterns;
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

/// What the references pass sees of functions and their calls.
#[derive(Default)]
pub(super) struct Seen {
    checks: Checks,
    clients: Clients,
    delegates: Vec<(Finding, Vec<ItemId>)>,
    patterns: patterns::Patterns,
    outside_uses: HashSet<String>,
    signatures: HashMap<ItemId, Signature>,
    calls: Vec<Call>,
    /// Functions the code hands around, and classes it hands around: who calls them is unknown.
    escaped: HashSet<ItemId>,
    /// The names of methods called on what ty does not know.
    unknown: HashSet<String>,
    /// What packages import in their `__init__`: their interface, which code outside the project calls.
    exported: HashSet<ItemId>,
    /// Explicit exports of a module through a literal `__all__`.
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
    /// The parameters that let in `None`.
    optional: Vec<Parameter>,
    /// The parameters that the body branches on, with their default.
    flags: Vec<(Parameter, bool)>,
    selector: Option<(Parameter, String)>,
    /// Each parameter but `*args` and `**kwargs`, and its place among the positional ones.
    names: Vec<(String, Option<usize>)>,
    /// The parameters that the body only hands on, each with the call it is handed to.
    handed: Vec<(Parameter, (TextSize, Slot))>,
    /// Its result, named `return`, if it lets in `None` and no `return` gives it, with how many
    /// `return`s there are.
    result: Option<(Parameter, usize)>,
    private_result: Option<Parameter>,
    consumed: HashSet<String>,
}

/// Where a call passes a value: at a place among its positional arguments, or by name.
enum Slot {
    At(usize),
    Named(String),
}

struct Parameter {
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
        Self { checks, ..Self::default() }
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
        let parameters = &function.parameters;
        let positional = parameters.posonlyargs.len() + parameters.args.len();
        let clumps = self.checks.contains(&Smell::DataClump);
        let (mut passed, used) = handed_on(function, clumps.then_some(resolver));
        let branches = branched(function);
        let mut optional = Vec::new();
        let mut flags = Vec::new();
        let choice = self
            .checks
            .contains(&Smell::SpeculativeGenerality)
            .then(|| delegation::selector(function))
            .flatten();
        let mut selector = None;
        let mut names = Vec::new();
        let mut handed = Vec::new();
        // Only data clumps count the first parameter after the receiver.
        let mut skip = usize::from(!clumps);
        for (index, param) in parameters.iter_non_variadic_params().enumerate() {
            let name = param.parameter.name.as_str();
            let at = (index < positional).then_some(index);
            let describe = || Parameter {
                name: name.to_owned(),
                at,
                line: resolver.line(param),
                quote: resolver.quote(param),
            };
            names.push((name.to_owned(), at));
            if let Some((subject, value)) = &choice
                && name == *subject
            {
                selector = Some((describe(), value.clone()));
            }
            if param.default.as_deref().is_some_and(Expr::is_none_literal_expr)
                || param
                    .parameter
                    .annotation
                    .as_deref()
                    .is_some_and(|ty| resolver.optional_annotation(ty))
            {
                optional.push(describe());
            }
            if branches.contains(name)
                && let Some(default) =
                    param.default.as_deref().and_then(Expr::as_boolean_literal_expr)
            {
                flags.push((describe(), default.value));
            }
            if index == 0 && matches!(name, "self" | "cls") {
                skip += 1;
            }
            if index >= skip
                && let Some(slot) = passed.remove(name)
            {
                handed.push((describe(), slot));
            }
        }
        let consumed = used
            .into_iter()
            .filter(|(_, read)| clumps && *read)
            .map(|(name, _)| name.to_owned())
            .collect();
        let annotation = function.returns.as_deref().filter(|ty| resolver.optional_annotation(ty));
        let private = self.checks.contains(&Smell::UnusedReturn)
            && function.name.starts_with('_')
            && !function.name.ends_with("__")
            && !function.is_async
            && function.decorator_list.is_empty();
        let returns = (private || annotation.is_some())
            .then(|| resolver.non_none_returns(function))
            .flatten();
        let result = annotation.zip(returns).map(|(ty, count)| {
            let parameter = Parameter {
                name: "return".to_owned(),
                at: None,
                line: resolver.line(ty),
                quote: resolver.quote(ty),
            };
            (parameter, count)
        });
        let private_result = (private && returns.is_some()).then(|| Parameter {
            name: "return".to_owned(),
            at: None,
            line: resolver.line(&function.name),
            quote: resolver.quote(&function.name),
        });
        let signature = Signature {
            file,
            module,
            optional,
            flags,
            selector,
            names,
            handed,
            result,
            private_result,
            consumed,
        };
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
        let Some(call) = called(expr, parents) else {
            if kind == ItemKind::Function || (kind == ItemKind::Type && handed(expr, parents)) {
                self.escaped.insert(item);
            }
            return;
        };
        if !matches!(kind, ItemKind::Function | ItemKind::Type) {
            return;
        }
        let arguments = &call.arguments;
        let passed = |value: &Expr| Argument {
            choice: self
                .checks
                .contains(&Smell::SpeculativeGenerality)
                .then(|| delegation::literal(value))
                .flatten(),
            none: resolver.may_be_none(value),
            literal: value.as_boolean_literal_expr().map(|literal| literal.value),
        };
        self.calls.push(Call {
            target: item,
            discarded: matches!(parents, [.., AnyNodeRef::StmtExpr(_), AnyNodeRef::ExprCall(_)]),
            positional: arguments.args.iter().map(passed).collect(),
            keywords: (arguments.keywords.iter())
                .filter_map(|keyword| {
                    Some((keyword.arg.as_ref()?.to_string(), passed(&keyword.value)))
                })
                .collect(),
            spread: arguments.args.iter().any(Expr::is_starred_expr)
                || arguments.keywords.iter().any(|keyword| keyword.arg.is_none()),
            bound: kind == ItemKind::Type || resolver.bound(expr),
            site,
            start: call.start(),
        });
    }

    /// Notes `call` if it is `hasattr(x, "a")` or `getattr(x, "a", default)`,
    /// and `class` finds the class of the project that `x` is or is of.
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
        let [object, Expr::StringLiteral(key), rest @ ..] = &call.arguments.args[..] else {
            return;
        };
        let Some(name) = last_name(&call.func) else { return };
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
            && ruff_python_ast::helpers::any_over_body(&branch.body, |expr| {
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
        let operands: Vec<&Expr> = match expr {
            // An identity is no fact of the types, but `is None` is.
            Expr::Compare(compare)
                if compare.ops.iter().any(|op| matches!(op, CmpOp::Is | CmpOp::IsNot))
                    && !compare.operands.iter().any(Expr::is_none_literal_expr) =>
            {
                return;
            }
            Expr::Compare(compare) => compare.operands.iter().collect(),
            Expr::Call(call)
                if matches!(
                    last_name(&call.func),
                    Some("isinstance" | "issubclass" | "callable")
                ) =>
            {
                call.arguments.args.iter().collect()
            }
            _ => return,
        };
        let constant = |operand: &&Expr| {
            matches!(operand, Expr::Name(_) | Expr::Attribute(_)) && resolver.constant(operand)
        };
        // Where ty finds that code never runs, each check of it has an answer.
        let failed = |operand: &&Expr| {
            operand.as_name_expr().is_some_and(|name| after_failure(name.id.as_str(), parents))
        };
        if operands.iter().any(constant)
            || operands.iter().any(|operand| resolver.unreachable(operand))
            || operands.iter().any(failed)
        {
            return;
        }
        let Some(answer) = resolver.answer(expr) else { return };
        // A check can have a different answer on another supported interpreter.
        if ruff_python_ast::helpers::any_over_expr(expr, |part| {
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

    pub(super) fn export(&mut self, items: impl IntoIterator<Item = ItemId>, package: bool) {
        let exports = if package { &mut self.exported } else { &mut self.public };
        exports.extend(items);
    }

    /// Notes `expr`, which ty resolves to no item: a method called on what ty does not know may be the project's.
    pub(super) fn unresolved(
        &mut self,
        expr: &Expr,
        parents: &[AnyNodeRef<'_>],
        resolver: &Resolver<'_, '_>,
    ) {
        let direct = called(expr, parents).is_some();
        if let Expr::Attribute(attribute) = expr
            && (direct || self.checks.contains(&Smell::UnusedReturn))
            && resolver.unknown(&attribute.value)
        {
            self.outside_use(attribute.attr.as_str());
            if direct {
                self.unknown.insert(attribute.attr.to_string());
            }
        }
    }

    /// A private name used by a test, by reflection or in an export list can have other callers.
    pub(super) fn outside_use(&mut self, name: &str) {
        if self.checks.contains(&Smell::UnusedReturn) && name.starts_with('_') {
            self.outside_uses.insert(name.to_owned());
        }
    }

    pub(super) fn test_uses(&mut self, body: &[Stmt], resolver: &Resolver<'_, '_>) {
        if !self.checks.contains(&Smell::UnusedReturn) {
            return;
        }
        // A test can import a private function under a public name.
        let mut aliases = HashSet::new();
        for statement in super::definitions::statements(body) {
            if let Stmt::ImportFrom(import) = statement {
                aliases.extend(import.names.iter().filter_map(|alias| alias.asname.as_deref()));
            }
        }
        ruff_python_ast::helpers::any_over_body(body, |expr| {
            if let Expr::StringLiteral(s) = expr {
                self.outside_use(s.value.to_str());
            } else if matches!(expr, Expr::Name(_) | Expr::Attribute(_))
                && let Some(name) = last_name(expr)
                && (name.starts_with('_') || aliases.contains(name))
            {
                let items = resolver.items(expr);
                if items.is_empty() {
                    self.outside_use(name);
                }
                for item in items {
                    if let Some(signature) = self.signatures.get_mut(&item) {
                        signature.private_result = None;
                    }
                }
            }
            false
        });
    }

    /// The findings of `over-validation`, `literal-flag` and `pass-through-parameter`.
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
        findings.extend(self.clients.findings(model));
        findings.extend(self.patterns.findings(model));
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
            if self.exported(model, id) || self.public_api(model, id) {
                return true;
            }
            let Some(name) = check.subject.as_deref() else { return false };
            let Some(signature) = self.signatures.get(&id) else { return false };
            let Some((_, at)) = signature.names.iter().find(|(p, _)| p == name) else {
                return false;
            };
            if fixed.contains(&id) || signature.optional.iter().any(|p| p.name == name) {
                return true;
            }
            let Some(seen) = calls.get(&id) else {
                let name = bare(&model.items[id.index()].name);
                return !name.starts_with('_') || super::definitions::dunder(name);
            };
            seen.iter().any(|call| call.argument(name, *at).is_some_and(|arg| arg.none))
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
    fn exported(&self, model: &Model, item: ItemId) -> bool {
        let parent = model.items[item.index()].parent;
        self.exported.contains(&item) || parent.is_some_and(|class| self.exported.contains(&class))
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
        let mut escaped = self.escaped.clone();
        escaped.extend(
            self.escaped
                .iter()
                .filter(|&&item| items[item.index()].kind == ItemKind::Type)
                .filter_map(|&class| constructor(class)),
        );
        // A call of a class calls its constructor.
        let callee = |call: &Call| match items[call.target.index()].kind {
            ItemKind::Type => constructor(call.target),
            _ => Some(call.target),
        };
        let mut calls: HashMap<ItemId, Vec<&Call>> = HashMap::new();
        for call in &self.calls {
            if let Some(target) = callee(call) {
                calls.entry(target).or_default().push(call);
            }
        }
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
        let mut findings = self.delegations(delegates, model, &calls, &fixed);
        for (&function, signature) in &self.signatures {
            let item = &items[function.index()];
            let Some(seen) = calls.get(&function) else { continue };
            if fixed.contains(&function) || self.exported(model, function) {
                continue;
            }
            let qualified = model.qualified(function);
            if let Some(result) = &signature.private_result
                && model.complete
                && !self.outside_uses.contains(bare(&item.name))
                && seen.iter().all(|call| call.discarded)
            {
                let message = format!(
                    "all {} of `{qualified}` discard its return value",
                    counted(seen.len(), "known call")
                );
                findings.push(signature.finding(
                    Smell::UnusedReturn,
                    &qualified,
                    result,
                    message,
                    seen.iter().map(|call| call.site).collect(),
                ));
            }
            for (flag, default) in &signature.flags {
                findings.extend(literal_flag(&qualified, signature, (flag, *default), seen));
            }
            if !model.complete || self.public_api(model, function) {
                continue;
            }
            findings.extend(signature.single_choice(&qualified, seen));
            for optional in &signature.optional {
                findings.extend(over_validation(&qualified, signature, optional, seen));
            }
            if let Some((result, returns)) = &signature.result {
                let (returns, give) =
                    (counted(*returns, "return"), agreeing(*returns, "gives", "give"));
                let message = format!(
                    "`{qualified}` lets its result be None, but its {returns} never {give} None"
                );
                let also = seen.iter().map(|call| call.site).collect();
                findings.push(signature.finding(
                    Smell::OverValidation,
                    &qualified,
                    result,
                    message,
                    also,
                ));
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
            'handed: for (parameter, (start, slot)) in &signature.handed {
                let Some(made) = calls.get(&(signature.file, *start)) else { continue };
                let mut to = Vec::new();
                for call in made {
                    let target = callee(call).filter(|_| !call.spread);
                    let Some((target, other)) =
                        target.and_then(|target| Some((target, self.signatures.get(&target)?)))
                    else {
                        continue 'handed;
                    };
                    let name = (other.names.iter()).find(|(name, at)| match slot {
                        Slot::At(at_call) => *at == Some(at_call + usize::from(call.bound)),
                        Slot::Named(named) => name == named,
                    });
                    let Some((name, _)) = name else { continue 'handed };
                    to.push(((target, name.as_str()), call.site, call.start));
                }
                legs.insert((function, parameter.name.as_str()), to);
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
                let names = &self.signatures[&function].names;
                let receiver =
                    names.first().is_some_and(|(p, _)| matches!(p.as_str(), "self" | "cls"));
                names.get(usize::from(receiver)).is_none_or(|(p, _)| p != name)
            });
        }
        let chains = Chains::new(legs, forwarders);
        findings.extend(chains.findings(model, &self.signatures));
        findings
    }
}

impl Call {
    /// What the call passes for `parameter`: nothing, if its default holds.
    fn passes(&self, parameter: &Parameter) -> Option<&Argument> {
        self.argument(&parameter.name, parameter.at)
    }

    fn argument(&self, name: &str, at: Option<usize>) -> Option<&Argument> {
        if self.spread {
            // It may pass anything: `None`, or a value that is not written.
            return Some(&Argument { none: true, literal: None, choice: None });
        }
        let keyword = self.keywords.iter().find(|(keyword, _)| *keyword == name);
        if let Some((_, argument)) = keyword {
            return Some(argument);
        }
        let at = at.and_then(|at| at.checked_sub(usize::from(self.bound)));
        at.and_then(|at| self.positional.get(at))
    }
}

/// A finding for `flag` of `function`, `pkg.mod.f`, if each of its calls
/// `seen` writes it as a literal or leaves it at its default.
fn literal_flag(
    function: &str,
    signature: &Signature,
    (flag, default): (&Parameter, bool),
    seen: &[&Call],
) -> Option<Finding> {
    // The calls that set it to the other value.
    let mut set = Vec::new();
    for call in seen {
        let value = call.passes(flag).map_or(Some(default), |argument| argument.literal)?;
        if value != default {
            set.push(call.site);
        }
    }
    let other = if default { "False" } else { "True" };
    let message = format!(
        "`{function}` branches on `{}`, but each of its calls writes it as a literal: {} of {} set it to {other}",
        flag.name,
        set.len(),
        seen.len()
    );
    Some(signature.finding(Smell::LiteralFlag, function, flag, message, set))
}

/// A finding for `optional` of `function`, `pkg.mod.f`, if none of its calls
/// `seen` passes `None`.
fn over_validation(
    function: &str,
    signature: &Signature,
    optional: &Parameter,
    seen: &[&Call],
) -> Option<Finding> {
    if seen.iter().any(|call| call.passes(optional).is_none_or(|argument| argument.none)) {
        return None;
    }
    let calls = if seen.len() == 1 {
        "its 1 call never passes".to_owned()
    } else {
        format!("its {} calls never pass", seen.len())
    };
    let message = format!("`{function}` lets `{}` be None, but {calls} None", optional.name);
    let also = seen.iter().map(|call| call.site).collect();
    Some(signature.finding(Smell::OverValidation, function, optional, message, also))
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

/// The names that `function` branches on: what an `if`, a `while`, an
/// `assert`, a conditional expression or a comprehension tests, and the
/// operands of `and`, `or` and `not`.
fn branched(function: &StmtFunctionDef) -> HashSet<&str> {
    let mut tests = Tests(HashSet::new());
    tests.visit_body(&function.body);
    tests.0
}

struct Tests<'a>(HashSet<&'a str>);

impl<'a> Tests<'a> {
    fn test(&mut self, test: &'a Expr) {
        match test {
            Expr::Name(name) => {
                self.0.insert(name.id.as_str());
            }
            Expr::UnaryOp(not) if not.op == UnaryOp::Not => self.test(&not.operand),
            _ => {}
        }
    }
}

impl<'a> SourceOrderVisitor<'a> for Tests<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::If(check) => {
                self.test(&check.test);
                let clauses = check.elif_else_clauses.iter();
                clauses.filter_map(|clause| clause.test.as_ref()).for_each(|test| self.test(test));
            }
            Stmt::While(check) => self.test(&check.test),
            Stmt::Assert(check) => self.test(&check.test),
            _ => {}
        }
        source_order::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::If(choice) => self.test(&choice.test),
            Expr::BoolOp(both) => both.values.iter().for_each(|value| self.test(value)),
            _ => {}
        }
        source_order::walk_expr(self, expr);
    }

    fn visit_comprehension(&mut self, comprehension: &'a Comprehension) {
        comprehension.ifs.iter().for_each(|test| self.test(test));
        source_order::walk_comprehension(self, comprehension);
    }
}

/// The parameters of `function` that its body hands to one call as they are,
/// and uses in no other way, each with where it is handed.
type Transfers<'a> = HashMap<&'a str, (TextSize, Slot)>;

fn handed_on<'a>(
    function: &'a StmtFunctionDef,
    resolver: Option<&Resolver<'_, '_>>,
) -> (Transfers<'a>, HashMap<&'a str, bool>) {
    let names = function.parameters.iter_non_variadic_params();
    let mut uses = Uses {
        resolver,
        parameters: names.map(|p| (p.parameter.name.as_str(), p.parameter.name.start())).collect(),
        handed: HashMap::new(),
        used: HashMap::new(),
        nested: 0,
    };
    uses.visit_body(&function.body);
    let Uses { handed, used, .. } = uses;
    let single = (handed.into_iter())
        .filter(|(name, _)| !used.contains_key(name))
        .filter_map(|(name, mut calls)| (calls.len() == 1).then(|| (name, calls.remove(0))))
        .collect();
    (single, used)
}

/// How a function's body uses its parameters: those it hands to a call as
/// they are, with the calls, and those it uses in another way.
struct Uses<'a, 'r, 'db> {
    resolver: Option<&'r Resolver<'r, 'db>>,
    parameters: HashMap<&'a str, TextSize>,
    handed: HashMap<&'a str, Vec<(TextSize, Slot)>>,
    /// True when the current function reads the parameter outside a direct argument.
    used: HashMap<&'a str, bool>,
    /// How deep in nested functions and classes the walk is: what they hand
    /// on, they use.
    nested: usize,
}

impl<'a> Uses<'a, '_, '_> {
    /// The parameter that `expr` is, as it is.
    fn parameter(&self, expr: &'a Expr) -> Option<&'a str> {
        let name = expr.as_name_expr()?.id.as_str();
        self.parameters.contains_key(name).then_some(name)
    }

    fn hand(&mut self, call: &ExprCall, name: &'a str, slot: Slot) {
        self.handed.entry(name).or_default().push((call.start(), slot));
    }
}

impl<'a> SourceOrderVisitor<'a> for Uses<'a, '_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        let nested = matches!(stmt, Stmt::FunctionDef(_) | Stmt::ClassDef(_));
        self.nested += usize::from(nested);
        source_order::walk_stmt(self, stmt);
        self.nested -= usize::from(nested);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(name) if self.parameters.contains_key(name.id.as_str()) => {
                let id = name.id.as_str();
                let used = self.used.entry(id).or_default();
                if !*used && name.ctx == ExprContext::Load && self.nested == 0 {
                    *used = self
                        .resolver
                        .is_some_and(|resolver| resolver.bound_at(name, self.parameters[id]));
                }
            }
            Expr::Call(call) if self.nested == 0 => {
                self.visit_expr(&call.func);
                for (at, argument) in call.arguments.args.iter().enumerate() {
                    match self.parameter(argument) {
                        Some(name) => self.hand(call, name, Slot::At(at)),
                        None => self.visit_expr(argument),
                    }
                }
                for keyword in &call.arguments.keywords {
                    match (&keyword.arg, self.parameter(&keyword.value)) {
                        (Some(arg), Some(name)) => {
                            self.hand(call, name, Slot::Named(arg.to_string()));
                        }
                        _ => self.visit_expr(&keyword.value),
                    }
                }
                return;
            }
            Expr::Lambda(_) => {
                self.nested += 1;
                source_order::walk_expr(self, expr);
                self.nested -= 1;
                return;
            }
            _ => {}
        }
        source_order::walk_expr(self, expr);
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
        cleanup && ruff_python_ast::helpers::any_over_body(&attempt.body, |expr| {
            matches!(expr, Expr::Name(bound) if bound.ctx == ExprContext::Store && bound.id.as_str() == name)
        })
    })
}
