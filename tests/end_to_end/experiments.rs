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
fn fix_is_a_module_name_and_patch_flags_are_unknown() {
    let root = project("clean", None, "fix-module");
    fs::write(root.join("fix.py"), "def repair(): pass\n").unwrap();
    assert_eq!(run(&root, &["fix", "--json"]).code, Some(0));
    for flag in ["--deletion-plan", "--delete", "--verify"] {
        assert_eq!(run(&root, &["fix", flag]).code, Some(2));
    }
}

const STRUCTURE: [&str; 2] = ["unreachable-subsystem", "collapsible-abstraction"];

#[test]
fn application_roots_keep_live_paths_and_group_public_cycles_across_files() {
    let root = project("clean", None, "app-roots");
    let app = root.join("app");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("__init__.py"), "from .core import exported\n").unwrap();
    fs::write(
        app.join("core.py"),
        r#"
from .old import partner

def main(): return active()
def active(): return shared()
def shared(): return 1

def retired(): return partner() + shared()

def exported(): return _read()
def _read(): return 3
def plugin(): return prepare()
def prepare(): return 4
def dynamic(): return work()
def work(): return 5
callback = "app.core.dynamic"
"#,
    )
    .unwrap();
    fs::write(app.join("old.py"), "from .core import retired\n\ndef partner(): return retired()\n")
        .unwrap();
    fs::write(root.join("test_old.py"), "from app.core import retired\n").unwrap();
    fs::write(root.join("unrelated.py"), "def api(): return support()\ndef support(): return 1\n")
        .unwrap();
    choose_rules(&root, &STRUCTURE);
    assert_eq!(chosen_findings(&root, &STRUCTURE), [] as [serde_json::Value; 0]);
    fs::write(
        root.join("pyproject.toml"),
        r#"
[project.scripts]
start = "app.core:main"
[project.entry-points.plugins]
load = "app.core:plugin"
[tool.deslopy.lints]
unreachable-subsystem = "error"
"#,
    )
    .unwrap();
    let hits = chosen_findings(&root, &STRUCTURE);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["level"], "error");
    let notes = hits[0]["notes"].to_string();
    assert!(notes.contains("app.core.retired") && notes.contains("app.old.partner"));
    assert!(notes.contains("tests mention") && !notes.contains("shared"), "{notes}");
}

#[test]
fn analysis_counts_class_members_once_and_respects_a_guarded_launcher() {
    let root = project("clean", None, "app-guard");
    fs::write(
        root.join("service.py"),
        r#"
class Active:
    def run(self): return live()
def live(): return 1

class Old:
    def run(self): return _detail()
def _detail(): return 2

if __name__ == "__main__":
    Active().run()
"#,
    )
    .unwrap();
    assert_eq!(chosen_findings(&root, &STRUCTURE), [] as [serde_json::Value; 0]);
    choose_rules(&root, &STRUCTURE);
    let hits = chosen_findings(&root, &STRUCTURE);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["key"], "service.Old");
    assert!(hits[0]["notes"].to_string().contains("3 definition lines"));
    fs::write(root.join("broken.py"), "if :").unwrap();
    assert_eq!(chosen_findings(&root, &STRUCTURE), [] as [serde_json::Value; 0]);
}

#[test]
fn single_client_forwarders_include_the_factory_and_exclude_state_and_multiple_users() {
    let root = project("clean", None, "one-client");
    fs::write(
        root.join("service.py"),
        r"
def send(x): return x + 1
class Direct:
    def call(self, value): return send(value)
class Adapter:
    def apply(self, value): return send(value)
def _make(): return Adapter()
def run(x): return _make().apply(x), Direct().call(x)

class Stateful:
    def __init__(self): self.count = 0
    def invoke(self, x): return send(x)

class Shared:
    def forward(self, x): return send(x)

class Changes:
    def change(self, x): return send(x + 1)

def first(x): return Shared().forward(x), Stateful().invoke(x)
def second(x): return Shared().forward(x), Changes().change(x)
",
    )
    .unwrap();
    assert_eq!(chosen_findings(&root, &STRUCTURE), [] as [serde_json::Value; 0]);
    choose_rules(&root, &STRUCTURE);
    let hits = chosen_findings(&root, &STRUCTURE);
    assert_eq!(hits.len(), 2, "{hits:?}");
    let hit = hits.iter().find(|d| d["key"] == "service.Adapter").unwrap();
    assert_eq!(hit["level"], "warning");
    assert!(
        hit["notes"]
            .to_string()
            .contains("service.run → service._make → service.Adapter.apply → service.send")
    );
    assert!(hits.iter().any(|d| d["key"] == "service.Direct"));
}

#[test]
fn a_factory_and_its_private_protocol_need_a_single_client_and_implementation() {
    let root = project("clean", None, "factory-contract");
    let source = r"
from typing import Protocol

class _Store(Protocol):
    def read(self) -> int: ...

class Disk:
    def read(self) -> int: return 1

def _open() -> _Store:
    return Disk()

def fetch(): return _open().read()
";
    choose_rules(&root, &STRUCTURE);
    fs::write(root.join("service.py"), source).unwrap();
    let hits = chosen_findings(&root, &STRUCTURE);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["key"], "service._open");
    assert!(hits[0]["notes"].to_string().contains("service._Store"));
    for extra in [
        "def other(): return _open().read()",
        "class Memory:\n    def read(self) -> int: return 2\nvalue = Memory()",
    ] {
        fs::write(root.join("service.py"), format!("{source}\n{extra}\n")).unwrap();
        assert_eq!(chosen_findings(&root, &STRUCTURE), [] as [serde_json::Value; 0]);
    }
}

#[test]
fn replay_counts_deleted_definitions_and_ignores_moves_and_tests() {
    let root = project("clean", None, "replay-score");
    super::git(&root, &["init", "-q"]);
    let commit = |name| {
        super::git(&root, &["add", "-A"]);
        super::git(&root, &["commit", "-qm", name]);
    };
    fs::write(root.join("pyproject.toml"), "[project.scripts]\nstart = 'app:main'\n").unwrap();
    fs::write(root.join("app.py"), "def main(): return 1\ndef _stable(): return 7\ndef old(): return _leaf()\ndef _leaf(): return 2\ndef _move(): return 3\n").unwrap();
    fs::write(root.join("test_app.py"), "def test_old(): pass\n").unwrap();
    fs::write(root.join("README.md"), "::: app._stable\n").unwrap();
    commit("before");
    fs::write(root.join("app.py"), "def main(): return 1\ndef _stable(): return 7\n").unwrap();
    fs::write(root.join("other.py"), "def _move(): return 3\n").unwrap();
    fs::remove_file(root.join("test_app.py")).unwrap();
    commit("after");

    let result = super::command("python3", &root)
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/replay.py"))
        .args([
            ".",
            "--binary",
            super::PROGRAM,
            "--warn",
            "deletion-candidate",
            "--warn",
            STRUCTURE[0],
            "HEAD",
        ])
        .output()
        .unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let score = &report["overlap"];
    assert_eq!(score["predicted"], 2);
    assert_eq!(score["removed"], 2);
    assert_eq!(score["matched_lines"], 1);
    assert_eq!(score["precision"], 0.5);
    assert_eq!(score["recall"], 0.5);
}

#[test]
fn a_package_script_only_enables_its_own_package_and_children() {
    let root = project("clean", None, "launch-package");
    let app = root.join("cli");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("__init__.py"), "def main(): return 1\n").unwrap();
    let source = "def old(): return helper()\ndef helper(): return 2\n";
    fs::write(app.join("archive.py"), source).unwrap();
    fs::write(root.join("external.py"), source).unwrap();
    fs::write(
        root.join("pyproject.toml"),
        "[project.scripts]\nstart = 'cli:main'\n[tool.deslopy.lints]\nunreachable-subsystem = 'warn'\n",
    )
    .unwrap();
    let hits = chosen_findings(&root, &STRUCTURE);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["file"], "cli/archive.py");
}

const TEST_ONLY: [&str; 1] = ["test-only-function"];

#[test]
fn test_only_functions_need_resolved_calls_and_a_complete_scan() {
    let root = project("clean", None, "test-only-functions");
    fs::write(root.join("other.py"), "def snapshot(): pass\n").unwrap();
    fs::write(
        root.join("service.py"),
        "def snapshot(): return str(1)\ndef imported(): pass\ndef shadowed(): pass\n",
    )
    .unwrap();
    fs::write(
        root.join("test_output.py"),
        "from service import snapshot as render, imported, shadowed\n\
         import service as api\n\
         assert render() != 'snapshot'\n\
         api.snapshot()\n\
         callback = imported\n\
         def test_local(shadowed): shadowed()\n",
    )
    .unwrap();
    assert_eq!(chosen_findings(&root, &TEST_ONLY), [] as [serde_json::Value; 0]);
    choose_rules(&root, &TEST_ONLY);
    let hits = chosen_findings(&root, &TEST_ONLY);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["key"], "service.snapshot");
    assert_eq!(hits[0]["level"], "warning");
    let notes = hits[0]["notes"].to_string();
    assert!(notes.contains("test_output.py:3") && notes.contains("test_output.py:4"), "{notes}");
    fs::write(root.join("broken.py"), "if :").unwrap();
    assert_eq!(chosen_findings(&root, &TEST_ONLY), [] as [serde_json::Value; 0]);
}

#[test]
fn test_only_functions_exclude_production_uses_and_external_interfaces() {
    let root = project("clean", None, "test-only-exclusions");
    let pkg = root.join("pkg");
    fs::create_dir(&pkg).unwrap();
    fs::write(pkg.join("extra.py"), "def exported(): pass\n").unwrap();
    fs::write(
        pkg.join("__init__.py"),
        "from .api import exposed\nfrom .extra import *\ndef public(): pass\n",
    )
    .unwrap();
    fs::write(
        pkg.join("api.py"),
        r#"
__all__ = ["listed"]
def listed(): pass
def exposed(): pass
def run(): pass
def click(): pass
def worker(): pass
def active(): pass
def callback(): pass
def dynamic(): pass
def uncertain(): pass
def forwarded(): pass
def configure(): pass
def _private(): pass
def helper(): pass
class Client:
    def request(self): pass
"#,
    )
    .unwrap();
    fs::write(
        root.join("main.py"),
        r#"
from pkg.api import active as start, callback, forwarded as external
import pkg.api as api
start()
registry = [callback]
getattr(api, "dynamic")()
def handle(client): client.uncertain()
@hookspec(firstresult=True)
def configure(): pass
"#,
    )
    .unwrap();
    fs::write(
        root.join("test_api.py"),
        "from pkg import api, public, extra
public()
extra.exported()
api.listed()
api.exposed()
api.run()
api.click()
api.worker()
api.active()
api.callback()
api.dynamic()
api.uncertain()
api.forwarded()
api.configure()
api._private()
api.Client().request()
api.helper()
",
    )
    .unwrap();
    fs::write(
        root.join("pyproject.toml"),
        r#"
[project.scripts]
run = "pkg.api:run"
[project.gui-scripts]
click = "pkg.api:click"
[project.entry-points.plugins]
worker = "pkg.api:worker"
[tool.deslopy.lints]
test-only-function = "error"
"#,
    )
    .unwrap();
    let hits = chosen_findings(&root, &TEST_ONLY);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["key"], "pkg.api.helper");
    assert_eq!(hits[0]["level"], "error");
}

const PUBLIC_METHOD: [&str; 1] = ["unused-public-method"];

#[test]
fn unused_public_method_requires_clients_of_two_distinct_methods() {
    let root = project("clean", None, "unused-public-method");
    fs::write(
        root.join("graph.py"),
        "class Graph:
    def reaches(self): return False
    def project(self): return self.nodes()
    def nodes(self): return []
",
    )
    .unwrap();
    let client = root.join("client.py");
    let code = "from graph import Graph as G\ng = G()\ng.project()\n";
    fs::write(&client, format!("{code}g.nodes()\n")).unwrap();
    assert_eq!(chosen_findings(&root, &PUBLIC_METHOD), [] as [serde_json::Value; 0]);
    choose_rules(&root, &PUBLIC_METHOD);
    let hits = chosen_findings(&root, &PUBLIC_METHOD);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["key"], "graph.Graph.reaches");
    assert_eq!(hits[0]["level"], "warning");
    assert_eq!(hits[0]["line"], 2);
    let notes = hits[0]["notes"].to_string();
    assert!(notes.contains("client.py:3") && notes.contains("client.py:4"), "{notes}");

    for extra in [
        "g.project()",
        "g.nodes()\ncallback = g.reaches",
        "g.nodes()\ndef dispatch(other): return other.reaches",
        "g.nodes()\ngetattr(g, 'reaches')()",
        "g.nodes()\ndef run(name): getattr(g, name)()",
        "g.nodes()\ndef run(graph: G | str, name): getattr(graph, name)()",
        "g.nodes()\nclass Child(G): pass",
        "g.nodes()\nif :",
    ] {
        fs::write(&client, format!("{code}{extra}\n")).unwrap();
        assert_eq!(chosen_findings(&root, &PUBLIC_METHOD), [] as [serde_json::Value; 0], "{extra}");
    }
}

#[test]
fn unused_public_method_respects_tests_protocols_and_exports() {
    let root = project("clean", None, "public-method-contracts");
    let pkg = root.join("pkg");
    fs::create_dir(&pkg).unwrap();
    fs::write(pkg.join("__init__.py"), "from .api import Published\n").unwrap();
    fs::write(
        pkg.join("api.py"),
        "from typing import Protocol

class Reader(Protocol):
    def read(self) -> int: ...

class Buffer:
    def read(self) -> int: return 0
    def reset(self): return 1
    def copy(self): return self
    def size(self): return 2
    def _helper(self): return 3
    @property
    def value(self): return 4

class Plugin:
    def first(self): return 1
    def second(self): return 2
    def third(self): return 3
    def fourth(self): return 4

class Published:
    def flush(self): return 1
    def size(self): return 2
    def close(self): return 3

plugin = Plugin()
plugin.first()
plugin.second()
for_client = Buffer()
for_client.copy()
for_client.size()
published = Published()
published.size()
published.close()
",
    )
    .unwrap();
    choose_rules(&root, &PUBLIC_METHOD);
    let hits = chosen_findings(&root, &PUBLIC_METHOD);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["key"], "pkg.api.Buffer.reset");
    fs::write(root.join("test_api.py"), "from pkg.api import Buffer\nBuffer().reset()\n").unwrap();
    assert_eq!(chosen_findings(&root, &PUBLIC_METHOD), [] as [serde_json::Value; 0]);
}

const TEST_METHOD: [&str; 1] = ["test-only-method"];

#[test]
fn test_only_methods_require_resolved_calls_on_the_right_class() {
    let root = project("clean", None, "test-only-method");
    let pkg = root.join("_internal");
    fs::create_dir(&pkg).unwrap();
    fs::write(pkg.join("__init__.py"), "from .buffer import Buffer\n__all__ = ['Buffer']\n")
        .unwrap();
    fs::write(
        pkg.join("buffer.py"),
        "from typing import Union

class Buffer:
    def read(self): return 1
    def render(self, prefix=' ' * 2): return prefix
    def registered(self, obj=object()): return obj
    def _private(self): return 3
    @staticmethod
    def static(): return 4

def consume(value: Union[str, Buffer]):
    return value.read() if isinstance(value, Buffer) else value
",
    )
    .unwrap();
    fs::write(
        root.join("other.py"),
        "class Other:\n    def render(self): return 2\nOther().render()\n",
    )
    .unwrap();
    let test = root.join("test_buffer.py");
    let code = "from _internal import Buffer as B\nfrom other import Other\nB().read()\n";
    fs::write(
        &test,
        format!(
            "{code}b = B()\nb.render()\nB().render()\nb.registered()\nb._private()\nb.static()\n"
        ),
    )
    .unwrap();
    assert_eq!(chosen_findings(&root, &TEST_METHOD), [] as [serde_json::Value; 0]);
    choose_rules(&root, &["unused-public-method", "test-only-function"]);
    assert_eq!(chosen_findings(&root, &TEST_METHOD), [] as [serde_json::Value; 0]);
    let rules = ["test-only-method", "unused-public-method", "test-only-function"];
    choose_rules(&root, &rules);
    let hits = chosen_findings(&root, &rules);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["lint"], TEST_METHOD[0]);
    assert_eq!(hits[0]["level"], "warning");
    assert_eq!(hits[0]["key"], "_internal.buffer.Buffer.render");
    let notes = hits[0]["notes"].to_string();
    assert!(notes.contains("test_buffer.py:5") && notes.contains("test_buffer.py:6"), "{notes}");

    fs::write(&test, format!("{code}callback = B().render\ndef test_local(obj): obj.render()\n"))
        .unwrap();
    assert_eq!(chosen_findings(&root, &rules), [] as [serde_json::Value; 0]);
}

#[test]
fn test_only_methods_protect_production_references_and_public_contracts() {
    let root = project("clean", None, "test-method-contracts");
    let pkg = root.join("pkg");
    fs::create_dir(&pkg).unwrap();
    fs::write(pkg.join("__init__.py"), "").unwrap();
    fs::write(pkg.join("api.py"), "class Store:\n    def load(self): return 1\n").unwrap();
    fs::write(root.join("test_api.py"), "from pkg.api import Store\nStore().load()\n").unwrap();
    fs::write(root.join("pyproject.toml"), "[tool.deslopy.lints]\ntest-only-method='error'\n")
        .unwrap();
    let hits = chosen_findings(&root, &TEST_METHOD);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["level"], "error");
    for extra in [
        "Store().load()",
        "callback = Store().load",
        "registry = [Store]",
        "def dispatch(obj): obj.load()",
        "def dispatch(name): getattr(Store(), name)()",
        "def dispatch(s: Store, name): getattr(s.__class__, name)",
        "def dispatch(s: Store, name): getattr(type(s), name)",
        "getattr(Store(), 'load')()",
        "class Child(Store): pass",
        "from typing import Protocol\nclass Reader(Protocol):\n    def load(self) -> int: ...",
        "__all__ = ['Store']",
        "if :",
    ] {
        fs::write(root.join("client.py"), format!("from pkg.api import Store\n{extra}\n")).unwrap();
        assert_eq!(chosen_findings(&root, &TEST_METHOD), [] as [serde_json::Value; 0], "{extra}");
    }
    fs::write(root.join("client.py"), "").unwrap();
    fs::write(pkg.join("__init__.py"), "from .api import Store\n").unwrap();
    assert_eq!(chosen_findings(&root, &TEST_METHOD), [] as [serde_json::Value; 0]);
}

#[test]
fn enabling_all_seven_path_checks_preserves_each_warning() {
    let root = project("paths", None, "combined-paths");
    let app = root.join("app");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("__init__.py"), "").unwrap();
    fs::write(
        app.join("core.py"),
        r#"
def retired(): return helper()
def helper(): return 3
if __name__ == "__main__": print("ready")
"#,
    )
    .unwrap();
    fs::write(
        root.join("catalog.py"),
        "
class Catalog:
    def read(self): return []
    def write(self): return 0
    def sample(self): return 1
    def reset(self): return 2

def example(): return 1
def transform(x): return x + 1
class Adapter:
    def apply(self, x): return transform(x)
def run(x): return Adapter().apply(x)

c = Catalog()
c.read()
c.write()
",
    )
    .unwrap();
    fs::write(
        root.join("test_catalog.py"),
        "from catalog import Catalog, example\nexample()\nCatalog().sample()\n",
    )
    .unwrap();

    let rules = [PATHS.as_slice(), &STRUCTURE, &TEST_ONLY, &TEST_METHOD, &PUBLIC_METHOD].concat();
    assert_eq!(chosen_findings(&root, &rules), [] as [serde_json::Value; 0]);
    choose_rules(&root, &rules);
    let all = chosen_findings(&root, &rules);
    assert_eq!(all.len(), rules.len(), "{all:?}");
    for &rule in &rules {
        choose_rules(&root, &[rule]);
        let one = chosen_findings(&root, &rules);
        assert_eq!(one.len(), 1, "{rule}: {one:?}");
        assert_eq!(one[0]["lint"], rule);
        assert!(all.contains(&one[0]), "{rule}: {all:?}");
    }
}

#[test]
fn documented_apis_protect_only_the_named_functions_classes_and_methods() {
    let root = project("clean", None, "documented-apis");
    let rules = ["test-only-function", "test-only-method", "unused-public-method"];
    choose_rules(&root, &rules);
    for module in ["public", "internal"] {
        fs::write(
            root.join(format!("{module}.py")),
            "
def preview(): return 1
class Catalog:
    def read(self): return []
    def write(self): return 0
    def preview(self): return 1
    def reset(self): return 2

c = Catalog()
c.read()
c.write()
",
        )
        .unwrap();
    }
    fs::write(
        root.join("test_catalog.py"),
        "
import public
import internal
public.preview()
internal.preview()
public.Catalog().preview()
internal.Catalog().preview()
",
    )
    .unwrap();
    let keys = || {
        let mut keys: Vec<_> = chosen_findings(&root, &rules)
            .into_iter()
            .map(|f| f["key"].as_str().unwrap().to_owned())
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(keys().len(), 6);
    let docs = root.join("docs/reference");
    fs::create_dir_all(&docs).unwrap();
    fs::write(
        docs.join("api.md"),
        "
::: public.Catalog
    options:
      show_root_heading: true

See internal.Catalog and internal.preview.

```markdown
::: internal.Catalog
```
",
    )
    .unwrap();
    fs::write(
        docs.join("api.rst"),
        "
.. currentmodule:: public

.. autofunction:: preview

.. code-block:: rst

    .. autoclass:: internal.Catalog
",
    )
    .unwrap();
    assert_eq!(keys(), ["internal.Catalog.preview", "internal.Catalog.reset", "internal.preview"]);
    fs::write(root.join("README.md"), "::: internal.preview\n").unwrap();
    assert_eq!(keys(), ["internal.Catalog.preview", "internal.Catalog.reset"]);
    fs::write(root.join("README.md"), "::: internal.Catalog.preview\n").unwrap();
    assert_eq!(keys(), ["internal.Catalog.reset", "internal.preview"]);
    fs::write(docs.join("other.rst"), ".. autoclass:: internal.Catalog\n").unwrap();
    assert_eq!(keys(), ["internal.preview"]);
}

#[test]
fn compatibility_and_deletion_keep_the_stronger_report_for_the_same_definition() {
    let root = project("clean", None, "compat-deletion");
    fs::write(
        root.join("one.py"),
        "
def _old():
    '''Deprecated. Use create instead.'''
    return 1

def _unused(): return 2
",
    )
    .unwrap();
    fs::write(root.join("two.py"), "def _old(): return 3\n").unwrap();
    let rules = ["compat-shim", "deletion-candidate"];
    for (compat, deletion, expected) in [
        ("error", "warn", "compat-shim"),
        ("warn", "warn", "compat-shim"),
        ("warn", "error", "deletion-candidate"),
        ("off", "warn", "deletion-candidate"),
    ] {
        fs::write(root.join("pyproject.toml"), format!(
            "[tool.deslopy.lints]\ncompat-shim = '{compat}'\ndeletion-candidate = '{deletion}'\n"
        )).unwrap();
        let hits = chosen_findings(&root, &rules);
        assert_eq!(hits.len(), 3, "{hits:?}");
        assert!(hits.iter().any(|h| h["lint"] == expected && h["key"] == "one._old"));
        for key in ["one._unused", "two._old"] {
            assert!(hits.iter().any(|h| h["lint"] == "deletion-candidate" && h["key"] == key));
        }
    }
}

#[test]
fn external_interfaces_protect_signatures_helpers_and_whole_modules() {
    let root = project("clean", None, "external-interfaces");
    fs::write(root.join("_plugin.py"), "class Plugin:\n    def render(self): return 42\n").unwrap();
    fs::write(root.join("test_plugin.py"), "from _plugin import Plugin\nPlugin().render()\n")
        .unwrap();
    fs::write(
        root.join("service.py"),
        "
class Base:
    field = 1
class Child(Base):
    field = 2

def fetch(n: int | None): return n
def exported(n: int | None): return n
def other(n: int | None): return n
def start(n: int | None): return n
def _imported(): return 1
def _unused(): return 1
fetch(1)
exported(1)
other(1)
start(1)
",
    )
    .unwrap();
    fs::write(
        root.join("consumer.py"),
        "from service import _imported as handler, exported as exported\n",
    )
    .unwrap();
    fs::write(root.join("README.md"), "::: _plugin.Plugin\n\n::: service.fetch\n").unwrap();
    let rules = ["over-validation", "test-only-method", "deletion-candidate"];
    for checks in
        ["", "deletion-candidate='warn'", "deletion-candidate='warn'\ntest-only-method='warn'"]
    {
        fs::write(
            root.join("pyproject.toml"),
            format!("[project.scripts]\napp='service:start'\n[tool.deslopy.lints]\n{checks}\n"),
        )
        .unwrap();
        let hits = chosen_findings(&root, &rules);
        let keys: Vec<_> = hits.iter().map(|h| h["key"].as_str().unwrap()).collect();
        let mut expected = vec!["service.other(n)"];
        if !checks.is_empty() {
            expected.push("service._unused");
        }
        assert_eq!(keys, expected);
    }
}

#[test]
fn tests_can_disprove_a_none_claim_without_creating_production_calls() {
    let root = project("clean", None, "none-counterexample");
    fs::write(
        root.join("service.py"),
        "
def reset(x: int | None, y: int | None): return x, y
def example(x: int | None): return x
class Store:
    def __init__(self, n: int | None): self.n = n
    def set(self, n: int | None): self.n = n
reset(1, 2)
Store(3).set(4)
",
    )
    .unwrap();
    fs::write(
        root.join("test_api.py"),
        "
from service import reset as restore, Store as S, example
restore(1, y=None)
S(None).set(None)
example(1)
",
    )
    .unwrap();
    for rules in [&[][..], &["test-only-function", "unused-return-value"]] {
        choose_rules(&root, rules);
        let hits = chosen_findings(&root, &["over-validation"]);
        let keys: Vec<_> = hits.iter().map(|h| h["key"].as_str().unwrap()).collect();
        assert_eq!(keys, ["service.reset(x)"]);
    }
}

#[test]
fn explicit_deprecations_are_distinct_from_notes_and_examples() {
    let root = project("clean", None, "explicit-deprecations");
    fs::write(
        root.join("api.py"),
        "
import warnings
from typing_extensions import deprecated

# For backward compatibility
@deprecated('use load')
def old(): pass

def warn():
    warnings.warn('use load', category=DeprecationWarning)

def pending():
    warnings.warn(PendingDeprecationWarning('use load'))

class Old:
    '''Original interface.

    .. deprecated:: 1.0
    '''

@route(deprecated=True)
def route_old(): pass

@route(deprecated=False)
def route_current(): pass

def quoted():
    '''> DEPRECATED: Use load.'''

def soft():
    '''Soft-deprecated, use load.'''

# For backward compatibility
alias = old

def load():
    '''This feature is not yet deprecated.'''

def help_text():
    '''If the command is marked as deprecated, show a warning.'''

def link():
    '''Use this instead of the deprecated Path.link_to.'''
",
    )
    .unwrap();
    let rules = ["compat-shim", "compat-comment"];
    for notes in [false, true] {
        if notes {
            choose_rules(&root, &rules[1..]);
        }
        let hits = chosen_findings(&root, &rules);
        let mut keys: Vec<_> = hits
            .iter()
            .filter(|h| h["lint"] == rules[0])
            .map(|h| h["key"].as_str().unwrap())
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "api.Old",
                "api.old",
                "api.pending",
                "api.quoted",
                "api.route_old",
                "api.soft",
                "api.warn"
            ]
        );
        let weak: Vec<_> = hits
            .iter()
            .filter(|h| h["lint"] == rules[1])
            .map(|h| h["key"].as_str().unwrap())
            .collect();
        assert_eq!(weak, if notes { &["api.alias"][..] } else { &[] });
    }
}

#[test]
fn equivalent_handler_and_factory_branches_preserve_pattern_identity() {
    for (fixture, file, rule, original, equivalent, different) in [
        (
            "python_patterns",
            "forms.py",
            "repeated-handler-chain",
            "found = cache(query)\n    if found is not None:",
            "if (found := cache(query)) is not None:",
            "if (found := cache(query)):",
        ),
        (
            "patterns",
            "backends.py",
            "constructor-family",
            "elif settings.backend is Backend.JSON:",
            "if settings.backend is Backend.JSON:",
            "if settings.backend is Backend.CSV:",
        ),
    ] {
        let root = project(fixture, None, rule);
        choose_rules(&root, &[rule]);
        let path = root.join(file);
        let source = fs::read_to_string(&path).unwrap();
        let keys = || {
            chosen_findings(&root, &[rule])
                .into_iter()
                .map(|h| h["key"].clone())
                .collect::<Vec<_>>()
        };
        let expected = keys();
        assert_eq!(expected.len(), 1);
        fs::write(&path, source.replacen(original, equivalent, 1)).unwrap();
        assert_eq!(keys(), expected, "{rule}");
        fs::write(&path, source.replacen(original, different, 1)).unwrap();
        assert!(keys().is_empty(), "{rule}");
    }
}

#[test]
fn backend_selection_requires_the_same_mapping_and_distinct_operations() {
    let root = project("clean", None, "backend-selection");
    for module in ["alpha", "beta"] {
        fs::write(
            root.join(format!("{module}.py")),
            "def encode(x): return x\ndef decode(x): return x\n",
        )
        .unwrap();
    }
    let path = root.join("codec.py");
    let code = "
import alpha, beta
A, B = 1, 2

def dump(kind, value):
    if kind == A:
        return alpha.encode(value)
    elif kind == B:
        return beta.encode(value)
    raise ValueError(kind)

def load(kind, data):
    if kind == B:
        return beta.decode(data)
    if kind == A:
        return alpha.decode(data)
    raise ValueError(kind)
";
    fs::write(&path, code).unwrap();
    let rules = ["repeated-backend"];
    assert_eq!(chosen_findings(&root, &rules), [] as [serde_json::Value; 0]);
    choose_rules(&root, &rules);
    let hits = chosen_findings(&root, &rules);
    assert_eq!(hits.len(), 1);
    let key = hits[0]["key"].as_str().unwrap();
    for detail in ["codec.dump", "codec.load", "alpha", "beta", "encode", "decode"] {
        assert!(key.contains(detail), "{key}");
    }
    for different in [
        code.replace("beta.decode", "alpha.decode")
            .replace("return alpha.decode(data)\n    raise", "return beta.decode(data)\n    raise"),
        code.replace("decode", "encode"),
        code.replace("beta.decode", "alpha.decode"),
        code.replace("beta.decode", "beta.encode"),
        code.replace("if kind == B:", "if data == B:"),
        code.replace("return alpha.decode(data)", "return data"),
    ] {
        fs::write(&path, &different).unwrap();
        assert!(chosen_findings(&root, &rules).is_empty(), "{different}");
    }
}
