//! Explicit contracts apply to resolved production code. They never run the project.
use super::{chosen_findings, project, run};
use std::fs;
use std::path::{Path, PathBuf};

const RULES: [&str; 10] = [
    "invariant-write",
    "invariant-read",
    "invariant-escape",
    "immutable-field",
    "invariant-construction",
    "forbidden-call",
    "stale-invariant",
    "duplicate-invariant",
    "unchecked-invariant",
    "unknown-invariant",
];

const LEDGER: &str = r#"
[BAL-1]
statement = "A balance changes only through a deposit."
protects = ["ledger.Account.balance"]
writers = ["Account.__init__", "Account.deposit"]
readers = ["Account.total"]
dependents = ["Account.total"]
tests = ["tests/test_balance.py::TestLedger::test_deposit"]
"#;

fn ledger(name: &str) -> PathBuf {
    let root = project("clean", None, name);
    fs::create_dir(root.join("tests")).unwrap();
    fs::write(
        root.join("tests/test_balance.py"),
        "
from ledger import Account
class TestLedger:
    def test_deposit(self):
        a = Account()
        a.balance = 1
        a.deposit(2)
        assert a.total() == 3
",
    )
    .unwrap();
    fs::write(
        root.join("ledger.py"),
        "
class Account:
    balance: int
    def __init__(self):
        self.balance = 0
        self.items: list[int] = []
    def deposit(self, amount: int):
        self.balance += amount
    def total(self):
        return self.balance
def open_account(): return Account()
",
    )
    .unwrap();
    root
}

fn hits(root: &Path) -> Vec<serde_json::Value> {
    chosen_findings(root, &RULES)
}

#[test]
fn field_ownership_follows_imports_and_ignores_unrelated_names() {
    let root = ledger("contract-owner");
    let path = root.join("client.py");
    fs::write(
        &path,
        "
from ledger import Account as A
class Other:
    balance: int
def apply(a: A, b: Other):
    b.balance = a.balance
    a.balance = 2
    a.balance += 3
    del a.balance
",
    )
    .unwrap();
    assert_eq!(hits(&root), [] as [serde_json::Value; 0]);
    fs::write(root.join("invariants.toml"), LEDGER).unwrap();
    let results = hits(&root);
    assert_eq!(results.len(), 2, "{results:?}");
    let write = &results[0];
    assert_eq!(write["lint"], "invariant-write");
    assert_eq!(write["line"], 7);
    assert!(write["notes"].to_string().contains("client.py:9:1"));
    assert!(write["notes"].to_string().contains("invariants.toml:2:"));
    assert_eq!(results[1]["lint"], "invariant-read");
    assert_eq!(results[1]["line"], 6);
    fs::write(path, "from ledger import Account\ndef apply(a: Account):\n    a.deposit(2)\n    return a.total()\n").unwrap();
    assert_eq!(hits(&root), [] as [serde_json::Value; 0]);
}

#[test]
fn initializer_only_permissions_cover_direct_container_changes() {
    let root = ledger("contract-init");
    fs::write(
        root.join("invariants.toml"),
        r#"
[ITEMS]
statement = "The initial batch is fixed."
protects = ["Account.items"]
immutable_after = "__init__"
tests = ["tests/test_balance.py::TestLedger::test_deposit"]
"#,
    )
    .unwrap();
    fs::write(
        root.join("edit.py"),
        "
from ledger import Account
def edit(a: Account):
    a.items.append(4)
    a.items[0] = 10
    del a.items[0]
    a.items += [8]
    setattr(a, 'items', [])
    delattr(a, 'items')
def read(a: Account):
    return a.items[0], len(a.items)
",
    )
    .unwrap();
    let results = hits(&root);
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0]["lint"], "immutable-field");
    assert_eq!(results[0]["line"], 4);
    for n in 5..=9 {
        assert!(results[0]["notes"].to_string().contains(&format!("edit.py:{n}:1")), "{results:?}");
    }
}

#[test]
fn package_call_bans_stay_local_and_factory_rules_cover_all_clients() {
    let root = ledger("contract-call");
    let ui = root.join("ui");
    fs::create_dir(&ui).unwrap();
    fs::write(
        ui.join("invariants.toml"),
        r#"
[UI]
statement = "Only the service can open accounts."
forbidden_calls = ["ledger.open_account", "Account.deposit"]
tests = ["tests/test_balance.py::TestLedger::test_deposit"]
[FACTORY]
statement = "Accounts use the factory."
protects = ["Account"]
constructors = ["open_account"]
tests = ["tests/test_balance.py::TestLedger::test_deposit"]
"#,
    )
    .unwrap();
    fs::write(
        ui.join("panel.py"),
        "
from ledger import Account, open_account as create
def render(a: Account):
    a.deposit(1)
    return create()
",
    )
    .unwrap();
    fs::write(
        root.join("service.py"),
        "
from ledger import Account as A, open_account
def start(): return open_account()
def bypass(): return A()
",
    )
    .unwrap();
    let results = hits(&root);
    assert_eq!(results.len(), 3, "{results:?}");
    assert_eq!(results[0]["lint"], "invariant-construction");
    assert_eq!(results[0]["file"], "service.py");
    assert_eq!(results[1]["file"], "ui/panel.py");
    assert_eq!(results[2]["file"], "ui/panel.py");
    let scoped = run(&root, &["service", "--sarif"]);
    let report: serde_json::Value = serde_json::from_str(&scoped.stdout).unwrap();
    let results = report["runs"][0]["results"].as_array().unwrap();
    assert!(results.iter().any(|hit| hit["ruleId"] == "invariant-construction"));
    assert!(results.iter().all(|hit| hit["ruleId"] != "forbidden-call"));
}

#[test]
fn stale_declarations_report_the_record_and_unknown_comments_report_python() {
    let root = ledger("contract-links");
    fs::write(
        root.join("invariants.toml"),
        LEDGER
            .replace(
                "dependents = [\"Account.total\"]",
                "dependents = [\"Account.gone\", \"old.read\"]",
            )
            .replace("::test_deposit", "::test_removed"),
    )
    .unwrap();
    fs::write(root.join("src/net/invariants.toml"), LEDGER).unwrap();
    fs::write(
        root.join("query.py"),
        "# relies on LOST-2: already validated\n# relies on BAL-1: valid\ntext = '# relies on IGNORED'\n",
    )
    .unwrap();
    let results = hits(&root);
    assert_eq!(results.len(), 5, "{results:?}");
    assert_eq!(results[0]["lint"], "stale-invariant");
    assert_eq!(results[0]["file"], "invariants.toml");
    assert_eq!(results[0]["line"], 2);
    assert_eq!(results[2]["lint"], "duplicate-invariant");
    let comment = results.iter().find(|h| h["lint"] == "unknown-invariant").unwrap();
    assert_eq!(comment["file"], "query.py");
    assert!(comment["key"].as_str().unwrap().contains("LOST-2"));
    assert!(results.iter().any(|h| h["lint"] == "unchecked-invariant" && h["level"] == "warning"));
}

#[test]
fn invalid_declarations_fail_closed_before_a_baseline_update() {
    let root = ledger("contract-invalid");
    for bad in [
        "[broken",
        "[X]\nstatement='ok'\nwriteers=[]",
        "[X]\nstatement='ok'\nwriters=[]",
        "[X]\nstatement='ok'\nprotects=['x']\nimmutable_after='publish'",
    ] {
        fs::write(root.join("invariants.toml"), bad).unwrap();
        let result = run(&root, &["--update-baseline", "debt"]);
        assert_eq!(result.code, Some(2), "{bad}");
        assert!(result.stderr.contains("invariants.toml"));
        assert!(!root.join("debt").exists());
    }
}

#[test]
fn invariant_severity_and_baselines_follow_the_normal_linter() {
    let root = ledger("contract-baseline");
    fs::write(
        root.join("invariants.toml"),
        LEDGER.replace("[\"Account.__init__\", \"Account.deposit\"]", "[]"),
    )
    .unwrap();
    let hits_before = hits(&root);
    assert_eq!(hits_before.len(), 2, "{hits_before:?}");
    assert_eq!(run(&root, &["--update-baseline", "debt"]).code, Some(0));
    let path = root.join("ledger.py");
    fs::write(&path, format!("\n\n{}", fs::read_to_string(&path).unwrap())).unwrap();
    assert_eq!(run(&root, &["--baseline", "debt"]).code, Some(0));
    fs::write(root.join("pyproject.toml"), "[tool.deslopy.lints]\ninvariant-write='warn'\n")
        .unwrap();
    assert_eq!(hits(&root)[0]["level"], "warning");
    fs::write(root.join("pyproject.toml"), "[tool.deslopy.lints]\ninvariant-write='off'\n")
        .unwrap();
    assert_eq!(hits(&root), [] as [serde_json::Value; 0]);
}

#[test]
fn return_a_snapshot_instead_of_a_mutable_alias() {
    let root = ledger("contract-return");
    fs::write(
        root.join("invariants.toml"),
        r#"
[BATCH]
statement = "Only the account owns its batch."
protects = ["Account.items"]
writers = ["Account.__init__"]
tests = ["tests/test_balance.py::TestLedger::test_deposit"]
"#,
    )
    .unwrap();
    fs::write(
        root.join("batch.py"),
        "
from ledger import Account
def leak(a: Account): return a.items
def snapshot(a: Account): return list(a.items)
def frozen(a: Account): return tuple(a.items)
",
    )
    .unwrap();
    let reports = hits(&root);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(reports[0]["lint"], "invariant-escape");
    assert_eq!(reports[0]["line"], 3);
}

#[test]
fn a_factory_must_own_the_constructor_even_through_cls() {
    let root = ledger("contract-cls");
    fs::write(
        root.join("thing.py"),
        "
class Token:
    @classmethod
    def issue(cls): return cls()
    @classmethod
    def bypass(cls): return cls()
def show(kind: type[Token]):
    return Token.issue()
",
    )
    .unwrap();
    fs::write(
        root.join("invariants.toml"),
        r#"
[AUTH]
statement = "Only issue creates tokens."
protects = ["Token"]
constructors = ["Token.issue"]
simplification = "Consumers can trust issued tokens."
tests = ["tests/test_balance.py::TestLedger::test_deposit"]
"#,
    )
    .unwrap();
    let reports = hits(&root);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(reports[0]["line"], 6);
    assert!(reports[0]["notes"].to_string().contains("thing.Token.issue"));
}

#[test]
fn short_names_must_be_unique_and_a_helper_is_no_test() {
    let root = ledger("contract-ambiguous");
    fs::write(root.join("other.py"), "class Account:\n    balance: int\n").unwrap();
    fs::write(root.join("test_other.py"), "def helper(): pass\n").unwrap();
    fs::write(
        root.join("invariants.toml"),
        r#"
[OWNER]
statement = "The balance has one writer."
protects = ["Account.balance"]
writers = ["Account.deposit"]
tests = ["test_other.py::helper"]
"#,
    )
    .unwrap();
    let reports = hits(&root);
    assert_eq!(reports.len(), 2, "{reports:?}");
    assert_eq!(reports[0]["lint"], "stale-invariant");
    assert_eq!(reports[1]["lint"], "unchecked-invariant");
}

#[test]
fn the_skill_example_rejects_an_extra_writer() {
    let root = project("clean", None, "contract-skill");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/invariants/example");
    super::copy_directory(&example, &root);
    assert_eq!(run(&root, &["--full"]).code, Some(0));
    assert_eq!(hits(&root), [] as [serde_json::Value; 0]);
    fs::write(
        root.join("importer.py"),
        "
from timeline import Timeline
def import_slot(t: Timeline):
    t._slots.append((0, 1))
",
    )
    .unwrap();
    let findings = hits(&root);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0]["lint"], "invariant-write");
    assert!(findings[0]["notes"].to_string().contains("Timeline.book"));
}
