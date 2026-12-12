//! What the calls of the project pass to its functions, and what its checks
//! ask.
//!
//! `over-validation`: checks of what the types say.
//!
//! A parameter that lets in `None`, which no call passes: the `| None` and
//! each check for `None` guard against nothing. Only a function whose every
//! call the project shows counts: not one that the code hands around, that a
//! decorator wraps, or that a method of the same name may stand in for: in a
//! base class, a subclass, a class outside the project, or a `Protocol`. A constructor's
//! calls are its class's. A package's interface, what its `__init__` imports,
//! has callers outside the project.
//!
//! A result that lets in `None`, which no `return` gives: each caller's check
//! for `None` guards against nothing. The same functions count. A body that
//! can run off its end returns `None`, and a generator's result is no value.
//!
//! A check whose answer the types give: a comparison, or a call of
//! `isinstance`, `issubclass` or `callable`, that ty finds always true or
//! always false. A check of a constant, as `MODE == "fast"`, switches on
//! configuration, and does not count. Nor does a check in the package's
//! interface, where callers outside the project can pass any value, a check
//! of a parameter that lets in `None`, whose type is at fault, or one in code
//! that ty finds never runs.
//!
//! `hasattr(x, "a")` and `getattr(x, "a", default)` on an instance of a class
//! of the project, or on the class: the class says whether it has `a`. Not
//! counted: a class that makes attributes (`__getattr__`), one with a base
//! outside the project, which may give it any attribute, and a `Protocol`,
//! which classes of any attributes can be.
//!
//! `literal-flag`: a parameter with a default of `True` or `False` that the
//! function branches on, and that each call writes as `True` or `False` or
//! leaves at its default. Each call picks one of two functions when it is
//! written, and a value that no call picks keeps a branch that never runs.
//! The functions that count are those of `None` parameters.
//!
//! `pass-through-parameter`: a parameter that functions hand on, one to the
//! next, and none of them uses: its one use is an argument of one call of the
//! project, whose function is known. A function that hands it to more calls
//! works with it. Each of them must know of a value that
//! only the last one needs (Ousterhout's pass-through variable). A forwarder
//! adds nothing, so a chain goes through it without counting it. A chain ends
//! at a constructor, which hands values to the parts it makes, and at a
//! function whose signature it does not choose: one that the code hands
//! around, or that a method of the same name may stand in for. A chain in one
//! module is the module's own: it counts when it reaches another module.

use std::collections::{BTreeMap, HashMap, HashSet};

use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor};
use ruff_python_ast::{
    AnyNodeRef, CmpOp, Comprehension, Expr, ExprCall, ExprContext, ParameterWithDefault, Stmt,
    StmtFunctionDef, UnaryOp,
};
use ruff_text_size::{Ranged, TextSize};

mod clients;
mod patterns;
pub(super) use patterns::field_checks;
mod transfers;

use super::definitions::{called, last_name};
use super::inherit::{Bases, bare, nearest, reached};
use super::interfaces::Class;
use super::resolve::Resolver;
use crate::model::{Experiments, FileId, Finding, ItemId, ItemKind, Model, NodeId, Smell, Wrapper};
use crate::words::{agreeing, counted};
use clients::Clients;
use transfers::{Chains, Legs, clumps};

/// Decorators that leave a function's parameters as they are.
const PLAIN: [&str; 5] = ["cache", "classmethod", "lru_cache", "override", "staticmethod"];

/// What the references pass sees of functions and their calls.
#[derive(Default)]
pub(super) struct Seen {
    experiments: Experiments,
    clients: Clients,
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
    probes: Vec<Probe>,
    checks: Vec<Check>,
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
#[derive(Clone, Copy)]
struct Argument {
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
    pub(super) fn new(experiments: Experiments) -> Self {
        Self { experiments, ..Self::default() }
    }

    pub(super) fn signature(
        &mut self,
        function: &StmtFunctionDef,
        (item, items): (ItemId, &[crate::model::Item]),
        (file, module): (FileId, NodeId),
        resolver: &Resolver<'_, '_>,
    ) {
        self.patterns.read(&self.experiments, function, (item, items), file, resolver);
        let plain = function.decorator_list.iter().all(|decorator| {
            last_name(&decorator.expression).is_some_and(|name| PLAIN.contains(&name))
        });
        if !plain {
            return;
        }
        if self.experiments.contains(&Smell::RepeatedOperation) {
            self.clients.read(function, item, file, resolver);
        }
        let parameters = &function.parameters;
        let positional = parameters.posonlyargs.len() + parameters.args.len();
        let all: Vec<_> = (parameters.iter_non_variadic_params().enumerate())
            .map(|(at, parameter)| (parameter, (at < positional).then_some(at)))
            .collect();
        let described = |(parameter, at): &(&ParameterWithDefault, Option<usize>)| Parameter {
            name: parameter.parameter.name.to_string(),
            at: *at,
            line: resolver.line(parameter),
            quote: resolver.quote(parameter),
        };
        let optional = all.iter().filter(|(parameter, _)| {
            parameter.default.as_deref().is_some_and(Expr::is_none_literal_expr)
                || parameter
                    .parameter
                    .annotation
                    .as_deref()
                    .is_some_and(|ty| resolver.optional_annotation(ty))
        });
        let branched = branched(function);
        let flags = all.iter().filter_map(|one| {
            let default = one.0.default.as_deref()?.as_boolean_literal_expr()?.value;
            branched.contains(one.0.parameter.name.as_str()).then(|| (described(one), default))
        });
        let (optional, flags) = (optional.map(described).collect(), flags.collect());
        let names = (all.iter())
            .map(|(parameter, at)| (parameter.parameter.name.to_string(), *at))
            .collect();
        let (mut passed, used) =
            handed_on(function, self.experiments.contains(&Smell::DataClump).then_some(resolver));
        // What the function works on: its first parameter, after `self` or `cls`.
        let receiver = all
            .first()
            .is_some_and(|(first, _)| matches!(first.parameter.name.as_str(), "self" | "cls"));
        let handed = (all.iter().skip(
            usize::from(!self.experiments.contains(&Smell::DataClump)) + usize::from(receiver),
        ))
        .filter_map(|one| Some((described(one), passed.remove(one.0.parameter.name.as_str())?)))
        .collect();
        // A bare `-> None` lets in nothing else.
        let result = (function.returns.as_deref())
            .filter(|returns| resolver.optional_annotation(returns))
            .and_then(|returns| {
                let (line, quote) = (resolver.line(returns), resolver.quote(returns));
                let parameter = Parameter { name: "return".to_owned(), at: None, line, quote };
                Some((parameter, resolver.non_none_returns(function)?))
            });
        let consumed = if self.experiments.contains(&Smell::DataClump) {
            used.into_iter().filter(|(_, read)| *read).map(|(name, _)| name.to_owned()).collect()
        } else {
            HashSet::new()
        };
        let private = function.name.starts_with('_') && !function.name.ends_with("__");
        let private_result = (self.experiments.contains(&Smell::UnusedReturn)
            && private
            && !function.is_async
            && function.decorator_list.is_empty()
            && resolver.non_none_returns(function).is_some())
        .then(|| Parameter {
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
    pub(super) fn probe(
        &mut self,
        call: &ExprCall,
        class: impl FnOnce(&Expr) -> Option<ItemId>,
        (file, module): (FileId, NodeId),
        resolver: &Resolver<'_, '_>,
    ) {
        let arguments = &call.arguments;
        let asks = match (&*call.func, arguments.args.len()) {
            (Expr::Name(name), 2) => name.id.as_str() == "hasattr",
            (Expr::Name(name), 3) => name.id.as_str() == "getattr",
            _ => false,
        };
        if let (true, [x, Expr::StringLiteral(attribute), ..]) = (asks, &arguments.args[..])
            && arguments.keywords.is_empty()
            && let Some(class) = class(x)
        {
            self.probes.push(Probe {
                class,
                attribute: attribute.value.to_str().to_owned(),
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
        let subject = operands.iter().find_map(|operand| operand.as_name_expr());
        let subject = subject.map(|name| name.id.to_string());
        let (at, written) = ((file, resolver.line(expr)), resolver.written_as(expr));
        let quote = resolver.quote(expr);
        self.checks.push(Check { holder, answer, subject, module, at, written, quote });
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
            && (direct || self.experiments.contains(&Smell::UnusedReturn))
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
        if self.experiments.contains(&Smell::UnusedReturn) && name.starts_with('_') {
            self.outside_uses.insert(name.to_owned());
        }
    }

    pub(super) fn test_uses(&mut self, body: &[Stmt], resolver: &Resolver<'_, '_>) {
        if !self.experiments.contains(&Smell::UnusedReturn) {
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
    pub(super) fn settle(self, model: &Model, classes: &[Class], below: &Bases) -> Vec<Finding> {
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
        findings.extend(self.decided(model));
        findings.extend(self.clients.findings(model));
        findings.extend(self.patterns.findings(model));
        findings
    }

    /// A finding for each check whose answer the types give, outside the package's interface.
    /// A check for `None` of a parameter that lets it in is honest: a default of `None` under
    /// a type without it is a fault of the type, not of the check.
    fn decided(&self, model: &Model) -> Vec<Finding> {
        let honest = |check: &&Check| {
            let signature = check.holder.and_then(|holder| self.signatures.get(&holder));
            let named = |parameter: &Parameter| check.subject.as_deref() == Some(&parameter.name);
            signature.is_some_and(|signature| signature.optional.iter().any(named))
        };
        let exported = |item: ItemId| self.exported(model, item) || self.public_api(model, item);
        let mut by_key: BTreeMap<(String, &str), Vec<&Check>> = BTreeMap::new();
        let reported = self.checks.iter().filter(|check| !check.holder.is_some_and(exported));
        for check in reported.filter(|check| !honest(check)) {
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
        let members: HashSet<(ItemId, &str)> = (model.items.iter())
            .filter_map(|item| Some((item.parent?, bare(&item.name))))
            .collect();
        let has = |class, attribute| members.contains(&(class, attribute));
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
            if lineage.iter().any(open) || inherits("__getattr__") || inherits("__getattribute__") {
                continue;
            }
            let answer = if inherits(attribute) {
                "which it has".to_owned()
            } else {
                let mut having: Vec<String> = reached(below, class)
                    .into_iter()
                    .filter(|&sub| has(sub, attribute))
                    .map(|class| model.qualified(class))
                    .collect();
                having.sort();
                match &having[..] {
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
    fn parameters(&self, model: &Model, kinds: &Kinds, below: &Bases) -> Vec<Finding> {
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
        let mut findings = Vec::new();
        for (&function, signature) in &self.signatures {
            let item = &items[function.index()];
            let Some(seen) = calls.get(&function) else { continue };
            if fixed.contains(&function) || self.exported(model, function) {
                continue;
            }
            let qualified = format!("{}.{}", model.tree.display(signature.module), item.name);
            if let Some(result) = &signature.private_result
                && model.complete
                && !self.outside_uses.contains(bare(&item.name))
                && seen.iter().all(|call| call.discarded)
            {
                let message = format!(
                    "all {} of `{qualified}` discard its return value",
                    counted(seen.len(), "known call")
                );
                findings.push(finding(
                    Smell::UnusedReturn,
                    &qualified,
                    signature,
                    result,
                    message,
                    seen.iter().map(|call| call.site).collect(),
                ));
            }
            for (flag, default) in &signature.flags {
                findings.extend(literal_flag(&qualified, signature, (flag, *default), seen));
            }
            if self.public_api(model, function) {
                continue;
            }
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
                findings.push(finding(
                    Smell::OverValidation,
                    &qualified,
                    signature,
                    result,
                    message,
                    also,
                ));
            }
        }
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
        if self.experiments.contains(&Smell::DataClump) {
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
    fn passes(&self, parameter: &Parameter) -> Option<Argument> {
        if self.spread {
            // It may pass anything: `None`, or a value that is not written.
            return Some(Argument { none: true, literal: None });
        }
        let keyword = self.keywords.iter().find(|(keyword, _)| *keyword == parameter.name);
        if let Some(&(_, argument)) = keyword {
            return Some(argument);
        }
        let at = parameter.at.and_then(|at| at.checked_sub(usize::from(self.bound)));
        at.and_then(|at| self.positional.get(at)).copied()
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
    Some(finding(Smell::LiteralFlag, function, signature, flag, message, set))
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
    Some(finding(Smell::OverValidation, function, signature, optional, message, also))
}

/// A finding on `parameter` of `function`, with the calls at `also`.
fn finding(
    smell: Smell,
    function: &str,
    signature: &Signature,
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
        module: signature.module,
        at: (signature.file, parameter.line),
        quote: parameter.quote.clone(),
        also,
        notes: Vec::new(),
        kinds: Vec::new(),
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
