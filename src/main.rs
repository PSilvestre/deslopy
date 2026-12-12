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
mod rules;
mod words;

use std::cmp::Reverse;
use std::fmt;
use std::path::PathBuf;
use std::process::ExitCode;

use allow::List;
use levels::{Level, Levels};

pub const TOOL: &str = env!("CARGO_BIN_NAME");

#[derive(Debug)]
pub struct Error(String);

impl Error {
    pub fn new(message: impl Into<String>) -> Error {
        Error(message.into())
    }
}

/// What `[tool.deslopy]` in `project`, a parsed `pyproject.toml`, sets for `key`.
pub(crate) fn setting<'a>(project: &'a toml::Table, key: &str) -> Option<&'a toml::Value> {
    project.get("tool")?.get("deslopy")?.get(key)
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
    baseline: Option<PathBuf>,
    update_baseline: Option<PathBuf>,
    format: OutputFormat,
    full: bool,
    deletion_plan: bool,
    python: Option<PathBuf>,
}

fn usage() -> String {
    format!(
        "\
usage: {TOOL} [package_or_module] [--allow <path>] [--baseline <path>]
       [--update-baseline <path>] [--json | --sarif] [--full] [--python <path>]
       {TOOL} fix [--delete [KEY]] --verify <command> [--verify <command> ...] [--python <path>]
       {TOOL} fix --deletion-plan [--python <path>]

Run the lints in the closest directory with a pyproject.toml.
The experimental fix command checks temporary copies and prints a unified diff.
Use --delete to try deletion groups instead of conversions. Use --deletion-plan to list the groups as JSON.

options:
  <package_or_module>          check only one package or module (e.g. my_package.io)
  --allow <path>               pass the listed exceptions, each with a reason above it
  --baseline <path>            pass the listed known debt; an entry whose finding
                               is gone fails, until its line is removed
  --update-baseline <path>     write the findings that --allow does not pass to <path>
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

/// The argument that names a package or module to check, as the usage writes it.
const SCOPE: &str = "<package_or_module>";

/// The flags, and whether each takes a value.
const FLAGS: [(&str, bool); 7] = [
    ("--allow", true),
    ("--baseline", true),
    ("--update-baseline", true),
    ("--json", false),
    ("--sarif", false),
    ("--full", false),
    ("--python", true),
];

/// Reads the command line: a flag's value is the next word, or follows `=`.
/// No flag may be given more than once.
fn parse_arguments(arguments: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let arguments = match arguments {
        [verb, plan, rest @ ..] if verb == "fix" && plan == "--deletion-plan" => {
            options.deletion_plan = true;
            rest
        }
        _ => arguments,
    };
    let mut given = Vec::new();
    let mut words = arguments.iter().map(String::as_str).peekable();
    while let Some(word) = words.next() {
        if !word.starts_with('-') {
            if options.scope.replace(word.to_owned()).is_some() {
                return Err(format!("unexpected argument '{word}'"));
            }
            given.push(SCOPE);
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
            "--baseline" => options.baseline = Some(PathBuf::from(value)),
            "--update-baseline" => options.update_baseline = Some(PathBuf::from(value)),
            "--json" => options.format = OutputFormat::Json,
            "--sarif" => options.format = OutputFormat::Sarif,
            "--full" => options.full = true,
            "--python" => options.python = Some(PathBuf::from(value)),
            _ => unreachable!("{flag} has no meaning"),
        }
    }
    if options.deletion_plan && given.iter().any(|&flag| flag != "--python") {
        return Err("--deletion-plan accepts only --python".to_owned());
    }
    let exclusive = [
        ("--json", "--sarif"),
        ("--baseline", "--update-baseline"),
        ("--json", "--update-baseline"),
        ("--sarif", "--update-baseline"),
        ("--full", "--json"),
        ("--full", "--sarif"),
        ("--full", "--update-baseline"),
        // A baseline of one package would drop the debt of the others.
        (SCOPE, "--update-baseline"),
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
    if let [verb, rest @ ..] = arguments.as_slice()
        && verb == "fix"
        && rest.iter().any(|a| {
            matches!(a.as_str(), "--delete" | "--verify" | "--help" | "-h")
                || a.starts_with("--verify=")
        })
    {
        return verified_patch(rest);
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
    if options.deletion_plan {
        let checks = model::Checks::from([model::Smell::DeletionCandidate]);
        let model = model::build(&root, &project, options.python.as_deref(), None, checks)?;
        print_deletions(&model);
        return Ok(model.complete);
    }
    let asked = history::asked(&project).map_err(failed)?;
    let log = history::start(&root, asked)?;
    let allow = options.allow.as_deref().map(List::allow).transpose()?;
    let baseline = options.baseline.as_deref().map(List::baseline).transpose()?;
    let scope = options.scope.as_deref();
    let enabled = |lint| levels.of(lint) != Level::Off;
    let checks = lint::checks(enabled);
    let mut model = model::build(&root, &project, options.python.as_deref(), scope, checks)?;
    let history = log.read(&mut model)?;
    let mut all = lint::check(&model, enabled);
    if let Some(history) = &history {
        history.weigh(&model, &mut all);
    }
    all.sort_by(|a, b| {
        let rank =
            |d: &lint::Diagnostic| (levels.of(d.lint), d.lint, Reverse(d.weight), Reverse(d.size));
        rank(a).cmp(&rank(b)).then_with(|| a.key.cmp(&b.key))
    });

    // Severity comes first. At equal severity the specific compatibility report precedes deletion.
    if enabled(lint::Lint::DeletionCandidate) && enabled(lint::Lint::CompatShim) {
        let mut reported = std::collections::HashSet::new();
        all.retain(|d| {
            !matches!(d.lint, lint::Lint::CompatShim | lint::Lint::DeletionCandidate)
                || reported.insert((d.key.clone(), d.location.as_ref().map(|at| at.file.clone())))
        });
    }
    if let Some(path) = options.update_baseline {
        if !model.complete {
            return Err(Error::new(format!(
                "incomplete scan: cannot write baseline {}",
                path.display()
            )));
        }
        let debt: Vec<&lint::Diagnostic> =
            all.iter().filter(|d| !allow.as_ref().is_some_and(|allow| allow.covers(d))).collect();
        let count = allow::write_baseline(&path, &debt)?;
        eprintln!("{TOOL}: wrote {count} entries to {}", path.display());
        return Ok(true);
    }
    let mut reported = all;
    // Only a complete project scan shows which entries are fixed.
    let whole = scope.is_none() && model.complete;
    let allowed = allow.map(|allow| allow.sift(&mut reported, whole));
    let debt = baseline.map(|baseline| baseline.sift(&mut reported, whole));
    let passed = format::Passed { allowed, debt, complete: model.complete };
    let out = match options.format {
        OutputFormat::Text => format::render(&reported, options.full, &levels, &passed),
        OutputFormat::Json => format::render_json(&reported, &levels, &passed),
        OutputFormat::Sarif => format::render_sarif(&reported, &levels, &passed),
    };
    print!("{out}");
    Ok(format::passes(&reported, &levels, &passed))
}

/// Keep a group intact across files. The verifier must never parse human-readable notes.
fn print_deletions(model: &model::Model) {
    use serde_json::json;

    let mut groups = std::collections::BTreeMap::new();
    for hit in &model.findings {
        if hit.smell != model::Smell::DeletionCandidate {
            continue;
        }
        let sites: Vec<_> = std::iter::once(&hit.at)
            .chain(&hit.also)
            .map(|&(file, line)| {
                let file = &model.files[file.index()];
                json!({"file": file.path, "line": line, "module": model.tree.display(file.module)})
            })
            .collect();
        groups.insert(&hit.key, sites);
    }
    println!("{}", json!({"complete": model.complete, "groups": groups}));
}

fn verified_patch(args: &[String]) -> ExitCode {
    let run = || -> Result<_, Error> {
        let failed = |e| Error::new(format!("cannot run fix with Python: {e}"));
        let root = model::root(&std::env::current_dir().map_err(failed)?)?;
        std::process::Command::new(if cfg!(windows) { "python" } else { "python3" })
            .args(["-I", "-c", include_str!("../scripts/verified.py")])
            .arg(std::env::current_exe().map_err(failed)?)
            .args(args)
            .current_dir(root)
            .status()
            .map_err(failed)
    };
    match run() {
        Ok(status) => ExitCode::from(u8::from(!status.success())),
        Err(error) => {
            eprintln!("{TOOL}: {error}");
            ExitCode::from(2)
        }
    }
}
