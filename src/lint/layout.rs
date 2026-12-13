//! `wide-directory` and `long-file`: how the code is laid out in files. A
//! reader takes in a directory by listing it and finds their way in a file by
//! scrolling through it, so each has a most it holds. A directory's members
//! are its Python files and its directories that hold Python files; a file's
//! lines are all of them, blank and comment lines too; test code counts like
//! any other. A directory is in the scope when each of its files is.

use std::collections::{BTreeMap, BTreeSet};

use super::{Diagnostic, Lint, Location, Picture, files_where, listed};
use crate::limits::Limit;
use crate::model::{File, FileId, Model};

fn sources(model: &Model) -> impl Iterator<Item = &File> {
    model
        .files
        .iter()
        .filter(|file| std::path::Path::new(&file.path).extension().is_some_and(|ext| ext == "py"))
}

pub(super) fn check(model: &Model) -> Vec<Diagnostic> {
    let concerned = |file: &File| model.in_scope(file.module);
    let mut diagnostics: Vec<Diagnostic> = model
        .files
        .iter()
        .enumerate()
        .filter(|(_, file)| file.lines > Limit::FileLines.get() && concerned(file))
        .map(|(index, file)| long_file(file, FileId::new(index)))
        .collect();
    // By directory, its members, and whether each file below it is in scope.
    let mut directories: BTreeMap<&str, (BTreeSet<&str>, bool)> = BTreeMap::new();
    for file in sources(model) {
        for (directory, member) in holders(&file.path) {
            let (members, within) =
                directories.entry(directory).or_insert_with(|| (BTreeSet::new(), true));
            members.insert(member);
            *within &= concerned(file);
        }
    }
    diagnostics.extend(
        directories
            .iter()
            .filter(|(_, (members, within))| {
                *within && members.len() > Limit::DirectoryMembers.get()
            })
            .map(|(directory, (members, _))| wide_directory(model, directory, members)),
    );
    diagnostics
}

/// Each directory that holds `path`, outermost first, `""` for the root, with
/// the member it holds `path` by: `src/lint/cycles.rs` is in the root by
/// `src/`, in `src` by `lint/`, and in `src/lint` by `cycles.rs`.
fn holders(path: &str) -> impl Iterator<Item = (&str, &str)> {
    let ends = path.match_indices('/').map(|(at, _)| at + 1).chain([path.len()]);
    let mut start = 0usize;
    ends.map(move |end| {
        let held = (&path[..start.saturating_sub(1)], &path[start..end]);
        start = end;
        held
    })
}

fn long_file(file: &File, id: FileId) -> Diagnostic {
    Diagnostic {
        lint: Lint::LongFile,
        key: file.path.clone(),
        message: format!(
            "`{}` is long: it has {} lines, more than {}",
            file.path,
            file.lines,
            Limit::FileLines.get()
        ),
        location: Some(Location { file: file.path.clone(), line: 1 }),
        notes: Vec::new(),
        picture: Picture::Bar {
            label: "lines".to_owned(),
            length: file.lines,
            most: Limit::FileLines.get(),
        },
        size: file.lines,
        files: BTreeSet::from([id]),
        weight: 0,
    }
}

/// The report of `directory`, which holds `members`.
fn wide_directory(model: &Model, directory: &str, members: &BTreeSet<&str>) -> Diagnostic {
    let inside = if directory.is_empty() { String::new() } else { format!("{directory}/") };
    let shown = if directory.is_empty() { "./" } else { inside.as_str() };
    let (directories, files): (Vec<String>, Vec<String>) =
        members.iter().map(|&member| member.to_owned()).partition(|member| member.ends_with('/'));
    let notes = [(files, "file", "files"), (directories, "directory", "directories")]
        .into_iter()
        .filter(|(names, ..)| !names.is_empty())
        .map(|(names, one, many)| {
            let noun = if names.len() == 1 { one } else { many };
            format!("{} {noun}: {}", names.len(), listed(&names))
        })
        .collect();
    // The file of the package it is, if it is one, else its first file.
    let below = sources(model).map(|file| &file.path).filter(|path| path.starts_with(&inside));
    let declaring = if members.contains("__init__.py") {
        Some(format!("{inside}__init__.py"))
    } else {
        below.min().cloned()
    };
    Diagnostic {
        lint: Lint::WideDirectory,
        key: shown.to_owned(),
        message: format!(
            "`{shown}` is wide: it holds {} files and directories, more than {}",
            members.len(),
            Limit::DirectoryMembers.get()
        ),
        location: declaring.map(|file| Location { file, line: 1 }),
        notes,
        picture: Picture::Bar {
            label: "holds".to_owned(),
            length: members.len(),
            most: Limit::DirectoryMembers.get(),
        },
        size: members.len(),
        files: files_where(model, |file| file.path.starts_with(&inside)),
        weight: 0,
    }
}
