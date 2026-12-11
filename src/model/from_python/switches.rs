//! `repeated-switch`: several functions that switch on the same kinds, so a
//! new kind must be added to each. A switch tests one value against three or
//! more classes of the project, with `isinstance` or `case C()`; against two
//! or more members of one enum of the project; or against two or more
//! strings, with `==`, `is`, `in` or `case`. It takes two tests or more: one
//! test of several kinds is a filter, and so are tests that `and` or `or`
//! join. A test with `!=`, `is not` or `not in` does not count: it holds each
//! kind that it does not name, a new kind too.
//!
//! A switch over an enum tests half of its members or more: a test of one or
//! two members of many is a filter, which a new member does not change.
//!
//! Switches over classes go together by the nearest class that the classes
//! all inherit from, with the switches below it. Switches over members go
//! together by their enum, and switches over strings when they share two
//! strings. A group of switches over strings tests one attribute of the
//! project at most: a switch on another value, as a local variable, joins the
//! group of the attribute with which it shares the most strings. The switches must be
//! apart: the methods of one class are one place, and so are the functions
//! of the module that defines the kinds. A method of the enum is the enum's
//! own. A switch that ends in `assert_never` is exhaustive: a type checker
//! finds each switch that a new kind misses. A run on a scope counts the
//! switches in it, over kinds defined in it.
//!
//! A switch with a default is partial on purpose: a new kind gets the default,
//! and needs no arm. The default is an `else` or a last `case _`, or, when each
//! arm leaves, the code after the switch. A default that raises is none: each
//! kind that the switch takes needs an arm. A switch is partial when one of
//! its branches gives a value and none raises. A switch branches: a test
//! outside an `if`, a `match` or a conditional expression, as
//! `any(isinstance(x, A) for x in xs)`, is a filter. `not isinstance(x, A)` is
//! a guard.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use ruff_python_ast::comparable::ComparableExpr;
use ruff_python_ast::{CmpOp, Expr, ExprIf, Pattern, Stmt, StmtMatch};
use ruff_text_size::{Ranged, TextSize};

use super::definitions::{last_name, shape};
use super::inherit::{Bases, bare, below, reached};
use super::resolve::Resolver;
use crate::limits::Limit;
use crate::model::{FileId, Finding, ItemId, ItemKind, Model, NodeId, Smell};

/// What the references pass sees of tests of a value against kinds.
#[derive(Default)]
pub(super) struct Switches {
    tests: Vec<Test>,
    /// The values, by function, that `assert_never` takes.
    exhaustive: HashSet<(ItemId, u64)>,
    /// The arms of `if` chains, `match`es and conditional expressions, by function, each with
    /// the default of its branch.
    defaults: HashMap<(ItemId, TextSize), Fallback>,
}

/// A test, in a function, of a value against one kind.
struct Test {
    function: ItemId,
    /// The value tested, by the shape of its expression.
    subject: u64,
    /// The attribute of the project that the value is, if it is one.
    field: Option<ItemId>,
    /// Where the test starts: tests of several kinds at once share it.
    arm: TextSize,
    kind: Kind,
    module: NodeId,
    at: (FileId, u32),
    quote: String,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Class(ItemId),
    /// A member of an enum.
    Member(ItemId),
    Text(String),
}

/// What a branch does with a kind that none of its arms names.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Fallback {
    /// It gives a value: an `else`, a last `case _`, or the code after arms that each leave.
    Value,
    /// It raises: each kind needs an arm.
    Raises,
    /// It goes on past the branch: the arm of a kind may be further on.
    Neither,
}

/// The tests of a value in one function.
struct Switch<'a> {
    function: ItemId,
    first: &'a Test,
    kinds: BTreeSet<&'a Kind>,
}

/// Where a switch is, for how many places a new kind changes.
#[derive(PartialEq, Eq, Hash)]
enum Place {
    /// The module that defines the kinds.
    Home,
    /// The methods of a class.
    Class(ItemId),
    Function(ItemId),
}

impl Switches {
    /// Notes the kinds that `expr` in `function` tests a value against: an
    /// `isinstance` call, or a comparison; or the value that `assert_never`
    /// takes. The condition that holds `expr` starts at `arm`.
    pub(super) fn test(
        &mut self,
        (expr, arm): (&Expr, TextSize),
        function: Option<ItemId>,
        (file, module): (FileId, NodeId),
        resolver: &Resolver<'_, '_>,
    ) {
        let Some(function) = function else { return };
        let (subject, kinds) = match expr {
            Expr::Call(call) => match (&*call.func, &call.arguments.args[..]) {
                (func, [subject]) if last_name(func) == Some("assert_never") => {
                    self.exhaustive.insert((function, shape(ComparableExpr::from(subject))));
                    return;
                }
                (Expr::Name(name), [subject, classes]) if name.id.as_str() == "isinstance" => {
                    let classes = match classes {
                        Expr::Tuple(tuple) => &tuple.elts[..],
                        one => std::slice::from_ref(one),
                    };
                    let kinds = classes.iter().filter_map(|class| resolver.class_of(class));
                    (subject, kinds.map(Kind::Class).collect())
                }
                _ => return,
            },
            Expr::Compare(compare) => {
                let ([op], value) = (&*compare.ops, compare.second_operand()) else { return };
                let values = match (op, value) {
                    (CmpOp::In, Expr::Tuple(tuple)) => tuple.elts.iter().collect(),
                    (CmpOp::In, Expr::Set(set)) => set.elts.iter().collect(),
                    (CmpOp::In, Expr::List(list)) => list.elts.iter().collect(),
                    (CmpOp::Eq | CmpOp::Is, value) => vec![value],
                    _ => return,
                };
                let kinds = values.into_iter().filter_map(|value| constant(value, resolver));
                (compare.first_operand(), kinds.collect())
            }
            _ => return,
        };
        self.note(function, (subject, arm), kinds, (file, module), (resolver, expr));
    }

    /// Notes the kinds that the cases of `stmt` in `function` test its subject against.
    pub(super) fn matched(
        &mut self,
        stmt: &StmtMatch,
        function: Option<ItemId>,
        place: (FileId, NodeId),
        resolver: &Resolver<'_, '_>,
    ) {
        let Some(function) = function else { return };
        for case in &stmt.cases {
            let mut kinds = Vec::new();
            cased(&case.pattern, resolver, &mut kinds);
            let arm = case.pattern.start();
            self.note(function, (&stmt.subject, arm), kinds, place, (resolver, &case.pattern));
        }
    }

    /// Notes the arms of `stmt`, an `if` chain or a `match` that `rest` follows, in `function`,
    /// if it has a default.
    pub(super) fn branched(&mut self, stmt: &Stmt, rest: &[Stmt], function: Option<ItemId>) {
        let Some(function) = function else { return };
        let (arms, other): (Vec<(TextSize, &[Stmt])>, _) = match stmt {
            Stmt::If(chain) => {
                let mut arms = vec![(chain.test.start(), &chain.body[..])];
                let mut other = None;
                for clause in &chain.elif_else_clauses {
                    match &clause.test {
                        Some(test) => arms.push((test.start(), &clause.body)),
                        None => other = Some(&clause.body[..]),
                    }
                }
                (arms, other)
            }
            Stmt::Match(switch) => {
                let (cases, other) = match switch.cases.split_last() {
                    Some((last, cases))
                        if last.guard.is_none() && last.pattern.is_irrefutable() =>
                    {
                        (cases, Some(&last.body[..]))
                    }
                    _ => (&switch.cases[..], None),
                };
                (cases.iter().map(|case| (case.pattern.start(), &case.body[..])).collect(), other)
            }
            _ => return,
        };
        let default = |last: Option<&Stmt>| {
            if last.is_some_and(Stmt::is_raise_stmt) { Fallback::Raises } else { Fallback::Value }
        };
        let default = match other {
            Some(other) => default(other.last()),
            // The code after the switch is its default, past the tests that leave too.
            None if arms.iter().all(|(_, body)| leaves(body)) => {
                default(rest.iter().find(|stmt| !continues(stmt)))
            }
            None => Fallback::Neither,
        };
        self.defaults.extend(arms.iter().map(|&(arm, _)| ((function, arm), default)));
    }

    /// Notes the arm of `choice`, which has a default, in `function`.
    pub(super) fn chosen(&mut self, choice: &ExprIf, function: Option<ItemId>) {
        let arm = function.map(|function| ((function, choice.test.start()), Fallback::Value));
        self.defaults.extend(arm);
    }

    fn note(
        &mut self,
        function: ItemId,
        (subject, arm): (&Expr, TextSize),
        kinds: Vec<Kind>,
        (file, module): (FileId, NodeId),
        (resolver, at): (&Resolver<'_, '_>, impl Ranged + Copy),
    ) {
        if kinds.is_empty() {
            return;
        }
        let field = match &resolver.items(subject)[..] {
            [field] => Some(*field),
            _ => None,
        };
        let subject = shape(ComparableExpr::from(subject));
        let (at, quote) = ((file, resolver.line(at)), resolver.quote(at));
        for kind in kinds {
            let quote = quote.clone();
            self.tests.push(Test { function, subject, field, arm, kind, module, at, quote });
        }
    }

    /// A finding for each group of switches over the same kinds in two
    /// functions or more.
    pub(super) fn settle(self, model: &Model) -> Vec<Finding> {
        let mut tested: BTreeMap<(ItemId, u64), Vec<&Test>> = BTreeMap::new();
        for test in self.tests.iter().filter(|test| model.in_scope(test.module)) {
            tested.entry((test.function, test.subject)).or_default().push(test);
        }
        // A test outside a branch, as `any(isinstance(x, A) for x in xs)`, is a filter.
        tested.retain(|switch, tests| {
            let arms = tests.iter().filter_map(|test| self.defaults.get(&(switch.0, test.arm)));
            let defaults: HashSet<Fallback> = arms.copied().collect();
            let partial =
                defaults.contains(&Fallback::Value) && !defaults.contains(&Fallback::Raises);
            !self.exhaustive.contains(switch) && !defaults.is_empty() && !partial
        });
        let mut families: BTreeMap<ItemId, Vec<Switch>> = BTreeMap::new();
        let mut enums: BTreeMap<ItemId, Vec<Switch>> = BTreeMap::new();
        let mut strings = Vec::new();
        for ((function, _), tests) in tested {
            let of = |wanted: fn(&Kind) -> bool| -> Vec<&Test> {
                tests.iter().copied().filter(|test| wanted(&test.kind)).collect()
            };
            if let Some(switch) = switch(
                function,
                &of(|kind| matches!(kind, Kind::Class(_))),
                Limit::SwitchClasses.get(),
            ) && let Some(family) = family(&model.bases, &switch.kinds)
            {
                families.entry(family).or_default().push(switch);
            }
            let own = model.items[function.index()].parent;
            for (enumeration, members) in by_enum(&tests, model) {
                if own != Some(enumeration) {
                    let all = self::members(enumeration, model).len();
                    let covered = (all * Limit::SwitchCoverage.get()).div_ceil(100);
                    let values = Limit::SwitchValues.get().max(covered);
                    enums
                        .entry(enumeration)
                        .or_default()
                        .extend(switch(function, &members, values));
                }
            }
            let texts = of(|kind| matches!(kind, Kind::Text(_)));
            strings.extend(switch(function, &texts, Limit::SwitchValues.get()));
        }
        let below = below(&model.bases);
        let owner = |item: ItemId| Some(model.items[item.index()].owner);
        let families = topmost(families, &model.bases).into_iter().map(|(family, group)| {
            let kinds = subclasses(family, model, &below);
            (Smell::TypeSwitch, model.qualified(family), kinds, owner(family), group)
        });
        let enums = enums.into_iter().map(|(enumeration, group)| {
            let kinds = members(enumeration, model);
            (Smell::MemberSwitch, model.qualified(enumeration), kinds, owner(enumeration), group)
        });
        let strings = shared(strings).into_iter().map(|(field, group)| {
            let kinds = texts(&group);
            let home = field.and_then(owner);
            (Smell::StringSwitch, kinds.join(", "), kinds, home, group)
        });
        (families.chain(enums).chain(strings))
            .filter(|(.., home, _)| home.is_none_or(|home| model.in_scope(home)))
            .filter_map(|(smell, name, kinds, home, group)| {
                finding(smell, &name, kinds, (home, model), group)
            })
            .collect()
    }
}

/// The tests among `tests` of the members of each enum, by the enum.
fn by_enum<'a>(tests: &[&'a Test], model: &Model) -> BTreeMap<ItemId, Vec<&'a Test>> {
    let mut members: BTreeMap<ItemId, Vec<&Test>> = BTreeMap::new();
    for &test in tests {
        if let Kind::Member(member) = test.kind
            && let Some(enumeration) = model.items[member.index()].parent
        {
            members.entry(enumeration).or_default().push(test);
        }
    }
    members
}

/// The switches by family, each with those of the families below it.
fn topmost<'a>(
    families: BTreeMap<ItemId, Vec<Switch<'a>>>,
    bases: &Bases,
) -> BTreeMap<ItemId, Vec<Switch<'a>>> {
    let present: Vec<ItemId> = families.keys().copied().collect();
    let mut merged: BTreeMap<ItemId, Vec<Switch>> = BTreeMap::new();
    for (family, switches) in families {
        let top = (reached(bases, family).into_iter())
            .filter(|base| present.contains(base))
            .find(|&base| !reached(bases, base).iter().any(|up| present.contains(up)));
        merged.entry(top.unwrap_or(family)).or_default().extend(switches);
    }
    merged
}

/// The strings that `group` switches on, as code writes them: `"fast"`.
fn texts(group: &[Switch<'_>]) -> Vec<String> {
    let texts: BTreeSet<&str> = (group.iter())
        .flat_map(|switch| &switch.kinds)
        .filter_map(|kind| if let Kind::Text(text) = kind { Some(&**text) } else { None })
        .collect();
    texts.into_iter().map(|text| format!("\"{text}\"")).collect()
}

/// The kinds of `family`, as code writes them: it and the classes below it.
fn subclasses(family: ItemId, model: &Model, below: &Bases) -> Vec<String> {
    let classes = reached(below, family).into_iter().chain([family]);
    classes.map(|class| bare(&model.items[class.index()].name).to_owned()).collect()
}

/// The members of `enumeration`, as code writes them: `HolderKind.CODING`.
fn members(enumeration: ItemId, model: &Model) -> Vec<String> {
    let name = bare(&model.items[enumeration.index()].name);
    let members = (model.items.iter())
        .filter(|member| member.parent == Some(enumeration) && member.kind == ItemKind::Field);
    members.map(|member| format!("{name}.{}", bare(&member.name))).collect()
}

/// The kind a value that a test compares with is: a member of an enum of the
/// project, written `Kind.NAME`, or a string.
fn constant(value: &Expr, resolver: &Resolver<'_, '_>) -> Option<Kind> {
    match value {
        Expr::StringLiteral(string) => Some(Kind::Text(string.value.to_str().to_owned())),
        Expr::Attribute(_) => resolver.member_of(value).map(Kind::Member),
        _ => None,
    }
}

/// Adds to `kinds` what `pattern` tests against.
fn cased(pattern: &Pattern, resolver: &Resolver<'_, '_>, kinds: &mut Vec<Kind>) {
    match pattern {
        Pattern::MatchValue(value) => kinds.extend(constant(&value.value, resolver)),
        Pattern::MatchClass(class) => {
            kinds.extend(resolver.class_of(&class.cls).map(Kind::Class));
        }
        Pattern::MatchOr(any) => any.patterns.iter().for_each(|one| cased(one, resolver, kinds)),
        Pattern::MatchAs(named) => {
            if let Some(pattern) = &named.pattern {
                cased(pattern, resolver, kinds);
            }
        }
        _ => {}
    }
}

/// The switch that `tests` in `function` make, if they test `least` kinds or
/// more, in two tests or more.
fn switch<'a>(function: ItemId, tests: &[&'a Test], least: usize) -> Option<Switch<'a>> {
    let kinds: BTreeSet<&Kind> = tests.iter().map(|test| &test.kind).collect();
    let arms: HashSet<TextSize> = tests.iter().map(|test| test.arm).collect();
    (kinds.len() >= least && arms.len() > 1).then(|| Switch { function, first: tests[0], kinds })
}

/// The nearest class that each of the classes in `kinds` is or inherits from.
fn family(bases: &Bases, kinds: &BTreeSet<&Kind>) -> Option<ItemId> {
    let mut classes = kinds
        .iter()
        .filter_map(|kind| if let Kind::Class(class) = kind { Some(*class) } else { None });
    let above = |class| reached(bases, class).into_iter().chain([class]);
    let mut common: Vec<ItemId> = above(classes.next()?).collect();
    for class in classes {
        let theirs: Vec<ItemId> = above(class).collect();
        common.retain(|one| theirs.contains(one));
    }
    let lower = |one: ItemId| {
        common.iter().any(|&other| other != one && reached(bases, other).contains(&one))
    };
    common.iter().copied().find(|&one| !lower(one))
}

/// The switches over strings, in groups that share two strings, each with
/// the attribute of the project that it tests, if it tests one. A switch on
/// another value joins the attribute with which it shares the most strings.
fn shared(mut switches: Vec<Switch<'_>>) -> Vec<(Option<ItemId>, Vec<Switch<'_>>)> {
    // Those on an attribute first: each other switch then sees each attribute's group.
    switches.sort_by_key(|switch| switch.first.field.is_none());
    let mut groups: Vec<(Option<ItemId>, Vec<Switch>)> = Vec::new();
    for switch in switches {
        let common = |group: &[Switch]| {
            let each = group.iter().map(|other| other.kinds.intersection(&switch.kinds).count());
            each.max().unwrap_or(0)
        };
        let field = switch.first.field.or_else(|| {
            (groups.iter().filter(|(field, _)| field.is_some()))
                .filter(|(_, group)| common(group) >= Limit::SwitchValues.get())
                .max_by_key(|(_, group)| common(group))
                .and_then(|&(field, _)| field)
        });
        let joins = |(of, group): &(Option<ItemId>, Vec<Switch>)| {
            common(group) >= Limit::SwitchValues.get() && (of.is_none() || *of == field)
        };
        let (joined, apart): (Vec<_>, Vec<_>) = groups.into_iter().partition(joins);
        let mut group: Vec<Switch> = joined.into_iter().flat_map(|(_, group)| group).collect();
        group.push(switch);
        groups = apart;
        groups.push((field, group));
    }
    groups
}

/// A finding for `group`, switches over `kinds` that `name` names, which
/// `home` defines, if they are in two places or more.
fn finding(
    smell: Smell,
    name: &str,
    kinds: Vec<String>,
    (home, model): (Option<NodeId>, &Model),
    mut group: Vec<Switch>,
) -> Option<Finding> {
    group.sort_by_key(|switch| switch.first.at);
    let place = |switch: &Switch| match model.items[switch.function.index()].parent {
        _ if Some(switch.first.module) == home => Place::Home,
        Some(class) => Place::Class(class),
        None => Place::Function(switch.function),
    };
    let places: HashSet<Place> = group.iter().map(place).collect();
    if places.len() < Limit::SwitchFunctions.get() {
        return None;
    }
    let functions: HashSet<ItemId> = group.iter().map(|switch| switch.function).collect();
    let what = match smell {
        Smell::TypeSwitch => format!("the subclasses of `{name}`"),
        Smell::StringSwitch => format!("the strings {name}"),
        _ => format!("the members of `{name}`"),
    };
    let first = group[0].first;
    Some(Finding {
        smell,
        key: name.to_owned(),
        message: format!(
            "{} functions switch on {what}: a new kind must be added to each",
            functions.len()
        ),
        module: first.module,
        at: first.at,
        quote: first.quote.clone(),
        also: group[1..].iter().map(|switch| switch.first.at).collect(),
        notes: Vec::new(),
        kinds,
    })
}

/// Whether `body` leaves its block at its end: it returns, raises, or goes on to the next turn of
/// a loop, or out of it.
fn leaves(body: &[Stmt]) -> bool {
    matches!(
        body.last(),
        Some(Stmt::Return(_) | Stmt::Raise(_) | Stmt::Continue(_) | Stmt::Break(_))
    )
}

/// Whether `stmt` is an `if` with no `else` whose arms each leave: more tests of a switch, or a
/// guard, before its default.
fn continues(stmt: &Stmt) -> bool {
    let Stmt::If(chain) = stmt else { return false };
    leaves(&chain.body)
        && chain
            .elif_else_clauses
            .iter()
            .all(|clause| clause.test.is_some() && leaves(&clause.body))
}
