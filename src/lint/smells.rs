//! What the front end finds in the code itself. Each is reported where it is
//! first written, with the line there.

use super::{Diagnostic, Lint, Location, Picture, clickable, listed};
use crate::model::{FileId, Model, Smell};

pub(crate) fn experiments(enabled: impl Fn(Lint) -> bool) -> crate::model::Experiments {
    [
        Smell::RepeatedOperation,
        Smell::DataClump,
        Smell::UnusedReturn,
        Smell::RepeatedTraversal,
        Smell::RepeatedAdapter,
        Smell::ConstructorFamily,
        Smell::DataclassCopy,
        Smell::RepeatedStateScope,
        Smell::RepeatedProperty,
        Smell::RepeatedHandlerChain,
    ]
    .into_iter()
    .filter(|&smell| enabled(reported(smell).0))
    .collect()
}

/// A report of each finding in scope.
pub(super) fn check(model: &Model) -> Vec<Diagnostic> {
    let location = |(file, line): (FileId, u32)| Location {
        file: model.files[file.index()].path.clone(),
        line,
    };
    model
        .findings
        .iter()
        .filter(|finding| model.in_scope(finding.module))
        .map(|finding| {
            let (lint, places, help) = reported(finding.smell);
            let also: Vec<String> =
                finding.also.iter().map(|&place| clickable(&location(place))).collect();
            let mut notes = Vec::new();
            if !also.is_empty() {
                notes.push(format!("{places} {}", listed(&also)));
            }
            notes.extend(finding.notes.iter().cloned());
            notes.push(help.to_owned());
            Diagnostic {
                lint,
                key: finding.key.clone(),
                message: finding.message.clone(),
                location: Some(location(finding.at)),
                notes,
                picture: Picture::Quote(finding.quote.lines().map(str::to_owned).collect()),
                size: 1 + finding.also.len(),
                files: [finding.at].iter().chain(&finding.also).map(|&(file, _)| file).collect(),
                weight: 0,
            }
        })
        .collect()
}

/// The lint that reports `smell`, the words before its other places, and its help.
fn reported(smell: Smell) -> (Lint, &'static str, &'static str) {
    match smell {
        Smell::CompatShim => {
            (Lint::CompatShim, "also at", "move its callers to what replaces it, then remove it")
        }
        Smell::OverValidation => (
            Lint::OverValidation,
            "its calls are at",
            "take None out of its type, and remove the checks for None",
        ),
        Smell::DecidedCheck => (
            Lint::OverValidation,
            "the same check is at",
            "the type and the check disagree: if the type is right, remove the check; if a value can break the type, fix the type, or check the value once where it enters the project and give it a type that says so",
        ),
        Smell::AttributeCheck => (
            Lint::OverValidation,
            "also at",
            "let the classes say it: an attribute in the class, or a method they override",
        ),
        Smell::ImportGuard => (
            Lint::OverValidation,
            "also at",
            "import it without the guard, and remove the code for its absence",
        ),
        Smell::CommentNoise => {
            (Lint::CommentNoise, "also at", "say in words what the code means, or why it is so")
        }
        Smell::DataclassCopy => {
            (Lint::DataclassCopy, "also at", "consider dataclasses.replace for the changed field")
        }
        Smell::RepeatedStateScope => (
            Lint::RepeatedStateScope,
            "also at",
            "share a context manager that restores the saved value on every exit",
        ),
        Smell::RepeatedProperty => (
            Lint::RepeatedProperty,
            "also at",
            "consider a shared descriptor that preserves field types and documentation",
        ),
        Smell::RepeatedHandlerChain => (
            Lint::RepeatedHandlerChain,
            "also at",
            "share the ordered calls and stop at the first result other than None",
        ),
        Smell::RepeatedTraversal => (
            Lint::RepeatedTraversal,
            "the other sites are at",
            "share an iterator that yields each node before it reads its children",
        ),
        Smell::RepeatedAdapter => (
            Lint::RepeatedAdapter,
            "the other sites are at",
            "share the translation in one function, preserving its error handling",
        ),
        Smell::ConstructorFamily => (
            Lint::ConstructorFamily,
            "the other sites are at",
            "select the constructors together and pass each caller the constructor it needs",
        ),
        Smell::RepeatedOperation => (
            Lint::RepeatedOperation,
            "the other clients are at",
            "give the receiver one method for the shared operation",
        ),
        Smell::DataClump => (
            Lint::DataClump,
            "the values travel through",
            "consider one value object for the group if the values describe one concept",
        ),
        Smell::UnusedReturn => (
            Lint::UnusedReturn,
            "the calls are at",
            "check whether callers missed the result, or simplify the return while preserving side effects",
        ),
        Smell::LiteralFlag => (
            Lint::LiteralFlag,
            "the calls that set it are at",
            "give each value its own function, or remove the branch that no call takes",
        ),
        Smell::TimeInTest => (
            Lint::TimeInTest,
            "it uses the clock at",
            "let the code tell the test its timing: give it something to wait on that says the work is done, or a clock that the test sets",
        ),
        Smell::PassThrough => (
            Lint::PassThroughParameter,
            "it is handed on at",
            "let the function that uses it get it another way: from an object that it already has, or from one context object that the chain hands on in place of many values",
        ),
        Smell::TemporalInterface => (
            Lint::TemporalInterface,
            "also at",
            "set it in `__init__`, or let one method do the steps in order",
        ),
        Smell::WideClass => (
            Lint::WideClass,
            "also at",
            "give each group of attributes that go together a class of its own",
        ),
        Smell::TypeSwitch => (
            Lint::RepeatedSwitch,
            "the others are at",
            "if the switches grow faster than the kinds, keep the functions and end each switch with `assert_never`, so that a type checker finds each switch that a new kind misses; if the kinds grow faster, give the base class a method for each switch, and let each subclass override it (the history tells which grows)",
        ),
        Smell::MemberSwitch => (
            Lint::RepeatedSwitch,
            "the others are at",
            "if the switches grow faster than the kinds, end each switch with `assert_never`; if the kinds grow faster, give each kind a class with a method for each switch (State or Strategy) (the history tells which grows)",
        ),
        Smell::StringSwitch => (
            Lint::RepeatedSwitch,
            "the others are at",
            "if the switches grow faster than the kinds, make the kinds an enum and end each switch with `assert_never`; if the kinds grow faster, give each kind a class with a method for each switch (State or Strategy) (the history tells which grows)",
        ),
        Smell::CopiedOverride => (
            Lint::CopiedOverride,
            "the others are at",
            "move the shared statements into the base class, and let each subclass override only the step that differs (Template Method)",
        ),
        Smell::ParallelHierarchy => (
            Lint::ParallelHierarchy,
            "the other classes are at",
            "merge each pair into one class, or let each class of one hierarchy hold one of the other as a part (Bridge)",
        ),
        Smell::LoneInterface => (
            Lint::LoneInterface,
            "its implementation is at",
            "use the implementation in its place until a second one comes",
        ),
    }
}
