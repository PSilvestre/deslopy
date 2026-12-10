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

use super::definitions::{called, last_name};
use super::inherit::{bare, below, nearest, reached};
use super::interfaces::Class;
use super::resolve::Resolver;
use crate::limits::Limit;
use crate::model::{FileId, Finding, ItemId, ItemKind, Model, NodeId, Smell, Wrapper};

/// Decorators that leave a function's parameters as they are.
const PLAIN: [&str; 5] = ["cache", "classmethod", "lru_cache", "override", "staticmethod"];

/// What the references pass sees of functions and their calls.
#[derive(Default)]
pub(super) struct Seen {
    signatures: HashMap<ItemId, Signature>,
    calls: Vec<Call>,
    /// Functions the code hands around, and classes it hands around: who calls them is unknown.
    escaped: HashSet<ItemId>,
    /// The names of methods called on what ty does not know.
    unknown: HashSet<String>,
    /// What packages import in their `__init__`: their interface, which code outside the project calls.
    exported: HashSet<ItemId>,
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
    pub(super) fn signature(
        &mut self,
        function: &StmtFunctionDef,
        item: ItemId,
        (file, module): (FileId, NodeId),
        resolver: &Resolver<'_, '_>,
    ) {
        let plain = function.decorator_list.iter().all(|decorator| {
            last_name(&decorator.expression).is_some_and(|name| PLAIN.contains(&name))
        });
        if !plain {
            return;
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
        let optional = all.iter().filter(|(parameter, _)| accepts_none(parameter));
        let branched = branched(function);
        let flags = all.iter().filter_map(|one| {
            let default = one.0.default.as_deref()?.as_boolean_literal_expr()?.value;
            branched.contains(one.0.parameter.name.as_str()).then(|| (described(one), default))
        });
        let (optional, flags) = (optional.map(described).collect(), flags.collect());
        let names = (all.iter())
            .map(|(parameter, at)| (parameter.parameter.name.to_string(), *at))
            .collect();
        let mut passed = handed_on(function);
        // What the function works on: its first parameter, after `self` or `cls`.
        let receiver = all
            .first()
            .is_some_and(|(first, _)| matches!(first.parameter.name.as_str(), "self" | "cls"));
        let handed = (all.iter().skip(1 + usize::from(receiver)))
            .filter_map(|one| Some((described(one), passed.remove(one.0.parameter.name.as_str())?)))
            .collect();
        // A bare `-> None` lets in nothing else.
        let result = (function.returns.as_deref())
            .filter(|returns| !returns.is_none_literal_expr() && names_none(returns))
            .and_then(|returns| {
                let (line, quote) = (resolver.line(returns), resolver.quote(returns));
                let parameter = Parameter { name: "return".to_owned(), at: None, line, quote };
                Some((parameter, never_none(function, resolver)?))
            });
        let signature = Signature { file, module, optional, flags, names, handed, result };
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
        let subject = operands.iter().find_map(|operand| operand.as_name_expr());
        let subject = subject.map(|name| name.id.to_string());
        let (at, written) = ((file, resolver.line(expr)), resolver.written_as(expr));
        let quote = resolver.quote(expr);
        self.checks.push(Check { holder, answer, subject, module, at, written, quote });
    }

    pub(super) fn export(&mut self, items: Vec<ItemId>) {
        self.exported.extend(items);
    }

    /// Notes `expr`, which ty resolves to no item: a method called on what ty does not know may be the project's.
    pub(super) fn unresolved(
        &mut self,
        expr: &Expr,
        parents: &[AnyNodeRef<'_>],
        resolver: &Resolver<'_, '_>,
    ) {
        if let Expr::Attribute(attribute) = expr
            && called(expr, parents).is_some()
            && resolver.unknown(&attribute.value)
        {
            self.unknown.insert(attribute.attr.to_string());
        }
    }

    /// A finding for each parameter that lets in `None`, which no call
    /// passes, and for each attribute a check asks a class for.
    pub(super) fn settle(self, model: &Model, classes: &[Class]) -> Vec<Finding> {
        let kinds = Kinds {
            foreign: classes.iter().filter(|class| class.foreign).map(|class| class.item).collect(),
            protocols: classes
                .iter()
                .filter(|class| class.protocol)
                .map(|class| class.item)
                .collect(),
        };
        let mut findings = self.parameters(model, &kinds);
        findings.extend(self.probes(model, &kinds));
        findings.extend(self.decided(model));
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
        let exported = |item: ItemId| {
            let parent = model.items[item.index()].parent;
            self.exported.contains(&item)
                || parent.is_some_and(|class| self.exported.contains(&class))
        };
        let mut by_key: BTreeMap<String, Vec<&Check>> = BTreeMap::new();
        let reported = self.checks.iter().filter(|check| !check.holder.is_some_and(exported));
        for check in reported.filter(|check| !honest(check)) {
            let holder = check
                .holder
                .map_or_else(|| model.tree.display(check.module), |item| model.qualified(item));
            by_key.entry(format!("{holder}: {}", check.written)).or_default().push(check);
        }
        by_key
            .into_iter()
            .map(|(key, checks)| {
                let first = checks[0];
                let answer = if first.answer { "True" } else { "False" };
                let holder = key.split(": ").next().unwrap_or_default();
                Finding {
                    smell: Smell::DecidedCheck,
                    message: format!(
                        "`{holder}` checks `{}`, which the types say is always {answer}",
                        first.written
                    ),
                    key,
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
    fn probes(&self, model: &Model, kinds: &Kinds) -> Vec<Finding> {
        let members: HashSet<(ItemId, &str)> = (model.items.iter())
            .filter_map(|item| Some((item.parent?, bare(&item.name))))
            .collect();
        let has = |class, attribute| members.contains(&(class, attribute));
        let mut asked: BTreeMap<(ItemId, &str), Vec<&Probe>> = BTreeMap::new();
        for probe in &self.probes {
            asked.entry((probe.class, probe.attribute.as_str())).or_default().push(probe);
        }
        let below = below(&model.bases);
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
                let mut having: Vec<String> = reached(&below, class)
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

    /// A finding for each parameter that lets in `None`, which no call passes.
    fn parameters(&self, model: &Model, kinds: &Kinds) -> Vec<Finding> {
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
        let mut calls: HashMap<ItemId, Vec<&Call>> = HashMap::new();
        for call in &self.calls {
            let target = match items[call.target.index()].kind {
                ItemKind::Type => constructor(call.target),
                _ => Some(call.target),
            };
            if let Some(target) = target {
                calls.entry(target).or_default().push(call);
            }
        }
        let below = below(&model.bases);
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
                            || nearest(&below, class, same).is_some())
                });
                escaped.contains(&function) || stands_in
            })
            .collect();
        let mut findings = Vec::new();
        for (&function, signature) in &self.signatures {
            let item = &items[function.index()];
            let Some(seen) = calls.get(&function) else { continue };
            let exported = self.exported.contains(&function)
                || item.parent.is_some_and(|class| self.exported.contains(&class));
            if fixed.contains(&function) || exported {
                continue;
            }
            let qualified = format!("{}.{}", model.tree.display(signature.module), item.name);
            for (flag, default) in &signature.flags {
                findings.extend(literal_flag(&qualified, signature, (flag, *default), seen));
            }
            for optional in &signature.optional {
                findings.extend(over_validation(&qualified, signature, optional, seen));
            }
            if let Some((result, returns)) = &signature.result {
                let returns = match returns {
                    1 => "its 1 return never gives".to_owned(),
                    count => format!("its {count} returns never give"),
                };
                let message = format!("`{qualified}` lets its result be None, but {returns} None");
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
        let callee = |call: &Call| match items[call.target.index()].kind {
            ItemKind::Type => constructor(call.target),
            _ => Some(call.target),
        };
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
                    to.push(((target, name.as_str()), call.site));
                }
                legs.insert((function, parameter.name.as_str()), to);
            }
        }
        let forwarders: HashSet<ItemId> = (model.wrappers.iter())
            .filter(|(_, wrapper)| matches!(wrapper, Wrapper::Forwarder { .. }))
            .map(|(&function, _)| function)
            .collect();
        let chains = Chains { legs, forwarders, depths: HashMap::new() };
        chains.findings(model, &self.signatures)
    }
}

/// The parameters that functions only hand on, and where to.
struct Chains<'a> {
    legs: Legs<'a>,
    forwarders: HashSet<ItemId>,
    /// How many functions in a row, from each parameter's, hand its value on
    /// without a use, forwarders not counted.
    depths: HashMap<Hand<'a>, usize>,
}

impl<'a> Chains<'a> {
    /// A finding for each function that starts chains of more than
    /// `pass-through-parameter.functions`, with the longest chain.
    fn findings(mut self, model: &Model, signatures: &HashMap<ItemId, Signature>) -> Vec<Finding> {
        for hand in self.legs.keys().copied().collect::<Vec<_>>() {
            self.depth(hand, &mut HashSet::new());
        }
        // What a function that counts hands on starts no chain of its own.
        let landed: HashSet<Hand<'_>> = (self.legs.iter())
            .filter(|((function, _), _)| !self.forwarders.contains(function))
            .flat_map(|(_, to)| to.iter().map(|&(to, _)| to))
            .collect();
        let mut heads: BTreeMap<ItemId, Vec<(usize, &str)>> = BTreeMap::new();
        for (&hand, &count) in &self.depths {
            let starts = !landed.contains(&hand) && !self.forwarders.contains(&hand.0);
            if starts && count >= Limit::PassThroughFunctions.get() {
                heads.entry(hand.0).or_default().push((count, hand.1));
            }
        }
        let mut findings = Vec::new();
        for (function, mut handed) in heads {
            // The helpers of one module are its own: no other module's interface carries the value.
            let module = |function: &ItemId| model.items[function.index()].owner;
            let crosses = |path: &[ItemId]| path.iter().any(|f| module(f) != module(&path[0]));
            handed.retain(|&(_, name)| crosses(&self.longest((function, name)).0));
            if handed.is_empty() {
                continue;
            }
            handed.sort_by_key(|&(count, name)| (std::cmp::Reverse(count), name));
            let (count, name) = handed[0];
            let (path, also) = self.longest((function, name));
            let names: Vec<String> =
                path.iter().map(|&function| model.qualified(function)).collect();
            let signature = &signatures[&function];
            let parameter = (signature.handed.iter())
                .find(|(parameter, _)| parameter.name == name)
                .map(|(parameter, _)| parameter)
                .expect("a chain starts at a handed parameter");
            let message = format!(
                "`{}` takes `{name}` only to hand it on: {count} functions in a row pass it without a use, to `{}`",
                names[0],
                names[names.len() - 1]
            );
            let mut found =
                finding(Smell::PassThrough, &names[0], signature, parameter, message, also);
            found.notes.push(format!("the path: `{}`", names.join("` → `")));
            if handed.len() > 1 {
                let others: Vec<&str> = handed[1..].iter().map(|&(_, name)| name).collect();
                found.notes.push(format!("it hands on `{}` the same way", others.join("`, `")));
            }
            findings.push(found);
        }
        findings
    }

    /// The functions of the longest chain from `hand`, each once, and the calls between them.
    fn longest(&self, mut hand: Hand<'a>) -> (Vec<ItemId>, Vec<(FileId, u32)>) {
        let (mut path, mut also, mut passed) = (vec![hand.0], Vec::new(), HashSet::from([hand]));
        while let Some(next) = self.legs.get(&hand) {
            let fresh = next.iter().filter(|(to, _)| !passed.contains(to));
            let deepest = fresh.max_by_key(|(to, _)| self.depths.get(to).copied().unwrap_or(0));
            let Some(&(to, site)) = deepest else { break };
            (hand, _) = (to, passed.insert(to));
            path.push(to.0);
            also.push(site);
        }
        (path, also)
    }

    fn depth(&mut self, hand: Hand<'a>, open: &mut HashSet<Hand<'a>>) -> usize {
        if let Some(&known) = self.depths.get(&hand) {
            return known;
        }
        let Some(to) = self.legs.get(&hand).cloned() else { return 0 };
        if !open.insert(hand) {
            // A function that hands it to itself: the chain goes no further.
            return 0;
        }
        let deepest = to.iter().map(|&(next, _)| self.depth(next, open)).max();
        open.remove(&hand);
        let own = usize::from(!self.forwarders.contains(&hand.0));
        let found = own + deepest.unwrap_or(0);
        self.depths.insert(hand, found);
        found
    }
}

/// A parameter of a function, by its name.
type Hand<'a> = (ItemId, &'a str);

/// Each parameter that a function only hands on, to the parameter it is handed to, and where.
type Legs<'a> = HashMap<Hand<'a>, Vec<(Hand<'a>, (FileId, u32))>>;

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
fn handed_on(function: &StmtFunctionDef) -> HashMap<&str, (TextSize, Slot)> {
    let names = function.parameters.iter_non_variadic_params();
    let mut uses = Uses {
        parameters: names.map(|parameter| parameter.parameter.name.as_str()).collect(),
        handed: HashMap::new(),
        used: HashSet::new(),
        nested: 0,
    };
    uses.visit_body(&function.body);
    let Uses { handed, used, .. } = uses;
    (handed.into_iter())
        .filter(|(name, _)| !used.contains(name))
        .filter_map(|(name, mut calls)| (calls.len() == 1).then(|| (name, calls.remove(0))))
        .collect()
}

/// How a function's body uses its parameters: those it hands to a call as
/// they are, with the calls, and those it uses in another way.
struct Uses<'a> {
    parameters: HashSet<&'a str>,
    handed: HashMap<&'a str, Vec<(TextSize, Slot)>>,
    used: HashSet<&'a str>,
    /// How deep in nested functions and classes the walk is: what they hand
    /// on, they use.
    nested: usize,
}

impl<'a> Uses<'a> {
    /// The parameter that `expr` is, as it is.
    fn parameter(&self, expr: &'a Expr) -> Option<&'a str> {
        let name = expr.as_name_expr()?.id.as_str();
        self.parameters.contains(name).then_some(name)
    }

    fn hand(&mut self, call: &ExprCall, name: &'a str, slot: Slot) {
        self.handed.entry(name).or_default().push((call.start(), slot));
    }
}

impl<'a> SourceOrderVisitor<'a> for Uses<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        let nested = matches!(stmt, Stmt::FunctionDef(_) | Stmt::ClassDef(_));
        self.nested += usize::from(nested);
        source_order::walk_stmt(self, stmt);
        self.nested -= usize::from(nested);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(name) if self.parameters.contains(name.id.as_str()) => {
                self.used.insert(name.id.as_str());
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

/// How many `return`s the body of `function` has, if it has one or more,
/// none of them may give `None`, and the body cannot run off its end. A
/// generator's result is no value.
fn never_none(function: &StmtFunctionDef, resolver: &Resolver<'_, '_>) -> Option<usize> {
    let mut returns = Returns { values: Vec::new(), generator: false };
    returns.visit_body(&function.body);
    let count = returns.values.len();
    let none = |value: Option<&Expr>| value.is_none_or(|value| resolver.may_be_none(value));
    let gives = !returns.generator && ends(&function.body) && !returns.values.into_iter().any(none);
    (gives && count > 0).then_some(count)
}

/// Whether `body` cannot run off its end: it ends in a `return` or a
/// `raise`, or in an `if`, `with` or `try` whose every way out does.
fn ends(body: &[Stmt]) -> bool {
    match body.last() {
        Some(Stmt::Return(_) | Stmt::Raise(_)) => true,
        Some(Stmt::If(branch)) => {
            ends(&branch.body)
                && branch.elif_else_clauses.last().is_some_and(|last| last.test.is_none())
                && branch.elif_else_clauses.iter().all(|clause| ends(&clause.body))
        }
        Some(Stmt::With(with)) => ends(&with.body),
        Some(Stmt::Try(attempt)) => {
            (ends(&attempt.body) || ends(&attempt.orelse))
                && attempt.handlers.iter().all(|handler| match handler {
                    ruff_python_ast::ExceptHandler::ExceptHandler(handler) => ends(&handler.body),
                })
        }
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
        if !cleanup {
            return false;
        }
        let mut assigns = Assigns { name, found: false };
        assigns.visit_body(&attempt.body);
        assigns.found
    })
}

/// Whether code assigns `name`.
struct Assigns<'n> {
    name: &'n str,
    found: bool,
}

impl<'a> SourceOrderVisitor<'a> for Assigns<'_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(bound) = expr
            && bound.ctx == ExprContext::Store
            && bound.id.as_str() == self.name
        {
            self.found = true;
        }
        source_order::walk_expr(self, expr);
    }
}

/// The values of a body's `return`s, and whether it yields, not counting the
/// functions and classes written in it.
struct Returns<'a> {
    values: Vec<Option<&'a Expr>>,
    generator: bool,
}

impl<'a> SourceOrderVisitor<'a> for Returns<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
            Stmt::Return(found) => {
                self.values.push(found.value.as_deref());
                source_order::walk_stmt(self, stmt);
            }
            _ => source_order::walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Lambda(_) => {}
            Expr::Yield(_) | Expr::YieldFrom(_) => self.generator = true,
            _ => source_order::walk_expr(self, expr),
        }
    }
}

/// Whether a parameter lets in `None`: its default is `None`, or its annotation names it.
fn accepts_none(parameter: &ParameterWithDefault) -> bool {
    parameter.default.as_deref().is_some_and(Expr::is_none_literal_expr)
        || parameter.parameter.annotation.as_deref().is_some_and(names_none)
}

/// `X | None`, `Optional[X]`, `Union[X, None]`, `Annotated[X | None, ...]`, and the same in a string.
fn names_none(annotation: &Expr) -> bool {
    match annotation {
        Expr::NoneLiteral(_) => true,
        Expr::BinOp(union) => names_none(&union.left) || names_none(&union.right),
        Expr::Subscript(subscript) => {
            let arguments = match &*subscript.slice {
                Expr::Tuple(tuple) => &tuple.elts[..],
                slice => std::slice::from_ref(slice),
            };
            match last_name(&subscript.value) {
                Some("Optional") => true,
                Some("Union") => arguments.iter().any(names_none),
                Some("Annotated") => arguments.first().is_some_and(names_none),
                _ => false,
            }
        }
        Expr::StringLiteral(string) => {
            let text = string.value.to_str();
            text.contains("None") || text.contains("Optional[")
        }
        _ => false,
    }
}
