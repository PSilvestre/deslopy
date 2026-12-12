//! The lints. `module-cycle` reads which modules use which, by where code is
//! written; `tangle`, `field-leak`, `navigation` and `shallow-module` read the
//! graph of which things know which, wherever they are written; `wide-directory`
//! and `long-file` read how the files are laid out; `wall-of-text` reads the README,
//! and the comments and docstrings that the front end finds.
//! The other lints report what the front end finds in the code itself.

mod cycles;
mod layout;
mod leaks;
mod prose;
mod shallow;
mod smells;
mod tangles;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::graph::{Graph, ThingId};
use crate::limits::Limit;
use crate::model::{File, FileId, ItemId, Model, NodeId, Reference};
use crate::words::{counted, listed};

pub(crate) use smells::experiments;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Lint {
    ModuleCycle,
    Tangle,
    FieldLeak,
    Navigation,
    ShallowModule,
    WideDirectory,
    LongFile,
    CompatShim,
    OverValidation,
    CommentNoise,
    LoneInterface,
    TemporalInterface,
    LiteralFlag,
    PassThroughParameter,
    WideClass,
    RepeatedSwitch,
    CopiedOverride,
    ParallelHierarchy,
    WallOfText,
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

impl Lint {
    pub(crate) const ALL: [Lint; 30] = [
        Lint::ModuleCycle,
        Lint::Tangle,
        Lint::FieldLeak,
        Lint::Navigation,
        Lint::ShallowModule,
        Lint::WideDirectory,
        Lint::LongFile,
        Lint::CompatShim,
        Lint::OverValidation,
        Lint::CommentNoise,
        Lint::LoneInterface,
        Lint::TemporalInterface,
        Lint::LiteralFlag,
        Lint::PassThroughParameter,
        Lint::WideClass,
        Lint::RepeatedSwitch,
        Lint::CopiedOverride,
        Lint::ParallelHierarchy,
        Lint::WallOfText,
        Lint::TimeInTest,
        Lint::RepeatedOperation,
        Lint::DataClump,
        Lint::UnusedReturn,
        Lint::RepeatedTraversal,
        Lint::RepeatedAdapter,
        Lint::ConstructorFamily,
        Lint::DataclassCopy,
        Lint::RepeatedStateScope,
        Lint::RepeatedProperty,
        Lint::RepeatedHandlerChain,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Lint::ModuleCycle => "module-cycle",
            Lint::Tangle => "tangle",
            Lint::FieldLeak => "field-leak",
            Lint::Navigation => "navigation",
            Lint::ShallowModule => "shallow-module",
            Lint::WideDirectory => "wide-directory",
            Lint::LongFile => "long-file",
            Lint::CompatShim => "compat-shim",
            Lint::OverValidation => "over-validation",
            Lint::CommentNoise => "comment-noise",
            Lint::LoneInterface => "lone-interface",
            Lint::TemporalInterface => "temporal-interface",
            Lint::LiteralFlag => "literal-flag",
            Lint::PassThroughParameter => "pass-through-parameter",
            Lint::WideClass => "wide-class",
            Lint::RepeatedSwitch => "repeated-switch",
            Lint::CopiedOverride => "copied-override",
            Lint::ParallelHierarchy => "parallel-hierarchy",
            Lint::WallOfText => "wall-of-text",
            Lint::RepeatedOperation => "repeated-operation",
            Lint::DataClump => "data-clump",
            Lint::UnusedReturn => "unused-return-value",
            Lint::RepeatedTraversal => "repeated-traversal",
            Lint::RepeatedAdapter => "repeated-adapter",
            Lint::ConstructorFamily => "constructor-family",
            Lint::DataclassCopy => "dataclass-copy",
            Lint::RepeatedStateScope => "repeated-state-scope",
            Lint::RepeatedProperty => "repeated-property",
            Lint::RepeatedHandlerChain => "repeated-handler-chain",
            Lint::TimeInTest => "time-in-test",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Lint> {
        Lint::ALL.into_iter().find(|lint| lint.name() == name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Location {
    pub file: String,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Diagnostic {
    pub lint: Lint,
    /// Stable identifier used in the allow file.
    pub key: String,
    pub message: String,
    pub location: Option<Location>,
    pub notes: Vec<String>,
    pub picture: Picture,
    /// How much it spans: the modules, things, places, functions or lines.
    /// In its lint, the largest come first.
    pub size: usize,
    /// The files of the code it is about: those that a fix changes.
    pub files: BTreeSet<FileId>,
    /// How often its code changes: with the history, the recent commits
    /// that changed its files. Those that change most come first.
    pub weight: usize,
}

/// Each client module's access sites and callers, with modules in scope first.
pub(crate) type ClientSites = BTreeMap<(bool, String), Vec<(Location, String)>>;

/// Why a report is a problem, drawn under its notes: the shape of what it
/// found, at a size a reader takes in at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Picture {
    /// Members that know each other in a circle, from the suggested cut: each
    /// step's member knows the next step's, and the last step's the first's.
    /// `rest` says what of the whole the circle leaves out.
    Circle { steps: Vec<Step>, rest: Option<String> },
    /// A field, `owner`'s, and the modules whose code works on it, with how
    /// many places in each, most first; then what of its other fields is
    /// known outside, and what is kept.
    Spread { owner: String, field: String, clients: ClientSites, others: Vec<String> },
    /// How many functions a module shows and hides, and each list it is
    /// learned by that is longer than a reader holds in mind.
    Lists { shown: usize, hidden: usize, lists: Vec<(String, usize)> },
    /// How much there is of what has a most: a directory's files and
    /// directories, a file's lines.
    Bar { label: String, length: usize, most: usize },
    /// The lines of code a report is about, as written.
    Quote(Vec<String>),
}

/// A member of a circle, and its tie to the next one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    pub member: String,
    /// Where the tie is first written.
    pub site: Location,
    /// What of the next member the code there uses: `listen uses Stream`.
    pub uses: String,
}

/// Every lint over `model`, of what its scope holds.
pub(crate) fn check(model: &Model) -> Vec<Diagnostic> {
    let graph = Graph::new(model);
    let mut diagnostics = cycles::check(model);
    diagnostics.extend(tangles::check(model, &graph));
    diagnostics.extend(leaks::check(model, &graph));
    diagnostics.extend(shallow::check(model, &graph));
    diagnostics.extend(layout::check(model));
    diagnostics.extend(prose::check(model));
    diagnostics.extend(smells::check(model));
    diagnostics
}

/// The references by which one member of a circle knows another.
#[derive(Default)]
struct Tie {
    items: BTreeSet<ItemId>,
    /// The items whose code holds them.
    holders: BTreeSet<ItemId>,
    /// By each module it is written in, as its report counts them, its
    /// first site there.
    written: BTreeMap<NodeId, (String, u32)>,
}

impl Tie {
    /// Adds `reference`, which is to `item` or to a wrapper of it, written in
    /// `module`.
    fn add(&mut self, model: &Model, item: ItemId, reference: &Reference, module: NodeId) {
        self.items.insert(item);
        self.holders.extend(reference.holder);
        let path = &model.files[reference.file.index()].path;
        let site = (path.clone(), reference.line);
        let first = self.written.entry(module).or_insert_with(|| site.clone());
        if site < *first {
            *first = site;
        }
    }

    /// How many items it ties by: what cutting it takes.
    fn cost(&self) -> usize {
        self.items.len()
    }

    fn site(&self) -> Location {
        let (file, line) = self.written.values().min().expect("a tie has a site");
        Location { file: file.clone(), line: *line }
    }

    /// `src/kinds.py:2:1: `kinds` uses `socket` by 1 item: LIMIT`, and the
    /// first site in each other module it is written in.
    fn note(&self, model: &Model, verb: &str, (from, to): &(String, String)) -> String {
        let site = self.site();
        let firsts: BTreeSet<&(String, u32)> = self.written.values().collect();
        let elsewhere: Vec<String> = firsts
            .into_iter()
            .filter(|(file, line)| (file, *line) != (&site.file, site.line))
            .map(|(file, line)| clickable(&Location { file: file.clone(), line: *line }))
            .collect();
        let also = if elsewhere.is_empty() {
            String::new()
        } else {
            format!("; also at {}", listed(&elsewhere))
        };
        format!(
            "{}: `{from}` {verb} `{to}` by {}: {}{also}",
            clickable(&site),
            counted(self.items.len(), "item"),
            listed(&names(model, &self.items))
        )
    }

    /// The step of a circle from `member`, whose code it is in: what it
    /// uses of the next, and the item whose code does, when that is one.
    fn step(&self, model: &Model, member: &str) -> Step {
        let items = listed(&names(model, &self.items));
        let uses = match &names(model, &self.holders)[..] {
            [holder] => format!("{holder} uses {items}"),
            _ => format!("uses {items}"),
        };
        Step { member: member.to_owned(), site: self.site(), uses }
    }
}

fn names(model: &Model, items: &BTreeSet<ItemId>) -> Vec<String> {
    items.iter().map(|item| model.items[item.index()].name.clone()).collect()
}

/// What is reported of a circle of `members` `noun`s, by the ties between
/// them. Draw the shortest circle through the first tie. Prefer a cheap tie that breaks
/// a large group into smaller parts.
fn circle_report(
    model: &Model,
    verb: &str,
    noun: &str,
    members: usize,
    mut ties: Vec<((String, String), &Tie)>,
) -> (Option<Location>, Vec<String>, Picture) {
    ties.sort_by(|(a, tie_a), (b, tie_b)| (tie_a.cost(), a).cmp(&(tie_b.cost(), b)));
    let mut notes = Vec::new();
    if members > Limit::HeldInMind.get()
        && let Some((cut, largest)) = best_cut(&ties)
    {
        ties[..=cut].rotate_right(1);
        let ((from, to), tie) = &ties[0];
        let effect = match largest {
            0 => "break every circle in this group".to_owned(),
            n => format!(
                "reduce the largest group of mutually dependent members from {members} to {n}"
            ),
        };
        notes.push(format!(
            "{}: removing the tie from `{from}` to `{to}` would {effect}",
            clickable(&tie.site())
        ));
    }
    notes.extend(
        ties.iter().take(Limit::HeldInMind.get()).map(|(names, tie)| tie.note(model, verb, names)),
    );
    if ties.len() > Limit::HeldInMind.get() {
        notes.push(format!("and {}", counted(ties.len() - Limit::HeldInMind.get(), "more tie")));
    }
    let circle = shortest_circle(&ties);
    let steps = circle
        .iter()
        .map(|&at| {
            let ((user, _), tie) = &ties[at];
            tie.step(model, user)
        })
        .collect();
    let left_out: Vec<String> = [
        (members - circle.len(), format!("more {noun}")),
        (ties.len() - circle.len(), "more tie".to_owned()),
    ]
    .into_iter()
    .filter(|&(count, _)| count > 0)
    .map(|(count, noun)| counted(count, &noun))
    .collect();
    let rest = (!left_out.is_empty()).then(|| format!("not drawn: {}", left_out.join(", ")));
    let picture = Picture::Circle { steps, rest };
    (ties.first().map(|(_, tie)| tie.site()), notes, picture)
}

/// Of the ties in the report, the one whose removal leaves the smallest cyclic component.
fn best_cut(ties: &[((String, String), &Tie)]) -> Option<(usize, usize)> {
    let mut ids = BTreeMap::new();
    let mut id = |name| {
        let next = ids.len();
        *ids.entry(name).or_insert(next)
    };
    let edges: Vec<_> = ties.iter().map(|((from, to), _)| (id(from), id(to))).collect();
    let mut graph = vec![Vec::new(); ids.len()];
    for &(from, to) in &edges {
        graph[from].push(to);
    }
    edges
        .iter()
        .take(Limit::HeldInMind.get())
        .enumerate()
        .filter_map(|(cut, &(from, to))| {
            graph[from].retain(|&target| target != to);
            let largest = crate::graph::circles(&graph).iter().map(Vec::len).max().unwrap_or(0);
            graph[from].push(to);
            (largest < graph.len()).then_some((cut, largest))
        })
        .min_by_key(|&(cut, largest)| (largest, cut))
}

/// The shortest circle through the first of `ties`, each by the names of the
/// two it ties: the indexes of the ties it takes, in order, the first first.
/// Of two as short, it takes the cheaper ties, which come first.
fn shortest_circle<T>(ties: &[((String, String), T)]) -> Vec<usize> {
    let ((start, end), _) = &ties[0];
    // By member, the tie it was first reached by, going out from `end`.
    let mut reached: BTreeMap<&str, Option<usize>> = BTreeMap::from([(end.as_str(), None)]);
    let mut queue = VecDeque::from([end.as_str()]);
    while let Some(at) = queue.pop_front().filter(|&at| at != start) {
        for (index, ((from, to), _)) in ties.iter().enumerate() {
            if from == at && !reached.contains_key(to.as_str()) {
                reached.insert(to, Some(index));
                queue.push_back(to);
            }
        }
    }
    let mut circle = vec![];
    let mut at = start.as_str();
    while let Some(&Some(index)) = reached.get(at) {
        circle.push(index);
        at = &ties[index].0.0;
    }
    circle.push(0);
    circle.reverse();
    circle
}

/// `file:line:1`, the shape rustc writes, so terminals and editors link it.
pub(crate) fn clickable(location: &Location) -> String {
    format!("{}:{}:1", location.file, location.line)
}

/// The files of `model` that `holds` holds.
fn files_where(model: &Model, holds: impl Fn(&File) -> bool) -> BTreeSet<FileId> {
    let files = model.files.iter().enumerate();
    files.filter(|(_, file)| holds(file)).map(|(index, _)| FileId::new(index)).collect()
}

/// `my_package.kinds.Ready`: where a thing is defined, and its name there.
fn full_name(model: &Model, graph: &Graph, thing: ThingId) -> String {
    let thing = &graph.things[thing.index()];
    format!("{}.{}", model.tree.display(thing.home), model.items[thing.item.index()].name)
}

/// The first line of `module`'s file, if it has one: a namespace package has none.
fn module_location(model: &Model, module: NodeId) -> Option<Location> {
    model
        .files
        .iter()
        .find(|file| file.module == module)
        .map(|file| Location { file: file.path.clone(), line: 1 })
}
