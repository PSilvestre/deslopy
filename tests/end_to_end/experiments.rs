use std::fs;

use super::{choose_rules, chosen_findings, project, run};

const PATHS: [&str; 2] = ["deletion-candidate", "forwarding-chain"];

#[test]
fn private_paths_count_a_shared_leaf_once_and_stop_at_live_callers() {
    let root = project("paths", None, "private-paths");
    assert_eq!(chosen_findings(&root, &PATHS), [] as [serde_json::Value; 0]);
    choose_rules(&root, &PATHS);
    let hits = chosen_findings(&root, &PATHS);
    assert_eq!(hits.len(), 2, "{hits:?}");
    let deletion = hits.iter().find(|d| d["lint"] == PATHS[0]).unwrap();
    assert_eq!(deletion["key"], "service._unused");
    let notes = deletion["notes"].to_string();
    assert!(notes.contains("8 definition lines") && notes.contains("tests mention"));
    assert!(notes.contains("middle._leaf") && !notes.contains("_shared"));
    let chain = hits.iter().find(|d| d["lint"] == PATHS[1]).unwrap();
    assert_eq!(chain["key"], "service._start");
    let notes = chain["notes"].to_string();
    assert!(notes.contains("service.run → service._start → middle._adapt → middle.finish"));
    assert!(notes.contains("After service.run → middle.finish"));
    assert!(notes.contains("4 definition lines"));
}

#[test]
fn paths_protect_plugins_callbacks_exports_and_cycles() {
    let root = project("paths", None, "protected-paths");
    fs::write(
        root.join("pyproject.toml"),
        r#"
[project.scripts]
tool = "service:_cli"
[project.entry-points.plugins]
worker = "service:_plugin"
[tool.deslopy.lints]
deletion-candidate = "warn"
forwarding-chain = "warn"
"#,
    )
    .unwrap();
    fs::write(
        root.join("service.py"),
        r#"
from middle import _adapt, _left, _right, _shared

__all__ = ["_export"]
def _cli(): return 1
def _plugin(): return 2
def _export(): return 3
def _callback(): return 4
def _dynamic(): return 5
def _a(x): return _b(x)
def _b(x): return _a(x)
def _first(x): return _adapt(x)
def _second(x): return _adapt(x)
def run(x): return _a(x), _first(x), _second(x), _left(x), _right(x), _shared(x)
callbacks = [_callback, "_dynamic"]
"#,
    )
    .unwrap();
    let hits = chosen_findings(&root, &PATHS);
    assert!(hits.is_empty(), "{hits:?}");
}

#[test]
fn deletion_groups_cover_a_class_or_method_once() {
    let root = project("clean", None, "class-paths");
    fs::write(
        root.join("service.py"),
        r"
def _helper(): return 1

class _Old:
    def run(self): return self._read()
    def _read(self): return _helper()

class _Live:
    def run(self): return self._read()
    def _read(self): return 1
    def _unused(self): return self._leaf()
    def _leaf(self): return self._read()

def run(): return _Live().run()
",
    )
    .unwrap();
    fs::write(
        root.join("test_service.py"),
        "from service import _Live\nassert _Live()._unused()\n",
    )
    .unwrap();
    assert_eq!(chosen_findings(&root, &PATHS), [] as [serde_json::Value; 0]);
    choose_rules(&root, &PATHS[..1]);
    let hits = chosen_findings(&root, &PATHS);
    assert_eq!(hits.len(), 2, "{hits:?}");
    let class = hits.iter().find(|d| d["key"] == "service._Old").unwrap();
    let notes = class["notes"].to_string();
    assert!(notes.contains("4 definition lines") && notes.contains("service._helper"), "{notes}");
    let method = hits.iter().find(|d| d["key"] == "service._Live._unused").unwrap();
    let notes = method["notes"].to_string();
    assert!(notes.contains("2 definition lines") && notes.contains("tests mention"), "{notes}");
    assert!(notes.contains("_Live._leaf") && !notes.contains("_read"));
}

#[test]
fn deletion_respects_class_hooks_callbacks_and_dynamic_calls() {
    let root = project("clean", None, "class-hooks");
    choose_rules(&root, &PATHS);
    fs::write(
        root.join("service.py"),
        r#"
from typing import Protocol

class Hook(Protocol):
    def _hook(self): ...

class Base:
    def _override(self): return 1

class _Child(Base):
    def _override(self): return 2

class Worker:
    def _stub(self): pass
    def _hook(self): return 3
    def _callback(self): return 4
    def _unknown(self): return 5
    def _lookup(self): return 6
    @property
    def _value(self): return 7
    def __len__(self): return 8

def run(obj):
    return obj._unknown(), getattr(Worker(), "_lookup")

callbacks = [Worker()._callback]

def register(cls): return cls
@register
class _Plugin:
    def _registered(self): return 0

class Dispatcher:
    def run(self, key): return getattr(self, f"_run_{key}")()
    def _run_task(self): return 1

class Platform:
    def run(self):
        if False: self._other_os()
    def _other_os(self): return 1

class _Setup:
    state = register(Worker)

class _Repeated:
    def _first(self): return 1
class _Repeated:
    def _second(self): return 2

class _Dynamic:
    pass

path = "service._Dynamic"
"#,
    )
    .unwrap();
    let hits = chosen_findings(&root, &PATHS);
    assert!(hits.is_empty(), "{hits:?}");
}

#[test]
fn deletion_distinguishes_test_imports_from_production_and_entry_points() {
    let root = project("clean", None, "module-paths");
    let package = root.join("app");
    fs::create_dir(&package).unwrap();
    fs::write(package.join("__init__.py"), "from . import _relative\n").unwrap();
    for name in ["_direct", "_relative", "_from", "_dynamic", "_cli", "_plugin", "public"] {
        fs::write(package.join(format!("{name}.py")), "def run(): return 1\n").unwrap();
    }
    fs::write(package.join("_setup.py"), "def run(): return 1\nrun()\n").unwrap();
    fs::write(
        package.join("_old.py"),
        "class _Worker:\n    def _work(self): return 1\n\ndef run(): return 2\n",
    )
    .unwrap();
    fs::write(root.join("test_app.py"), "import app._old as old\n").unwrap();
    fs::write(
        root.join("main.py"),
        r#"
import importlib
import app._direct as direct
from app._from import run
importlib.import_module("app._dynamic")
"#,
    )
    .unwrap();
    fs::write(
        root.join("pyproject.toml"),
        r#"
[project.scripts]
app = "app._cli:run"
[project.entry-points.plugins]
worker = "app._plugin"
[tool.deslopy.lints]
deletion-candidate = "warn"
"#,
    )
    .unwrap();
    let hits = chosen_findings(&root, &PATHS);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["key"], "app._old");
    let notes = hits[0]["notes"].to_string();
    assert!(notes.contains("4 lines") && notes.contains("tests mention"), "{notes}");
}

#[test]
fn incomplete_scans_withhold_both_path_reports() {
    let root = project("paths", None, "partial-paths");
    choose_rules(&root, &PATHS);
    fs::write(root.join("broken.py"), "if :").unwrap();
    let output = run(&root, &["--json"]);
    let report: serde_json::Value = serde_json::from_str(&output.stdout).unwrap();
    assert_eq!(report["complete"], false);
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|hit| PATHS.iter().all(|rule| hit["lint"] != *rule))
    );
}

#[test]
fn verified_patch_excludes_test_side_effects_and_leaves_sources_intact() {
    let root = project("clean", None, "verified-patch");
    let path = root.join("items.py");
    let source = "def items():\n    return list([1, 2])\n";
    fs::write(&path, source).unwrap();
    fs::write(
        root.join("verify.py"),
        r"
from items import items
from pathlib import Path
assert items() == [1, 2]
assert not Path('ran').exists()
Path('ran').touch()
print('checked')
",
    )
    .unwrap();
    let output = run(
        &root,
        &["fix", "--verify", "python3 verify.py", "--verify", "python3 -m compileall -q items.py"],
    );
    assert_eq!(output.code, Some(0), "{}", output.stderr);
    assert_eq!(output.stderr.matches("checked").count(), 2);
    assert!(output.stdout.contains("+    return [1, 2]"));
    assert!(!output.stdout.contains("checked"));
    assert_eq!(fs::read_to_string(path).unwrap(), source);
    assert!(!root.join("ran").exists());
}

#[test]
fn failed_checks_never_emit_a_patch() {
    let root = project("clean", None, "failed-patch");
    let source = "xs = tuple(tuple(range(3)))\n";
    fs::write(root.join("items.py"), source).unwrap();
    for (check, when) in [
        ("raise SystemExit(1)", "before editing"),
        ("assert 'tuple(tuple' in open('items.py').read()", "after editing"),
    ] {
        fs::write(root.join("verify.py"), check).unwrap();
        let output = run(&root, &["fix", "--verify", "python3 verify.py"]);
        assert_eq!(output.code, Some(1));
        assert_eq!(output.stdout, "");
        assert!(output.stderr.contains(when), "{}", output.stderr);
        assert_eq!(fs::read_to_string(root.join("items.py")).unwrap(), source);
    }
}

#[test]
fn verification_retries_files_together_and_skips_ambiguous_or_commented_edits() {
    let root = project("clean", None, "partial-patch");
    fs::write(root.join("a.py"), "xs = tuple(list(range(3)))\n").unwrap();
    fs::write(root.join("b.py"), "xs = list([2])\n").unwrap();
    fs::write(root.join("c.py"), "xs = list([3])\n").unwrap();
    fs::write(root.join("keep.py"), "xs = list([1]), list([2])\nys = list( # required\n    [3])\n")
        .unwrap();
    fs::write(root.join("verify.py"), "assert 'list([2])' in open('b.py').read()\n").unwrap();
    let output = run(&root, &["fix", "--verify", "python3 verify.py"]);
    assert_eq!(output.code, Some(0), "{}", output.stderr);
    assert!(output.stdout.contains("+xs = tuple(range(3))"));
    assert!(output.stdout.contains("+xs = [3]"));
    assert!(!output.stdout.contains("b.py") && !output.stdout.contains("keep.py"));
    assert!(output.stderr.contains("Rejected b.py"));
}

#[test]
fn verification_stops_on_an_incomplete_project() {
    let root = project("clean", None, "incomplete-patch");
    fs::write(root.join("bad.py"), "def bad(:").unwrap();
    fs::write(root.join("items.py"), "xs = list([1])").unwrap();
    let output = run(&root, &["fix", "--verify", "python3 -c 'print(123)'"]);
    assert_eq!(output.code, Some(1));
    assert_eq!(output.stdout, "");
    assert!(output.stderr.contains("Incomplete scan"));
}

#[test]
fn deletion_plan_includes_helpers_and_tests_can_reject_the_group() {
    let root = project("paths", None, "delete-plan");
    let plan = run(&root, &["fix", "--deletion-plan"]);
    assert_eq!(plan.code, Some(0), "{}", plan.stderr);
    let report: serde_json::Value = serde_json::from_str(&plan.stdout).unwrap();
    assert_eq!(report["groups"]["service._unused"].as_array().unwrap().len(), 4);

    let rejected = run(&root, &["fix", "--delete", "--verify", "python3 test_demo.py"]);
    assert_eq!(rejected.code, Some(1), "{}", rejected.stderr);
    assert_eq!(rejected.stdout, "");
    assert!(rejected.stderr.contains("after editing"));
}

#[test]
fn verified_deletions_keep_cross_file_groups_intact() {
    let root = project("paths", None, "delete-imports");
    fs::write(root.join("test_demo.py"), "from service import run\nassert run(1) == (4, 2)\n")
        .unwrap();
    let output =
        run(&root, &["fix", "--delete", "service._unused", "--verify", "python3 test_demo.py"]);
    assert_eq!(output.code, Some(0), "{}", output.stderr);
    assert!(output.stderr.contains("Verified deletion service._unused"));
    for name in ["_unused", "_left", "_right", "_leaf"] {
        assert!(output.stdout.contains(&format!("-def {name}(")), "{}", output.stdout);
    }
    assert!(output.stdout.contains("+from middle import _adapt, _shared"));
    assert!(!output.stdout.contains("-def _shared"));
    assert!(fs::read_to_string(root.join("middle.py")).unwrap().contains("def _leaf"));
}

#[test]
fn deletion_retries_independent_groups_in_one_file_and_deletes_whole_files() {
    let root = project("clean", None, "delete-groups");
    let source = "class Live:\n    def _old(self): return 1\n\nclass _Gone:\n    pass\n\ndef _keep(): return list([1])\n";
    fs::write(root.join("service.py"), source).unwrap();
    fs::write(root.join("_retired.py"), "def run(): return 2").unwrap();
    fs::write(root.join("test_api.py"), "from service import Live, _keep\nassert _keep() == [1]\n")
        .unwrap();
    let output = run(&root, &["fix", "--delete", "--verify", "python3 test_api.py"]);
    assert_eq!(output.code, Some(0), "{}", output.stderr);
    assert!(output.stderr.contains("Rejected service._keep"), "{}", output.stderr);
    assert_eq!(fs::read_to_string(root.join("service.py")).unwrap(), source);
    assert!(root.join("_retired.py").exists());
    super::git(&root, &["init", "-q"]);
    fs::write(root.join("verified.patch"), output.stdout).unwrap();
    super::git(&root, &["apply", "verified.patch"]);
    assert!(!root.join("_retired.py").exists());
    let edited = fs::read_to_string(root.join("service.py")).unwrap();
    assert!(edited.contains("class Live:\n    pass"), "{edited}");
    assert!(edited.contains("def _keep(): return list([1])"));
    assert!(!edited.contains("_Gone"));
}

#[test]
fn deletion_requires_a_candidate_and_an_unchanged_result() {
    let root = project("clean", None, "delete-guard");
    fs::write(root.join("_old.py"), "def run(): return 1\n").unwrap();
    fs::write(
        root.join("test_guard.py"),
        "import sys\nfrom pathlib import Path\nPath(sys.argv[1]).touch()\n",
    )
    .unwrap();
    for args in [
        &["fix", "--delete", "unknown", "--verify", "python3 test_guard.py _old.py"][..],
        &["fix", "--delete", "--verify", "python3 test_guard.py _old.py"],
        &["fix", "--delete", "--verify", "python3 -c 'raise SystemExit(1)'"],
    ] {
        let output = run(&root, args);
        assert_eq!(output.code, Some(1), "{}", output.stderr);
        assert_eq!(output.stdout, "");
    }
    let output = run(&root, &["fix", "--verify", "python3 test_guard.py _old.py"]);
    assert_eq!(output.code, Some(0));
    assert_eq!(output.stdout, "");
}
