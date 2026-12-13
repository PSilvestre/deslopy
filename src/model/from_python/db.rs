//! The database ty reads a project through: the files on disk, the project's Python environment,
//! the bundled typeshed, and the roots imports resolve from. It infers the return types of the
//! project's unannotated functions too, and checks nothing.

use std::collections::HashSet;
use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ruff_db::files::{File, Files, system_path_to_file};
use ruff_db::parsed::{ParsedModuleRef, parsed_module};
use ruff_db::source::{SourceText, line_index};
use ruff_db::system::walk_directory::WalkState;
use ruff_db::system::{OsSystem, System, SystemPath, SystemPathBuf};
use ruff_db::vendored::VendoredFileSystem;
use ty_module_resolver::{FallibleStrategy, SearchPathSettings};
use ty_python_core::program::ProgramSettings;
use ty_python_core::{Program, ProgramFile};
use ty_python_semantic::dependency::DependencyMetadata;
use ty_python_semantic::lint::{LintRegistry, RuleSelection};
use ty_python_semantic::types::check_types;
use ty_python_semantic::{
    AnalysisSettings, PythonEnvironment, PythonVersionWithSource, ReturnTypeInference,
    SemanticModel, SysPrefixPathOrigin, default_lint_registry,
};

use crate::Error;

fn api_page(root: &SystemPath, path: &SystemPath) -> bool {
    let relative = path.strip_prefix(root).expect("found below the root");
    matches!(relative.as_str(), "README.md" | "README.rst")
        || relative.starts_with("doc")
        || relative.starts_with("docs")
}

#[salsa::db]
#[derive(Clone)]
pub(super) struct Db {
    storage: salsa::Storage<Self>,
    files: Files,
    system: OsSystem,
    vendored: VendoredFileSystem,
    settings: Arc<ProgramSettings>,
    /// No rules: deslopy reads what ty infers, and reports none of ty's diagnostics.
    rules: Arc<RuleSelection>,
    /// How ty reads the project's files: it infers the return type of a function without one.
    analysis: Arc<AnalysisSettings>,
    /// How ty reads the other files, those of the environment: as `ty check` does.
    library: Arc<AnalysisSettings>,
    /// The project's files.
    project: Arc<HashSet<File>>,
}

impl Db {
    pub(super) fn new(root: &SystemPath) -> Db {
        let vendored = ty_vendored::file_system().clone();
        let analysis = AnalysisSettings {
            return_type_inference: ReturnTypeInference::Always,
            ..Default::default()
        };
        Db {
            storage: salsa::Storage::new(None),
            files: Files::default(),
            system: OsSystem::new(root),
            settings: Arc::new(ProgramSettings::empty(&vendored)),
            vendored,
            rules: Arc::default(),
            analysis: Arc::new(analysis),
            library: Arc::default(),
            project: Arc::default(),
        }
    }

    /// Python sources, invariants and API pages share the same ignore rules and directory walk.
    pub(super) fn project_files(
        &self,
        root: &SystemPath,
    ) -> (Vec<SystemPathBuf>, Vec<SystemPathBuf>, Vec<SystemPathBuf>, bool) {
        let complete = AtomicBool::new(true);
        let found = Mutex::new(Vec::new());
        let pages = Mutex::new(Vec::new());
        let declarations = Mutex::new(Vec::new());
        self.system.walk_directory(root).standard_filters(true).run(|| {
            Box::new(|entry| {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        eprintln!("{}: {error}", crate::TOOL);
                        complete.store(false, Ordering::Relaxed);
                        return WalkState::Continue;
                    }
                };
                let path = entry.path();
                if entry.file_type().is_directory()
                    && path.join("pyvenv.cfg").as_std_path().exists()
                {
                    return WalkState::Skip;
                }
                if entry.file_type().is_file() {
                    let files = match path.extension() {
                        Some("py") => &found,
                        Some("toml") if path.file_name() == Some("invariants.toml") => {
                            &declarations
                        }
                        Some("md" | "rst") if api_page(root, path) => &pages,
                        _ => return WalkState::Continue,
                    };
                    files.lock().expect("no walker panics").push(path.to_path_buf());
                }
                WalkState::Continue
            })
        });
        let mut found = found.into_inner().expect("no walker panics");
        found.sort();
        let mut declarations = declarations.into_inner().expect("no walker panics");
        declarations.sort();
        (found, pages.into_inner().expect("no walker panics"), declarations, complete.into_inner())
    }

    /// Makes imports resolve from `roots`, the first-party roots, then from
    /// the project's Python environment and the standard library: the one
    /// `named`, or else the one ty finds. Its Python version is the one ty
    /// reads for, or else the newest. Returns the environment's
    /// `site-packages` directories.
    pub(super) fn resolve_from(
        &mut self,
        roots: Vec<SystemPathBuf>,
        named: Option<(SystemPathBuf, SysPrefixPathOrigin)>,
    ) -> Result<Vec<SystemPathBuf>, Error> {
        let environment = match named {
            Some((path, origin)) => {
                Some(PythonEnvironment::new(path, origin, &self.system).map_err(ty_error)?)
            }
            None => {
                PythonEnvironment::discover(Some(self.system.current_directory()), &self.system)
                    .map_err(ty_error)?
            }
        };
        let mut paths = SearchPathSettings::new(roots);
        let mut python_version = PythonVersionWithSource::default();
        if let Some(environment) = &environment {
            let packages = environment.site_packages_paths(&self.system).map_err(ty_error)?;
            python_version = environment
                .python_version_from_metadata()
                .cloned()
                .or_else(|| packages.python_version_from_layout())
                .unwrap_or_default();
            paths.site_packages_paths = packages.into_vec();
        }
        let search_paths = paths
            .to_search_paths(&self.system, &self.vendored, &FallibleStrategy)
            .map_err(ty_error)?;
        let settings = ProgramSettings {
            python_version,
            search_paths,
            python_environment: Ok(environment),
            ..ProgramSettings::empty(&self.vendored)
        };
        settings.search_paths.try_register_static_roots(self);
        self.settings = Arc::new(settings);
        Ok(paths.site_packages_paths)
    }

    /// The environment that imports resolve from, if there is one.
    pub(super) fn environment(&self) -> Option<&PythonEnvironment> {
        self.settings.last_usable_python_environment()
    }

    pub(super) fn python_version(&self) -> &PythonVersionWithSource {
        &self.settings.python_version
    }

    pub(super) fn file(&self, path: &SystemPath) -> Result<File, Error> {
        system_path_to_file(self, path).map_err(|error| Error::new(format!("{path}: {error}")))
    }

    /// Infers the types of `files` on each core, for the reads after it, with `project` as the
    /// project's files. The clones of the database share what each infers.
    pub(super) fn infer(&mut self, project: HashSet<File>, files: &[File]) {
        self.project = Arc::new(project);
        let next = AtomicUsize::new(0);
        let cores = std::thread::available_parallelism().map_or(1, NonZero::get);
        std::thread::scope(|scope| {
            for _ in 0..cores.min(files.len()) {
                let (db, next) = (self.clone(), &next);
                let infer = move || {
                    while let Some(&file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        check_types(&db, db.program_file(file));
                    }
                };
                // ty's inference goes deeper than a thread's 2 MiB: ty's threads have this stack.
                let thread = std::thread::Builder::new().stack_size(ruff_db::STACK_SIZE);
                thread.spawn_scoped(scope, infer).expect("the system starts a thread");
            }
        });
    }

    pub(super) fn parsed(&self, file: File) -> ParsedModuleRef {
        parsed_module(self, self.program_file(file).python_file(self)).load(self)
    }

    /// The first error reading or parsing the source, with its position when known.
    pub(super) fn source_issue(&self, file: File, source: &SourceText) -> Option<String> {
        if let Some(error) = source.read_error() {
            return Some(format!(": {error}"));
        }
        let parsed = self.parsed(file);
        let error = parsed.errors().first()?;
        let at = line_index(self, file).line_column(error.location.start(), source);
        Some(format!(":{}:{}: cannot parse: {}", at.line, at.column, error.error))
    }

    pub(super) fn semantic(&self, file: File) -> SemanticModel<'_> {
        SemanticModel::new(self, self.program_file(file))
    }

    fn program_file(&self, file: File) -> ProgramFile<'_> {
        program(self).program_file(self, file)
    }
}

#[salsa::db]
trait Settled: ty_python_core::Db {
    fn settings(&self) -> &ProgramSettings;
}

/// The one program: interning it hashes every search path, so salsa keeps it.
#[salsa::tracked(returns(copy))]
fn program(db: &dyn Settled) -> Program<'_> {
    Program::from_settings(db, db.settings())
}

#[salsa::db]
impl Settled for Db {
    fn settings(&self) -> &ProgramSettings {
        &self.settings
    }
}

#[salsa::db]
impl salsa::Database for Db {}

#[salsa::db]
impl ruff_db::Db for Db {
    fn vendored(&self) -> &VendoredFileSystem {
        &self.vendored
    }

    fn system(&self) -> &dyn System {
        &self.system
    }

    fn files(&self) -> &Files {
        &self.files
    }
}

#[salsa::db]
impl ty_module_resolver::Db for Db {}

#[salsa::db]
impl ty_python_core::Db for Db {
    fn should_check_file(&self, file: File) -> bool {
        !file.path(self).is_vendored_path()
    }
}

#[salsa::db]
impl ty_python_semantic::Db for Db {
    fn check_file(&self, _file: File) -> Vec<ruff_db::diagnostic::Diagnostic> {
        Vec::new()
    }

    fn program_file(&self, file: File) -> ProgramFile<'_> {
        Db::program_file(self, file)
    }

    fn python_version_with_source(&self, _file: File) -> &PythonVersionWithSource {
        &self.settings.python_version
    }

    fn rule_selection(&self, _file: File) -> &RuleSelection {
        &self.rules
    }

    fn lint_registry(&self) -> &LintRegistry {
        default_lint_registry()
    }

    fn analysis_settings(&self, file: File) -> &AnalysisSettings {
        if self.project.contains(&file) { &self.analysis } else { &self.library }
    }

    fn dependency_metadata(&self, _file: File) -> Option<&DependencyMetadata> {
        None
    }

    fn verbose(&self) -> bool {
        false
    }

    fn is_open_file(&self, _file: File) -> bool {
        false
    }

    fn dyn_clone(&self) -> Box<dyn ty_python_semantic::Db> {
        Box::new(self.clone())
    }
}

/// An error of ty, as deslopy reports it.
fn ty_error(error: impl std::fmt::Display) -> Error {
    Error::new(format!("ty: {error}"))
}
