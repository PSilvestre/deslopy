//! End-to-end tests of `deslopy` on small Python projects. A fixture family is
//! a base project in `tests/fixtures/<family>` and its variants in
//! `tests/variants/<family>/<variant>`, each holding only the files it
//! changes: restructurings that must report the same keys, and a fix.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TOOL: &str = "deslopy";
const PROGRAM: &str = env!("CARGO_BIN_EXE_deslopy");

/// A copy of `fixture`, with `variant`'s files over it, to run `test` in.
fn project(fixture: &str, variant: Option<&str>, test: &str) -> PathBuf {
    let copy = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    if copy.exists() {
        std::fs::remove_dir_all(&copy).unwrap();
    }
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    copy_directory(&tests.join("fixtures").join(fixture), &copy);
    if let Some(variant) = variant {
        copy_directory(&tests.join("variants").join(fixture).join(variant), &copy);
    }
    copy
}

fn copy_directory(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_directory(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// `program` in `directory`, with the project's own environment and repository, whatever the
/// caller's are.
fn command(program: &str, directory: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(directory);
    for variable in ["VIRTUAL_ENV", "CONDA_PREFIX", "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        command.env_remove(variable);
    }
    command
}

fn run(directory: &Path, arguments: &[&str]) -> Run {
    let Output { status, stdout, stderr } = command(PROGRAM, directory)
        .args(arguments)
        // Plain text, whatever colour the caller asks for (CI sets `CARGO_TERM_COLOR`).
        .env("CARGO_TERM_COLOR", "never")
        .output()
        .unwrap();
    let run = Run {
        code: status.code(),
        stdout: String::from_utf8(stdout).unwrap(),
        stderr: String::from_utf8(stderr).unwrap(),
    };
    eprintln!("$ {TOOL} {}\n{}{}", arguments.join(" "), run.stdout, run.stderr);
    run
}

/// Each `<lint> <key>` that `deslopy` reports in `project`, sorted.
fn keys(project: &Path) -> Vec<String> {
    let baseline = project.with_extension("keys");
    let update = run(project, &["--update-baseline", baseline.to_str().unwrap()]);
    assert_eq!(update.code, Some(0));
    let mut keys: Vec<String> = std::fs::read_to_string(&baseline)
        .unwrap()
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect();
    keys.sort();
    keys
}

/// The keys of `family`'s base, or of one of its variants.
fn variant_keys(family: &str, variant: Option<&str>) -> Vec<String> {
    let test = format!("{family}-{}", variant.unwrap_or("base"));
    keys(&project(family, variant, &test))
}

#[test]
fn a_clean_project_exits_zero_from_any_directory_in_it() {
    let project = project("clean", None, "clean");
    for directory in [project.clone(), project.join("src/net/socket")] {
        let result = run(&directory, &[]);
        assert_eq!(result.code, Some(0));
        assert!(result.stdout.contains(&format!("{TOOL}: ok")));
    }
}

#[test]
fn outside_a_python_project_it_reports_an_error() {
    // Outside this repository, whose `pyproject.toml` is the package's.
    let directory = std::env::temp_dir().join(format!("{TOOL}-no-project"));
    std::fs::create_dir_all(&directory).unwrap();
    let result = run(&directory, &[]);
    assert_eq!(result.code, Some(2));
    assert!(result.stderr.contains("no pyproject.toml here or above"));
}

#[test]
fn version_flag_prints_version() {
    let project = project("clean", None, "version");
    for flag in ["--version", "-V", "version"] {
        let result = run(&project, &[flag]);
        assert_eq!(result.code, Some(0), "{flag}");
        assert_eq!(result.stdout.trim(), format!("{TOOL} {}", env!("CARGO_PKG_VERSION")));
        assert!(result.stderr.is_empty(), "{flag}");
    }
}

#[test]
fn json_output_reports_diagnostics() {
    let result = run(&project("clean", None, "json-clean"), &["--json"]);
    assert_eq!(result.code, Some(0));
    let value: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["count"], 0);
    assert_eq!(value["baseline"], serde_json::Value::Null);
    assert_eq!(value["diagnostics"], serde_json::json!([]));

    let result = run(&project("field_leak", None, "json-field-leak"), &["--json"]);
    assert_eq!(result.code, Some(1));
    let value: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(value["count"], 2);
    let diagnostics = value["diagnostics"].as_array().unwrap();
    assert!(
        diagnostics
            .iter()
            .all(|d| d["lint"] == "field-leak" && d["file"].is_string() && d["line"].is_number())
    );
}

#[test]
fn sarif_output_describes_every_lint() {
    let result = run(&project("clean", None, "sarif-clean"), &["--sarif"]);
    assert_eq!(result.code, Some(0));
    let value: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(value["version"], "2.1.0");
    let driver = &value["runs"][0]["tool"]["driver"];
    assert_eq!(driver["name"], TOOL);
    let mut documented: Vec<_> = include_str!("../README.md")
        .lines()
        .filter(|row| ["| error |", "| warn |", "| off |"].iter().any(|end| row.ends_with(end)))
        .filter_map(|row| row.strip_prefix("| `")?.split_once("` | ").map(|(name, _)| name))
        .collect();
    let mut reported: Vec<_> = driver["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| rule["id"].as_str().unwrap())
        .collect();
    documented.sort_unstable();
    reported.sort_unstable();
    assert_eq!(reported, documented);
    assert_eq!(value["runs"][0]["results"], serde_json::json!([]));
}

#[test]
fn sarif_output_locates_each_step_of_a_circle() {
    let result = run(&project("module_cycle", None, "sarif-module-cycle"), &["--sarif"]);
    assert_eq!(result.code, Some(1));
    let value: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let results = value["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["ruleId"], "module-cycle");
    assert_eq!(results[0]["level"], "error");
    assert_eq!(results[0]["partialFingerprints"]["deslopy/v1"], "net.kinds,net.socket");
    assert_eq!(
        results[0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "src/net/kinds.py"
    );
    assert_eq!(results[0]["relatedLocations"].as_array().unwrap().len(), 2);
}

#[test]
fn field_findings_show_each_clients_share_of_an_owners_fields() {
    let run_queue = run(&project("field_leak", None, "field_leak"), &[]);
    assert_eq!(run_queue.code, Some(1));
    assert!(
        run_queue
            .stdout
            .contains("2 fields of `runqueue.queue.ring.RunQueue` used by 2 client modules")
    );
    assert!(run_queue.stdout.contains("  runqueue.sched.policy\n    items — 3 of 5 access sites"));
    assert!(run_queue.stdout.contains("  runqueue.sched.report\n    items — 2 of 5 access sites"));
    assert!(
        run_queue
            .stdout
            .contains("src/runqueue/sched/report.py:5:1 `runqueue.sched.report.backlog`")
    );
}

#[test]
fn a_leaked_attribute_leaks_however_it_is_reached_and_not_once_the_class_does_the_work() {
    let leaked = [
        "field-leak runqueue.queue.ring.RunQueue.head",
        "field-leak runqueue.queue.ring.RunQueue.items",
    ];
    assert_eq!(variant_keys("field_leak", None), leaked);
    // Methods that hand the attributes out or set them hide nothing.
    assert_eq!(variant_keys("field_leak", Some("getters")), leaked);
    assert_eq!(
        variant_keys("field_leak", Some("properties")),
        [
            "field-leak runqueue.queue.ring.RunQueue._head",
            "field-leak runqueue.queue.ring.RunQueue._items"
        ]
    );
    // Reading an enum member, a frozen dataclass, a function, a `NewType` or an alias of a
    // literal, or a tuple or a frozenset of them, is no leak. A class of the same name elsewhere
    // and a receiver that ty knows only in part do not change that. Neither is calling a method
    // that the class body binds to a function, or a function that `functools.cache` makes.
    assert_eq!(variant_keys("field_leak", Some("values")), leaked);
    // A subclass that assigns an attribute again has no attribute of its own.
    let subclassed = run(&project("field_leak", Some("subclassed"), "subclassed"), &[]);
    assert!(subclassed.stdout.contains("items — 1 of 6 access sites"));
    // The work moved into the class and a subclass; reading a number is no leak.
    assert_eq!(variant_keys("field_leak", Some("real")), Vec::<String>::new());
}

#[test]
fn a_class_guards_what_its_methods_keep_in_step_with_what_it_keeps() {
    // `Stats` keeps `_names`, but no method keeps `done` or `failed` in step with it: they are
    // its interface. `Ledger.add` keeps `used` in step with `_peak` through `_note`.
    assert_eq!(
        variant_keys("field_leak", Some("kept")),
        [HEAD, ITEMS, "field-leak runqueue.queue.stats.Ledger.used"]
    );
}

#[test]
fn a_builder_exposes_its_product_and_a_record_exposes_the_fields_it_only_copies() {
    assert_eq!(
        variant_keys("field_leak", Some("products")),
        [
            "field-leak runqueue.queue.build.Event.stop",
            "field-leak runqueue.queue.build.Job.result",
            "field-leak runqueue.queue.build.Resettable.graph",
            HEAD,
            ITEMS,
        ]
    );
}

#[test]
fn the_modules_that_define_a_class_or_a_subclass_of_it_are_inside() {
    let inside = run(&project("field_leak", Some("inside"), "inside"), &[]);
    assert!(inside.stdout.contains("items — 3 of 5 access sites"));
    assert_eq!(variant_keys("field_leak", Some("inside")), [HEAD, ITEMS]);
}

#[test]
fn code_that_reaches_through_a_part_to_its_members_navigates() {
    // A call of the clock's method is the clock's business; work on the list of tasks leaks.
    let result = run(&project("field_leak", Some("navigation"), "navigation"), &[]);
    assert!(result.stdout.contains(
        "warning[navigation]: code outside `RunQueue` reaches through `RunQueue.clock`: 2 places in 1 module"
    ));
    assert!(result.stdout.contains("= note: take the part as the parameter"));
    assert_eq!(
        variant_keys("field_leak", Some("navigation")),
        [
            "field-leak runqueue.queue.ring.RunQueue.head",
            "field-leak runqueue.queue.ring.RunQueue.items",
            "navigation runqueue.queue.ring.RunQueue.clock",
        ]
    );
}

#[test]
fn a_class_guards_only_the_attributes_that_a_method_of_its_own_uses() {
    // A context object hands out what it holds, and a frozen record's property derives a view:
    // neither guards those attributes. Two methods that reach in the same way are two places.
    let result = run(&project("review", None, "review-leaks"), &["lib", "--full"]);
    assert!(
        result.stdout.contains("code outside `Shared` reaches through `Shared.pool`: 2 places")
    );
    assert!(!result.stdout.contains("`Context.pool`"));
    assert!(!result.stdout.contains("`Launched.sends`"));
}

#[test]
fn a_scoped_run_reports_what_the_scope_holds() {
    let project = project("review", None, "review-scope");
    // The root's circle, and the class of another package that `app` reaches into, are not `app`'s.
    let app = run(&project, &["app", "--full"]);
    assert!(!app.stdout.contains("module-cycle") && !app.stdout.contains("`Context."));
    let all = run(&project, &["--full"]);
    assert!(
        all.stdout.contains("error[module-cycle]: 2 modules in `.` use each other in a circle")
    );
    // An implementation outside the scope is code that the run is not about.
    let lib = run(&project, &["lib", "--full"]);
    assert!(!lib.stdout.contains("`lib.interfaces.stats._Config`"));
    assert!(
        all.stdout
            .contains("`lib.interfaces.stats._Config` is an interface with one implementation")
    );
    // A protocol that the higher layer implements is a seam: `lib` cannot import `app.link`.
    assert!(!all.stdout.contains("`lib.interfaces.channel.Channel`"));
    assert!(
        lib.stdout
            .contains("`lib.interfaces.hooks.Subscriber` is an interface with one implementation")
    );
}

#[test]
fn a_switch_covers_its_kinds_in_places_apart_on_one_subject() {
    let result = run(&project("review", None, "review-switch"), &["lib", "--full"]);
    // `cost` tests another attribute's "F" and "B": other kinds.
    assert!(result.stdout.contains("2 functions switch on the strings \"B\", \"F\""));
    // `timing` tests a local variable that holds a `Bar.kind`: it shares three strings with
    // `style`, and two with `run`, which tests `Transfer.kind`. The two attributes stay apart.
    assert!(
        result.stdout.contains("2 functions switch on the strings \"compute\", \"recv\", \"send\"")
    );
    assert!(!result.stdout.contains("\"send\", \"start\""));
    // Tests of one or two of six events are filters; the methods of `Span` are one place.
    assert!(!result.stdout.contains("`lib.switches.events.Event`"));
    assert!(!result.stdout.contains("`lib.switches.kinds.SpanKind`"));
}

#[test]
fn a_phase_and_the_hooks_of_a_base_make_no_order() {
    let result = run(&project("review", None, "review-order"), &["lib", "--full"]);
    // `leave` sets `_visitor` back: `lock` fails while someone is inside, not before `enter`.
    assert!(!result.stdout.contains("`lib.methods.door.Door`"));
    // The publisher of `Subscriber` calls the hooks of `Timer` in its own order.
    assert!(!result.stdout.contains("`lib.interfaces.hooks.Timer` makes"));
}

#[test]
fn a_cached_function_is_no_state_and_a_trivial_step_no_copy() {
    let result = run(&project("review", None, "review-methods"), &["lib", "--full"]);
    // Twelve of the seventeen attributes of `Search` are caches of functions.
    assert!(!result.stdout.contains("`lib.methods.memo.Search.__init__`"));
    // `Left` and `Right` share an import, the call of the method they override, and one line.
    assert!(!result.stdout.contains("`lib.methods.override.Base`"));
}

#[test]
fn a_pair_that_a_factory_bridges_is_no_parallel_hierarchy() {
    // Each mechanism of `app.runtime` builds itself from its configuration of `lib.interfaces.plan`.
    let result = run(&project("review", None, "review-pairs"), &["--full"]);
    assert!(!result.stdout.contains("parallel-hierarchy"));
}

#[test]
fn a_class_outside_the_project_that_it_counts_immutable_does_not_leak() {
    let project = project("review", None, "review-immutable");
    let leak = "`Worker.jobs` is known outside `Worker`";
    assert!(run(&project, &["lib", "--full"]).stdout.contains(leak));
    // A queue is a handle that its users act through.
    let pyproject = project.join("pyproject.toml");
    let text = std::fs::read_to_string(&pyproject).unwrap();
    std::fs::write(&pyproject, text + "[tool.deslopy]\nimmutable = [\"queue.Queue\"]\n").unwrap();
    assert!(!run(&project, &["lib", "--full"]).stdout.contains(leak));
}

#[test]
fn a_module_cycle_stays_one_through_a_re_export_or_an_annotation_until_code_moves() {
    let net = run(&project("module_cycle", None, "module_cycle"), &[]);
    assert_eq!(net.code, Some(1));
    assert!(
        net.stdout.contains("error[module-cycle]: 2 modules in `net` use each other in a circle")
    );
    assert!(!net.stdout.contains("error[tangle]"));
    // Things in a chain: moving `BACKLOG_MOST` to its one user breaks it.
    assert!(net.stdout.contains(
        "    ┌─▶ kinds\n\
         \x20   │     ┃ kinds.py:6   Stream.__init__ uses BACKLOG_MOST\n\
         \x20   │     ▼\n\
         \x20   │   socket\n\
         \x20   │     │ socket.py:6  listen uses Stream\n\
         \x20   └─────┘\n"
    ));
    let cycle = ["module-cycle net.kinds,net.socket"];
    for variant in ["reexported", "type_checking"] {
        assert_eq!(variant_keys("module_cycle", Some(variant)), cycle, "{variant}");
    }
    assert_eq!(variant_keys("module_cycle", Some("moved")), Vec::<String>::new());
    // A package can hold two layers: a module that the circle uses, and one that uses it.
    let layered = run(&project("module_cycle", Some("layered"), "layered"), &[]);
    assert!(layered.stdout.contains(
        "`net.wire` holds two layers: the circle uses `wire.limits`, and `wire.server` uses the \
         circle; move one layer out of `wire`"
    ));
}

#[test]
fn a_tangle_stays_one_however_it_is_laid_out_until_it_is_untied() {
    let boot = run(&project("tangle", None, "tangle"), &[]);
    assert!(
        boot.stdout
            .contains("error[tangle]: 2 things know each other in a circle, across 2 modules")
    );
    assert!(boot.stdout.contains(
        "    ┌─▶ boot.kernel.tasks.Tasks\n\
         \x20   │     ┃ tasks.py:8    Tasks.spawn uses Timers, Timers.arm\n\
         \x20   │     ▼\n\
         \x20   │   boot.kernel.timers.Timers\n\
         \x20   │     │ timers.py:16  Timers.fire uses Tasks, Tasks.wake\n\
         \x20   └─────┘\n"
    ));
    let cycle = "module-cycle boot.kernel.tasks,boot.kernel.timers";
    let tasks_and_timers = "tangle boot.kernel.tasks.Tasks,boot.kernel.timers.Timers";
    assert_eq!(variant_keys("tangle", None), [cycle, tasks_and_timers]);
    // Lifting `Tasks` into the package puts the modules in order, and leaves the tangle.
    assert_eq!(
        variant_keys("tangle", Some("lifted")),
        ["tangle boot.kernel.Tasks,boot.kernel.timers.Timers"]
    );
    // `tick` unties `Timers` from `Tasks`. A lambda that forwards to it ties nothing, as a `def`
    // would not, and neither do the names that a class body binds to a function.
    assert_eq!(variant_keys("tangle", Some("untied")), Vec::<String>::new());

    let ring = project("tangle", Some("ring"), "tangle-ring");
    let result = run(&ring, &[]);
    assert!(
        result
            .stdout
            .contains("error[tangle]: 8 things know each other in a circle, all in `boot.ring`")
    );
    let ring_key = "tangle boot.ring.A,boot.ring.B,boot.ring.C,boot.ring.D,\
                    boot.ring.E,boot.ring.F,boot.ring.G,boot.ring.H";
    assert_eq!(keys(&ring), [cycle, tasks_and_timers, ring_key]);
    assert!(result.stdout.contains("removing the tie from `boot.ring.A` to `boot.ring.B` would break every circle in this group"));
    let path = ring.join("src/boot/ring.py");
    let opened = std::fs::read_to_string(&path).unwrap().replace("next: B | None", "next: object");
    std::fs::write(path, opened).unwrap();
    assert_eq!(keys(&ring), [cycle, tasks_and_timers]);
}

#[test]
fn a_large_tangle_points_at_the_cut_that_breaks_its_circles() {
    let root = project("tangle", Some("ring"), "ring-with-shortcut");
    let path = root.join("src/boot/ring.py");
    let code =
        std::fs::read_to_string(&path).unwrap().replace("class A:", "class A:\n    shortcut: C");
    std::fs::write(&path, &code).unwrap();
    let report = run(&root, &["boot.ring", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&report.stdout).unwrap();
    let tangle = &json["diagnostics"][0];
    let cut = code.lines().position(|line| line.contains("next: D | None")).unwrap() + 1;
    assert_eq!(tangle["line"], cut);
    assert!(tangle["notes"].as_array().unwrap().iter().any(|note| {
        note.as_str()
            .unwrap()
            .contains("from `boot.ring.C` to `boot.ring.D` would break every circle")
    }));
    std::fs::write(path, code.replace("next: D | None", "next: object")).unwrap();
    assert_eq!(run(&root, &["boot.ring"]).code, Some(0));
}

#[test]
fn a_shallow_module_stays_shallow_however_it_is_dressed_until_it_does_more_with_less() {
    let store = run(&project("shallow", None, "shallow"), &[]);
    assert!(store.stdout.contains(
        "error[shallow-module]: `inventory.store` is shallow: it shows 8 of its 13 functions"
    ));
    assert!(store.stdout.contains(
        "= note: `Store` shows 8 functions: Store.contains, Store.get, Store.insert, \
         Store.is_full, Store.largest, +3 more"
    ));
    assert!(store.stdout.contains(
        "                5\n\
         \x20   shows  █████│███ 8\n\
         \x20   hides  █████│ 5\n\
         \x20   Store  █████│███ 8\n"
    ));
    // Forwarders hide nothing, and functions that use the store are still its own.
    for variant in ["padded", "free_functions"] {
        assert_eq!(
            variant_keys("shallow", Some(variant)),
            ["shallow-module inventory.store"],
            "{variant}"
        );
    }
    let free = run(&project("shallow", Some("free_functions"), "shallow-free"), &[]);
    assert!(free.stdout.contains(
        "= note: `Store` shows 8 functions: Store.get, Store.insert, contains, is_full, \
         largest, +3 more"
    ));
    assert_eq!(variant_keys("shallow", Some("deep")), Vec::<String>::new());
}

#[test]
fn small_classes_that_each_show_a_few_functions_are_not_shallow_however_many_they_show_in_all() {
    let stats = run(&project("small_types", None, "small_types"), &[]);
    assert!(stats.stdout.contains(&format!("{TOOL}: ok")));
    assert_eq!(stats.code, Some(0));
}

#[test]
fn a_long_file_and_a_wide_directory_are_reported_until_they_are_split() {
    let project = project("clean", None, "layout");
    let kinds = project.join("src/net/kinds.py");
    let original = std::fs::read_to_string(&kinds).unwrap();
    let padded = original.clone() + &"\n".repeat(2_000 - original.lines().count());
    std::fs::write(&kinds, &padded).unwrap();
    let socket = project.join("src/net/socket");
    let parts = |count: usize| {
        for n in 1..=count {
            std::fs::write(socket.join(format!("part{n}.py")), format!("PART = {n}\n")).unwrap();
        }
    };
    // 2,000 lines, and 15 files: at the most, not past it.
    parts(13);
    assert_eq!(keys(&project), Vec::<String>::new());

    parts(14);
    std::fs::write(&kinds, padded + "LATE = 1\n").unwrap();
    let result = run(&project, &[]);
    assert_eq!(result.code, Some(1));
    assert!(result.stdout.contains(
        "error[wide-directory]: `src/net/socket/` is wide: it holds 16 files and directories, \
         more than 15\n\
         \x20 --> src/net/socket/__init__.py:1:1\n\
         \x20 = note: 16 files: __init__.py, datagram.py, part1.py, part10.py, part11.py, \
         +11 more\n"
    ));
    assert!(result.stdout.contains(
        "error[long-file]: `src/net/kinds.py` is long: it has 2001 lines, more than 2000\n\
         \x20 --> src/net/kinds.py:1:1\n"
    ));
    assert_eq!(keys(&project), ["long-file src/net/kinds.py", "wide-directory src/net/socket/"]);

    // A directory that is no package is at its first file.
    let tools = project.join("tools");
    std::fs::create_dir(&tools).unwrap();
    for n in 1..=16 {
        std::fs::write(tools.join(format!("tool{n:02}.py")), "TOOL = 1\n").unwrap();
    }
    let result = run(&project, &[]);
    assert!(result.stdout.contains(
        "`tools/` is wide: it holds 16 files and directories, more than 15\n\
         \x20 --> tools/tool01.py:1:1\n"
    ));
}

const HEAD: &str = "field-leak runqueue.queue.ring.RunQueue.head";
const ITEMS: &str = "field-leak runqueue.queue.ring.RunQueue.items";

#[test]
fn an_allowed_entry_needs_a_reason_above_its_block() {
    let project = project("field_leak", None, "allow-reason");
    let allow = project.with_extension("allow");
    std::fs::write(&allow, format!("# the tests read it\n{HEAD}\n\n{ITEMS}\n")).unwrap();
    let unreasoned = run(&project, &["--allow", allow.to_str().unwrap()]);
    assert_eq!(unreasoned.code, Some(2));
    assert!(unreasoned.stderr.contains(":4: an allowed entry needs a reason"));
}

/// A copy of the field-leak project whose allow file passes `RunQueue.head`, and whose
/// baseline, which `--update-baseline` writes, holds the rest: its allow file and baseline.
fn listed(test: &str) -> (PathBuf, String, String) {
    let project = project("field_leak", None, test);
    let path = |extension: &str| project.with_extension(extension).to_str().unwrap().to_owned();
    let (allow, baseline) = (path("allow"), path("baseline"));
    std::fs::write(&allow, format!("# the tests read it\n{HEAD}\n")).unwrap();
    assert_eq!(run(&project, &["--allow", &allow, "--update-baseline", &baseline]).code, Some(0));
    (project, allow, baseline)
}

#[test]
fn the_baseline_takes_what_the_allow_file_does_not_pass_and_new_findings_fail() {
    let (project, allow, baseline) = listed("baseline");
    let written = std::fs::read_to_string(&baseline).unwrap();
    assert!(written.contains(ITEMS) && !written.contains(HEAD));
    let passed = run(&project, &["--allow", &allow, "--baseline", &baseline]);
    assert_eq!(passed.code, Some(0));
    assert!(passed.stdout.contains(&format!("{TOOL}: ok; 1 in the baseline; 1 allowed")));

    let ring =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/variants/tangle/ring/src/boot/ring.py");
    std::fs::copy(ring, project.join("src/runqueue/ring.py")).unwrap();
    let new = run(&project, &["--allow", &allow, "--baseline", &baseline]);
    assert_eq!(new.code, Some(1));
    assert!(new.stdout.contains("error[tangle]: 8 things"));
    assert!(!new.stdout.contains("error[field-leak]"));
}

#[test]
fn paid_debt_fails_until_its_line_goes_and_a_fixed_exception_is_named() {
    let (project, allow, baseline) = listed("baseline-paid");
    let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/variants/field_leak/real");
    copy_directory(&real, &project);
    let fixed = run(&project, &["--allow", &allow, "--baseline", &baseline]);
    assert_eq!(fixed.code, Some(1));
    assert!(fixed.stdout.contains(&format!("1 allowed entry in {allow} is now fixed")));
    assert!(fixed.stdout.contains(&format!("1 baseline entry in {baseline} is now fixed")));
    assert!(fixed.stdout.contains(&format!("\n  - {ITEMS}\n")));
    let json = run(&project, &["--allow", &allow, "--baseline", &baseline, "--json"]);
    let value: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(value["baseline"]["fixed"], serde_json::json!([ITEMS]));
    assert_eq!(value["allow"]["fixed"], serde_json::json!([HEAD]));
    assert_eq!(run(&project, &["--update-baseline", &baseline]).code, Some(0));
    assert_eq!(run(&project, &["--allow", &allow, "--baseline", &baseline]).code, Some(0));
}

#[test]
fn sarif_names_the_fixed_entry_that_fails_the_check() {
    let project = project("clean", None, "sarif-fixed");
    std::fs::write(project.join("debt"), ITEMS).unwrap();
    let sarif = run(&project, &["--baseline", "debt", "--sarif"]);
    assert_eq!(sarif.code, Some(1));
    let value: serde_json::Value = serde_json::from_str(&sarif.stdout).unwrap();
    let fixed = &value["runs"][0]["results"][0];
    assert_eq!(fixed["ruleId"], "fixed-baseline-entry");
    assert_eq!(fixed["level"], "error");
    assert!(fixed["message"]["text"].as_str().unwrap().contains(ITEMS));
}

#[test]
fn a_check_of_one_package_names_no_entry_fixed_and_writes_no_baseline() {
    // It sees only the package's own findings. A baseline of them would drop the others' debt.
    let (project, allow, baseline) = listed("baseline-scoped");
    let real = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/variants/field_leak/real");
    copy_directory(&real, &project);
    let scoped = run(&project, &["runqueue.sched", "--allow", &allow, "--baseline", &baseline]);
    assert_eq!(scoped.code, Some(0));
    assert!(!scoped.stdout.contains("now fixed"));
    let update = run(&project, &["runqueue.sched", "--update-baseline", &baseline]);
    assert_eq!(update.code, Some(2));
}

#[test]
fn a_package_or_module_given_limits_the_report_to_what_concerns_it() {
    let project = project("tangle", Some("ring"), "scope");
    let ring = run(&project, &["boot.ring"]);
    assert_eq!(ring.code, Some(1));
    assert!(ring.stdout.contains("error[tangle]: 8 things"));
    assert!(!ring.stdout.contains("boot.kernel"));
    let missing = run(&project, &["boot.nowhere"]);
    assert_eq!(missing.code, Some(2));
    assert!(missing.stderr.contains("boot.nowhere: no such package or module"));
}

#[test]
fn code_kept_for_old_callers_is_a_compat_shim() {
    assert_eq!(variant_keys("smells", None), Vec::<String>::new());
    assert_eq!(variant_keys("smells", Some("compat_shim")), ["compat-shim jobs.old.open_pool"]);
    let root = project("smells", Some("compat_shim"), "compat-notes");
    choose_rules(&root, &["compat-comment"]);
    let notes = chosen_findings(&root, &["compat-comment"]);
    let names: Vec<_> = notes.iter().map(|h| h["key"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        ["jobs.old.get_jobs", "jobs.old.open_jobs", "jobs.old.read_jobs", "jobs.old.read_pool"]
    );
}

#[test]
fn a_parameter_that_lets_in_none_that_no_call_passes_is_over_validation() {
    // A function handed around, one that a method of the same name or a protocol's stands in for,
    // and one that its package's `__init__` exports keep their parameters: who calls them is
    // unknown. A call may pass None through an alias of its type, through the names that a class
    // body binds to the function, or through `super()`. A result lets in None when a return
    // may give it, or when the body can run off its end. In a `finally` clause, a name that the
    // `try` assigns may still hold its value from before.
    assert_eq!(
        variant_keys("smells", Some("over_validation")),
        [
            "lone-interface jobs.sink.Sink",
            "over-validation jobs.boundaries._square: n is None",
            "over-validation jobs.boundaries.webhook: local is None",
            "over-validation jobs.checks.scale: isinstance(size, int)",
            "over-validation jobs.cleanup.use: size is not None",
            "over-validation jobs.public.Service._save(count)",
            "over-validation jobs.results.first(return)",
            "over-validation jobs.results.tag(return)",
            "over-validation jobs.results.tag(value)",
            "over-validation jobs.shapes.resize(size)",
            "over-validation jobs.store.Pool.__init__(name)",
            "over-validation jobs.store.load(limit)"
        ]
    );
    let result = run(&project("smells", Some("over_validation"), "over-validation"), &["--full"]);
    assert!(result.stdout.contains("its calls are at src/jobs/runner.py:9:1"));
    assert!(result.stdout.contains(
        "`jobs.results.first` lets its result be None, but its 1 return never gives None"
    ));
    // A check of a constant is a switch, and a parameter that lets in None may be None.
    assert!(result.stdout.contains(
        "`jobs.checks.scale` checks `isinstance(size, int)`, which the types say is always True"
    ));
}

#[test]
fn a_comment_with_a_label_history_or_the_words_of_its_line_is_noise() {
    // A label that a source defines, and a paper's section, point to something a reader finds.
    assert_eq!(
        variant_keys("smells", Some("comment_noise")),
        [
            "comment-noise jobs.notes: (Ana, 2026-11-13",
            "comment-noise jobs.notes: load jobs",
            "comment-noise jobs.notes: we decided",
            "comment-noise jobs.notes: §7",
        ]
    );
    let result = run(&project("smells", Some("comment_noise"), "comment-noise"), &[]);
    assert!(result.stdout.contains("│ # Load the jobs\n    │ jobs = load(path)"));
}

#[test]
fn an_interface_with_one_implementation_only_warns() {
    // An interface can be an extension point that nothing uses yet, so it does not fail the check.
    let project = project("smells", Some("lone_interface"), "lone-interface");
    let warned = run(&project, &[]);
    assert_eq!(warned.code, Some(0));
    assert!(warned.stdout.contains(
        "warning[lone-interface]: `jobs.backend.Backend` is an interface with one implementation: `jobs.backend.LocalBackend`"
    ));
    // ty finds the classes of a protocol's shape: `Loud.send` takes another parameter.
    assert!(warned.stdout.contains(
        "warning[lone-interface]: `jobs.channels.Channel` is an interface with one implementation: `jobs.channels.PipeChannel`"
    ));
    assert!(!warned.stdout.contains("Sink") && !warned.stdout.contains("Labelled"));
    assert!(warned.stdout.contains(&format!("{TOOL}: ok, 2 warnings")));
    // A warning that one accepts goes in the allow file, as an error does.
    assert_eq!(
        keys(&project),
        ["lone-interface jobs.backend.Backend", "lone-interface jobs.channels.Channel"]
    );
}

#[test]
fn the_project_file_sets_how_much_a_lint_counts() {
    let project = project("smells", Some("lone_interface"), "levels");
    let level = |level: &str| {
        let pyproject = "[project]\nname = \"jobs\"\nversion = \"0.1.0\"\n\n[tool.deslopy.lints]\n";
        let text = format!("{pyproject}lone-interface = \"{level}\"\n");
        std::fs::write(project.join("pyproject.toml"), text).unwrap();
        run(&project, &[])
    };
    let error = level("error");
    assert_eq!(error.code, Some(1));
    assert!(error.stdout.contains("error[lone-interface]"));
    let off = level("off");
    assert_eq!(off.code, Some(0));
    assert!(!off.stdout.contains("lone-interface"));
    let unknown = level("loud");
    assert_eq!(unknown.code, Some(2));
    assert!(
        unknown
            .stderr
            .contains("`tool.deslopy.lints.lone-interface`: \"error\", \"warn\" or \"off\"")
    );
}

#[test]
fn a_guard_of_an_import_that_the_project_requires_is_over_validation() {
    // Of its environment, a distribution whose module has another name.
    let project = project("smells", Some("import_guard"), "import-guard");
    let site_packages = project.join(".venv/lib/python3.12/site-packages");
    let uvloop = site_packages.join("uvloop-1.0.dist-info");
    std::fs::create_dir_all(&uvloop).unwrap();
    std::fs::write(uvloop.join("METADATA"), "Name: uvloop\n").unwrap();
    std::fs::write(uvloop.join("RECORD"), "uvloop/__init__.py,,\n").unwrap();
    let attrs = site_packages.join("attrs-1.0.dist-info");
    std::fs::create_dir_all(&attrs).unwrap();
    std::fs::write(attrs.join("METADATA"), "Name: attrs\n").unwrap();
    std::fs::write(attrs.join("RECORD"), "attrs/__init__.py,,\n").unwrap();
    let distribution = site_packages.join("py_yaml-6.0.dist-info");
    std::fs::create_dir_all(&distribution).unwrap();
    std::fs::write(project.join(".venv/pyvenv.cfg"), "home = /usr/bin\nversion = 3.12.0\n")
        .unwrap();
    std::fs::write(distribution.join("METADATA"), "Metadata-Version: 2.1\nName: Py_Yaml\n")
        .unwrap();
    std::fs::write(distribution.join("RECORD"), "yaml/__init__.py,,\n").unwrap();
    let result = run(&project, &[]);
    assert!(result.stdout.contains(
        "`jobs.formats` guards the import of `yaml` against `ImportError`, but the project always has it: `Py_Yaml>=6` is in `[project] dependencies`"
    ));
    // The two guards of `yaml` are one finding.
    assert_eq!(result.stdout.matches("guards the import of `yaml`").count(), 1);
    // An extra, a requirement with a marker, a guard that holds one of them, and a module of the
    // project, which imports an extra, may be absent.
    assert_eq!(
        keys(&project),
        ["over-validation jobs.formats import attrs", "over-validation jobs.formats import yaml"]
    );
}

#[test]
fn a_class_whose_methods_fail_until_another_runs_is_a_temporal_interface() {
    let project = project("smells", Some("temporal_interface"), "temporal-interface");
    let result = run(&project, &[]);
    assert!(result.stdout.contains(
        "error[temporal-interface]: `jobs.session.Session` makes its callers call `open` first: `send`, `close` fail until it sets `_socket`"
    ));
    assert!(
        result.stdout.contains(
            "│ if self._socket is None:\n    │     raise RuntimeError(\"call open first\")"
        )
    );
    // A method can also fail once the attribute is set.
    assert!(result.stdout.contains(
        "`jobs.session.Plan` makes its callers call `add` before `freeze`: it fails once `freeze` sets `_frozen`"
    ));
    // A method that returns while it is None needs no order. A method that `__init__` calls, one
    // that a method calls itself, and `__enter__` set it in time. `rename` fails while a phase
    // is set, and works again once `close` sets it back.
    assert_eq!(
        keys(&project),
        [
            "temporal-interface jobs.session.Plan.add",
            "temporal-interface jobs.session.Session.open"
        ]
    );
}

#[test]
fn a_parameter_that_three_functions_hand_on_unused_is_a_pass_through() {
    let project = project("smells", Some("pass_through"), "pass-through");
    let result = run(&project, &[]);
    assert!(result.stdout.contains(
        "warning[pass-through-parameter]: `jobs.report.report` takes `width` only to hand it on: 3 functions in a row pass it without a use, to `jobs.text.render`"
    ));
    assert!(result.stdout.contains(
        "the path: `jobs.report.report` → `jobs.report.page` → `jobs.report.section` → `jobs.text.render`"
    ));
    // A forwarder adds no link, a function that hands it to two calls works with it, and
    // what a function works on, its first parameter, is no pass-through. A chain in one module,
    // through its helpers, is the module's own.
    let found: Vec<String> =
        keys(&project).into_iter().filter(|key| key.starts_with("pass-through")).collect();
    assert_eq!(found, ["pass-through-parameter jobs.report.report(width)"]);
}

#[test]
fn a_function_that_branches_on_a_boolean_each_call_writes_is_a_literal_flag() {
    let project = project("smells", Some("literal_flag"), "literal-flag");
    let result = run(&project, &[]);
    assert!(result.stdout.contains(
        "error[literal-flag]: `jobs.flags.merge` branches on `skip_total`, but each of its calls writes it as a literal: 1 of 3 set it to True"
    ));
    assert!(result.stdout.contains("the calls that set it are at src/jobs/flags.py:38:1"));
    // Two functions in one, a branch that no call takes, and a method called on an instance.
    for answer in [
        "`jobs.flags.render` branches on `compact`, but each of its calls writes it as a literal: 2 of 3",
        "`jobs.flags.scan` branches on `strict`, but each of its calls writes it as a literal: 0 of 2 set it to False",
        "`jobs.flags.Picker.pick` branches on `first`, but each of its calls writes it as a literal: 1 of 2",
    ] {
        assert!(result.stdout.contains(answer), "{answer}");
    }
    // A call that computes the value, a flag kept as data, and a flag handed on are no literal flags.
    assert_eq!(
        keys(&project),
        [
            "literal-flag jobs.flags.Picker.pick(first)",
            "literal-flag jobs.flags.merge(skip_total)",
            "literal-flag jobs.flags.render(compact)",
            "literal-flag jobs.flags.scan(strict)",
        ]
    );
}

#[test]
fn a_class_that_sets_up_more_attributes_than_a_reader_can_follow_is_a_wide_class() {
    let project = project("smells", Some("wide_class"), "wide-class");
    let result = run(&project, &[]);
    assert!(result.stdout.contains(
        "error[wide-class]: `jobs.engine.Engine.__init__` sets 22 attributes: a reader cannot keep that many in mind"
    ));
    // The groups that only some methods use. `describe` uses more than a reader holds in mind,
    // and joins none.
    for group in [
        "`cache`, `cache_hits`, `cache_misses` go together: `forget`, `lookup` use them and no other attribute",
        "`log`, `errors` go together: `note` uses them and no other attribute",
        "`name`, `host`, `port`, `retries`, `timeout`, +3 more copy parameters of `__init__`",
    ] {
        assert!(result.stdout.contains(group), "{group}");
    }
    // `Pool` sets 15 attributes: three times what a reader holds in mind, which is the most.
    assert_eq!(keys(&project), ["wide-class jobs.engine.Engine"]);
}

#[test]
fn the_project_file_sets_the_limits_that_the_lints_count_against() {
    let project = project("smells", Some("wide_class"), "limits");
    let limits = |limits: &str| {
        let pyproject =
            "[project]\nname = \"jobs\"\nversion = \"0.1.0\"\n\n[tool.deslopy.limits]\n";
        std::fs::write(project.join("pyproject.toml"), format!("{pyproject}{limits}\n")).unwrap();
        run(&project, &[])
    };
    // Seven in mind: notes list seven names, and `describe`'s seven attributes make a group.
    let seven = limits("held-in-mind = 7\nwide-class.attributes = 22");
    assert_eq!(seven.code, Some(0));
    assert!(!seven.stdout.contains("wide-class"));
    let seven = limits("held-in-mind = 7\nwide-class = { attributes = 21 }");
    assert_eq!(seven.code, Some(1));
    assert!(seven.stdout.contains(
        "`name`, `host`, `port`, `retries`, `timeout`, `verbose`, `region`, +1 more copy parameters"
    ));
    for (set, why) in [
        ("held-in-mind = 12", "`tool.deslopy.limits.held-in-mind`: a whole number from 3 to 9"),
        (
            "long-file.lines = 0",
            "`tool.deslopy.limits.long-file.lines`: a whole number of 1 or more",
        ),
        ("long-file.words = 10", "`tool.deslopy.limits`: no limit `long-file.words`"),
    ] {
        let wrong = limits(set);
        assert_eq!(wrong.code, Some(2), "{set}");
        assert!(wrong.stderr.contains(why), "{set}: {}", wrong.stderr);
    }
}

#[test]
fn functions_that_switch_on_the_same_kinds_are_a_repeated_switch_that_only_warns() {
    let project = project("smells", Some("repeated_switch"), "repeated-switch");
    let result = run(&project, &[]);
    assert_eq!(result.code, Some(0));
    for kinds in [
        "the subclasses of `jobs.kinds.Shape`",
        "the members of `jobs.kinds.Color`",
        "the strings \"fast\", \"slow\"",
    ] {
        let message = format!(
            "warning[repeated-switch]: 2 functions switch on {kinds}: a new kind must be added to each"
        );
        assert!(result.stdout.contains(&message), "{message}");
    }
    // A test of several kinds at once is a filter, and so are tests that `or` joins. A test with
    // `is not` is a guard. A method of the enum is the enum's own. A switch that ends in
    // `assert_never` is exhaustive. A switch with a default that gives a value, an `else`, a
    // `case _` or the code after it, is partial: a new kind needs no arm.
    assert_eq!(
        keys(&project),
        [
            "repeated-switch \"fast\", \"slow\"",
            "repeated-switch jobs.kinds.Color",
            "repeated-switch jobs.kinds.Shape",
        ]
    );
}

/// Runs git in `project` with `arguments`, as a test user.
fn git(project: &Path, arguments: &[&str]) {
    let status = command("git", project)
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(arguments)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn the_history_counts_what_grows_and_no_moved_code() {
    let project = project("smells", Some("repeated_switch"), "history");
    let git = |arguments: &[&str]| git(&project, arguments);
    let commit = |message: &str| {
        git(&["add", "-A"]);
        git(&["commit", "-qm", message]);
    };
    let edit = |file: &str, change: &dyn Fn(String) -> String| {
        let path = project.join("src/jobs").join(file);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        std::fs::write(&path, change(text)).unwrap();
    };
    let sides =
        "\n\ndef sides(shape: Shape) -> int:\n    return 4 if isinstance(shape, Square) else 0\n";
    let rolls = "\n\ndef rolls(shape: Shape) -> bool:\n    return isinstance(shape, Circle)\n";
    git(&["init", "-q"]);
    commit("the kinds, and switches on them");
    edit("draw.py", &|text| text + sides);
    commit("a switch");
    edit("draw.py", &|text| text + rolls);
    commit("another switch");
    // A move adds no switch code.
    edit("draw.py", &|text| text.replace(sides, ""));
    edit("geometry.py", &|_| format!("from jobs.kinds import Shape, Square{sides}"));
    commit("move a switch");
    edit("kinds.py", &|text| text + "\n\nclass Hexagon(Shape):\n    pass\n");
    commit("a kind");
    // A test of a kind's name outside the switches' files is no switch code.
    let audit = "from jobs.kinds import Square\n\n\ndef audited(kinds: set[type]) -> bool:\n    return Square in kinds\n";
    edit("audit.py", &|_| audit.to_owned());
    commit("other code");
    let result = run(&project, &[]);
    assert_eq!(result.code, Some(0));
    assert!(result.stdout.contains(
        "the history: 1 commit added a kind, and 2 commits added switch code for the kinds there were: the switches grow faster"
    ));
    assert!(
        result
            .stdout
            .contains("the history: neither the kinds nor the switches grew since they came")
    );
    let mut pyproject = std::fs::read_to_string(project.join("pyproject.toml")).unwrap();
    pyproject.push_str("\n[tool.deslopy]\nhistory = false\n");
    std::fs::write(project.join("pyproject.toml"), pyproject).unwrap();
    assert!(!run(&project, &[]).stdout.contains("= note: the history:"));
}

#[test]
fn a_test_that_sleeps_or_reads_the_real_clock_is_time_in_test() {
    let project = project("smells", Some("time_in_test"), "time-in-test");
    let result = run(&project, &[]);
    assert_eq!(result.code, Some(1));
    assert!(result.stdout.contains(
        "`tests.test_clock.test_waits_for_the_worker` uses the real clock: `time.sleep`"
    ));
    // ty sees through the alias, and a function written in a test is part of it.
    assert!(
        result
            .stdout
            .contains("`tests.test_clock.test_reads_the_clock` uses the real clock: `now`")
    );
    assert!(result.stdout.contains("it uses the clock at tests/test_clock.py:17:1"));
    // A wait of zero, the project's own `sleep`, and code that is no test are not reported.
    assert_eq!(
        keys(&project),
        [
            "time-in-test tests.test_clock.test_reads_the_clock",
            "time-in-test tests.test_clock.test_waits_for_the_worker",
        ]
    );
}

#[test]
fn the_subclasses_of_two_classes_that_come_in_pairs_are_a_parallel_hierarchy_that_only_warns() {
    let project = project("smells", Some("parallel_hierarchy"), "parallel-hierarchy");
    let result = run(&project, &[]);
    assert_eq!(result.code, Some(0));
    assert!(result.stdout.contains(
        "warning[parallel-hierarchy]: The subclasses of `jobs.formats.Reader` and \
         `jobs.formats.TextWriter` come in pairs: 3 kinds have a class in each, `Csv`, `Json`, `Xml`"
    ));
    assert!(result.stdout.contains("let each class of one hierarchy hold one of the other"));
    // `Writer` holds the same pairs as `TextWriter`, which is lower, and `Parser` has too few.
    assert_eq!(keys(&project), ["parallel-hierarchy jobs.formats.Reader,jobs.formats.TextWriter"]);
}

const README_RULES: [&str; 5] =
    ["empty-claim", "repeated-pitch", "section-bloat", "buried-quickstart", "badge-soup"];

#[test]
fn readme_checks_are_independent_and_opt_in() {
    let root = project("clean", None, "readme-options");
    let pitch = "This tool collects build logs and stores each report in a local directory.";
    let badges =
        "[![build](https://img.shields.io/badge/build-pass)](https://example.org) ".repeat(6);
    let mut sections = String::new();
    for i in 1..=5 {
        writeln!(sections, "## Feature {i}\n\nSave time.\n").unwrap();
    }
    let details = "Read the manual for details about the file layout. ".repeat(30);
    let text = format!(
        "# Kit\n\n{badges}<img src=\"https://ci.example.org/badge.svg\">\n\nBlazing **fast**.\n\n{pitch}\n\n## Details\n\n{pitch}\n\n{details}\n\n{sections}## Usage\n\n```sh\npip install kit\n```\n"
    );
    std::fs::write(root.join("README.md"), text).unwrap();
    assert_eq!(chosen_findings(&root, &README_RULES), [] as [serde_json::Value; 0]);
    for rule in README_RULES {
        choose_rules(&root, &[rule]);
        let hits = chosen_findings(&root, &README_RULES);
        assert_eq!(hits.len(), 1, "{rule}: {hits:?}");
        assert_eq!(hits[0]["lint"], rule);
        assert_eq!(hits[0]["level"], "warning");
        assert_eq!(hits[0]["file"], "README.md");
    }
    choose_rules(&root, &README_RULES);
    let report = run(&root, &["net", "--json"]);
    let scoped: serde_json::Value = serde_json::from_str(&report.stdout).unwrap();
    assert_eq!(scoped["count"], 0);
}

#[test]
fn readme_checks_skip_examples_quotes_and_supported_claims() {
    let root = project("clean", None, "readme-controls");
    choose_rules(&root, &README_RULES);
    let text = r"# Kit

Try `pip install kit`.

> Blazing fast with seamless integration.

We are not production-ready.

The parser isn’t blazing fast.

Blazing fast at 300 requests per second.

See the [benchmark](https://example.org) for our blazing fast parser.

```markdown
Production-ready with seamless integration.
![badge](badge.svg) ![badge](badge.svg) ![badge](badge.svg) ![badge](badge.svg)
![badge](badge.svg) ![badge](badge.svg) ![badge](badge.svg) ![badge](badge.svg)
```

## FAQ

";
    let questions = "### Can I install this version?\n\nYes.\n\n".repeat(6);
    let details = "Read the manual for details about the file layout. ".repeat(35);
    let update = "Fixed a bug in the command that copies large archives to external drives.";
    let badges = "![build](badge.svg) ".repeat(4);
    std::fs::write(
        root.join("README.md"),
        format!("{text}{questions}{details}\n\n```python\nimport kit\n```\n\n## May\n\n{update}\n\n{badges}\n\n## June\n\n{update}\n\n{badges}\n"),
    )
    .unwrap();
    assert_eq!(chosen_findings(&root, &README_RULES), [] as [serde_json::Value; 0]);
}

#[test]
fn readme_limits_apply_to_each_check() {
    let root = project("clean", None, "readme-limits");
    choose_rules(&root, &README_RULES);
    let config = root.join("pyproject.toml");
    let mut settings = std::fs::read_to_string(&config).unwrap();
    settings.push_str(
        "[tool.deslopy.limits]
repeated-pitch.words = 4
section-bloat.sections = 2
section-bloat.words = 4
buried-quickstart.words = 7
badge-soup.badges = 1
",
    );
    std::fs::write(&config, settings).unwrap();
    let text = "# Kit

![build](badge.svg) ![CI](ci/badge.svg)

## Logs

Save all logs locally.

## Privacy

Save all logs locally.

## Start

```python
import kit
```
";
    std::fs::write(root.join("README.md"), text).unwrap();
    let hits = chosen_findings(&root, &README_RULES);
    let names: Vec<_> = hits.iter().map(|d| d["lint"].as_str().unwrap()).collect();
    assert_eq!(names, README_RULES[1..]);
}

#[test]
fn readme_reports_have_stable_keys_and_source_locations() {
    let root = project("clean", None, "readme-keys");
    let path = root.join("docs/README.md");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let body = "# Kit\n\nA production-ready toolkit.\n";
    std::fs::write(&path, body).unwrap();
    std::fs::write(root.join("pyproject.toml"), "[tool.deslopy.lints]\nempty-claim = 'error'\n")
        .unwrap();
    let report = run(&root, &["--sarif"]);
    assert_eq!(report.code, Some(1));
    let sarif: serde_json::Value = serde_json::from_str(&report.stdout).unwrap();
    let hit = &sarif["runs"][0]["results"][0];
    assert_eq!(hit["ruleId"], "empty-claim");
    assert_eq!(hit["locations"][0]["physicalLocation"]["region"]["startLine"], 3);
    assert_eq!(run(&root, &["--update-baseline", "debt"]).code, Some(0));
    std::fs::write(path, format!("\n\n{body}")).unwrap();
    assert_eq!(run(&root, &["--baseline", "debt"]).code, Some(0));
}

#[test]
fn readme_text_that_a_reader_cannot_scan_is_a_wall_of_text_that_only_warns() {
    let project = project("smells", Some("wall_of_text"), "wall-of-text");
    let result = run(&project, &[]);
    assert_eq!(result.code, Some(0));
    for message in [
        "README.md:9:1",
        "a paragraph of 90 words in 5 sentences: readers skip a wall of text",
        "a heading that lists 4 things: a heading names one",
        "3 of the 4 items of a list hold 3 sentences or more: readers skip a wall of text",
        "4 of its 4 items start with a code span: a table keyed by it reads faster",
        "a table cell of 45 words in 3 sentences: a cell holds one fact",
        "210 words with no heading, short list, table, code or picture between them",
    ] {
        assert!(result.stdout.contains(message), "{message}");
    }
    // A paragraph of 79 words, prose that code splits, commas in parentheses,
    // short items, a short cell and a badge are not reported. In the code, a
    // license header and a docstring of fields are not either.
    assert_eq!(
        keys(&project),
        [
            "wall-of-text README.md#lints:list",
            "wall-of-text README.md#options-flags-and-more-modes-and-kinds:heading",
            "wall-of-text README.md#story:stretch",
            "wall-of-text README.md#table:cell",
            "wall-of-text README.md#usage:paragraph",
            "wall-of-text jobs.retry.Policy.give_up:comment",
            "wall-of-text jobs.retry.backoff:comment",
        ]
    );
    // The README concerns the project, not one package of it; its code is in the package.
    let jobs = run(&project, &["jobs"]).stdout;
    assert!(!jobs.contains("README.md"));
    assert!(jobs.contains(
        "a paragraph of 148 words in 5 sentences in `jobs.retry.backoff`: readers skip a wall of text"
    ));
    assert!(jobs.contains("src/jobs/retry.py:56:1"));
}

#[test]
fn sibling_overrides_that_repeat_statements_are_a_copied_override_that_only_warns() {
    let project = project("smells", Some("copied_override"), "copied-override");
    let result = run(&project, &[]);
    assert_eq!(result.code, Some(0));
    assert!(result.stdout.contains(
        "warning[copied-override]: Subclasses of `jobs.reports.Report` repeat up to 3 statements in `render`: `Html`, `Text`"
    ));
    assert!(result.stdout.contains("the others are at src/jobs/reports.py:23:1"));
    // The two statements that the overrides of `title` share are too few.
    assert_eq!(keys(&project), ["copied-override jobs.reports.Report.render"]);
}

#[test]
fn a_check_of_whether_a_class_has_an_attribute_is_over_validation() {
    // A class that makes attributes, or that inherits from outside the project, may have any.
    let project = project("smells", Some("attribute_check"), "attribute-check");
    let result = run(&project, &[]);
    for answer in [
        "`jobs.ops.Op` has `name`, which it has",
        "`jobs.ops.Op` has `dim`, which only classes below it have: `jobs.ops.SumOp`",
        "`jobs.ops.Op` has `size`, which no class of the project has",
    ] {
        assert!(result.stdout.contains(answer), "{answer}");
    }
    assert_eq!(
        keys(&project),
        [
            "over-validation jobs.ops.Op.dim",
            "over-validation jobs.ops.Op.name",
            "over-validation jobs.ops.Op.size",
        ]
    );
}

#[test]
fn a_report_shows_the_errors_that_matter_most_and_full_shows_them_all() {
    let project = project("field_leak", None, "ranked");
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    // A README that only warns.
    let readme = tests.join("variants/smells/wall_of_text/README.md");
    std::fs::copy(readme, project.join("README.md")).unwrap();
    let mut pyproject = std::fs::read_to_string(project.join("pyproject.toml")).unwrap();
    pyproject.push_str("\n[tool.deslopy.limits]\nshown = 1\n");
    std::fs::write(project.join("pyproject.toml"), pyproject).unwrap();

    // `items` is known in 5 places, and `head` in 1: the larger comes first.
    let top = run(&project, &[]);
    assert_eq!(top.code, Some(1));
    let items =
        top.stdout.find("error[field-leak]: 2 fields of `runqueue.queue.ring.RunQueue`").unwrap();
    let head = top.stdout.find("    head — 1 access site").unwrap();
    assert!(items < head);
    assert!(!top.stdout.contains("warning["));
    assert!(top.stdout.ends_with(
        "note: showing 1 of 6 ranked reports. Use `--full` to see all.\n\
         deslopy: 2 errors, 5 warnings, well done!\n"
    ));

    let full = run(&project, &["--full"]);
    assert_eq!(full.code, Some(1));
    assert_eq!(full.stdout.matches("warning[wall-of-text]").count(), 5);
    assert!(full.stdout.find("warning[").unwrap() > full.stdout.find("    head —").unwrap());
    assert!(!full.stdout.contains("ranked reports"));
    let json = run(&project, &["--full", "--json"]);
    assert!(json.stderr.contains("'--full' and '--json' cannot be given together"));
}

#[test]
fn a_dependency_that_the_environment_does_not_hold_is_named_with_how_to_name_another() {
    let project = project("field_leak", None, "environment");
    let pyproject = project.join("pyproject.toml");
    let mut text = std::fs::read_to_string(&pyproject).unwrap();
    text.push_str("dependencies = [\"left-pad>=1\"]\n");
    std::fs::write(&pyproject, &text).unwrap();
    let missing = run(&project, &[]);
    assert!(missing.stderr.contains(
        "deslopy: 1 distribution that `[project] dependencies` requires is not installed: \
         `left-pad`"
    ));
    assert!(missing.stderr.contains("install the project's dependencies there, or name another"));

    assert_eq!(run(&project, &["--update-baseline", "debt"]).code, Some(2));
    assert!(!project.join("debt").exists());

    // An environment that holds it, outside the project's `.venv`.
    let environment = project.join("envs/main");
    let distribution = environment.join("lib/python3.12/site-packages/left_pad-1.0.dist-info");
    std::fs::create_dir_all(&distribution).unwrap();
    std::fs::write(distribution.join("METADATA"), "Name: left-pad\n").unwrap();
    std::fs::write(distribution.join("RECORD"), "left_pad/__init__.py,,\n").unwrap();
    std::fs::write(environment.join("pyvenv.cfg"), "home = /usr/bin\nversion = 3.12.0\n").unwrap();
    let named = run(&project, &["--python", "envs/main"]);
    assert!(!named.stderr.contains("not installed"), "{}", named.stderr);
    text.push_str("\n[tool.deslopy.environment]\npython = \"envs/main\"\n");
    std::fs::write(&pyproject, &text).unwrap();
    let set = run(&project, &[]);
    assert!(!set.stderr.contains("not installed"), "{}", set.stderr);

    let wrong = run(&project, &["--python", "envs/none"]);
    assert_eq!(wrong.code, Some(2));
    assert!(wrong.stderr.contains("Invalid `--python` argument `envs/none`"), "{}", wrong.stderr);
}

#[test]
fn a_file_that_does_not_parse_is_named_and_the_others_are_read() {
    let project = project("field_leak", None, "unparsed");
    std::fs::write(project.join("src/runqueue/broken.py"), "def broken(:\n    pass\n").unwrap();
    let result = run(&project, &[]);
    assert!(result.stderr.contains("deslopy: src/runqueue/broken.py:1:"), "{}", result.stderr);
    assert!(result.stderr.contains("cannot parse: "));
    assert!(
        result.stdout.contains("error[field-leak]: 2 fields of `runqueue.queue.ring.RunQueue`")
    );
}

#[test]
fn an_incomplete_scan_keeps_the_baseline() {
    let root = project("module_cycle", None, "incomplete-baseline");
    let baseline = root.join("debt");
    assert_eq!(run(&root, &["--update-baseline", "debt"]).code, Some(0));
    let debt = std::fs::read(&baseline).unwrap();
    let socket = root.join("src/net/socket.py");
    std::fs::write(&socket, "def broken(:\n").unwrap();
    let partial = run(&root, &["--baseline", "debt", "--json"]);
    let report: serde_json::Value = serde_json::from_str(&partial.stdout).unwrap();
    assert_eq!(report["baseline"]["fixed"], serde_json::json!([]));
    let update = run(&root, &["--update-baseline", "debt"]);
    assert_eq!(update.code, Some(2));
    assert_eq!(std::fs::read(&baseline).unwrap(), debt);
    std::fs::rename(socket, root.join("test_socket.py")).unwrap();
    let test = run(&root, &["--update-baseline", "debt"]);
    assert_eq!(test.code, Some(2));
    assert!(test.stderr.contains("test_socket.py:1:"));
    assert_eq!(std::fs::read(baseline).unwrap(), debt);
}

#[test]
fn incomplete_scans_fail_in_all_formats() {
    let root = project("clean", None, "incomplete-formats");
    std::fs::write(root.join("broken.py"), "def broken(:\n").unwrap();
    let partial = run(&root, &["--json"]);
    let report: serde_json::Value = serde_json::from_str(&partial.stdout).unwrap();
    assert_ne!(partial.code, Some(0));
    assert_eq!(report["ok"], false);
    assert_eq!(report["complete"], false);
    let text = run(&root, &[]);
    assert!(text.stdout.contains("incomplete scan"));
    assert!(!text.stdout.contains("deslopy: ok"));
    let sarif = run(&root, &["--sarif"]);
    let log: serde_json::Value = serde_json::from_str(&sarif.stdout).unwrap();
    assert_eq!(log["runs"][0]["invocations"][0]["executionSuccessful"], false);
}

#[test]
fn only_active_requirements_block_a_baseline_update() {
    let root = project("clean", None, "conditional-requirement");
    let config = root.join("pyproject.toml");
    let baseline = root.join("debt");
    let update = || run(&root, &["--update-baseline", "debt"]);
    for (marker, active) in [
        (">= '3.8'", true),
        ("< '3.0'", false),
        (">= '3.8' and sys_platform == 'unknown'", false),
        ("< '3.0' or sys_platform != 'unknown'", true),
    ] {
        std::fs::write(
            &config,
            format!(
                "[project]\ndependencies = [\"missing-dependency-xyz; python_version {marker}\"]\n"
            ),
        )
        .unwrap();
        std::fs::write(&baseline, "known debt").unwrap();
        assert_eq!(update().code, Some(if active { 2 } else { 0 }));
        assert_eq!(std::fs::read_to_string(&baseline).unwrap() == "known debt", active);
    }
}

#[test]
fn in_each_lint_the_code_that_changes_most_comes_first_and_the_history_follows_renames() {
    let project = project("field_leak", None, "churn");
    let pool = "class Pool:\n    def __init__(self) -> None:\n        self.free: list[int] = []\n        \
                self.size = 0\n\n    def take(self) -> int:\n        self.size -= 1\n        \
                return self.free.pop()\n";
    let drain = "from runqueue.pools import Pool\n\n\ndef drain(pool: Pool) -> None:\n    \
                 pool.free.clear()\n";
    let path = |name: &str| project.join("src/runqueue").join(name);
    std::fs::write(path("pool.py"), pool).unwrap();
    std::fs::write(path("drain.py"), drain).unwrap();
    let commit = |message: &str| {
        git(&project, &["add", "-A"]);
        git(&project, &["commit", "-qm", message]);
    };
    let grow = |name: &str, line: &str| {
        let text = std::fs::read_to_string(path(name)).unwrap();
        std::fs::write(path(name), text + line).unwrap();
    };
    git(&project, &["init", "-q"]);
    commit("the queue and the pool");
    grow("pool.py", "\n\nLIMIT = 1\n");
    commit("a limit");
    grow("pool.py", "\n\nSTEP = 1\n");
    commit("a step");
    git(&project, &["mv", "src/runqueue/pool.py", "src/runqueue/pools.py"]);
    commit("rename the pool");
    grow("pools.py", "\n\nSPARE = 1\n");
    commit("a spare");

    let result = run(&project, &[]);
    // `Pool.free` is known in one place, but its code changed most; a pure rename changes none.
    let at = |text: &str| result.stdout.find(text).unwrap();
    assert!(at("`Pool.free` is known outside") < at("2 fields of `runqueue.queue.ring.RunQueue`"));
    assert!(result.stdout.contains(
        "  --> src/runqueue/drain.py:5:1\n  = note: the history: 4 commits of the last 12 months \
         changed its code, 1 of them in 2 or more of its 2 modules\n"
    ));
    assert!(result.stdout.contains(
        "= note: the history: 1 commit of the last 12 months changed its code, 1 of them in 2 or \
         more of its 3 modules"
    ));
}

const EXPERIMENTS: [(&str, &str); 3] = [
    (
        "repeated-operation",
        "shop.catalog.Catalog.stock then shop.catalog.Catalog.set_stock: p0.set_stock(p1, p0.stock(p1) - 1)",
    ),
    ("data-clump", "shop.cart.pack(width, height, depth)"),
    ("unused-return-value", "shop.box._record(return)"),
];

fn experimental_findings(project: &Path) -> Vec<serde_json::Value> {
    chosen_findings(project, &EXPERIMENTS.map(|(rule, _)| rule))
}

fn chosen_findings(project: &Path, rules: &[&str]) -> Vec<serde_json::Value> {
    let output = run(project, &["--json"]);
    assert_ne!(output.code, Some(2), "{}", output.stderr);
    let report: serde_json::Value = serde_json::from_str(&output.stdout).unwrap();
    let hits = report["diagnostics"].as_array().unwrap();
    hits.iter().filter(|d| rules.iter().any(|rule| d["lint"] == *rule)).cloned().collect()
}

#[test]
fn experimental_checks_run_only_when_selected() {
    let project = project("experiments", None, "experimental-levels");
    assert_eq!(experimental_findings(&project), [] as [serde_json::Value; 0]);
    for (rule, key) in EXPERIMENTS {
        std::fs::write(
            project.join("pyproject.toml"),
            format!("[tool.deslopy.lints]\n{rule} = 'warn'\n"),
        )
        .unwrap();
        let selected = experimental_findings(&project);
        assert_eq!(selected.len(), 1, "{rule}");
        assert_eq!(selected[0]["key"], key);
        assert_eq!(selected[0]["level"], "warning");
    }
}

#[test]
fn experimental_checks_clear_when_the_interfaces_change() {
    let fixed = project("experiments", Some("fixed"), "experimental-fixed");
    assert_eq!(experimental_findings(&fixed), [] as [serde_json::Value; 0]);
}

#[test]
fn experimental_checks_skip_different_operations_changed_values_and_external_callers() {
    let controls = project("experiments", Some("controls"), "experimental-controls");
    assert_eq!(experimental_findings(&controls), [] as [serde_json::Value; 0]);
}

#[test]
fn repeated_operations_can_span_adjacent_statements() {
    let adjacent = project("experiments", Some("adjacent"), "experimental-adjacent");
    let findings = experimental_findings(&adjacent);
    assert!(findings.iter().any(|d| d["key"] == "shop.catalog.Catalog.stock then shop.catalog.Catalog.set_stock: p0.stock(p1); p0.set_stock(p1, 0)"));
}

#[test]
fn repeated_operations_have_separate_keys_and_follow_the_client_scope() {
    let root = project("experiments", None, "operations");
    choose_rules(&root, &["repeated-operation"]);
    assert_eq!(run(&root, &["--update-baseline", "debt"]).code, Some(0));
    for module in ["cart", "shipping"] {
        let file = root.join(format!("shop/{module}.py"));
        let source = std::fs::read_to_string(&file).unwrap();
        let increment = "\ndef add(catalog: Catalog, name: str):\n    catalog.set_stock(name, catalog.stock(name) + 1)\n";
        std::fs::write(file, source + increment).unwrap();
    }
    assert_eq!(experimental_findings(&root).len(), 2);
    let output = run(&root, &["--json", "--baseline", "debt", "shop.shipping"]);
    let report: serde_json::Value = serde_json::from_str(&output.stdout).unwrap();
    let findings = report["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["file"], "shop/shipping.py");
    assert!(findings[0]["key"].as_str().unwrap().contains("+ 1"));
}

#[test]
fn a_rebound_name_does_not_consume_a_parameter() {
    let root = project("experiments", None, "rebound");
    choose_rules(&root, &["data-clump"]);
    for body in
        ["a = b = c = 1\n    return a + b + c", "return [a + b + c for a, b, c in [(1,2,3)]]"]
    {
        std::fs::write(root.join("shop/box.py"), format!("def volume(a, b, c):\n    {body}\n"))
            .unwrap();
        assert_eq!(experimental_findings(&root), [] as [serde_json::Value; 0]);
    }
}

#[test]
fn tests_distinguish_private_functions_with_the_same_name() {
    let root = project("experiments", None, "test-binding");
    choose_rules(&root, &["unused-return-value"]);
    std::fs::write(root.join("other.py"), "def _record(): return 3\n").unwrap();
    std::fs::write(root.join("test_read.py"), "from other import _record\nassert _record() == 3\n")
        .unwrap();
    assert_eq!(experimental_findings(&root).len(), 1);
    std::fs::write(root.join("README.md"), [0xff]).unwrap();
    assert_eq!(experimental_findings(&root), [] as [serde_json::Value; 0]);
}

const PATTERNS: [&str; 3] = ["repeated-traversal", "repeated-adapter", "constructor-family"];

#[test]
fn pattern_rules_report_matching_sites_only_when_selected() {
    let project = project("patterns", None, "pattern-options");
    assert_eq!(chosen_findings(&project, &PATTERNS), [] as [serde_json::Value; 0]);
    for (rule, pair) in PATTERNS.into_iter().zip([
        ["tree.Node.mark", "tree.Node.set_depth"],
        ["wire.load_message", "wire.load_attachment"],
        ["backends.reader", "backends.writer"],
    ]) {
        std::fs::write(
            project.join("pyproject.toml"),
            format!("[tool.deslopy.lints]\n{rule} = 'warn'\n"),
        )
        .unwrap();
        let hits = chosen_findings(&project, &PATTERNS);
        assert_eq!(hits.len(), 1, "{rule}");
        assert_eq!(hits[0]["lint"], rule);
        assert!(hits[0]["message"].as_str().unwrap().starts_with("2 functions "), "{hits:?}");
        let key = hits[0]["key"].as_str().unwrap();
        assert!(pair.iter().all(|name| key.contains(name)), "{key}");
    }
}

#[test]
fn sharing_the_iterator_adapter_and_constructor_table_clears_the_findings() {
    let project = project("patterns", Some("fixed"), "pattern-fixes");
    assert_eq!(chosen_findings(&project, &PATTERNS), [] as [serde_json::Value; 0]);
}

#[test]
fn a_shared_adapter_is_visible_from_either_client_module() {
    let project = project("patterns", Some("typed_adapter"), "pattern-adapter-scope");
    let mut keys = Vec::new();
    for module in ["send", "receive"] {
        let result = run(&project, &[module, "--json"]);
        let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
        let hits: Vec<_> = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["lint"] == "repeated-adapter")
            .collect();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["file"], format!("{module}.py"));
        assert!(hits[0]["message"].as_str().unwrap().starts_with("2 functions "));
        keys.push(hits[0]["key"].clone());
    }
    assert_eq!(keys[0], keys[1]);
}

#[test]
fn reordering_pattern_methods_preserves_baselines_and_report_keys() {
    let root = project("patterns", None, "pattern-method-order");
    std::fs::write(
        root.join("pyproject.toml"),
        "[tool.deslopy.lints]\nrepeated-traversal='warn'\n",
    )
    .unwrap();
    let key = |root: &Path| {
        chosen_findings(root, &["repeated-traversal"])[0]["key"].as_str().unwrap().to_owned()
    };
    let original = key(&root);
    let (names, detail) = original.split_once(": ").unwrap();
    let (first, second) = names.split_once(", ").unwrap();
    let legacy = format!("repeated-traversal {second}, {first}: {detail}");
    std::fs::write(root.join("baseline"), legacy).unwrap();
    let path = root.join("tree.py");
    let source = std::fs::read_to_string(&path).unwrap();
    let mut methods: Vec<_> = source.split("\n    def ").collect();
    methods.swap(1, 2);
    std::fs::write(path, methods.join("\n    def ")).unwrap();
    assert_eq!(key(&root), original);
    let result = run(&root, &["--json", "--baseline", "baseline"]);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(report["baseline"]["covered"], 1);
    assert_eq!(report["baseline"]["fixed"], serde_json::json!([]));
}

const PYTHON_PATTERNS: [&str; 4] =
    ["dataclass-copy", "repeated-state-scope", "repeated-property", "repeated-handler-chain"];

fn choose_rules(project: &Path, rules: &[&str]) {
    let mut config = String::from("[tool.deslopy.lints]\n");
    for rule in rules {
        writeln!(config, "{rule} = 'warn'").unwrap();
    }
    std::fs::write(project.join("pyproject.toml"), config).unwrap();
}

#[test]
fn python_patterns_only_run_when_selected() {
    let root = project("python_patterns", None, "python-pattern-levels");
    assert_eq!(chosen_findings(&root, &PYTHON_PATTERNS), [] as [serde_json::Value; 0]);
    for (rule, detail) in PYTHON_PATTERNS.into_iter().zip([
        "Draft.stamp",
        "self.mode",
        "depth, height, width",
        "forms.cache(arg1), forms.lookup(arg1)",
    ]) {
        choose_rules(&root, &[rule]);
        let hits = chosen_findings(&root, &PYTHON_PATTERNS);
        assert_eq!(hits.len(), 1, "{rule}: {hits:?}");
        assert_eq!(hits[0]["lint"], rule);
        assert_eq!(hits[0]["level"], "warning");
        assert!(hits[0]["key"].as_str().unwrap().contains(detail), "{hits:?}");
    }
}

#[test]
fn shared_python_implementations_clear_the_four_findings() {
    let root = project("python_patterns", Some("shared"), "python-pattern-fixes");
    choose_rules(&root, &PYTHON_PATTERNS);
    assert_eq!(chosen_findings(&root, &PYTHON_PATTERNS), [] as [serde_json::Value; 0]);
}

#[test]
fn python_patterns_require_matching_behavior() {
    let root = project("python_patterns", None, "python-pattern-controls");
    let file = root.join("forms.py");
    let source = std::fs::read_to_string(&file).unwrap();
    for (rule, old, new) in [
        (
            "dataclass-copy",
            "    stamp: str = \"\"",
            "    stamp: str = \"\"\n\n    def __post_init__(self):\n        print(self)",
        ),
        ("dataclass-copy", "version=version, stamp=str(draft)", "stamp=str(draft)"),
        ("dataclass-copy", "stamp=str(draft)", "stamp=str([draft for draft in range(10)])"),
        ("dataclass-copy", "draft = Draft(name, version", "draft = Draft(name.upper(), version"),
        ("repeated-state-scope", "self.mode = saved", "self.mode = mode"),
        ("repeated-state-scope", "self.mode = mode", "self.mode = str(mode)"),
        (
            "repeated-property",
            "return self.values[\"width\"]",
            "return self.values.get(\"width\", 80)",
        ),
        ("repeated-property", "def height(self, value: int)", "def height(self, value: str)"),
        ("repeated-handler-chain", "if found is not None:", "if found:"),
        ("repeated-handler-chain", "found = lookup(query)", "found = cache(query)"),
        (
            "repeated-handler-chain",
            "return found\n    return None",
            "return found\n    return False",
        ),
    ] {
        assert!(source.contains(old));
        std::fs::write(&file, source.replace(old, new)).unwrap();
        choose_rules(&root, &[rule]);
        assert!(chosen_findings(&root, &PYTHON_PATTERNS).is_empty(), "{rule}: {new}");
    }
}

#[test]
fn python_patterns_compare_restored_arguments_and_handler_order() {
    let root = project("python_patterns", None, "python-pattern-protocols");
    choose_rules(&root, &["repeated-state-scope", "repeated-handler-chain"]);
    let file = root.join("forms.py");
    let source = std::fs::read_to_string(&file).unwrap()
        .replace("= self.mode", "= self.window.size()")
        .replace("self.mode = mode", "self.window.resize(mode, mode)")
        .replace("self.mode = previous", "self.window.resize(previous['width'], previous['height'])")
        .replace("self.mode = saved", "self.window.resize(saved['width'], saved['height'])")
        .replace("found = lookup(query)\n    if found is not None:\n        return found\n    return None", "return lookup(query)");
    std::fs::write(&file, &source).unwrap();
    assert_eq!(chosen_findings(&root, &PYTHON_PATTERNS).len(), 2);
    let controls = source
        .replace("saved['width'], saved['height']", "saved['height'], saved['width']")
        .replace("cache(query)", "lookup(query)")
        .replace("return lookup(query)", "return cache(query)");
    std::fs::write(&file, controls).unwrap();
    assert_eq!(chosen_findings(&root, &PYTHON_PATTERNS), [] as [serde_json::Value; 0]);
}

#[test]
fn a_field_report_measures_progress_while_the_field_still_leaks() {
    let before = project("field_groups", None, "field-group-before");
    let after = project("field_groups", Some("shared"), "field-group-after");
    let first = run(&before, &[]);
    let second = run(&after, &[]);
    for output in [&first, &second] {
        assert_eq!(output.code, Some(1));
        assert_eq!(output.stdout.matches("error[field-leak]").count(), 1, "{}", output.stdout);
        assert!(
            output.stdout.contains("2 fields of `block.Block` used by 1 client module\n  writer\n")
        );
        assert!(output.stdout.contains("outputs — 1 access site"));
        assert!(output.stdout.contains("deslopy: 2 errors"));
    }
    assert!(first.stdout.contains("slices — 6 access sites"));
    assert!(first.stdout.contains("and 1 more place"));
    assert!(second.stdout.contains("slices — 2 access sites"));
}

#[test]
fn full_field_groups_include_each_access_site() {
    let before = project("field_groups", None, "field-group-full");
    let full = run(&before, &["--full"]);
    assert!(!full.stdout.contains("more place"));
    assert!(full.stdout.contains("writer.py:18:1 `writer.output`"));
    assert_eq!(full.stdout.matches("--> writer.py:18:1").count(), 2);
    std::fs::write(before.join("debt"), "field-leak block.Block.outputs\n").unwrap();
    let single = run(&before, &["--full", "--baseline", "debt"]);
    assert!(!single.stdout.contains("more place"));
    assert!(single.stdout.contains("writer.py:18:1"));
}

#[test]
fn field_groups_keep_individual_keys_and_baseline_entries() {
    let before = project("field_groups", None, "field-group-keys");
    let after = project("field_groups", Some("shared"), "field-group-debt");
    let keys = keys(&before);
    assert_eq!(keys, ["field-leak block.Block.outputs", "field-leak block.Block.slices"]);
    let sarif = run(&after, &["--sarif"]);
    let report: serde_json::Value = serde_json::from_str(&sarif.stdout).unwrap();
    assert_eq!(report["runs"][0]["results"].as_array().unwrap().len(), 2);
    std::fs::write(after.join("debt"), "field-leak block.Block.slices\n").unwrap();
    let remaining = run(&after, &["--baseline", "debt"]);
    assert!(!remaining.stdout.contains("fields of"));
    assert!(remaining.stdout.contains("`Block.outputs` is known outside"));
    assert!(remaining.stdout.contains("1 error; 1 in the baseline"));
}

const ABSTRACTIONS: [&str; 5] = [
    "pass-through-layer",
    "speculative-generality",
    "redundant-model",
    "unnecessary-factory",
    "duplicate-policy",
];

fn check_warning_levels<const N: usize>(root: &Path, rules: [&str; N], details: [&str; N]) {
    let set = |rule, level| {
        std::fs::write(
            root.join("pyproject.toml"),
            format!("[tool.deslopy.lints]\n{rule} = '{level}'\n"),
        )
        .unwrap();
    };
    assert_eq!(run(root, &["--json"]).code, Some(0));
    let defaults = chosen_findings(root, &rules);
    assert_eq!(defaults.len(), N, "{defaults:?}");
    for (rule, detail) in rules.into_iter().zip(details) {
        let hit = defaults.iter().find(|hit| hit["lint"] == rule).unwrap();
        assert_eq!(hit["level"], "warning");
        assert!(hit["key"].as_str().unwrap().contains(detail), "{hit:?}");
        set(rule, "off");
        let hits = chosen_findings(root, &rules);
        assert_eq!(hits.len(), N - 1);
        assert!(hits.iter().all(|hit| hit["lint"] != rule));
    }
    set(rules[N - 1], "error");
    assert_eq!(run(root, &["--json"]).code, Some(1));
}

#[test]
fn abstraction_checks_warn_by_default_and_can_be_disabled_independently() {
    let root = project("abstractions", None, "abstraction-levels");
    check_warning_levels(
        &root,
        ABSTRACTIONS,
        [
            "gateway",
            "checkout._format(mode)",
            "orders.convert Order -> Ticket",
            "checkout._create",
            "p0 >= 8 and p1 > 20",
        ],
    );
}

#[test]
fn abstractions_that_change_the_result_or_support_another_choice_stay_quiet() {
    let root = project("abstractions", None, "abstraction-controls");
    for (file, old, new) in [
        ("orders", "cost=order.cost", "cost=order.cost + 1"),
        ("gateway", "orders.total(order)", "round(orders.total(order))"),
        ("checkout", "units, cost):", "units, cost=1):"),
        ("checkout", "mode=\"short\"", "mode=\"long\""),
        ("checkout", "amount > 20", "amount >= 20"),
    ] {
        let path = root.join(format!("{file}.py"));
        let code = std::fs::read_to_string(&path).unwrap();
        assert!(code.contains(old));
        std::fs::write(path, code.replace(old, new)).unwrap();
    }
    let hits = chosen_findings(&root, &ABSTRACTIONS);
    assert!(hits.is_empty(), "{hits:?}");
}

#[test]
fn callbacks_and_public_interfaces_can_have_unseen_callers() {
    let root = project("abstractions", None, "abstraction-api");
    let rules = ["pass-through-layer", "unnecessary-factory", "speculative-generality"];
    for (file, code) in
        [("checkout", "callbacks = [_create, _format]"), ("gateway", "__all__ = ['price', 'name']")]
    {
        let path = root.join(format!("{file}.py"));
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("{original}\n{code}\n")).unwrap();
    }
    let hits = chosen_findings(&root, &rules);
    assert!(hits.is_empty(), "{hits:?}");
}

const REDUCTIONS: [&str; 4] =
    ["constant-argument", "unused-parameter", "single-use-abstraction", "dead-branch"];

#[test]
fn reductions_show_one_edit_per_parameter_and_the_relevant_calls() {
    let root = project("reductions", None, "reduction-hits");
    assert_eq!(chosen_findings(&root, &REDUCTIONS), [] as [serde_json::Value; 0]);
    choose_rules(&root, &REDUCTIONS);
    let hits = chosen_findings(&root, &REDUCTIONS);
    assert_eq!(hits.len(), REDUCTIONS.len(), "{hits:?}");
    for (lint, key) in REDUCTIONS.into_iter().zip([
        "rates._price(scale)",
        "rates._round(places)",
        "rates._units",
        "rates._display(verbose)",
    ]) {
        assert!(
            hits.iter()
                .any(|hit| hit["lint"] == lint && hit["key"] == key && hit["level"] == "warning"),
            "{lint}: {hits:?}"
        );
    }
}

#[test]
fn reductions_run_independently() {
    let root = project("reductions", None, "reductions-one");
    for rule in REDUCTIONS {
        choose_rules(&root, &[rule]);
        let hits = chosen_findings(&root, &REDUCTIONS);
        // With dead-branch off, constant-argument also covers the boolean.
        let count = if rule == "constant-argument" { 2 } else { 1 };
        assert_eq!(hits.len(), count, "{rule}: {hits:?}");
        assert!(hits.iter().all(|hit| hit["lint"] == rule));
    }
}

#[test]
fn incomplete_scans_skip_reductions_that_need_callers() {
    let root = project("reductions", None, "reductions-incomplete");
    choose_rules(&root, &REDUCTIONS);
    std::fs::write(root.join("broken.py"), "def broken(:\n").unwrap();
    let result = run(&root, &["--json"]);
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(report["complete"], false);
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|hit| REDUCTIONS.iter().all(|rule| hit["lint"] != *rule))
    );
}

#[test]
fn reductions_preserve_callbacks_and_reassigned_conditions() {
    let root = project("reductions", Some("controls"), "reduction-controls");
    choose_rules(&root, &REDUCTIONS);
    // Both calls pass False, but the function reassigns the parameter before the branch.
    let hits = chosen_findings(&root, &REDUCTIONS);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["lint"], "constant-argument");
    assert_eq!(hits[0]["key"], "rates._display(verbose)");
}

#[test]
fn redundant_conversions_warn_by_default_and_respect_levels() {
    let root = project("reductions", None, "conversion-levels");
    check_warning_levels(&root, ["redundant-conversion"], ["rates: tuple(list(values))"]);
}

#[test]
fn conversions_distinguish_repeated_construction_from_a_generator_tradeoff() {
    let root = project("reductions", Some("controls"), "conversion-shapes");
    let rules = ["redundant-conversion", "temporary-list"];
    let hits = chosen_findings(&root, &rules);
    assert_eq!(hits.len(), 4, "{hits:?}");
    assert!(hits.iter().all(|hit| hit["lint"] == rules[0]));
    for expr in ["list([1])", "tuple((1, 2))", "list(tuple(xs))", "tuple(tuple(x for x in xs))"] {
        assert!(hits.iter().any(|hit| hit["key"] == format!("build: {expr}")), "{hits:?}");
    }
    choose_rules(&root, &["temporary-list"]);
    let hits = chosen_findings(&root, &["temporary-list"]);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["key"], "build: tuple([x for x in xs])");
}

#[test]
fn conversion_keys_survive_line_breaks_and_comments() {
    let root = project("reductions", None, "conversion-stability");
    let rules = ["redundant-conversion"];
    let path = root.join("rates.py");
    let mut keys = Vec::new();
    for expr in ["list([x for x in xs])", "list([x  # item\n for x in xs])"] {
        std::fs::write(&path, format!("def build(xs):\n    return {expr}\n")).unwrap();
        let hits = chosen_findings(&root, &rules);
        assert_eq!(hits.len(), 1);
        keys.push(hits[0]["key"].clone());
    }
    assert_eq!(keys[0], keys[1]);
}

#[test]
fn reductions_skip_indirect_calls_tests_and_missing_arguments() {
    let root = project("reductions", None, "reduction-external");
    choose_rules(&root, &REDUCTIONS);
    std::fs::write(root.join("rates.py"), r"
def _copy(x):
    return int(x)

def _recursive(x):
    return _recursive(x)

def _display(n, flag):
    if flag:
        return str(n)
    return n

def _price(n, scale):
    return n * scale

def hidden(n, extra):
    return n

def run(n, args):
    return _copy(n), _display(n, True), _display(n, False), _price(n, 8), _price(*args), hidden(n, 2)
").unwrap();
    std::fs::write(
        root.join("test_rates.py"),
        "from rates import _copy as copy, hidden\nassert copy(1) == hidden(1, 0)\n",
    )
    .unwrap();
    assert_eq!(chosen_findings(&root, &REDUCTIONS), [] as [serde_json::Value; 0]);
}

#[path = "end_to_end/coupling.rs"]
mod coupling;
#[path = "end_to_end/design.rs"]
mod design;
#[path = "end_to_end/experiments.rs"]
mod experiments;
#[path = "end_to_end/invariants.rs"]
mod invariants;
