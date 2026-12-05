//! What the methods of a class do with the attributes of its instance.
//!
//! `temporal-interface`: a class that makes its callers call its methods in
//! an order. `__init__` sets an attribute to `None`, and a public method sets
//! it. Another public method raises, or asserts, while it is `None`: callers
//! must call the setter first. Or it raises once it is set: callers must call
//! it before the setter. A method that `__init__` calls runs at once, and a
//! method that calls the setter itself sets the attribute when it needs it:
//! neither makes an order. What private and dunder methods, such as
//! `__enter__`, do is the class's own order.
//!
//! An attribute that a method sets back to `None` is a phase: a method that
//! fails once it is set works again after the reset, so it makes no order.
//! Overrides of a base class's methods are hooks, which the base's caller
//! calls in its own order: a hook that fails until another hook sets an
//! attribute makes no order for the class's callers.
//!
//! `wide-class`: a class whose `__init__` sets up more attributes than three
//! times what a reader holds in mind. Each method may read or change any of
//! them, so a reader keeps all of them in mind to follow one method. The
//! finding says how to group them. Attributes that some methods use, and
//! that no other method uses with the rest, can be a class of their own; a
//! method that uses more than a reader holds in mind joins no group. What
//! `__init__` copies from its parameters can come as one settings object. An
//! attribute that only `__init__` sets, to a function, is a method: a lambda,
//! a method of the class, or a `cache`, `lru_cache` or `partial` of a
//! function.

use std::collections::{BTreeMap, HashSet};

use ruff_python_ast::visitor::source_order::{self, SourceOrderVisitor};
use ruff_python_ast::{CmpOp, Expr, Stmt, StmtClassDef, UnaryOp};
use ruff_text_size::{Ranged, TextSize};

use crate::limits::Limit;
use crate::model::from_python::definitions::{last_name, receiver, statements};
use crate::model::from_python::{Origin, Source};
use crate::model::{Finding, NodeId, Smell};

/// A finding for each order that a class in `body` makes its callers keep,
/// and for each class that sets up more attributes than a reader can follow.
/// `overriding` holds the methods that override a base's, by module and name.
pub(super) fn find(
    body: &[Stmt],
    source: &Source,
    origin: &Origin,
    overriding: &HashSet<(NodeId, String)>,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    for class in statements(body).into_iter().filter_map(Stmt::as_class_def_stmt) {
        let name = format!("{}.{}", origin.name, class.name);
        let methods = Methods::of(class);
        findings.extend(wide(class, &methods, source, origin));
        let hook =
            |method: &str| overriding.contains(&(origin.node, format!("{}.{method}", class.name)));
        for ((setters, set), order) in methods.orders(hook) {
            let mut needs = order.needs;
            needs.sort_by_key(|need| need.1);
            let mut needing: Vec<&str> = needs.iter().map(|need| need.0).collect();
            needing.dedup();
            let setter = quoted(&setters).join(" or ");
            let attributes = quoted(&order.attributes).join(", ");
            let needed = quoted(&needing).join(", ");
            let (first, message) = if set {
                let fails = if needing.len() == 1 { "fails" } else { "fail" };
                let message = format!(
                    "`{name}` makes its callers call {setter} first: {needed} {fails} until it sets {attributes}"
                );
                (setters, message)
            } else {
                let it = if needing.len() == 1 { "it fails" } else { "they fail" };
                let message = format!(
                    "`{name}` makes its callers call {needed} before {setter}: {it} once {setter} sets {attributes}"
                );
                (needing, message)
            };
            let (_, first_at, last) = needs[0];
            let start = source.line(first_at);
            let quote = (start, source.quote(start, source.line(last)));
            let sets = order.sets.iter().map(|&at| (source.line(at), String::new()));
            let others = needs[1..].iter().map(|need| (source.line(need.1), String::new()));
            let places = std::iter::once(quote).chain(sets).chain(others);
            // The methods to call first.
            let key = format!(".{}.{}", class.name, first.join(","));
            findings.push(origin.finding(Smell::TemporalInterface, &key, message, places));
        }
    }
    findings
}

/// Attributes that public methods set, and the public methods that fail
/// until they are set, or once they are.
#[derive(Default)]
struct Order<'a> {
    attributes: Vec<&'a str>,
    /// Where the setters set them.
    sets: Vec<TextSize>,
    /// Each method that fails, from where to where.
    needs: Vec<(&'a str, TextSize, TextSize)>,
}

/// What the methods of a class do with the attributes of its instance.
#[derive(Default)]
struct Methods<'a> {
    /// The method being read, and its first parameter: `self`.
    reading: (&'a str, &'a str),
    /// Each attribute that a method sets: the method, the attribute, where,
    /// and whether to `None`.
    sets: Vec<(&'a str, &'a str, TextSize, bool)>,
    /// Each attribute that a method fails without: the method, the attribute,
    /// whether it fails while it is `None` (else once it is set), and from
    /// where to where.
    needs: Vec<(&'a str, &'a str, bool, TextSize, TextSize)>,
    /// Each method that a method calls on its instance, in a statement of
    /// its own: the caller and the callee.
    calls: Vec<(&'a str, &'a str)>,
    /// Each attribute that a method names: the method and the attribute.
    uses: Vec<(&'a str, &'a str)>,
    /// The parameters of the method being read.
    parameters: Vec<&'a str>,
    /// The attributes that `__init__` sets to one of its parameters as it is.
    copies: Vec<&'a str>,
    /// The methods that the class defines.
    defined: Vec<&'a str>,
    /// Where a method sets an attribute to a function.
    functions: HashSet<TextSize>,
}

impl<'a> Methods<'a> {
    /// What the methods of `class` do, but its static and class methods.
    fn of(class: &'a StmtClassDef) -> Methods<'a> {
        let mut methods = Methods::default();
        let defined = || class.body.iter().filter_map(Stmt::as_function_def_stmt);
        methods.defined = defined().map(|method| method.name.as_str()).collect();
        for method in defined() {
            let class_method = method
                .decorator_list
                .iter()
                .any(|d| last_name(&d.expression) == Some("classmethod"));
            if let Some(receiver) = receiver(method)
                && !class_method
            {
                methods.reading = (method.name.as_str(), receiver.name.as_str());
                let all = method.parameters.iter_non_variadic_params();
                methods.parameters = all.map(|p| p.parameter.name.as_str()).collect();
                methods.visit_body(&method.body);
            }
        }
        methods
    }

    /// The orders that the class makes its callers keep, by the public
    /// methods that set the attributes, and whether the others fail until
    /// they are set. `hook` says whether a method overrides a base's.
    fn orders(&self, hook: impl Fn(&str) -> bool) -> BTreeMap<(Vec<&'a str>, bool), Order<'a>> {
        let called = |caller: &str, callee: &str| self.calls.contains(&(caller, callee));
        let public = |name: &str| !name.starts_with('_') && !called("__init__", name);
        let late: HashSet<&str> = (self.sets.iter())
            .filter(|&&(method, _, _, none)| method == "__init__" && none)
            .map(|set| set.1)
            .collect();
        let phases: HashSet<&str> = (self.sets.iter())
            .filter(|&&(method, _, _, none)| !self.sets_up(method) && none)
            .map(|set| set.1)
            .collect();
        let mut setters: BTreeMap<&str, (Vec<&str>, Vec<TextSize>)> = BTreeMap::new();
        for &(method, attribute, at, none) in &self.sets {
            if public(method) && !none && late.contains(attribute) {
                let (by, sets) = setters.entry(attribute).or_default();
                by.push(method);
                sets.push(at);
            }
        }
        let mut orders: BTreeMap<(Vec<&str>, bool), Order> = BTreeMap::new();
        for (attribute, (mut by, sets)) in setters {
            by.dedup();
            let hooks = by.iter().all(|setter| hook(setter));
            let other = |method: &str| {
                public(method)
                    && !by.contains(&method)
                    && !by.iter().any(|setter| called(method, setter))
                    && (!hooks || !hook(method))
            };
            // Once a phase is set, a method that fails then works again after the reset.
            let ways = if phases.contains(attribute) { &[true][..] } else { &[true, false] };
            for &set in ways {
                let needs: Vec<(&str, TextSize, TextSize)> = (self.needs.iter())
                    .filter(|need| (need.1, need.2) == (attribute, set) && other(need.0))
                    .map(|&(method, _, _, first, last)| (method, first, last))
                    .collect();
                if !needs.is_empty() {
                    let order = orders.entry((by.clone(), set)).or_default();
                    order.attributes.push(attribute);
                    order.sets.extend(&sets);
                    order.needs.extend(needs);
                }
            }
        }
        orders
    }

    /// The attributes that `__init__` sets up, with the methods it calls, in
    /// the order it sets them: not those that only it sets, to a function.
    fn setup(&self) -> Vec<&'a str> {
        let method = |attribute: &str| {
            (self.sets.iter().filter(|set| set.1 == attribute))
                .all(|&(by, _, at, _)| self.sets_up(by) && self.functions.contains(&at))
        };
        let mut state = Vec::new();
        for &(by, attribute, _, _) in &self.sets {
            if self.sets_up(by) && !state.contains(&attribute) && !method(attribute) {
                state.push(attribute);
            }
        }
        state
    }

    /// Whether `method` sets the state up: `__init__`, or a method it calls.
    fn sets_up(&self, method: &str) -> bool {
        method == "__init__" || self.calls.contains(&("__init__", method))
    }

    /// How to group `state`, which `__init__` sets up: a note for each group
    /// that only some methods use, and that no method uses with the rest, but
    /// the largest; and one for what copies parameters of `__init__`. Methods
    /// that set the state up, and those that use more than a reader holds in
    /// mind, join no group.
    fn proposals(&self, state: &[&'a str]) -> Vec<String> {
        let mut by_method: BTreeMap<&str, HashSet<&str>> = BTreeMap::new();
        for &(method, attribute) in &self.uses {
            if !self.sets_up(method) && state.contains(&attribute) {
                by_method.entry(method).or_default().insert(attribute);
            }
        }
        // Each group: its attributes, and the methods that use them.
        let mut groups: Vec<(Vec<&str>, Vec<&str>)> = Vec::new();
        for (method, attributes) in by_method {
            if attributes.len() > Limit::HeldInMind.get() {
                continue;
            }
            let (joined, apart): (Vec<_>, Vec<_>) = (groups.into_iter())
                .partition(|(held, _)| held.iter().any(|one| attributes.contains(one)));
            let mut group: (Vec<&str>, _) = (attributes.into_iter().collect(), vec![method]);
            for (held, by) in joined {
                group.0.extend(held);
                group.1.extend(by);
            }
            groups = apart;
            groups.push(group);
        }
        let order = |attribute: &&str| state.iter().position(|one| one == attribute);
        for (attributes, methods) in &mut groups {
            attributes.sort_by_key(order);
            attributes.dedup();
            methods.sort_unstable();
        }
        groups.retain(|(attributes, _)| attributes.len() > 1);
        groups.sort_by_key(|(attributes, _)| {
            (std::cmp::Reverse(attributes.len()), order(&attributes[0]))
        });
        let mut notes: Vec<String> = (groups.iter().skip(1).take(Limit::HeldInMind.get() - 1))
            .map(|(attributes, methods)| {
                let uses = if methods.len() == 1 { "uses" } else { "use" };
                format!(
                    "{} go together: {} {uses} them and no other attribute",
                    some(attributes),
                    some(methods)
                )
            })
            .collect();
        if self.copies.len() >= Limit::HeldInMind.get() {
            notes.push(format!(
                "{} copy parameters of `__init__`: they can come as one settings object, such as a frozen dataclass",
                some(&self.copies)
            ));
        }
        notes
    }

    /// Notes that the method being read sets `target` to `value`.
    fn assign(&mut self, target: &'a Expr, value: &Expr) {
        self.set(target, value.is_none_literal_expr());
        if function(value, self.reading.1, &self.defined) {
            self.functions.insert(target.start());
        }
        let copied =
            matches!(value, Expr::Name(name) if self.parameters.contains(&name.id.as_str()));
        if let Some(attribute) = attribute(target, self.reading.1)
            && copied
            && self.reading.0 == "__init__"
            && !self.copies.contains(&attribute)
        {
            self.copies.push(attribute);
        }
    }

    /// Notes that the method being read fails, from `first` to `last`, while
    /// `test` is `failing`.
    fn fails(&mut self, test: &'a Expr, failing: bool, (first, last): (TextSize, TextSize)) {
        for set in [true, false] {
            for attribute in tested(test, self.reading.1, set == failing) {
                self.needs.push((self.reading.0, attribute, set, first, last));
            }
        }
    }

    /// Notes that the method being read sets `target`, to `None` when `none`.
    fn set(&mut self, target: &'a Expr, none: bool) {
        if let Expr::Tuple(targets) = target {
            for target in &targets.elts {
                self.set(target, false);
            }
        } else if let Some(attribute) = attribute(target, self.reading.1) {
            self.sets.push((self.reading.0, attribute, target.start(), none));
        }
    }
}

impl<'a> SourceOrderVisitor<'a> for Methods<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Assign(assign) => {
                for target in &assign.targets {
                    self.assign(target, &assign.value);
                }
            }
            Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    self.assign(&assign.target, value);
                }
            }
            // An `assert` fails while its test is false, an `if` that raises while it is true.
            Stmt::Assert(assert) => self.fails(&assert.test, false, (assert.start(), assert.end())),
            Stmt::If(check) => {
                if let Some(raise) = check.body.iter().find(|stmt| stmt.is_raise_stmt()) {
                    self.fails(&check.test, true, (check.start(), raise.end()));
                }
            }
            Stmt::Expr(statement) => {
                if let Expr::Call(call) = &*statement.value
                    && let Some(method) = attribute(&call.func, self.reading.1)
                {
                    self.calls.push((self.reading.0, method));
                }
            }
            _ => {}
        }
        source_order::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Some(attribute) = attribute(expr, self.reading.1) {
            self.uses.push((self.reading.0, attribute));
        }
        source_order::walk_expr(self, expr);
    }
}

/// A finding for `class` if `__init__`, with the methods it calls, sets up
/// more attributes than the limit of a class.
fn wide(
    class: &StmtClassDef,
    methods: &Methods,
    source: &Source,
    origin: &Origin,
) -> Option<Finding> {
    let mut defined = class.body.iter().filter_map(Stmt::as_function_def_stmt);
    let init = defined.find(|method| method.name.as_str() == "__init__")?;
    let state = methods.setup();
    if state.len() <= Limit::ClassAttributes.get() {
        return None;
    }
    let message = format!(
        "`{}.{}.__init__` sets {} attributes: a reader cannot keep that many in mind",
        origin.name,
        class.name,
        state.len()
    );
    let at = source.line(init.name.start());
    let mut finding = origin.finding(
        Smell::WideClass,
        &format!(".{}", class.name),
        message,
        [(at, source.quote(at, at))],
    );
    finding.notes = methods.proposals(&state);
    Some(finding)
}

/// `names`, quoted, up to what a reader holds in mind.
fn some(names: &[&str]) -> String {
    let shown = quoted(&names[..names.len().min(Limit::HeldInMind.get())]).join(", ");
    match names.len().saturating_sub(Limit::HeldInMind.get()) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// The attributes of `receiver` that `test` is true for while they are
/// `None`, when `none`; else those it is false for.
fn tested<'a>(test: &'a Expr, receiver: &str, none: bool) -> Vec<&'a str> {
    match test {
        Expr::BoolOp(test) => {
            test.values.iter().flat_map(|value| tested(value, receiver, none)).collect()
        }
        Expr::UnaryOp(test) if test.op == UnaryOp::Not => tested(&test.operand, receiver, !none),
        Expr::Compare(compare)
            if *compare.ops == [if none { CmpOp::Is } else { CmpOp::IsNot }]
                && compare.second_operand().is_none_literal_expr() =>
        {
            attribute(compare.first_operand(), receiver).into_iter().collect()
        }
        _ => Vec::new(),
    }
}

/// Whether `value` is a function: a lambda, one of `defined` on `receiver`,
/// or a `cache`, `lru_cache` or `partial` of a function.
fn function(value: &Expr, receiver: &str, defined: &[&str]) -> bool {
    let wraps = |func: &Expr| matches!(last_name(func), Some("cache" | "lru_cache" | "partial"));
    match value {
        Expr::Lambda(_) => true,
        // `lru_cache(maxsize=None)(f)` too.
        Expr::Call(call) => {
            wraps(&call.func) || matches!(&*call.func, Expr::Call(inner) if wraps(&inner.func))
        }
        _ => attribute(value, receiver).is_some_and(|name| defined.contains(&name)),
    }
}

/// The name of the attribute of `receiver` that `expr` is: `self.name`.
fn attribute<'a>(expr: &'a Expr, receiver: &str) -> Option<&'a str> {
    let Expr::Attribute(attribute) = expr else { return None };
    let on = matches!(&*attribute.value, Expr::Name(name) if name.id.as_str() == receiver);
    on.then(|| attribute.attr.as_str())
}

fn quoted(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| format!("`{name}`")).collect()
}
