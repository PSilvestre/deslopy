//! Architectural linter for Python projects: deep modules and narrow
//! interfaces, the rules of `deslop-please`, on ty's view of the code.

mod allow;
mod format;
mod graph;
mod history;
mod levels;
mod limits;
mod lint;
mod model;

use std::cmp::Reverse;
use std::fmt;
use std::path::PathBuf;
use std::process::ExitCode;

use allow::AllowList;
use levels::{Level, Levels};
use limits::Limit;

pub const TOOL: &str = env!("CARGO_BIN_NAME");

#[derive(Debug)]
pub struct Error(String);

impl Error {
    pub fn new(message: impl Into<String>) -> Error {
        Error(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Default)]
enum OutputFormat {
    #[default]
    Text,
    Json,
    Sarif,
}

#[derive(Default)]
struct Options {
    scope: Option<String>,
    allow: Option<PathBuf>,
    update_allow: Option<PathBuf>,
    format: OutputFormat,
    full: bool,
    python: Option<PathBuf>,
}

fn usage() -> String {
    format!(
        "\
usage: {TOOL} [package_or_module] [--allow <path>] [--update-allow <path>]
       [--json | --sarif] [--full] [--python <path>]

Runs the lints on the Python project: the closest directory with a
pyproject.toml.

options:
  <package_or_module>          check only one package or module (e.g. my_package.io)
  --allow <path>               suppress listed existing debt; new errors still fail
  --update-allow <path>        write current diagnostics to <path>
  --json                       write diagnostics as JSON to stdout
  --sarif                      write diagnostics as SARIF 2.1.0 to stdout
  --full                       show all reports, not only those that matter most
  --python <path>              the Python environment or interpreter that imports
                               resolve from
  -V, --version                print the version and exit
  -h, --help                   print this help and exit

A flag's value is the next word, or follows `=`: `--allow=<path>`.
"
    )
}

/// The flags, and whether each takes a value.
const FLAGS: [(&str, bool); 6] = [
    ("--allow", true),
    ("--update-allow", true),
    ("--json", false),
    ("--sarif", false),
    ("--full", false),
    ("--python", true),
];

/// Reads the command line: a flag's value is the next word, or follows `=`.
/// No flag may be given more than once.
fn parse_arguments(arguments: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut given = Vec::new();
    let mut words = arguments.iter().map(String::as_str).peekable();
    while let Some(word) = words.next() {
        if !word.starts_with('-') {
            if options.scope.replace(word.to_owned()).is_some() {
                return Err(format!("unexpected argument '{word}'"));
            }
            continue;
        }
        let (flag, attached) = word.split_once('=').map_or((word, None), |(f, v)| (f, Some(v)));
        let Some(&(flag, takes_value)) = FLAGS.iter().find(|(name, _)| *name == flag) else {
            return Err(format!("unexpected argument '{word}'"));
        };
        if given.contains(&flag) {
            return Err(format!("'{flag}' cannot be given more than once"));
        }
        given.push(flag);
        let value = match (takes_value, attached) {
            (true, Some(value)) => value,
            (true, None) => words
                .next_if(|next| !next.starts_with('-'))
                .ok_or_else(|| format!("'{flag}' needs a value"))?,
            (false, Some(value)) => return Err(format!("'{flag}' takes no value: '{value}'")),
            (false, None) => "",
        };
        if takes_value && value.is_empty() {
            return Err(format!("'{flag}' needs a path"));
        }
        match flag {
            "--allow" => options.allow = Some(PathBuf::from(value)),
            "--update-allow" => options.update_allow = Some(PathBuf::from(value)),
            "--json" => options.format = OutputFormat::Json,
            "--sarif" => options.format = OutputFormat::Sarif,
            "--full" => options.full = true,
            "--python" => options.python = Some(PathBuf::from(value)),
            _ => unreachable!("{flag} has no meaning"),
        }
    }
    let exclusive = [
        ("--json", "--sarif"),
        ("--allow", "--update-allow"),
        ("--json", "--update-allow"),
        ("--sarif", "--update-allow"),
        ("--full", "--json"),
        ("--full", "--sarif"),
        ("--full", "--update-allow"),
    ];
    match exclusive.into_iter().find(|(a, b)| given.contains(a) && given.contains(b)) {
        Some((a, b)) => Err(format!("'{a}' and '{b}' cannot be given together")),
        None => Ok(options),
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if matches!(arguments.as_slice(), [help] if help == "-h" || help == "--help" || help == "help")
    {
        print!("{}", usage());
        return ExitCode::SUCCESS;
    }
    if matches!(
        arguments.as_slice(),
        [version] if version == "-V" || version == "--version" || version == "version"
    ) {
        println!("{TOOL} {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let options = match parse_arguments(&arguments) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{TOOL}: {message}");
            eprint!("{}", usage());
            return ExitCode::from(2);
        }
    };
    match run(options) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{TOOL}: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(options: Options) -> Result<bool, Error> {
    let directory =
        std::env::current_dir().map_err(|e| Error::new(format!("current directory: {e}")))?;
    let root = model::root(&directory)?;
    let pyproject = root.join("pyproject.toml");
    let failed = |why: String| Error::new(format!("{}: {why}", pyproject.display()));
    let text = std::fs::read_to_string(&pyproject).map_err(|e| failed(e.to_string()))?;
    let project: toml::Table = text.parse().map_err(|e: toml::de::Error| failed(e.to_string()))?;
    let levels = Levels::read(&project).map_err(failed)?;
    limits::read(&project).map_err(failed)?;
    let asked = history::asked(&project).map_err(failed)?;
    let log = history::start(&root, asked)?;
    let scope = options.scope.as_deref();
    let mut model = model::build(&root, &project, options.python.as_deref(), scope)?;
    let history = log.read(&mut model)?;
    let mut all = lint::check(&model);
    all.retain(|diagnostic| levels.of(diagnostic.lint) != Level::Off);
    if let Some(history) = &history {
        history.weigh(&model, &mut all);
    }
    // A stable sort: errors first, the order of the lints, and in each lint the code that changes
    // most. Equals keep the order of the lint.
    all.sort_by_key(|d| (levels.of(d.lint), d.lint, Reverse(d.weight)));

    if let Some(path) = options.update_allow {
        let changes = allow::update(&path, &all)?;
        let (removed, added) = (changes.removed.len(), changes.added.len());
        eprintln!(
            "{TOOL}: wrote {} entries to {}: {removed} removed, {added} added",
            changes.entries,
            path.display()
        );
        let removed = changes.removed.iter().map(|line| ('-', line));
        for (sign, line) in removed.chain(changes.added.iter().map(|line| ('+', line))) {
            eprintln!("  {sign} {line}");
        }
        return Ok(true);
    }

    let (reported, fixed_allowed, allow_shown) = match &options.allow {
        Some(path) => {
            let allow = AllowList::read(path)?;
            let fixed = allow.fixed(&all);
            let active: Vec<_> = all.into_iter().filter(|d| !allow.is_allowed(d)).collect();
            (active, fixed, Some(path.display().to_string()))
        }
        None => (all, Vec::new(), None),
    };

    let allow_shown = allow_shown.as_deref();
    let out = match options.format {
        OutputFormat::Text => {
            let shown = if options.full { usize::MAX } else { Limit::Shown.get() };
            format::render(&reported, shown, &levels, &fixed_allowed, allow_shown)
        }
        OutputFormat::Json => format::render_json(&reported, &levels, &fixed_allowed, allow_shown),
        OutputFormat::Sarif => format::render_sarif(&reported, &levels),
    };
    print!("{out}");
    Ok(!reported.iter().any(|diagnostic| levels.of(diagnostic.lint) == Level::Error))
}
