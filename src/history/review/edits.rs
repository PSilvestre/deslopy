//! Map small commits to the present files. Git supplies paths and status, without patch bodies.

use std::collections::{BTreeSet, HashMap};
use std::num::NonZeroU32;
use std::path::Path;
use std::process::Command;

use crate::Error;
use crate::limits::Limit;
use crate::model::{FileId, Model};

use super::super::{MONTH, PATHS, failed};

pub(super) fn log(root: &Path, days: Option<NonZeroU32>) -> Result<String, Error> {
    let mut git = Command::new("git");
    git.current_dir(root).args([
        "log",
        "--no-merges",
        "--date-order",
        "--no-notes",
        "--no-color",
        "--no-ext-diff",
        "--no-show-signature",
        "--relative",
        "--find-renames",
        "--name-status",
        "-z",
        "--format=%x00%ct %H",
    ]);
    if let Some(days) = days {
        git.arg(format!("--since-as-filter={days} days ago"));
    }
    let output = git.arg("--").args(PATHS).output().map_err(failed)?;
    if !output.status.success() {
        return Err(failed(String::from_utf8_lossy(&output.stderr).trim()));
    }
    String::from_utf8(output.stdout).map_err(failed)
}

fn malformed() -> Error {
    Error::new("invalid Git name-status output")
}

/// Traverse renames even in bulk edits. Pure renames do not count as code changes.
fn changed<'a>(
    entries: &'a str,
    paths: &mut HashMap<&'a str, FileId>,
) -> Result<BTreeSet<FileId>, Error> {
    let mut fields = entries.trim_end_matches('\0').split('\0');
    let mut touched = BTreeSet::new();
    let mut width = 0;
    while let Some(status) = fields.next() {
        let path = fields.next().ok_or_else(malformed)?;
        width += 1;
        let status = status.trim_start();
        let file = if status.starts_with('R') {
            let to = fields.next().ok_or_else(malformed)?;
            let id = paths.remove(to);
            if let Some(id) = id {
                paths.insert(path, id);
            }
            id.filter(|_| status != "R100")
        } else if status == "A" {
            paths.remove(path)
        } else {
            paths.get(path).copied()
        };
        touched.extend(file);
    }
    if width > Limit::CouplingFiles.get() {
        touched.clear();
    }
    Ok(touched)
}

pub(super) fn by_file<'a>(
    log: &'a str,
    model: &Model,
    use_months: bool,
) -> Result<Vec<BTreeSet<&'a str>>, Error> {
    let mut paths: HashMap<_, _> =
        model.files.iter().enumerate().map(|(i, f)| (f.path.as_str(), FileId::new(i))).collect();
    let mut commits = Vec::new();
    for record in log.trim_matches('\0').split("\0\0").filter(|s| !s.is_empty()) {
        let (header, entries) = record.split_once('\0').ok_or_else(malformed)?;
        let (time, hash) = header.split_once(' ').ok_or_else(malformed)?;
        let time: i64 = time.parse().map_err(failed)?;
        commits.push((time, hash, changed(entries, &mut paths)?));
    }
    let last = commits.iter().map(|c| c.0).max().unwrap_or_default();
    let months = i64::try_from(Limit::HistoryMonths.get()).unwrap_or(i64::MAX);
    let since = last.saturating_sub(months.saturating_mul(MONTH));
    let mut edits = vec![BTreeSet::new(); model.files.len()];
    for (time, hash, files) in commits {
        if !use_months || time >= since {
            for id in files {
                edits[id.index()].insert(hash);
            }
        }
    }
    Ok(edits)
}
