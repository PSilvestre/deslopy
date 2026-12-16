//! What the git history says of the findings. It reads the commits that
//! change the Python files that are not tests, oldest first, once: git
//! writes them while deslopy reads the code.
//!
//! Each finding's weight is how often its code changes: the commits of the
//! last months (the limit `history.months`, from the last commit) that change
//! its files. In each lint, the report shows those that change most first: a
//! problem in code that changes often costs the most. Across lints, the
//! count favors the widest findings, so the order of the lints stays. A note
//! says how many, and for a finding in more than one module, how many of
//! them change two or more of its modules together.
//!
//! For the switches that `repeated-switch` finds, it counts the commits that
//! add a kind and those that add switch code for the kinds there are, in a
//! note. The design must make cheap what grows more often. It finds the kinds
//! by name, as the finding writes them. A kind comes in any file, as a class
//! does in its own. Switch code is in the files of the finding's switches:
//! other code that tests the same names, such as `"weight"`, is not this
//! design. A line is a test when it calls `isinstance`, compares, or is a
//! `case`.
//!
//! An agent that fixes a finding adds commits to the history, and the history
//! must not report the fix. It weighs the findings that
//! the code shows, and a fix removes what the code shows. And it counts
//! growth, not change. A kind is new in the first commit that writes it. A
//! commit adds switch code when it adds more tests of the kinds than it
//! removes. The commit in which the kinds first come counts as none. So code
//! that a commit moves, and a rewrite that removes switches, add nothing.
//!
//! The optional change-coupling check uses function names from Git hunk headers.
//!
//! A project reads its history unless `history = false` in `[tool.deslopy]`.
//! Without `history = true`, a project that is not in a git repository, or
//! whose clone is shallow, reads none, and says nothing of it.

mod coupling;
mod review;

pub(crate) use review::review;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread::JoinHandle;

use crate::limits::Limit;
use crate::lint::Diagnostic;
use crate::model::{FileId, Model, NodeId};
use crate::words::counted;
use crate::{Error, TOOL};

/// The files that the history reads: Python, and not tests, as deslopy reads tests.
const PATHS: [&str; 7] = [
    "*.py",
    ":(exclude,glob)**/test/**",
    ":(exclude,glob)**/tests/**",
    ":(exclude,glob)**/test_*.py",
    ":(exclude,glob)**/*_test.py",
    ":(exclude,glob)**/*_tests.py",
    ":(exclude,glob)**/conftest.py",
];

/// The seconds of a month, on average.
const MONTH: i64 = 2_629_746;

/// By how code writes it: each kind, as a finding and the kind's place in it.
type Written<'m> = HashMap<&'m str, Vec<(usize, usize)>>;

/// What the history holds of the project's files.
pub(crate) struct History {
    /// The commits of the last months, each by the files that it changed.
    recent: Vec<BTreeSet<FileId>>,
    pairs: Vec<Diagnostic>,
}

/// The git log of a project, which git writes while deslopy reads the code.
pub(crate) struct Log {
    asked: Option<bool>,
    /// What git writes, or why it does not.
    written: Option<JoinHandle<Result<String, Error>>>,
}

/// What `history` in `[tool.deslopy]` of `project`, a parsed
/// `pyproject.toml`, says: read the history, do not, or `None` for as it can.
pub(crate) fn asked(project: &toml::Table) -> Result<Option<bool>, String> {
    let set = crate::setting(project, "history");
    set.map(|set| set.as_bool().ok_or("`tool.deslopy.history`: true or false".to_owned()))
        .transpose()
}

/// Starts git on the log of the project at `root`, if `asked`, what
/// [`asked`] says, wants it read.
pub(crate) fn start(root: &Path, asked: Option<bool>) -> Result<Log, Error> {
    if !available(root, asked)? {
        return Ok(Log { asked, written: None });
    }
    let root = root.to_owned();
    Ok(Log { asked, written: Some(std::thread::spawn(move || written(&root))) })
}

fn available(root: &Path, asked: Option<bool>) -> Result<bool, Error> {
    if asked == Some(false) {
        return Ok(false);
    }
    match is_shallow(root) {
        Ok(true) | Err(_) if asked.is_none() => return Ok(false),
        Err(error) => return Err(error),
        Ok(true) => {
            eprintln!("{TOOL}: the git history is shallow: it counts only the commits it holds");
        }
        Ok(false) => {}
    }
    Ok(true)
}

impl Log {
    /// The history, once git has written it, with what it shows of the kinds
    /// of `model`'s findings, if the project reads one.
    pub(crate) fn read(self, model: &mut Model, pairs: bool) -> Result<Option<History>, Error> {
        let Some(written) = self.written else { return Ok(None) };
        match written.join().expect("git's reader does not panic") {
            Ok(log) => Ok(Some(history(model, &log, pairs))),
            Err(_) if self.asked.is_none() => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// Reads `log`, the git log of `model`'s project, and adds to its findings
/// what it shows of their kinds.
fn history(model: &mut Model, log: &str, pairs: bool) -> History {
    let mut written: Written = HashMap::new();
    for (at, finding) in model.findings.iter().enumerate() {
        for (kind, name) in finding.kinds.iter().enumerate() {
            written.entry(name).or_default().push((at, kind));
        }
    }
    let mut changes: Vec<Change> = Vec::new();
    lines(log, |line| {
        if let Line::Commit(time) = line {
            changes.push(Change {
                time,
                files: Vec::new(),
                renames: Vec::new(),
                hits: Vec::new(),
                functions: Vec::new(),
            });
        }
        let Some(change) = changes.last_mut() else { return };
        match line {
            Line::Commit(_) => {}
            Line::File(path) => change.files.push(path),
            Line::Renamed(from, to) => change.renames.push((from, to)),
            Line::Hunk(header) => {
                if pairs
                    && let Some(index) = change.files.len().checked_sub(1)
                    && let Some((_, context)) = header.split_once(" @@ ")
                    && let Some(signature) =
                        context.strip_prefix("def ").or_else(|| context.strip_prefix("async def "))
                    && let Some((name, _)) = signature.split_once('(')
                {
                    change.functions.push((index, name));
                }
            }
            Line::Added(text) => change.note(text, 1, &written),
            Line::Removed(text) => change.note(text, -1, &written),
        }
    });
    let named = named(&changes, model);
    // A kind is the project's, and comes where it comes. A switch is written
    // in the files of its finding.
    let places: Vec<HashSet<FileId>> = (model.findings.iter())
        .map(|finding| std::iter::once(&finding.at).chain(&finding.also).map(|at| at.0).collect())
        .collect();
    let mut counts: Vec<Count> =
        model.findings.iter().map(|finding| Count::new(finding.kinds.len())).collect();
    for (change, files) in changes.iter().zip(&named) {
        let mut commit = Commit::default();
        for hit in &change.hits {
            let switch = files[hit.file].is_some_and(|file| places[hit.at].contains(&file));
            commit.note(hit, switch, &counts);
        }
        commit.close(&mut counts);
    }
    let findings = model.findings.iter_mut().zip(&counts);
    for (finding, count) in findings.filter(|(_, count)| count.started()) {
        finding.notes.push(count.note());
    }
    let last = changes.iter().map(|change| change.time).max().unwrap_or_default();
    let since =
        last - MONTH * i64::try_from(Limit::HistoryMonths.get()).unwrap_or(i64::MAX / MONTH);
    let pairs = if pairs && model.complete {
        coupling::find(model, &changes, &named, since)
    } else {
        Vec::new()
    };
    History { recent: recent(&changes, &named, since), pairs }
}

/// What one commit changed: when, the files it changed, by their names
/// then, the files it renamed, and the kinds its lines write.
struct Change<'a> {
    time: i64,
    files: Vec<&'a str>,
    renames: Vec<(&'a str, &'a str)>,
    hits: Vec<Hit>,
    functions: Vec<(usize, &'a str)>,
}

impl Change<'_> {
    /// Notes the kinds that a line of its last file writes: a line that it
    /// adds (`sign` 1) or removes (`sign` -1).
    fn note(&mut self, line: &str, sign: isize, written: &Written) {
        let Some(file) = self.files.len().checked_sub(1) else { return };
        let mut test = None;
        tokens(line, |token| {
            for &(at, kind) in written.get(token).into_iter().flatten() {
                let test = *test.get_or_insert_with(|| is_test(line));
                self.hits.push(Hit { file, at, kind, sign, test });
            }
        });
    }
}

/// A kind of a finding that a line of a commit writes.
struct Hit {
    /// The file of the line, in [`Change::files`].
    file: usize,
    /// The finding, and the kind in it.
    at: usize,
    kind: usize,
    /// 1 when the commit adds the line, -1 when it removes it.
    sign: isize,
    /// Whether the line tests a value, as [`is_test`] says.
    test: bool,
}

/// By commit, the file of `model` that each of its files is now, if any. A
/// file is known by its name now: the history follows its renames.
fn named(changes: &[Change], model: &Model) -> Vec<Vec<Option<FileId>>> {
    let ids: HashMap<&str, FileId> = (model.files.iter().enumerate())
        .map(|(at, file)| (file.path.as_str(), FileId::new(at)))
        .collect();
    // By a name that a file had, its name now.
    let mut now: HashMap<&str, &str> = HashMap::new();
    let mut named = Vec::new();
    for change in changes.iter().rev() {
        named.push(change.files.iter().map(|path| ids.get(now_of(&now, path)).copied()).collect());
        let renamed: Vec<(&str, &str)> =
            change.renames.iter().map(|&(from, to)| (from, now_of(&now, to))).collect();
        now.extend(renamed);
    }
    named.reverse();
    named
}

/// The name now of the file that had the name `path`, by the renames in `now`.
fn now_of<'a>(now: &HashMap<&'a str, &'a str>, path: &'a str) -> &'a str {
    now.get(path).copied().unwrap_or(path)
}

/// The files of the model that each commit of the last months changed, by
/// their names now, newest first.
fn recent(changes: &[Change], named: &[Vec<Option<FileId>>], since: i64) -> Vec<BTreeSet<FileId>> {
    let recent = changes.iter().zip(named).rev().filter(|(change, _)| change.time >= since);
    recent
        .map(|(_, files)| files.iter().flatten().copied().collect::<BTreeSet<FileId>>())
        .filter(|files| !files.is_empty())
        .collect()
}

impl History {
    /// Gives each of `diagnostics` its weight: the recent commits that
    /// changed its files. Its first note says how many, and how many of them
    /// changed two or more of its modules.
    pub(crate) fn apply(self, model: &Model, diagnostics: &mut Vec<Diagnostic>) {
        diagnostics.extend(self.pairs);
        let module = |file: &FileId| model.files[file.index()].module;
        let months = counted(Limit::HistoryMonths.get(), "month");
        for diagnostic in diagnostics {
            let (mut changed, mut together) = (0, 0);
            for files in &self.recent {
                let touched: BTreeSet<NodeId> = files
                    .iter()
                    .filter(|file| diagnostic.files.contains(file))
                    .map(module)
                    .collect();
                changed += usize::from(!touched.is_empty());
                together += usize::from(touched.len() > 1);
            }
            diagnostic.weight = changed;
            if changed == 0 {
                continue;
            }
            let modules: BTreeSet<NodeId> = diagnostic.files.iter().map(module).collect();
            let together = match modules.len() {
                1 => String::new(),
                count => format!(", {together} of them in 2 or more of its {count} modules"),
            };
            let changed = counted(changed, "commit");
            let note =
                format!("the history: {changed} of the last {months} changed its code{together}");
            diagnostic.notes.insert(0, note);
        }
    }
}

/// What the history shows of the kinds of one finding so far.
struct Count {
    /// By kind: whether a commit wrote it yet.
    born: Vec<bool>,
    /// The commits that add a kind.
    kinds: usize,
    /// The commits that add switch code for the kinds there are.
    switches: usize,
}

impl Count {
    fn new(kinds: usize) -> Count {
        Count { born: vec![false; kinds], kinds: 0, switches: 0 }
    }

    /// The kinds have come: a commit wrote one of them.
    fn started(&self) -> bool {
        self.born.contains(&true)
    }

    fn note(&self) -> String {
        let (kinds, switches) = (self.kinds, self.switches);
        if kinds + switches == 0 {
            return "the history: neither the kinds nor the switches grew since they came"
                .to_owned();
        }
        let faster = match kinds.cmp(&switches) {
            std::cmp::Ordering::Less => "the switches grow faster",
            std::cmp::Ordering::Greater => "the kinds grow faster",
            std::cmp::Ordering::Equal => "both grow alike",
        };
        format!(
            "the history: {} added a kind, and {} added switch code for the kinds there were: {faster}",
            counted(kinds, "commit"),
            counted(switches, "commit")
        )
    }
}

/// What the commit being read does to each finding, by its index.
#[derive(Default)]
struct Commit {
    /// The kinds that it writes first.
    births: HashMap<usize, HashSet<usize>>,
    /// The tests of older kinds that it adds, less those it removes.
    tests: HashMap<usize, isize>,
}

impl Commit {
    /// Notes `hit`, which the commit writes, in a file of its finding's switches when `switch`.
    fn note(&mut self, hit: &Hit, switch: bool, counts: &[Count]) {
        if !counts[hit.at].born[hit.kind] {
            if hit.sign > 0 {
                self.births.entry(hit.at).or_default().insert(hit.kind);
            }
        } else if hit.test && switch {
            *self.tests.entry(hit.at).or_default() += hit.sign;
        }
    }

    /// Adds what the commit did to `counts`, and starts the next commit.
    fn close(&mut self, counts: &mut [Count]) {
        let Commit { births, tests } = std::mem::take(self);
        for (at, count) in counts.iter_mut().enumerate() {
            let born = births.get(&at);
            if count.started() {
                count.kinds += usize::from(born.is_some());
                count.switches += usize::from(tests.get(&at).is_some_and(|&net| net > 0));
            }
            for &kind in born.into_iter().flatten() {
                count.born[kind] = true;
            }
        }
    }
}

/// Whether `line` tests a value: it calls `isinstance`, compares, or is a `case`.
fn is_test(line: &str) -> bool {
    ["isinstance(", "==", "!=", " is ", " in "].iter().any(|op| line.contains(op))
        || line.trim_start().starts_with("case ")
}

/// Calls `each` with the names and strings in `line`: each dotted name
/// with each of its tails, `top.ReduceOp` and `ReduceOp`, and each string in
/// double quotes.
fn tokens(line: &str, mut each: impl FnMut(&str)) {
    let mut rest = line;
    while let Some(start) =
        rest.find(|c: char| c.is_alphanumeric() || c == '_' || c == '"' || c == '\'')
    {
        rest = &rest[start..];
        let quote = rest.chars().next().filter(|&c| c == '"' || c == '\'');
        if let Some(quote) = quote {
            let inner = &rest[1..];
            let (text, after) = inner.split_once(quote).unwrap_or((inner, ""));
            each(&format!("\"{text}\""));
            rest = after;
            continue;
        }
        let end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.'))
            .unwrap_or(rest.len());
        let name = rest[..end].trim_end_matches('.');
        each(name);
        name.match_indices('.').for_each(|(dot, _)| each(&name[dot + 1..]));
        rest = &rest[end..];
    }
}

/// A line of the history that matters.
enum Line<'a> {
    /// The start of the next commit, with its time.
    Commit(i64),
    /// A file that the commit changes, by its name after the commit.
    File(&'a str),
    /// A file that the commit renames: its name before, and after.
    Renamed(&'a str, &'a str),
    Hunk(&'a str),
    Added(&'a str),
    Removed(&'a str),
}

/// What git writes of the commits that change the files of [`PATHS`]
/// below `root`, oldest first.
fn written(root: &Path) -> Result<String, Error> {
    let arguments = [
        "log",
        "--reverse",
        "--no-merges",
        "--find-renames",
        "--unified=0",
        "--relative",
        "--format=%x00%ct",
        "-p",
        "--",
    ];
    let output = Command::new("git")
        .current_dir(root)
        .args(["-c", "core.quotepath=off"])
        .args(arguments)
        .args(PATHS)
        .stderr(Stdio::null())
        .output()
        .map_err(failed)?;
    if !output.status.success() {
        return Err(Error::new(format!("history: git log failed: {}", output.status)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Calls `each` with each line of `log` that matters, in order.
fn lines<'a>(log: &'a str, mut each: impl FnMut(Line<'a>)) {
    let mut header = false;
    let mut renamed = None;
    for line in log.split('\n') {
        if let Some(time) = line.strip_prefix('\0') {
            each(Line::Commit(time.trim().parse().unwrap_or_default()));
        } else if line.starts_with("diff --git ") {
            header = true;
        } else if line.starts_with("@@") {
            header = false;
            each(Line::Hunk(line));
        } else if header {
            if let Some(entry) = file_header(line, &mut renamed) {
                each(entry);
            }
        } else if let Some(added) = line.strip_prefix('+') {
            each(Line::Added(added));
        } else if let Some(removed) = line.strip_prefix('-') {
            each(Line::Removed(removed));
        }
    }
}

/// A deleted file has no current path. Keep its hunks separate from the preceding file.
fn file_header<'a>(line: &'a str, renamed: &mut Option<&'a str>) -> Option<Line<'a>> {
    if let Some(path) = line.strip_prefix("+++ ") {
        return Some(Line::File(path.strip_prefix("b/").unwrap_or(path)));
    }
    if let Some(from) = line.strip_prefix("rename from ") {
        *renamed = Some(from);
        return None;
    }
    let to = line.strip_prefix("rename to ")?;
    Some(Line::Renamed(renamed.take()?, to))
}

/// The error of a git that does not run.
fn failed(error: impl std::fmt::Display) -> Error {
    Error::new(format!("history: git: {error}"))
}

/// Whether the git repository at `root` holds only the latest commits of its history.
fn is_shallow(root: &Path) -> Result<bool, Error> {
    let arguments = ["rev-parse", "--is-shallow-repository"];
    let output = Command::new("git").current_dir(root).args(arguments).output().map_err(failed)?;
    if !output.status.success() {
        let why = String::from_utf8_lossy(&output.stderr);
        return Err(Error::new(format!("history: {}", why.trim())));
    }
    Ok(output.stdout.trim_ascii() == b"true")
}
