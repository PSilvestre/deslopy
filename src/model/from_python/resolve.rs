//! What ty says a name or an attribute is, as an item of the model, and
//! whether the value of an expression can change.

use std::collections::{HashMap, HashSet};

use ruff_db::files::File;
use ruff_db::source::source_text;
use ruff_python_ast::helpers::ReturnStatementVisitor;
use ruff_python_ast::statement_visitor::StatementVisitor;
use ruff_python_ast::{
    AnyNodeRef, Expr, ExprRef, ExprStringLiteral, StmtFunctionDef, StmtImportFrom,
};
use ruff_text_size::{Ranged, TextSize};
use ty_python_core::reachability_constraints::ScopedReachabilityConstraintId;
use ty_python_core::scope::NodeWithScopeRef;
use ty_python_core::semantic_index;
use ty_python_semantic::types::ide_support::ImportAliasResolution;
use ty_python_semantic::types::{Type, TypeDefinition, TypeDetail, TypeDisplayDetails};
use ty_python_semantic::{
    HasType, ResolvedDefinition, SemanticModel, definitions_for_attribute,
    definitions_for_imported_symbol, definitions_for_name,
};

use crate::Error;
use crate::model::ItemId;

/// Each item by where ty says it is defined: the start of the name a `def`,
/// `class` or assignment binds, or of the `self.name` an assignment binds.
pub(super) type Sites = HashMap<(File, TextSize), ItemId>;

/// Where each value class of the project is defined: the start of its name.
pub(super) type Values = HashSet<(File, TextSize)>;

/// Classes whose values nothing can change, of Python and its standard library.
const IMMUTABLE: [&str; 18] = [
    "Decimal",
    "Fraction",
    "LiteralString",
    "None",
    "Path",
    "PosixPath",
    "PurePath",
    "UUID",
    "bool",
    "bytes",
    "complex",
    "date",
    "datetime",
    "float",
    "int",
    "range",
    "str",
    "timedelta",
];

/// Abstract types of the standard library that have no method to change a value: code that
/// reads a value through one can not change it, as the type checker stops a write. What the
/// value holds is the business of its own class.
const READ_ONLY: [&str; 4] = ["AbstractSet", "Collection", "Mapping", "Sequence"];

/// Compiled classes outside the project whose values code may hold and read
/// as it reads an `int`: immutable, or handles that their users act through.
const IMMUTABLE_OUTSIDE: [&str; 5] =
    ["numpy.dtype", "torch.cuda.Event", "torch.cuda.Stream", "torch.device", "torch.dtype"];

/// Classes outside the project, by the package that defines them and their
/// name, that the project counts as immutable: `("torch", "Stream")`.
pub(super) type Outside = Vec<(String, String)>;

/// `immutable` in `[tool.deslopy]` of `project`, a parsed `pyproject.toml`
/// at `path`, else [`IMMUTABLE_OUTSIDE`].
pub(super) fn outside(project: &toml::Table, path: &str) -> Result<Outside, Error> {
    let set = crate::setting(project, "immutable");
    let invalid =
        || Error::new(format!("{path}: `tool.deslopy.immutable`: a list of `package.Class`"));
    let names: Vec<&str> = match set {
        None => IMMUTABLE_OUTSIDE.to_vec(),
        Some(set) => {
            let names = set.as_array().ok_or_else(invalid)?.iter().map(toml::Value::as_str);
            names.collect::<Option<_>>().ok_or_else(invalid)?
        }
    };
    let split = |name: &str| {
        let (package, class) = (name.split('.').next()?, name.rsplit_once('.')?.1);
        Some((package.to_owned(), class.to_owned()))
    };
    names.into_iter().map(|name| split(name).ok_or_else(invalid)).collect()
}

/// Classes of the standard library whose values are functions: what
/// `functools.cache` and `functools.partial` make. A cache changes no result.
const FUNCTIONS: [&str; 2] = ["_lru_cache_wrapper", "partial"];

/// How ty writes the types of functions and literals, whose values nothing can change.
const CALLABLES: [&str; 4] = ["(", "Literal[", "bound method ", "def "];

/// Types that hold values and are immutable when what they hold is.
const HOLDERS: [&str; 2] = ["tuple[", "frozenset["];

pub(super) struct Resolver<'a, 'db> {
    model: &'a SemanticModel<'db>,
    sites: &'a Sites,
    values: &'a Values,
    outside: &'a Outside,
}

impl<'a, 'db> Resolver<'a, 'db> {
    pub(super) fn new(
        model: &'a SemanticModel<'db>,
        sites: &'a Sites,
        values: &'a Values,
        outside: &'a Outside,
    ) -> Resolver<'a, 'db> {
        Resolver { model, sites, values, outside }
    }

    /// The same, in the model of a string annotation.
    pub(super) fn within<'b>(&'b self, model: &'b SemanticModel<'db>) -> Resolver<'b, 'db> {
        Resolver { model, ..*self }
    }

    /// The item defined at `at` in the module.
    pub(super) fn defined(&self, at: TextSize) -> Option<ItemId> {
        self.sites.get(&(self.model.file(), at)).copied()
    }

    /// The items a name or an attribute is, once each. ty sees through
    /// imports and aliases, and gives each place an attribute is assigned.
    /// Where it finds none, as for `super().__init__`, the function that its
    /// type is defined by is the item.
    pub(super) fn items(&self, expr: &Expr) -> Vec<ItemId> {
        let definitions = match expr {
            Expr::Name(name) => definitions_for_name(
                self.model,
                name.id.as_str(),
                AnyNodeRef::from(name),
                ImportAliasResolution::ResolveAliases,
            ),
            Expr::Attribute(attribute) => definitions_for_attribute(self.model, attribute),
            _ => Vec::new(),
        };
        if definitions.is_empty() && expr.is_attribute_expr() {
            return self.function_of(expr).into_iter().collect();
        }
        self.found(definitions)
    }

    pub(super) fn single(&self, expr: &Expr) -> Option<ItemId> {
        let [id] = self.items(expr)[..] else { return None };
        Some(id)
    }

    fn bindings(&self, name: &ruff_python_ast::ExprName) -> Vec<ResolvedDefinition<'db>> {
        definitions_for_name(
            self.model,
            name.id.as_str(),
            name.into(),
            ImportAliasResolution::PreserveAliases,
        )
    }

    /// The name refers only to the definition at `start` in this file.
    pub(super) fn bound_at(&self, name: &ruff_python_ast::ExprName, start: TextSize) -> bool {
        let bindings = self.bindings(name);
        let [binding] = bindings.as_slice() else { return false };
        let at = binding.focus_range(self.model.db());
        at.file() == self.model.file() && at.start() == start
    }

    /// Every binding for the name comes from this function in this file.
    pub(super) fn local(
        &self,
        expr: &ruff_python_ast::ExprName,
        function: &StmtFunctionDef,
    ) -> bool {
        let bindings = definitions_for_name(
            self.model,
            expr.id.as_str(),
            expr.into(),
            ImportAliasResolution::ResolveAliases,
        );
        !bindings.is_empty()
            && bindings.iter().all(|binding| {
                let at = binding.focus_range(self.model.db());
                at.file() == self.model.file() && function.range().contains(at.start())
            })
    }

    /// A literal module export list declares callers outside the project.
    pub(super) fn public(&self, name: &str) -> bool {
        ty_python_core::static_dunder_all::static_dunder_all(
            self.model.db(),
            self.model.program_file(),
        )
        .is_some_and(|names| names.iter().any(|entry| entry == name))
    }

    /// Resolve all imports or only explicit re-exports.
    pub(super) fn imported(&self, import: &StmtImportFrom, all: bool) -> Vec<ItemId> {
        let names = import
            .names
            .iter()
            .filter(|alias| {
                all || alias
                    .asname
                    .as_ref()
                    .is_some_and(|asname| asname.as_str() == alias.name.as_str())
                    || self.public(alias.asname.as_ref().unwrap_or(&alias.name).as_str())
            })
            .flat_map(|alias| {
                let resolution = ImportAliasResolution::ResolveAliases;
                definitions_for_imported_symbol(self.model, import, &alias.name, resolution)
            });
        self.found(names)
    }

    /// The items `definitions` are, once each.
    fn found(&self, definitions: impl IntoIterator<Item = ResolvedDefinition<'db>>) -> Vec<ItemId> {
        let db = self.model.db();
        let mut items: Vec<ItemId> = definitions
            .into_iter()
            .filter(|definition| matches!(definition, ResolvedDefinition::Definition(_)))
            .filter_map(|definition| {
                let range = definition.focus_range(db);
                self.sites.get(&(range.file(), range.start())).copied()
            })
            .collect();
        items.sort();
        items.dedup();
        items
    }

    /// Whether ty knows the value of `expr` to be immutable, or to be
    /// [`READ_ONLY`] where `expr` reads it. What `expr`
    /// reads through a receiver that ty knows only in part, as
    /// `Unknown | Tensor`, is what the known part holds.
    pub(super) fn immutable(&self, expr: ExprRef<'_>) -> bool {
        let Some(ty) = self.type_of(&expr) else { return false };
        let receiver = match expr {
            ExprRef::Attribute(attribute) => Some(&*attribute.value),
            ExprRef::Call(call) => call.func.as_attribute_expr().map(|method| &*method.value),
            _ => None,
        };
        match ty {
            Type::Union(union) if receiver.is_some_and(|receiver| self.unknown(receiver)) => {
                let mut known = (union.elements(self.model.db()).iter().copied())
                    .filter(|one| !matches!(one, Type::Dynamic(_)))
                    .peekable();
                known.peek().is_some() && known.all(|one| self.immutable_type(one, &mut Vec::new()))
            }
            _ => self.immutable_type(ty, &mut Vec::new()),
        }
    }

    /// Whether nothing can change a value of `ty`. An alias and a `NewType`
    /// are what they stand for. A value of `A & ~B`, as `isinstance` narrows
    /// it, is an `A`. A recursive alias is immutable when the rest of it is:
    /// `deciding` holds the aliases that hold `ty`.
    fn immutable_type(&self, ty: Type<'db>, deciding: &mut Vec<Type<'db>>) -> bool {
        let db = self.model.db();
        match ty {
            Type::Union(union) => {
                union.elements(db).iter().all(|&one| self.immutable_type(one, deciding))
            }
            Type::Intersection(both) => {
                both.iter_positive(db).any(|one| self.immutable_type(one, deciding))
            }
            Type::TypeAlias(alias) if !deciding.contains(&ty) => {
                deciding.push(ty);
                let immutable = self.immutable_type(alias.value_type(db), deciding);
                deciding.pop();
                immutable
            }
            Type::TypeAlias(_) => true,
            Type::NewTypeInstance(new) => self.immutable_type(new.concrete_base_type(db), deciding),
            _ => {
                let written = ty.display(db, &self.model.program_environment()).to_string_parts();
                self.immutable_written(&written, (0, &written.label), deciding)
            }
        }
    }

    /// Whether `part`, at its offset in the type that ty writes as `written`,
    /// holds only values that its reader can not change: `int | None`,
    /// `tuple[str, ...]`, `Literal[1, 2]`, `Mapping[str, Op]`, a function, a
    /// value class of the project, or an alias or a `NewType` of one. ty tags each name that it writes with its type.
    /// A class of the project is known by where it is defined, any other by
    /// its name.
    fn immutable_written(
        &self,
        written: &TypeDisplayDetails<'db>,
        (at, part): (usize, &str),
        deciding: &mut Vec<Type<'db>>,
    ) -> bool {
        split((at, part), '|').into_iter().all(|(at, part)| {
            let held = HOLDERS.iter().find_map(|holder| {
                Some((at + holder.len(), part.strip_prefix(holder)?.strip_suffix(']')?))
            });
            if let Some(held) = held {
                return (split(held, ',').into_iter())
                    .all(|one| one.1 == "..." || self.immutable_written(written, one, deciding));
            }
            // ty writes a class object or a module so, `<class 'Op'>`: no instance of `Op`.
            if part.starts_with('<') {
                return false;
            }
            let tag = tagged(written, at);
            if let Some(ty @ (Type::TypeAlias(_) | Type::NewTypeInstance(_))) = tag {
                return self.immutable_type(ty, deciding);
            }
            if let Some(site) = tag.and_then(|ty| self.site(ty, is_class)) {
                return self.values.contains(&site);
            }
            let class = part.split('[').next().unwrap_or(part);
            // ty writes `float*` for a `float` that is no `int`, and `complex*` so too.
            let class = class.rsplit('.').next().unwrap_or(class).trim_end_matches('*');
            CALLABLES.iter().any(|callable| part.starts_with(callable))
                || IMMUTABLE.contains(&class)
                || READ_ONLY.contains(&class)
                || FUNCTIONS.contains(&class)
                || tag.is_some_and(|ty| self.counted_immutable(ty, class))
        })
    }

    /// Whether the project counts `ty`, a class named `class` outside it, as
    /// immutable: ty finds it defined in the package, a directory or a file of
    /// the package's name.
    fn counted_immutable(&self, ty: Type<'db>, class: &str) -> bool {
        let db = self.model.db();
        let environment = self.model.program_environment();
        let defined =
            ty.definition(db, &environment).and_then(|definition| definition.focus_range(db));
        let Some(range) = defined else { return false };
        let path = range.file().path(db).as_str();
        let stems: Vec<&str> = path.split('/').filter_map(|part| part.split('.').next()).collect();
        (self.outside.iter())
            .any(|(package, name)| name == class && stems.contains(&package.as_str()))
    }

    /// Whether `expr` may be `None`: ty finds `None` assignable to its type,
    /// or does not know its type.
    pub(super) fn may_be_none(&self, expr: &Expr) -> bool {
        let (db, environment) = (self.model.db(), self.model.program_environment());
        let none = Type::none(db, &environment);
        self.type_of(expr).is_none_or(|ty| none.is_assignable_to(db, &environment, ty))
    }

    /// The answer of `check` if ty knows it from the types: its type is `Literal[True]` or
    /// `Literal[False]`.
    pub(super) fn answer(&self, check: &Expr) -> Option<bool> {
        match self.written(self.type_of(check)?).as_str() {
            "Literal[True]" => Some(true),
            "Literal[False]" => Some(false),
            _ => None,
        }
    }

    /// Whether ty finds that `expr` has no value: the code that holds it never runs.
    pub(super) fn unreachable(&self, expr: &Expr) -> bool {
        self.type_of(expr).is_some_and(|ty| matches!(ty, Type::Never))
    }

    /// Counts the returns if each must give a value other than `None` on every normal exit.
    pub(super) fn non_none_returns(&self, function: &StmtFunctionDef) -> Option<usize> {
        let index = semantic_index(self.model.db(), self.model.program_file());
        let scope = index.try_node_scope(NodeWithScopeRef::Function(function))?;
        let end = index.use_def_map(scope).end_of_scope_reachability();
        if scope.is_generator_function(index) || end != ScopedReachabilityConstraintId::ALWAYS_FALSE
        {
            return None;
        }
        let mut found = ReturnStatementVisitor::default();
        found.visit_body(&function.body);
        let returns = found.returns;
        let gives_value = returns
            .iter()
            .all(|stmt| stmt.value.as_deref().is_some_and(|value| !self.may_be_none(value)));
        (gives_value && !returns.is_empty()).then_some(returns.len())
    }

    /// Whether the annotation permits both `None` and another value.
    pub(super) fn optional_annotation(&self, annotation: &Expr) -> bool {
        let db = self.model.db();
        let Some(mut ty) = self.type_of(annotation) else { return false };
        let mut seen = Vec::new();
        while let Type::TypeAlias(alias) = ty {
            if seen.contains(&ty) {
                return false;
            }
            seen.push(ty);
            ty = alias.value_type(db);
        }
        let Type::Union(union) = ty else { return false };
        // An import with a None fallback makes the name optional, not the argument.
        let ambiguous =
            |expr: &Expr| expr.as_name_expr().is_some_and(|name| self.bindings(name).len() != 1);
        if ambiguous(annotation) {
            return false;
        }
        if let Expr::StringLiteral(string) = annotation
            && let Some((expr, model)) = self.annotation(string)
            && let Expr::Name(name) = expr
            && self.within(&model).bindings(&name).len() != 1
        {
            return false;
        }
        let parts = union.elements(db);
        parts.iter().any(|ty| ty.is_none(db))
            && !parts.iter().any(|ty| matches!(ty, Type::Dynamic(_) | Type::ClassLiteral(_)))
    }

    /// Whether ty knows the one value of `expr`: a literal or an enum member, as a constant holds.
    pub(super) fn constant(&self, expr: &Expr) -> bool {
        self.type_of(expr).is_some_and(|ty| self.written(ty).starts_with("Literal["))
    }

    /// Whether ty does not know what `expr` is.
    pub(super) fn unknown(&self, expr: &Expr) -> bool {
        self.type_of(expr).is_none_or(|ty| {
            let written = self.written(ty);
            let parts = split((0, &written), '|');
            parts.into_iter().any(|(_, part)| ["Unknown", "Any"].contains(&part))
        })
    }

    /// The function of the project that ty's type of `expr` is. It follows
    /// where Python looks a name up: `ones` in `ones = staticmethod(ones)` in a
    /// class body is the module's `ones`.
    pub(super) fn function_of(&self, expr: &Expr) -> Option<ItemId> {
        self.defining(expr, |definition| matches!(definition, TypeDefinition::Function(_)))
    }

    /// The class of the project whose instance, or whose class object, `expr` is.
    pub(super) fn class_of(&self, expr: &Expr) -> Option<ItemId> {
        self.defining(expr, is_class)
    }

    /// A dynamic lookup on a union can reach a member of any of its classes.
    pub(super) fn union_classes(&self, expr: &Expr) -> Vec<ItemId> {
        let Some(Type::Union(union)) = self.type_of(expr) else { return Vec::new() };
        union
            .elements(self.model.db())
            .iter()
            .filter_map(|&ty| self.sites.get(&self.site(ty, is_class)?).copied())
            .collect()
    }

    /// Whether `class` is a value class of the project: a frozen dataclass, an enum or a named
    /// tuple.
    pub(super) fn value_class(&self, class: ItemId) -> bool {
        self.values.iter().any(|site| self.sites.get(site) == Some(&class))
    }

    /// Whether the value of `expr` is an object of a class of the project.
    pub(super) fn project_object(&self, expr: ExprRef<'_>) -> bool {
        self.type_of(&expr).and_then(|ty| self.site(ty, is_class)).is_some()
    }

    /// The member of an enum of the project that `expr` is.
    pub(super) fn member_of(&self, expr: &Expr) -> Option<ItemId> {
        self.defining(expr, |definition| matches!(definition, TypeDefinition::EnumMember(_)))
    }

    /// The item that defines ty's type of `expr`, if `wanted` takes its definition.
    fn defining(
        &self,
        expr: &Expr,
        wanted: impl Fn(&TypeDefinition<'db>) -> bool,
    ) -> Option<ItemId> {
        self.sites.get(&self.site(self.type_of(expr)?, wanted)?).copied()
    }

    /// Where the project defines `ty`, if `wanted` takes its definition.
    fn site(
        &self,
        ty: Type<'db>,
        wanted: impl Fn(&TypeDefinition<'db>) -> bool,
    ) -> Option<(File, TextSize)> {
        let db = self.model.db();
        let definition = ty.definition(db, &self.model.program_environment()).filter(wanted)?;
        let range = definition.focus_range(db)?;
        let site = (range.file(), range.start());
        self.sites.contains_key(&site).then_some(site)
    }

    /// The absolute import name of a module object.
    pub(super) fn module_name(&self, expr: &Expr) -> Option<&str> {
        let Type::ModuleLiteral(module) = self.type_of(expr)? else { return None };
        let db = self.model.db();
        Some(module.module(db).name(db).as_str())
    }

    /// Whether the standard library defines this symbol at the given stub and name.
    pub(super) fn standard(&self, expr: &Expr, stub: &str, name: &str) -> bool {
        let db = self.model.db();
        let definition =
            self.type_of(expr).and_then(|ty| ty.definition(db, &self.model.program_environment()));
        definition.and_then(|found| found.focus_range(db)).is_some_and(|at| {
            at.file().path(db).as_vendored_path().is_some_and(|path| path.as_str().ends_with(stub))
                && &source_text(db, at.file())[at.range()] == name
        })
    }

    /// What ty says `node` is.
    pub(super) fn type_of(&self, node: &impl HasType) -> Option<Type<'db>> {
        node.inferred_type(self.model)
    }

    /// `at` as written, on one line.
    pub(super) fn written_as(&self, at: impl Ranged) -> String {
        let source = source_text(self.model.db(), self.model.file());
        source[at.range()].split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The line of code at `at`, as written.
    pub(super) fn quote(&self, at: impl Ranged) -> String {
        let source = source_text(self.model.db(), self.model.file());
        let index = self.model.line_index();
        source[index.line_range(index.line_index(at.start()), &source)].trim().to_owned()
    }

    /// Whether `expr` is a bound method, whose call passes its receiver itself.
    pub(super) fn bound(&self, expr: &Expr) -> bool {
        self.type_of(expr).is_some_and(|ty| matches!(ty, Type::BoundMethod(_)))
    }

    /// `ty` as ty writes it.
    fn written(&self, ty: Type<'db>) -> String {
        ty.display(self.model.db(), &self.model.program_environment()).to_string()
    }

    pub(super) fn line(&self, at: impl Ranged) -> u32 {
        let line = self.model.line_index().line_index(at.start());
        u32::try_from(line.get()).expect("fewer than 2^32 lines")
    }

    /// The model of the annotation a string holds, and its expression, if
    /// it holds one.
    pub(super) fn annotation(
        &self,
        string: &ExprStringLiteral,
    ) -> Option<(Expr, SemanticModel<'db>)> {
        let (parsed, model) = self.model.enter_string_annotation(string)?;
        Some((parsed.expr().clone(), model))
    }
}

fn is_class(definition: &TypeDefinition<'_>) -> bool {
    matches!(definition, TypeDefinition::StaticClass(_))
}

/// The type that ty tags the name at `at` of `written` with: of the
/// ranges that start there, the shortest.
fn tagged<'db>(written: &TypeDisplayDetails<'db>, at: usize) -> Option<Type<'db>> {
    let at = TextSize::try_from(at).ok()?;
    (written.targets.iter().zip(&written.details))
        .filter_map(|(range, detail)| match detail {
            TypeDetail::Type(ty) if range.start() == at => Some((range.len(), *ty)),
            _ => None,
        })
        .min_by_key(|&(length, _)| length)
        .map(|(_, ty)| ty)
}

/// The parts of `text` between each `separator` outside brackets, trimmed,
/// each with its offset: `text` starts at `at`.
fn split((at, text): (usize, &str), separator: char) -> Vec<(usize, &str)> {
    let trimmed = |start: usize, end: usize| {
        let part = text[start..end].trim_end();
        let rest = part.trim_start();
        (at + start + part.len() - rest.len(), rest)
    };
    let (mut parts, mut depth, mut start) = (Vec::new(), 0usize, 0);
    for (offset, c) in text.char_indices() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            _ if c == separator && depth == 0 => {
                parts.push(trimmed(start, offset));
                start = offset + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(trimmed(start, text.len()));
    parts
}
