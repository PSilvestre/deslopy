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

use std::collections::{BTreeMap, HashMap, HashSet};

use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor};
use ruff_python_ast::{
    AnyNodeRef, Comprehension, Expr, ExprCall, ParameterWithDefault, Stmt, StmtFunctionDef, UnaryOp,
};
use ruff_text_size::Ranged;

use super::definitions::{called, last_name};
use super::inherit::{bare, below, nearest, reached};
use super::interfaces::Class;
use super::resolve::Resolver;
use crate::model::{FileId, Finding, ItemId, ItemKind, Model, NodeId, Smell};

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
        self.signatures.insert(item, Signature { file, module, optional, flags });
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
        findings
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
        let mut findings = Vec::new();
        for (&function, signature) in &self.signatures {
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
            let Some(seen) = calls.get(&function) else { continue };
            let exported = self.exported.contains(&function)
                || item.parent.is_some_and(|class| self.exported.contains(&class));
            if escaped.contains(&function) || stands_in || exported {
                continue;
            }
            let qualified = format!("{}.{}", model.tree.display(signature.module), item.name);
            for (flag, default) in &signature.flags {
                findings.extend(literal_flag(&qualified, signature, (flag, *default), seen));
            }
            for optional in &signature.optional {
                findings.extend(over_validation(&qualified, signature, optional, seen));
            }
        }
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
