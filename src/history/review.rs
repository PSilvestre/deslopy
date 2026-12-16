//! Review module boundaries independently of lint levels and baselines.

mod edits;

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use crate::limits::Limit;
use crate::model::{self, FileId, Model};
use crate::{Error, Options, OutputFormat};

type Reads = HashMap<[String; 2], usize>;

fn read_counts(path: &Path) -> Result<Reads, Error> {
    let bad = |message: String| Error::new(format!("{}: {message}", path.display()));
    let file = std::fs::File::open(path).map_err(|e| bad(e.to_string()))?;
    let rows: Vec<(String, String, usize)> =
        serde_json::from_reader(std::io::BufReader::new(file)).map_err(|e| bad(e.to_string()))?;
    let mut counts = Reads::new();
    for (index, (a, b, count)) in rows.into_iter().enumerate() {
        let mut files = [a, b];
        files.sort_unstable();
        let invalid = |why: &str| bad(format!("row {}: {why}", index + 1));
        if files.iter().any(|name| !relative(name)) {
            return Err(invalid("use project-relative paths with / separators"));
        }
        if files[0] == files[1] || count == 0 {
            return Err(invalid("expected two different files and a positive session count"));
        }
        if counts.insert(files, count).is_some() {
            return Err(invalid("duplicate file pair"));
        }
    }
    Ok(counts)
}

fn relative(name: &str) -> bool {
    !name.contains(['\\', '\0'])
        && name.as_bytes().get(1) != Some(&b':')
        && name.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

#[derive(serde::Serialize)]
struct Pair<'a> {
    files: [&'a str; 2],
    edits: [usize; 2],
    joint: usize,
    sessions: Option<usize>,
    example: String,
    commits: Vec<&'a str>,
}

impl Pair<'_> {
    fn total(&self) -> usize {
        self.edits[0] + self.edits[1] - self.joint
    }

    /// Weight the share of joint edits by the support from both sources.
    fn compare(&self, other: &Self) -> Ordering {
        let weight = |pair: &Self| {
            let support = pair.sessions.unwrap_or(pair.joint).min(pair.joint);
            support as u128 * pair.joint as u128
        };
        let left = weight(self) * other.total() as u128;
        let right = weight(other) * self.total() as u128;
        right.cmp(&left).then(other.joint.cmp(&self.joint)).then(self.files.cmp(&other.files))
    }
}

pub(crate) fn review(
    root: &Path,
    project: &toml::Table,
    options: &Options,
    asked: Option<bool>,
) -> Result<bool, Error> {
    if !super::available(root, asked)? {
        return Err(Error::new(
            "coupling review needs Git history. Check history settings and clone depth.",
        ));
    }
    let reads = options.co_reads.as_deref().map(read_counts).transpose()?;
    let log = edits::log(root, options.days)?;
    let model = model::build(
        root,
        project,
        options.python.as_deref(),
        options.scope.as_deref(),
        model::Checks::new(),
    )?;
    if !model.complete {
        eprintln!("{}: incomplete scan, cannot review module coupling", crate::TOOL);
        return Ok(false);
    }
    if let Some(counts) = &reads {
        let paths: std::collections::HashSet<_> =
            model.files.iter().map(|f| f.path.as_str()).collect();
        let stale = counts
            .keys()
            .filter(|pair| pair.iter().any(|name| !paths.contains(name.as_str())))
            .count();
        if stale > 0 {
            eprintln!("{}: skipped {stale} co-read pairs with paths outside the scan", crate::TOOL);
        }
    }
    let edits = edits::by_file(&log, &model, options.days.is_none())?;
    let mut pairs = Vec::new();
    for ([a, b], example) in related(&model) {
        let files = [model.files[a.index()].path.as_str(), model.files[b.index()].path.as_str()];
        let sessions =
            reads.as_ref().and_then(|counts| counts.get(&files.map(str::to_owned))).copied();
        if reads.is_some() && sessions.is_none() {
            continue;
        }
        let (left, right) = (&edits[a.index()], &edits[b.index()]);
        let commits: Vec<_> = left.intersection(right).copied().collect();
        if commits.len() >= Limit::CouplingCommits.get() {
            pairs.push(Pair {
                files,
                edits: [left.len(), right.len()],
                joint: commits.len(),
                sessions,
                example,
                commits,
            });
        }
    }
    pairs.sort_unstable_by(Pair::compare);
    report(&pairs, options);
    Ok(true)
}

fn report(pairs: &[Pair<'_>], options: &Options) {
    if matches!(options.format, OutputFormat::Json) {
        println!("{}", serde_json::to_string_pretty(pairs).expect("pairs serialize to JSON"));
        return;
    }
    let total = pairs.len();
    let shown = if options.full { total } else { total.min(Limit::Shown.get()) };
    println!("{total} module pairs, showing {shown}");
    for p in &pairs[..shown] {
        let [a, b] = p.files;
        let [left, right] = p.edits;
        let sessions = p.sessions.map_or_else(String::new, |n| format!(", {n} sessions"));
        println!(
            "{a} ({left}) + {b} ({right}): {} of {} commits together{sessions}\n  {}",
            p.joint,
            p.total(),
            p.example
        );
    }
}

/// One reference per unordered pair, with the original direction and source line.
fn related(model: &Model) -> BTreeMap<[FileId; 2], String> {
    let owners: HashMap<_, _> =
        model.files.iter().enumerate().map(|(i, f)| (f.module, FileId::new(i))).collect();
    let mut pairs = BTreeMap::new();
    for r in &model.references {
        let target = model.items[r.item.index()].owner;
        if r.from == target || !(model.in_scope(r.from) || model.in_scope(target)) {
            continue;
        }
        let Some(&to) = owners.get(&target) else { continue };
        let mut key = [r.file, to];
        key.sort_unstable_by_key(|id| &model.files[id.index()].path);
        pairs.entry(key).or_insert_with(|| {
            format!("{}:{} → {}", model.files[r.file.index()].path, r.line, model.qualified(r.item))
        });
    }
    pairs
}
