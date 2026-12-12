//! The plain model the graph is built from: the hierarchy, the project's
//! files, the items they define and what each is written for, every reference
//! from code to an item outside `import` statements, and the functions that
//! only wrap others. It also holds the project's README.

mod from_python;
mod tree;

pub(crate) use tree::{NodeId, NodeKind, Tree};

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::Error;

/// The project that holds `start`: the nearest directory upward with a `pyproject.toml`.
pub(crate) fn root(start: &Path) -> Result<PathBuf, Error> {
    let root = start.ancestors().find(|directory| directory.join("pyproject.toml").is_file());
    let missing = || Error::new(format!("{}: no pyproject.toml here or above", start.display()));
    root.map(Path::to_path_buf).ok_or_else(missing)
}

pub(crate) type Experiments = std::collections::BTreeSet<Smell>;

/// The model of the project at `root`, whose `pyproject.toml` is `project`,
/// with the Python environment that `python` names, if it names one, for a
/// run on the package or module that `scope` names.
pub(crate) fn build(
    root: &Path,
    project: &toml::Table,
    python: Option<&Path>,
    scope: Option<&str>,
    experiments: Experiments,
) -> Result<Model, Error> {
    let mut model = from_python::build(root, project, python, scope, experiments)?;
    model.readme = readme(root, &mut model.complete);
    Ok(model)
}

/// The README that GitHub shows: the first of `.github/`, the root and `docs/` that has one.
fn readme(root: &Path, complete: &mut bool) -> Option<Document> {
    [".github/README.md", "README.md", "docs/README.md"].into_iter().find_map(|path| {
        let text = match std::fs::read_to_string(root.join(path)) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("{}: {path}: {error}", crate::TOOL);
                    *complete = false;
                }
                return None;
            }
        };
        Some(Document { path: path.to_owned(), text })
    })
}

#[derive(Debug, Default)]
pub(crate) struct Model {
    /// The run could read its inputs and dependencies.
    pub complete: bool,
    pub tree: Tree,
    /// By [`FileId`].
    pub files: Vec<File>,
    /// By [`ItemId`].
    pub items: Vec<Item>,
    /// From non-test code only: test code is no one's user.
    pub references: Vec<Reference>,
    /// What each wrapper hands on. No chain of forwarders loops.
    pub wrappers: HashMap<ItemId, Wrapper>,
    /// What the front end finds in the code itself, which the graph does not hold.
    pub findings: Vec<Finding>,
    /// By class: the project's classes it inherits from directly. A
    /// subclass has its bases' attributes as they are: no item of its own.
    pub bases: HashMap<ItemId, Vec<ItemId>>,
    pub readme: Option<Document>,
    /// The paragraphs of the comments and docstrings, outside tests.
    pub paragraphs: Vec<Paragraph>,
    /// The package or module that the run reports on, or the whole project.
    /// A finding is about what it holds, and counts what its code does.
    pub scope: Option<NodeId>,
}

impl Model {
    /// Whether the run reports on `node`: it is in the scope.
    pub(crate) fn in_scope(&self, node: NodeId) -> bool {
        self.scope.is_none_or(|scope| self.tree.is_within(node, scope))
    }
}

/// A paragraph of a comment or a docstring.
#[derive(Debug)]
pub(crate) struct Paragraph {
    /// What holds it: `pkg.mod.Class.method`, or `pkg.mod`.
    pub owner: String,
    pub module: NodeId,
    pub file: FileId,
    /// Its first and last lines.
    pub lines: (u32, u32),
    /// Its words, on one line.
    pub text: String,
    /// Its first lines, as written.
    pub quote: String,
}

/// A text for people to read, and its path from the project's root.
#[derive(Debug)]
pub(crate) struct Document {
    pub path: String,
    pub text: String,
}

impl Model {
    /// `pkg.mod.Name` for `item`.
    pub(crate) fn qualified(&self, item: ItemId) -> String {
        let item = &self.items[item.index()];
        format!("{}.{}", self.tree.display(item.owner), item.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct FileId(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ItemId(u32);

#[derive(Debug)]
pub(crate) struct File {
    /// Relative to the project's root, `/`-separated.
    pub path: String,
    pub module: NodeId,
    /// Every line of its text, blank and comment lines too.
    pub lines: usize,
}

#[derive(Debug)]
pub(crate) struct Item {
    /// How its module writes it: `RunQueue`, `RunQueue.push`, `RunQueue.items`.
    pub name: String,
    /// The module it is written in.
    pub owner: NodeId,
    pub kind: ItemKind,
    /// The class it is written in, for a method, an attribute or a nested
    /// class. `None` for a module's own item.
    pub parent: Option<ItemId>,
    /// A method that implements a protocol: a dunder such as `__len__`, or
    /// one marked `@override`. Its callers do not name it.
    pub protocol: bool,
    /// A method that works on an instance: not a static or class method, not
    /// a constructor (`__init__`, `__new__`, `__post_init__`), which only
    /// sets the attributes up, and not a property of a value class.
    pub takes_self: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ItemKind {
    /// A class or a type alias.
    Type,
    Function,
    /// An attribute of a class: assigned in its body or on `self` in a method.
    Field,
    /// A module's variable.
    Constant,
}

#[derive(Debug)]
pub(crate) struct Reference {
    pub file: FileId,
    pub line: u32,
    /// The module it is written in.
    pub from: NodeId,
    /// The innermost item whose definition holds it: a function, class,
    /// attribute or constant. `None` in a module's own statements.
    pub holder: Option<ItemId>,
    pub item: ItemId,
    /// For an attribute: what the code does with its value. For a call of
    /// an accessor: the same with what the call hands out.
    pub read: Read,
}

/// What code does with the value of an attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Read {
    /// It writes the attribute, or uses a value that it can change.
    Works,
    /// It only reads a value that it can not change: an immutable one (a
    /// number, text, `None`, or a tuple of these), one of a read-only type
    /// (`Mapping`), a field of a value class, or a copy that it takes.
    Copies,
    /// An owner copies its field's immutable value directly into a result.
    Returns,
    /// It reaches through an object of a class of the project to one of
    /// that object's members, `holder.part.method()`, or hands the object
    /// to a call, `f(holder.part)`.
    Navigates,
}

/// Slop in the code itself, found where it is written.
#[derive(Debug)]
pub(crate) struct Finding {
    pub smell: Smell,
    /// What it is about, stable for the allow file: `pkg.mod.old_name`.
    pub key: String,
    pub message: String,
    /// The module it is written in.
    pub module: NodeId,
    /// Where it is written first, and the lines there.
    pub at: (FileId, u32),
    pub quote: String,
    /// Its other places. For a parameter: the calls of its function.
    pub also: Vec<(FileId, u32)>,
    /// What this finding alone proposes, before the help of its smell.
    pub notes: Vec<String>,
    /// The kinds that a switch tests, as code writes them: `ReduceOp`,
    /// `HolderKind.CODING`, `"fast"`. The history finds them in each
    /// commit's lines.
    pub kinds: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Smell {
    /// Code kept only for old callers.
    CompatShim,
    /// A parameter that lets in `None`, which no call passes.
    OverValidation,
    /// A check whose answer the types give.
    DecidedCheck,
    /// A check of whether a class of the project has an attribute, which its type says.
    AttributeCheck,
    /// A guard against the failed import of a module that the project always has.
    ImportGuard,
    /// A comment a reader cannot use.
    CommentNoise,
    /// An abstract class with one implementation.
    LoneInterface,
    /// A class that makes its callers call its methods in an order.
    TemporalInterface,
    /// A parameter that a function branches on, which each call writes as a literal.
    LiteralFlag,
    /// A parameter that functions in a row hand on, and none of them uses.
    PassThrough,
    /// A class whose `__init__` sets up more attributes than a reader can follow.
    WideClass,
    /// Subclasses of one class told apart with `isinstance` in several functions.
    TypeSwitch,
    /// The members of one enum switched on in several functions.
    MemberSwitch,
    /// Switches over the same strings in several functions.
    StringSwitch,
    /// Overrides in sibling classes that repeat the same statements.
    CopiedOverride,
    /// Two classes whose subclasses come in pairs, one in each for each kind.
    ParallelHierarchy,
    /// A test that waits for real time to pass, or reads the real clock.
    TimeInTest,
    RepeatedOperation,
    DataClump,
    UnusedReturn,
    RepeatedTraversal,
    RepeatedAdapter,
    ConstructorFamily,
    DataclassCopy,
    RepeatedStateScope,
    RepeatedProperty,
    RepeatedHandlerChain,
}

/// A function that adds nothing of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Wrapper {
    /// Calls `target` and nothing else, passing its parameters on.
    /// `fields`: the attributes of `self` it calls that function on.
    Forwarder { target: ItemId, fields: Vec<ItemId> },
    /// Hands out or overwrites attributes of `self`, computing nothing:
    /// `lent` are those it hands out or overwrites, `copied` those whose
    /// values are immutable. `to_read`: it overwrites nothing, so code that
    /// calls it does with the attributes what it does with the call.
    Accessor { lent: Vec<ItemId>, copied: Vec<ItemId>, to_read: bool },
}

impl FileId {
    pub(crate) fn new(index: usize) -> FileId {
        FileId(u32::try_from(index).expect("fewer than 2^32 files"))
    }

    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}

impl ItemId {
    pub(crate) fn new(index: usize) -> ItemId {
        ItemId(u32::try_from(index).expect("fewer than 2^32 items"))
    }

    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }
}
