//! A project sets lint levels under `[tool.deslopy.lints]`. The rule table supplies the defaults.

use std::collections::BTreeMap;

pub(crate) use crate::rules::Level;
use crate::rules::Lint;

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
        self.0.get(&lint).copied().unwrap_or_else(|| lint.level())
    }
}
