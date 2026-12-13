//! A Python project, read with ty, turned into the plain model. The project
//! is the closest directory with a `pyproject.toml`. Its modules are its
//! Python files, named from the root of the project or from a `src`
//! directory that is not a package itself. The first part of a name is a
//! package. Test code (`tests`, `test_*`, `*_test`, `conftest`, and what a
//! directory of these names holds, `src` or not) is laid out like other
//! code. Its calls can provide evidence for lints but never create production references.

mod clocks;
mod db;
mod definitions;
mod environment;
mod hierarchies;
mod inherit;
mod interfaces;
mod overrides;
mod references;
mod resolve;
mod switches;
mod syntax;
mod validation;
mod wrappers;

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use ruff_db::source::{line_index, source_text};
use ruff_db::system::{SystemPath, SystemPathBuf};
use ruff_source_file::LineIndex;
use ruff_text_size::{TextRange, TextSize};

use crate::model::{Checks, File, FileId, Finding, Model, NodeId, NodeKind, Smell, Tree};
use db::Db;
use resolve::Resolver;
use syntax::Syntax;

use crate::{Error, TOOL};
use ty_python_semantic::types::Type;

/// The model of the project at `root`, whose `pyproject.toml` is `metadata`.
/// `python` is the environment that `--python` names.
pub(crate) fn build(
    root: &Path,
    metadata: &toml::Table,
    python: Option<&Path>,
    scope: Option<&str>,
    checks: Checks,
) -> Result<Model, Error> {
    let named = environment::named(root, metadata, python)?;
    let outside = resolve::outside(metadata, &root.join("pyproject.toml").display().to_string())?;
    let root = environment::utf8(root)?;
    let mut db = Db::new(&root);
    let (paths, pages, declarations, complete) = db.project_files(&root);
    let layout = Layout::new(&root, &paths);
    let site_packages = db.resolve_from(layout.roots, named)?;
    let required = environment::Required::new(metadata, &site_packages, db.python_version())?;
    let environment = environment::available(&required, db.environment());
    let mut model = Model { complete: complete && environment, ..Model::default() };
    model.readme = super::readme(root.as_std_path(), &mut model.complete);
    let field_checks = validation::field_checks(&checks);
    // The non-test files and the test files, each with its id and module.
    let (mut project, mut sources, mut tests) = (HashSet::new(), Vec::new(), Vec::new());
    for (path, (relative, module)) in paths.iter().zip(layout.files) {
        let node = module_node(&mut model.tree, &module);
        let file = db.file(path)?;
        project.insert(file);
        // Each part of the path but the file name.
        let mut directories = relative.rsplit('/').skip(1);
        let test = model.tree.is_test(node) || directories.any(is_test_module);
        let source = source_text(&db, file);
        if let Some(issue) = db.source_issue(file, &source) {
            eprintln!("{TOOL}: {relative}{issue}");
            model.complete = false;
        }
        model.files.push(File {
            path: relative,
            module: node,
            lines: source.as_str().lines().count(),
        });
        let at = (file, FileId::new(model.files.len() - 1), node);
        if test { tests.push(at) } else { sources.push(at) }
    }
    let find = |query: &str| model.tree.find(query);
    let missing = |query: &str| Error::new(format!("{query}: no such package or module"));
    model.scope = scope.map(|query| find(query).ok_or_else(|| missing(query))).transpose()?;
    db.infer(project.clone(), &sources.iter().map(|&(file, ..)| file).collect::<Vec<_>>());
    let mut defined = definitions::Found::default();
    for &(file, _, node) in &sources {
        definitions::read(&mut defined, file, node, &db.parsed(file).syntax().body);
    }
    let definitions::Found { items, mut sites, mut functions, values } = defined;
    model.items = items;
    let mut inherited = inherit::Inherited::default();
    for &(file, _, _) in &sources {
        let semantic = db.semantic(file);
        let resolver = Resolver::new(&semantic, &sites, &values, &outside);
        inherit::read(&resolver, &model.items, &db.parsed(file).syntax().body, &mut inherited);
    }
    model.bases = inherit::merge(&mut model.items, &mut sites, &mut functions, inherited);
    let mut contracts =
        validation::invariants::load(&declarations, &root, &mut model, &checks, metadata)?;
    let mut found = references::Found::new(checks);
    found.seen.external_uses(metadata, &pages, &model)?;
    for &(file, id, node) in &sources {
        let semantic = db.semantic(file);
        let resolver = Resolver::new(&semantic, &sites, &values, &outside);
        let package = model.files[id.index()].path.ends_with("__init__.py");
        let parsed = db.parsed(file);
        let body = &parsed.syntax().body;
        let origin = Origin { name: model.tree.display(node), node, file: id };
        model
            .findings
            .extend(field_checks.iter().flat_map(|check| check(body, &resolver, &origin)));
        found.seen.ownership(body, &resolver, &origin, &model);
        found.seen.collect_paths(body, &resolver, &origin, &functions, package);
        found.seen.delegates(body, &resolver, &origin, &model, package);
        contracts.check(&origin, body, parsed.tokens(), &resolver, &model);
        let module = references::Module {
            id,
            node,
            package: package.then_some(origin.name.as_str()),
            items: &model.items,
        };
        references::read(&mut found, module, &resolver, body);
    }
    found.mark_setup(&mut model.items);
    model.references = found.references;
    model.wrappers = wrappers::settle(found.candidates, &functions);
    let subclasses = inherit::below(&model.bases);
    found.seen.prepare_tests(&model, &subclasses);
    for &(file, id, node) in &tests {
        let origin = Origin { name: model.tree.display(node), node, file: id };
        let parsed = db.parsed(file);
        let body = &parsed.syntax().body;
        let semantic = db.semantic(file);
        let resolver = Resolver::new(&semantic, &sites, &values, &outside);
        contracts.tests(&model.files[id.index()].path, body);
        found.seen.test_uses(body, id, &resolver, &model);
        model.findings.extend(clocks::find(&semantic, &project, body, &origin));
    }
    let violations = contracts.finish(&model);
    model.findings.extend(violations);
    model.findings.extend(found.switches.settle(&model, &subclasses));
    model.findings.extend(found.overrides.settle(&model, &subclasses));
    model.findings.extend(hierarchies::find(&found.classes, &model, &subclasses));
    if let Some(&(file, _, _)) = sources.first() {
        let semantic = db.semantic(file);
        let environment = semantic.program_environment();
        let assignable = |ty: Type<'_>, to| ty.is_assignable_to(semantic.db(), &environment, to);
        let interfaces = interfaces::find(
            &found.classes,
            &model,
            &found.instances,
            &subclasses,
            assignable,
            |interface, implementation| found.seen.one_implementation(interface, implementation),
        );
        model.findings.extend(interfaces);
    }
    model.findings.extend(found.seen.settle(&model, &found.classes, &subclasses));
    let mut syntax = Syntax::new(inherit::overriding(&model));
    for &(file, id, node) in &sources {
        let origin = Origin { name: model.tree.display(node), node, file: id };
        let (text, parsed, index) =
            (source_text(&db, file), db.parsed(file), line_index(&db, file));
        let source = Source::new(&text, &index);
        syntax.read(&source, parsed.tokens(), &parsed.syntax().body, &required, origin);
    }
    let (findings, paragraphs) = syntax.settle();
    model.findings.extend(findings);
    model.paragraphs = paragraphs;
    // The report ends the process soon: freeing all that ty holds takes longer than most passes.
    std::mem::forget(db);
    Ok(model)
}

/// A module being read, for what is found in it.
struct Origin {
    /// `pkg.mod`.
    name: String,
    node: NodeId,
    file: FileId,
}

impl Origin {
    /// A finding for each key of `found`, with the first message of the key and all its places.
    fn findings(
        &self,
        smell: Smell,
        found: impl IntoIterator<Item = (String, String, (u32, String))>,
    ) -> Vec<Finding> {
        let mut by_key: BTreeMap<String, (String, Vec<(u32, String)>)> = BTreeMap::new();
        for (key, message, place) in found {
            by_key.entry(key).or_insert_with(|| (message, Vec::new())).1.push(place);
        }
        by_key
            .into_iter()
            .map(|(key, (message, places))| self.finding(smell, &key, message, places))
            .collect()
    }

    /// A finding keyed by the module's name and `what`, at the first of
    /// `places`: each a line, and what is written there.
    fn finding(
        &self,
        smell: Smell,
        what: &str,
        message: String,
        places: impl IntoIterator<Item = (u32, String)>,
    ) -> Finding {
        let mut places = places.into_iter();
        let (line, quote) = places.next().expect("a finding has a place");
        let mut also: Vec<(FileId, u32)> =
            places.map(|(at, _)| (self.file, at)).filter(|&(_, at)| at != line).collect();
        also.dedup();
        Finding {
            smell,
            key: format!("{}{what}", self.name),
            message,
            module: self.node,
            at: (self.file, line),
            quote,
            also,
            notes: Vec::new(),
            kinds: Vec::new(),
        }
    }
}

/// The code of a module, by line. Lines are counted from 1.
struct Source<'a> {
    code: &'a str,
    lines: Vec<&'a str>,
    index: &'a LineIndex,
}

impl<'a> Source<'a> {
    fn new(code: &'a str, index: &'a LineIndex) -> Source<'a> {
        Source { code, lines: code.lines().collect(), index }
    }

    /// The line that `at` is on.
    fn line(&self, at: TextSize) -> u32 {
        u32::try_from(self.index.line_index(at).get()).expect("fewer than 2^32 lines")
    }

    /// The text of line `line`, without its end: empty past the last line.
    fn text_of(&self, line: u32) -> &'a str {
        let at = (line as usize).checked_sub(1);
        at.and_then(|at| self.lines.get(at)).copied().unwrap_or("")
    }

    /// The code in `range`.
    fn slice(&self, range: TextRange) -> &'a str {
        &self.code[range]
    }

    /// The lines of the code in `range`, each with the line it is on.
    fn lines_in(&self, range: TextRange) -> impl Iterator<Item = (u32, &'a str)> {
        (self.line(range.start())..).zip(self.slice(range).lines())
    }

    /// Lines `first` to `last`, six at most, without the indent of the first.
    fn quote(&self, first: u32, last: u32) -> String {
        let (first, last) = (first as usize, (last as usize).min(first as usize + 5));
        let indent = self.lines[first - 1].len() - self.lines[first - 1].trim_start().len();
        let quoted =
            self.lines[first - 1..last].iter().map(|text| text.get(indent..).unwrap_or(text));
        quoted.collect::<Vec<_>>().join("\n")
    }
}

/// Where imports resolve from, and by file: its path from the root, `/`-separated, and its
/// module, by its names.
struct Layout {
    roots: Vec<SystemPathBuf>,
    files: Vec<(String, Vec<String>)>,
}

impl Layout {
    fn new(root: &SystemPath, paths: &[SystemPathBuf]) -> Layout {
        let relative: Vec<Vec<&str>> = paths
            .iter()
            .map(|path| {
                let relative = path.strip_prefix(root).expect("found below the root");
                relative.components().map(|part| part.as_str()).collect()
            })
            .collect();
        let present: HashSet<String> = relative.iter().map(|parts| parts.join("/")).collect();
        let mut roots = vec![root.to_path_buf()];
        let mut files = Vec::new();
        for parts in &relative {
            // The parts below the innermost `src` directory that is no package.
            let start = (0..parts.len().saturating_sub(1))
                .rev()
                .find(|&at| {
                    parts[at] == "src"
                        && !present.contains(&format!("{}/__init__.py", parts[..=at].join("/")))
                })
                .map_or(0, |at| {
                    let source = root.join(parts[..=at].join("/"));
                    if !roots.contains(&source) {
                        roots.push(source);
                    }
                    at + 1
                });
            let (file, directories) = parts[start..].split_last().expect("a path names a file");
            let mut names: Vec<String> = directories.iter().map(|&part| part.to_owned()).collect();
            let stem = file.strip_suffix(".py").unwrap_or(file);
            if stem != "__init__" {
                names.push(stem.to_owned());
            }
            files.push((parts.join("/"), names));
        }
        Layout { roots, files }
    }
}

/// The node of the module `names` names, made with its packages if it is new.
fn module_node(tree: &mut Tree, names: &[String]) -> NodeId {
    let mut node = Tree::root();
    for (depth, name) in names.iter().enumerate() {
        let kind = if depth == 0 { NodeKind::Package } else { NodeKind::Module };
        node = tree.child(node, kind, name);
        if is_test_module(name) {
            tree.node_mut(node).test = true;
        }
    }
    node
}

fn is_test_module(name: &str) -> bool {
    matches!(name, "tests" | "test" | "conftest")
        || name.starts_with("test_")
        || name.ends_with("_test")
        || name.ends_with("_tests")
}
