//! A single client can bypass a stateless wrapper or a private factory and its interface.

use ruff_python_ast::{ExprCall, StmtClassDef, helpers::body_without_leading_docstring};

use super::{
    BTreeSet, FileId, Finding, HashMap, HashSet, ItemId, Model, Resolver, Seen, Smell, delegation,
};
use crate::model::from_python::interfaces::Class;

#[derive(Default)]
pub(super) struct Layers {
    interfaces: Vec<(ItemId, ItemId, (FileId, u32))>,
    operations: HashMap<ItemId, (ItemId, ItemId)>,
    temporary: HashSet<(ItemId, ItemId)>,
}

impl Layers {
    pub(super) fn record(&mut self, class: ItemId, c: &StmtClassDef, resolver: &Resolver<'_, '_>) {
        let [stmt] = body_without_leading_docstring(&c.body) else { return };
        if let Some((_, method, target)) = delegation::forwarder(stmt, resolver, true)
            && target != class
        {
            self.operations.insert(class, (method, target));
        }
    }
}

impl Seen {
    pub(in crate::model::from_python) fn one_implementation(
        &mut self,
        interface: &Class,
        implementation: ItemId,
    ) {
        if self.checks.contains(&Smell::CollapsibleAbstraction) {
            self.paths.collapse.interfaces.push((interface.item, implementation, interface.at));
        }
    }

    pub(in crate::model::from_python::validation) fn temporary_call(
        &mut self,
        call: &ExprCall,
        resolver: &Resolver<'_, '_>,
    ) {
        if let Some(attr) = call.func.as_attribute_expr()
            && let Some(make) = attr.value.as_call_expr()
            && make.arguments.is_empty()
            && let Some(source) = resolver.single(&make.func)
            && let Some(operation) = resolver.single(&call.func)
        {
            self.paths.collapse.temporary.insert((source, operation));
        }
    }

    pub(super) fn collapsible(
        &self,
        model: &Model,
        candidates: &BTreeSet<ItemId>,
        fixed: &HashSet<ItemId>,
    ) -> Vec<Finding> {
        let layers = &self.paths.collapse;
        let mut uses = HashMap::new();
        for r in &model.references {
            uses.entry(r.item).and_modify(|site| *site = None).or_insert(Some(r));
        }
        let only = |id| uses.get(&id).copied().flatten();
        let factories = layers.interfaces.iter().filter_map(|&(interface, class, at)| {
            let factory = only(interface)?.holder?;
            let definition = self.paths.definitions.get(&factory)?;
            if definition.forwards != Some(class)
                || !candidates.contains(&factory)
                || !super::private(&model.items[interface.index()].name)
                || !super::private(&model.items[factory.index()].name)
                || self.protected(model, interface, fixed)
                || only(class)?.holder != Some(factory)
            {
                return None;
            }
            let call = only(factory)?;
            let client = model.qualified(call.holder?);
            let key = model.qualified(factory);
            let target = model.qualified(class);
            let contract = model.qualified(interface);
            Some(Finding {
                smell: Smell::CollapsibleAbstraction,
                message: format!("one client uses `{key}`, the only reference to `{contract}`"),
                notes: vec![
                    format!("{client} → {key} → {target}"),
                    format!("only `{target}` implements `{contract}`"),
                ],
                key,
                module: model.items[factory.index()].owner,
                at: definition.at,
                quote: definition.quote.clone(),
                also: vec![at, (call.file, call.line)],
                kinds: Vec::new(),
            })
        });
        layers
            .operations
            .iter()
            .filter_map(|(&class, &(method, target))| {
                if !candidates.contains(&class) || self.protected(model, method, fixed) {
                    return None;
                }
                let consumer = only(method)?;
                let client = consumer.holder?;
                let constructor = only(class)?;
                let mut path = vec![model.qualified(client)];
                let mut also = Vec::new();
                let mut source = class;
                if constructor.holder != Some(client) {
                    let factory = constructor.holder?;
                    let site = self.paths.definitions.get(&factory)?;
                    if !super::private(&model.items[factory.index()].name)
                        || site.forwards != Some(class)
                        || !candidates.contains(&factory)
                        || only(factory)?.holder != Some(client)
                    {
                        return None;
                    }
                    source = factory;
                    path.push(model.qualified(factory));
                    also.push(site.at);
                }
                if !layers.temporary.contains(&(source, method)) || client == target {
                    return None;
                }
                path.extend([model.qualified(method), model.qualified(target)]);
                also.push((consumer.file, consumer.line));
                let key = model.qualified(class);
                let first = &self.paths.definitions[&class];
                Some(Finding {
                    smell: Smell::CollapsibleAbstraction,
                    message: format!("one client constructs `{key}` only to forward a call"),
                    key,
                    notes: vec![path.join(" → ")],
                    module: model.items[class.index()].owner,
                    at: first.at,
                    quote: first.quote.clone(),
                    also,
                    kinds: Vec::new(),
                })
            })
            .chain(factories)
            .collect()
    }
}
