//! Exercise each design rule through the CLI, alone and together.

use super::{choose_rules, chosen_findings, git, project, run};
use std::fs;

const RULES: [&str; 13] = [
    "repeated-cleanup",
    "repeated-error-translation",
    "unpacked-object",
    "feature-envy",
    "callable-class",
    "repeated-default",
    "scattered-invariant",
    "exclusive-fields",
    "repeated-transaction",
    "repeated-construction",
    "manual-dispatch",
    "change-coupling",
    "empty-context-manager",
];

fn check(rule: &str, source: &str, change: (&str, &str)) {
    let root = project("clean", None, rule);
    let path = root.join("operations.py");
    fs::write(&path, source).unwrap();
    assert_eq!(chosen_findings(&root, &RULES), [] as [serde_json::Value; 0]);
    choose_rules(&root, &[rule]);
    let hits = chosen_findings(&root, &RULES);
    assert_eq!(hits.len(), 1, "{rule}: {hits:?}");
    assert_eq!(hits[0]["lint"], rule);
    assert_eq!(hits[0]["level"], "warning");
    assert_eq!(hits[0]["file"], "operations.py");
    choose_rules(&root, &RULES);
    assert_eq!(chosen_findings(&root, &[rule]), hits);
    fs::write(path, source.replacen(change.0, change.1, 1)).unwrap();
    assert_eq!(chosen_findings(&root, &[rule]), [] as [serde_json::Value; 0]);
}

#[test]
fn cleanup_needs_the_same_guard_action_and_reset() {
    check(
        "repeated-cleanup",
        "
class Server:
    def stop(self):
        if self.timer is not None:
            self.timer.cancel()
            self.timer = None

    def reset(self, active):
        if active:
            if self.timer is not None:
                self.timer.cancel()
                self.timer = None
                self.notify()
",
        ("self.timer = None", "self.other = None"),
    );
}

#[test]
fn translation_preserves_cause_and_skips_retry_logic() {
    check(
        "repeated-error-translation",
        "
def decode(value):
    try: return int(value)
    except ValueError as e: raise RuntimeError(str(e)) from e

def flush(value):
    try: return float(value)
    except ValueError as e: raise RuntimeError(str(e)) from e

def retry(value):
    try: return float(value)
    except ValueError as e:
        if value: return 0
        raise RuntimeError(str(e)) from e
",
        ("from e", "from None"),
    );
}

#[test]
fn arguments_must_come_from_the_same_object_and_fill_matching_slots() {
    check(
        "unpacked-object",
        "
class Settings:
    host: str
    port: int
    tls: bool
def connect(host, port, tls): pass

def retry(a: Settings, b: Settings):
    connect(a.host, a.port, tls=a.tls)
    connect(b.host, b.port, tls=b.tls)
",
        ("tls=a.tls", "tls=b.tls"),
    );
}

#[test]
fn unpacked_fields_must_work_for_every_known_call() {
    let root = project("clean", None, "unpacked-api");
    let rule = ["unpacked-object"];
    choose_rules(&root, &rule);
    let path = root.join("settings.py");
    let source = "
class Config:
    host: str
    port: int
    tls: bool

class Endpoint:
    def __init__(self, host, port, tls): pass

def read(a: Config): return Endpoint(a.host, a.port, a.tls)
def load(b: Config): return Endpoint(b.host, b.port, b.tls)
";
    fs::write(&path, source).unwrap();
    assert_eq!(chosen_findings(&root, &rule).len(), 1);
    fs::write(&path, source.replace("port, tls):", "port, tls=False):")).unwrap();
    assert_eq!(chosen_findings(&root, &rule), [] as [serde_json::Value; 0]);
    for extra in [
        "default = Endpoint('localhost', 80, False)",
        "def make(args): return Endpoint(*args)",
        "def custom(a: Config): return Endpoint(a.host, 8080, a.tls)",
        "factory = Endpoint",
        "__all__ = ['Endpoint']",
    ] {
        fs::write(&path, format!("{source}\n{extra}\n")).unwrap();
        assert!(chosen_findings(&root, &rule).is_empty(), "{extra}");
    }
}

#[test]
fn unpacked_fields_skip_copies_and_new_module_dependencies() {
    let root = project("clean", None, "unpacked-layer");
    let rule = ["unpacked-object"];
    choose_rules(&root, &rule);
    fs::write(
        root.join("settings.py"),
        "
class Config:
    host: str
    port: int
    tls: bool
    def __init__(self, host, port, tls): pass
",
    )
    .unwrap();
    fs::write(
        root.join("application.py"),
        "
from settings import Config
from transport import connect
def retry(a: Config, b: Config):
    connect(a.host, port=a.port, tls=a.tls)
    connect(b.host, tls=b.tls, port=b.port)
    first = Config(a.host, a.port, a.tls)
    second = Config(b.host, b.port, b.tls)
    return first, second
",
    )
    .unwrap();
    let path = root.join("transport.py");
    let connect = "def connect(host, port, tls): pass";
    fs::write(&path, connect).unwrap();
    assert_eq!(chosen_findings(&root, &rule), [] as [serde_json::Value; 0]);
    fs::write(path, format!("from settings import Config\n{connect}\ndef configure(options: Config): return options.host\n")).unwrap();
    assert_eq!(chosen_findings(&root, &rule).len(), 1);
}

#[test]
fn translations_skip_local_context_and_shared_factories() {
    let root = project("clean", None, "translation-inputs");
    let rule = ["repeated-error-translation"];
    choose_rules(&root, &rule);
    let handler = "
def number(text, context, failure):
    try: return int(text)
    except ValueError as exc: raise RuntimeError(context) from exc
    try: return int(text)
    except ValueError as exc: raise convert(exc) from exc
    try: return int(text)
    except failure as exc: raise RuntimeError('failed') from exc
";
    fs::write(
        root.join("parser.py"),
        format!(
            "def convert(exc): return RuntimeError(str(exc))\n{handler}{}",
            handler.replace("number", "count")
        ),
    )
    .unwrap();
    assert_eq!(chosen_findings(&root, &rule), [] as [serde_json::Value; 0]);
}

#[test]
fn cleanup_skips_a_reassigned_receiver() {
    let root = project("clean", None, "cleanup-rebound");
    let rule = ["repeated-cleanup"];
    choose_rules(&root, &rule);
    fs::write(
        root.join("session.py"),
        "
class Session:
    def stop(self):
        if self.timer is not None:
            self.timer.cancel()
            self.timer = None
    def reset(self, other):
        self = other
        if self.timer is not None:
            self.timer.cancel()
            self.timer = None
",
    )
    .unwrap();
    assert_eq!(chosen_findings(&root, &rule), [] as [serde_json::Value; 0]);
}

#[test]
fn feature_envy_requires_a_foreign_owner_and_an_unused_receiver() {
    check(
        "feature-envy",
        "
from typing import Protocol

class Plugin(Protocol):
    name: str
    owner: str
    version: str

class Host:
    def label(self, plugin: Plugin):
        return plugin.name, plugin.owner, plugin.version

class Order:
    subtotal: int
    tax: int
    discount: int

class Service:
    def total(self, order: Order):
        return order.subtotal + order.tax - order.discount

    def estimate(self, order: Order):
        order = Order()
        return order.subtotal + order.tax - order.discount
",
        ("order.discount", "self.discount"),
    );
}

#[test]
fn callable_class_requires_exclusive_immediate_use() {
    check(
        "callable-class",
        "
class _Trim:
    def apply(self, text): return text.strip()
def clean(text): return _Trim().apply(text)
def label(text): return _Trim().apply(text)
",
        ("def label(text): return _Trim().apply(text)", "plugin = _Trim()"),
    );
}

#[test]
fn default_matches_a_field_and_a_literal_across_methods() {
    check(
        "repeated-default",
        "
class Page:
    title: str | None
    def name(self): return self.title if self.title is not None else 'untitled'
    def display(self): return self.title if self.title is not None else 'untitled'
    def log(self): return self.title if self.title is not None else 'untitled'
",
        ("else 'untitled'", "else 'unknown'"),
    );
}

#[test]
fn invariant_needs_the_same_resolved_field_across_modules() {
    let root = project("clean", None, "invariant");
    fs::write(
        root.join("types_local.py"),
        "class Order:\n    total: int\n    def __init__(self, n: int): self.total = n\n    def reset(self): self.total = 0\nclass Quote:\n    total: int\n",
    )
    .unwrap();
    let body = "from types_local import Order, Quote\ndef validate(order: Order):\n    if order.total < 0: raise ValueError('negative')\n";
    fs::write(root.join("one.py"), body).unwrap();
    let nested = "from types_local import Order, Quote\nclass Service:\n    strict: bool\n    order: Order\n    def check(self):\n        if self.order.total < 0: raise ValueError('invalid')\n";
    fs::write(root.join("two.py"), nested).unwrap();
    let rules = ["scattered-invariant"];
    assert_eq!(chosen_findings(&root, &rules), [] as [serde_json::Value; 0]);
    choose_rules(&root, &rules);
    let hits = chosen_findings(&root, &rules);
    assert_eq!(hits.len(), 1);
    assert!(hits[0]["key"].as_str().unwrap().contains("Order.total"));
    let notes = hits[0]["notes"].to_string();
    assert!(notes.contains("2 guards across 2 modules"), "{notes}");
    assert!(notes.contains("Order.__init__") && notes.contains("Order.reset"), "{notes}");
    choose_rules(&root, &RULES);
    assert_eq!(chosen_findings(&root, &rules), hits);
    let conditional = nested.replace("if self.order", "if self.strict:\n            if self.order");
    fs::write(root.join("two.py"), conditional).unwrap();
    assert_eq!(chosen_findings(&root, &rules), [] as [serde_json::Value; 0]);
    fs::write(root.join("two.py"), nested.replace("order: Order", "order: Quote")).unwrap();
    assert_eq!(chosen_findings(&root, &rules), [] as [serde_json::Value; 0]);
}

#[test]
fn exclusive_fields_need_an_exactly_one_constraint_and_a_consumer() {
    check(
        "exclusive-fields",
        "
class Result:
    def __init__(self, value: str | None, error: str | None):
        if (value is None) == (error is None):
            raise ValueError()
        self.value = value
        self.error = error
    def read(self):
        if self.error is not None: raise RuntimeError(self.error)
        return self.value
",
        ("==", "!="),
    );
}

#[test]
fn transaction_requires_rollback_on_the_same_session_and_reraise() {
    check(
        "repeated-transaction",
        "
class Session:
    def commit(self): pass
    def rollback(self): pass
def save(db: Session, other: Session):
    try:
        write()
        db.commit()
    except Exception:
        db.rollback()
        raise

def delete(conn: Session):
    try:
        remove()
        conn.commit()
    except Exception:
        conn.rollback()
        raise
",
        ("db.rollback()", "other.rollback()"),
    );
}

#[test]
fn repeated_construction_matches_the_graph_and_the_arguments() {
    check(
        "repeated-construction",
        "
class Address:
    def __init__(self, host, port): pass
class Client:
    def __init__(self, address): pass
def sync(host): return Client(Address(host, 443))
def refresh(server): return Client(Address(server, 443))
",
        ("host, 443", "host, 80"),
    );
}

#[test]
fn dispatch_requires_the_same_mapping_even_when_branches_move() {
    check(
        "manual-dispatch",
        "
def encode(x): return str(x)
def decode(x): return int(x)
def one(mode, data):
    if mode == 'a': return encode(data)
    if mode == 'b': return decode(data)
    raise KeyError(mode)
def two(mode, value):
    match mode:
        case 'b': return decode(value)
        case 'a': return encode(value)
        case _: raise KeyError(mode)
",
        ("decode(value)", "encode(value)"),
    );
}

pub(super) fn commit_pair(root: &std::path::Path, n: i32, target: i32) {
    fs::write(
        root.join("api.py"),
        format!("from store import load\n\ndef get():\n    return load() + {n}\n"),
    )
    .unwrap();
    fs::write(
        root.join("store.py"),
        format!("def load():\n    return {target}\n\ndef unrelated():\n    return {n}\n"),
    )
    .unwrap();
    fs::write(root.join("other.py"), format!("def separate():\n    return {n}\n")).unwrap();
    git(root, &["add", "*.py"]);
    git(root, &["commit", "-qm", "update"]);
}

#[test]
fn change_coupling_counts_related_function_edits_only_when_history_is_available() {
    let root = project("clean", None, "change-coupling");
    git(&root, &["init", "-q"]);
    let rules = ["change-coupling"];
    for n in 0..=3 {
        commit_pair(&root, n, n);
    }
    assert_eq!(chosen_findings(&root, &rules), [] as [serde_json::Value; 0]);
    choose_rules(&root, &rules);
    let hits = chosen_findings(&root, &rules);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["key"], "api.get, store.load");
    assert!(hits[0]["message"].as_str().unwrap().contains("3 commits"));
    choose_rules(&root, &RULES);
    assert_eq!(chosen_findings(&root, &rules), hits);
    assert!(run(&root, &["store", "--json"]).stdout.contains("change-coupling"));
    fs::write(
        root.join("pyproject.toml"),
        "[tool.deslopy]\nhistory=false\n[tool.deslopy.lints]\nchange-coupling='warn'\n",
    )
    .unwrap();
    assert_eq!(chosen_findings(&root, &rules), [] as [serde_json::Value; 0]);
    choose_rules(&root, &rules);
    (4..=7).for_each(|n| commit_pair(&root, n, 3));
    assert_eq!(chosen_findings(&root, &rules), [] as [serde_json::Value; 0]);
}

#[test]
fn empty_scope_requires_the_standard_decorator_and_no_lifecycle() {
    check(
        "empty-context-manager",
        "
from contextlib import contextmanager as scope

@scope
def _borrow(value):
    yield value

@scope
def _owned(value):
    try:
        yield value
    finally:
        value.close()

def contextmanager(f): return f

@contextmanager
def _custom(value):
    yield value
",
        ("yield value", "yield value.open()"),
    );
}

#[test]
fn a_baseline_covers_only_the_recorded_translation() {
    let root = project("clean", None, "translation-baseline");
    fs::write(
        root.join("pyproject.toml"),
        "[tool.deslopy.lints]\nrepeated-error-translation='error'\n",
    )
    .unwrap();
    let path = root.join("handler.py");
    let handlers = |second: &str| {
        ["first", "other"]
            .map(|name| {
                format!(
                    "
def {name}(text):
    try: int(text)
    except ValueError as exc: raise RuntimeError('number') from exc
    try: float(text)
    except ValueError as exc: raise RuntimeError('{second}') from exc
"
                )
            })
            .join("")
    };
    fs::write(&path, handlers("number")).unwrap();
    assert_eq!(run(&root, &["--update-baseline", "known"]).code, Some(0));
    fs::write(&path, handlers("decimal")).unwrap();
    let result = run(&root, &["--baseline", "known", "--sarif"]);
    assert_eq!(result.code, Some(1));
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    let findings = report["runs"][0]["results"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["ruleId"], "repeated-error-translation");
    assert_eq!(findings[0]["level"], "error");
}
