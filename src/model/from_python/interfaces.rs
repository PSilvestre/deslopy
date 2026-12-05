//! `lone-interface`: an interface that one class of the project implements.
//! Until a second class does, the interface is a layer that hides nothing.
//!
//! An abstract class inherits from `ABC`, has the metaclass `ABCMeta`, or has
//! an `@abstractmethod`; a class implements it when it is below it and not
//! abstract. A `Protocol` names no implementers: a class implements it when
//! ty finds the class's instances assignable to the protocol's. ty knows an
//! instance's type where the code names one: an annotation, a call of the
//! class, or a method's `self`. The class must also define a member of the
//! protocol: a class whose bases ty knows only in part fits every protocol.
//! A protocol that no class of the project implements describes code outside
//! it, and one of dunder methods alone, such as `__call__`, plain functions
//! implement.
//!
//! An interface is a seam when its implementation's module uses, at some
//! remove, a module that names the interface and does not use the
//! implementation's: that module could not import the implementation in its
//! place without a circle. A seam keeps a lower
//! layer from knowing a higher one, and is not reported. Nor is an interface
//! whose implementation is outside the scope: code that the run is not
//! about.

use std::collections::{HashMap, HashSet};

use ruff_python_ast::{Expr, Stmt, StmtClassDef};
use ty_python_semantic::types::Type;

use super::definitions::{dunder, last_name};
use super::inherit::{bare, below, reached};
use super::resolve::Resolver;
use crate::model::{FileId, Finding, ItemId, Model, NodeId, Smell};

/// Bases that give a class no members.
const EMPTY: [&str; 4] = ["ABC", "Generic", "Protocol", "object"];

/// A class of the project, and where it is written.
pub(super) struct Class {
    pub(super) item: ItemId,
    /// It is abstract.
    interface: bool,
    pub(super) protocol: bool,
    /// It has a base outside the project, which may give it any member.
    pub(super) foreign: bool,
    pub(super) at: (FileId, u32),
    pub(super) quote: String,
}

impl Class {
    pub(super) fn new(
        class: &StmtClassDef,
        item: ItemId,
        file: FileId,
        resolver: &Resolver<'_, '_>,
    ) -> Class {
        let named = |expr: &Expr, name: &str| last_name(expr) == Some(name);
        let abstract_method = |stmt: &Stmt| {
            stmt.as_function_def_stmt().is_some_and(|function| {
                function.decorator_list.iter().any(|d| named(&d.expression, "abstractmethod"))
            })
        };
        let interface = class.bases().iter().any(|base| named(base, "ABC"))
            || class.keywords().iter().any(|keyword| {
                keyword.arg.as_ref().is_some_and(|arg| arg.as_str() == "metaclass")
                    && named(&keyword.value, "ABCMeta")
            })
            || class.body.iter().any(abstract_method);
        let foreign = class.bases().iter().any(|base| {
            let base = base.as_subscript_expr().map_or(base, |generic| &generic.value);
            resolver.items(base).is_empty()
                && !last_name(base).is_some_and(|name| EMPTY.contains(&name))
        });
        Class {
            item,
            interface,
            protocol: class.bases().iter().any(|base| named(base, "Protocol")),
            foreign,
            at: (file, resolver.line(&class.name)),
            quote: resolver.quote(&class.name),
        }
    }
}

/// What ty says the instances of each class are.
#[derive(Default)]
pub(super) struct Instances<'db>(HashMap<ItemId, Type<'db>>);

impl<'db> Instances<'db> {
    /// Notes `ty`, if it is an instance of `class`. The type of an instance
    /// that the code names wins over that of `self`.
    pub(super) fn note(&mut self, class: ItemId, ty: Type<'db>) {
        match ty {
            Type::NominalInstance(_) | Type::ProtocolInstance(_) => {
                self.0.insert(class, ty);
            }
            Type::TypeVar(_) => {
                self.0.entry(class).or_insert(ty);
            }
            _ => {}
        }
    }
}

/// A finding for each interface of `classes` that one class implements.
/// `assignable` says whether ty finds the first type assignable to the second.
pub(super) fn find<'db>(
    classes: &[Class],
    model: &Model,
    instances: &Instances<'db>,
    assignable: impl Fn(Type<'db>, Type<'db>) -> bool,
) -> Vec<Finding> {
    let below = below(&model.bases);
    let interfaces: HashSet<ItemId> = (classes.iter())
        .filter(|class| class.interface || class.protocol)
        .map(|class| class.item)
        .collect();
    let mut members: HashMap<ItemId, HashSet<&str>> = HashMap::new();
    for item in &model.items {
        let name = bare(&item.name);
        if let Some(class) = item.parent
            && !dunder(name)
        {
            members.entry(class).or_default().insert(name);
        }
    }
    // What a class defines, itself or in a class of the project above it.
    let defined = |class: ItemId| -> HashSet<&str> {
        let above = reached(&model.bases, class).into_iter();
        let own = std::iter::once(class).chain(above);
        own.filter_map(|class| members.get(&class)).flatten().copied().collect()
    };
    let at: HashMap<ItemId, (FileId, u32)> =
        classes.iter().map(|class| (class.item, class.at)).collect();
    let implementations = |interface: &Class| -> Vec<ItemId> {
        if !interface.protocol {
            let below = reached(&below, interface.item).into_iter();
            return below.filter(|class| !interfaces.contains(class)).collect();
        }
        let Some(&protocol @ Type::ProtocolInstance(_)) = instances.0.get(&interface.item) else {
            return Vec::new();
        };
        let wanted = defined(interface.item);
        (classes.iter())
            .filter(|class| !interfaces.contains(&class.item))
            .filter(|class| !defined(class.item).is_disjoint(&wanted))
            .filter(|class| {
                instances.0.get(&class.item).is_some_and(|&ty| assignable(ty, protocol))
            })
            .map(|class| class.item)
            .collect()
    };
    // By module, the modules whose items its code names.
    let mut uses: HashMap<NodeId, HashSet<NodeId>> = HashMap::new();
    for reference in &model.references {
        let owner = model.items[reference.item.index()].owner;
        uses.entry(reference.from).or_default().insert(owner);
    }
    let mut findings = Vec::new();
    for interface in classes.iter().filter(|class| class.interface || class.protocol) {
        let [only] = implementations(interface)[..] else { continue };
        let module = model.items[only.index()].owner;
        if !model.in_scope(module) || seam(model, &uses, interface.item, module) {
            continue;
        }
        findings.push(Finding {
            smell: Smell::LoneInterface,
            key: model.qualified(interface.item),
            message: format!(
                "`{}` is an interface with one implementation: `{}`",
                model.qualified(interface.item),
                model.qualified(only)
            ),
            module: model.items[interface.item.index()].owner,
            at: interface.at,
            quote: interface.quote.clone(),
            also: at.get(&only).copied().into_iter().collect(),
            notes: Vec::new(),
            kinds: Vec::new(),
        });
    }
    findings
}

/// Whether `module`, which implements `interface`, uses at some remove a
/// module that names the interface and does not use `module`, by `uses`.
fn seam(
    model: &Model,
    uses: &HashMap<NodeId, HashSet<NodeId>>,
    interface: ItemId,
    module: NodeId,
) -> bool {
    let naming: HashSet<NodeId> = (model.references.iter())
        .filter(|reference| reference.item == interface && reference.from != module)
        .filter(|reference| !uses.get(&reference.from).is_some_and(|used| used.contains(&module)))
        .map(|reference| reference.from)
        .collect();
    let (mut seen, mut work) = (HashSet::from([module]), vec![module]);
    while let Some(at) = work.pop() {
        for &used in uses.get(&at).into_iter().flatten() {
            if naming.contains(&used) {
                return true;
            }
            if seen.insert(used) {
                work.push(used);
            }
        }
    }
    false
}
