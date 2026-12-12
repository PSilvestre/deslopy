//! How much each lint counts. A project sets it in its `pyproject.toml`, as
//! cargo's `[lints]` table does:
//!
//! ```toml
//! [tool.deslopy.lints]
//! lone-interface = "error"
//! comment-noise = "off"
//! ```
//!
//! An error fails the check. A warning is reported and does not fail it. A
//! lint that is off is not reported. `lone-interface` warns: an interface can
//! be an extension point that nothing uses yet. `navigation` warns: a reader
//! that reaches through a part may have no better way. `repeated-switch`,
//! `copied-override` and `parallel-hierarchy` warn: they propose a design
//! pattern, and the code may be simpler without it. `pass-through-parameter`
//! warns: the value may have no better place. `wall-of-text` warns: a reader
//! may need the text as it is. Experimental lints are off by default. The rest are errors.

use std::collections::BTreeMap;

use crate::lint::Lint;

/// The most first: a report shows the errors first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    Error,
    Warn,
    Off,
}

impl Level {
    /// `error`, `warning` or `none`, as SARIF and rustc write it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warning",
            Level::Off => "none",
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Levels(BTreeMap<Lint, Level>);

impl Levels {
    /// The levels that `project`, a parsed `pyproject.toml`, sets.
    pub(crate) fn read(project: &toml::Table) -> Result<Levels, String> {
        let lints = crate::setting(project, "lints");
        let Some(lints) = lints else { return Ok(Levels::default()) };
        let lints = lints.as_table().ok_or("`tool.deslopy.lints` is no table")?;
        let mut levels = BTreeMap::new();
        for (name, level) in lints {
            let lint = Lint::parse(name)
                .ok_or_else(|| format!("`tool.deslopy.lints`: no lint `{name}`"))?;
            let level = match level.as_str() {
                Some("error") => Level::Error,
                Some("warn") => Level::Warn,
                Some("off") => Level::Off,
                _ => {
                    return Err(format!(
                        "`tool.deslopy.lints.{name}`: \"error\", \"warn\" or \"off\""
                    ));
                }
            };
            levels.insert(lint, level);
        }
        Ok(Levels(levels))
    }

    pub(crate) fn of(&self, lint: Lint) -> Level {
        let default = match lint {
            Lint::LoneInterface
            | Lint::Navigation
            | Lint::PassThroughParameter
            | Lint::RepeatedSwitch
            | Lint::CopiedOverride
            | Lint::ParallelHierarchy
            | Lint::WallOfText => Level::Warn,
            Lint::RepeatedOperation
            | Lint::DataClump
            | Lint::UnusedReturn
            | Lint::RepeatedTraversal
            | Lint::RepeatedAdapter
            | Lint::ConstructorFamily
            | Lint::DataclassCopy
            | Lint::RepeatedStateScope
            | Lint::RepeatedProperty
            | Lint::RepeatedHandlerChain => Level::Off,
            _ => Level::Error,
        };
        self.0.get(&lint).copied().unwrap_or(default)
    }
}
