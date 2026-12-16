//! Exercise the module review through the CLI against real Git history.

use super::design::commit_pair;
use super::{command, git, project, run};
use std::fs;

#[test]
fn coupling_review_counts_only_related_modules_in_small_commits() {
    let root = project("clean", None, "coupling-review");
    git(&root, &["init", "-q"]);
    for i in 0..3 {
        commit_pair(&root, i, 0);
    }
    for i in 0..9 {
        fs::write(root.join(format!("extra{i}.py")), "constant = 1\n").unwrap();
    }
    fs::write(root.join("empty.py"), "").unwrap();
    commit_pair(&root, 4, 0);
    let review = run(&root, &["--coupling", "--json"]);
    assert_eq!(review.code, Some(0));
    let pairs: Vec<serde_json::Value> = serde_json::from_str(&review.stdout).unwrap();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0]["files"], serde_json::json!(["api.py", "store.py"]));
    assert_eq!(pairs[0]["edits"], serde_json::json!([3, 3]));
    assert_eq!(pairs[0]["joint"], 3);
    assert!(pairs[0]["sessions"].is_null());
    assert!(run(&root, &["other", "--coupling"]).stdout.starts_with("0 module pairs"));
}

#[test]
fn coupling_review_filters_on_session_counts() {
    let root = project("clean", None, "coupling-reads");
    git(&root, &["init", "-q"]);
    for i in 0..3 {
        commit_pair(&root, i, 0);
    }
    let reads = root.join("pairs.json");
    let flags = ["--coupling", "--co-reads", "pairs.json"];
    fs::write(&reads, r#"[["store.py","api.py",6]]"#).unwrap();
    assert!(run(&root, &flags).stdout.contains("3 of 3 commits together, 6 sessions"));
    fs::write(&reads, r#"[["store.py","api.py",6],["api.py","store.py",6]]"#).unwrap();
    assert_eq!(run(&root, &flags).code, Some(2));
    fs::write(&reads, "[]").unwrap();
    assert!(run(&root, &flags).stdout.starts_with("0 module pairs"));
}

#[test]
fn coupling_review_requires_history_and_keeps_the_baseline() {
    let root = project("clean", None, "coupling-options");
    assert_eq!(run(&root, &["--coupling", "--update-baseline", "debt"]).code, Some(2));
    assert!(!root.join("debt").exists());
    fs::write(root.join("pyproject.toml"), "[tool.deslopy]\nhistory=false\n").unwrap();
    assert_eq!(run(&root, &["--coupling"]).code, Some(2));
}

#[test]
fn coupling_review_follows_a_rename_during_a_bulk_edit() {
    let root = project("clean", None, "coupling-rename");
    git(&root, &["init", "-q"]);
    for i in 0..3 {
        commit_pair(&root, i, 0);
    }
    git(&root, &["mv", "api.py", "client.py"]);
    for i in 0..12 {
        fs::write(root.join(format!("extra{i}.py")), "constant = 1\n").unwrap();
    }
    git(&root, &["add", "*.py"]);
    git(&root, &["commit", "-qm", "rename"]);
    let review = run(&root, &["client", "--coupling", "--days=7", "--json"]);
    let pairs: Vec<serde_json::Value> = serde_json::from_str(&review.stdout).unwrap();
    assert_eq!(pairs[0]["files"], serde_json::json!(["client.py", "store.py"]));
    assert_eq!(pairs[0]["edits"], serde_json::json!([3, 3]));
    assert_eq!(pairs[0]["commits"].as_array().unwrap().len(), 3);
    assert!(pairs[0]["example"].as_str().unwrap().starts_with("client.py:"));
}

#[test]
fn coupling_review_weights_joint_changes_by_the_share_of_shared_edits() {
    let root = project("clean", None, "coupling-rank");
    git(&root, &["init", "-q"]);
    for i in 0..3 {
        commit_pair(&root, i, 0);
    }
    for i in 0..8 {
        if i < 4 {
            fs::write(
                root.join("view.py"),
                format!("from labels import title\ntext = title + '{i}'\n"),
            )
            .unwrap();
        }
        fs::write(root.join("labels.py"), format!("title = '{i}'\n")).unwrap();
        git(&root, &["add", "*.py"]);
        git(&root, &["commit", "-qm", "labels"]);
    }
    let review = run(&root, &["--coupling", "--json"]);
    let rows: Vec<serde_json::Value> = serde_json::from_str(&review.stdout).unwrap();
    assert_eq!(rows[0]["joint"], 3);
    assert_eq!(rows[1]["joint"], 4);
    fs::write(root.join("reads.json"), r#"[["api.py","store.py",1],["view.py","labels.py",5]]"#)
        .unwrap();
    let review = run(&root, &["--coupling", "--co-reads=reads.json", "--json"]);
    let rows: Vec<serde_json::Value> = serde_json::from_str(&review.stdout).unwrap();
    assert_eq!(rows[0]["joint"], 4);
    assert_eq!(rows[0]["sessions"], 5);
}

#[test]
fn coupling_review_honors_limits_and_rejects_bad_options() {
    let root = project("clean", None, "coupling-limits");
    git(&root, &["init", "-q"]);
    for i in 0..2 {
        commit_pair(&root, i, 0);
    }
    let settings = root.join("pyproject.toml");
    let report = || run(&root, &["--coupling", "--json"]).stdout;
    assert_eq!(report().trim(), "[]");
    fs::write(&settings, "[tool.deslopy.limits]\ncoupling.min-commits = 2\n").unwrap();
    assert!(report().contains("api.py"));
    fs::write(
        &settings,
        "[tool.deslopy.limits]\ncoupling.min-commits = 2\ncoupling.max-files = 2\n",
    )
    .unwrap();
    assert_eq!(report().trim(), "[]");
    for options in [
        ["--coupling", "--days=0"],
        ["--coupling", "--days=no"],
        ["--coupling", "--sarif"],
        ["--co-reads", "pairs.json"],
        ["--days", "2"],
    ] {
        assert_eq!(run(&root, &options).code, Some(2));
    }
}

#[test]
fn coupling_review_checks_project_paths_and_session_counts() {
    let root = project("clean", None, "coupling-input");
    git(&root, &["init", "-q"]);
    commit_pair(&root, 0, 0);
    let read = |data: &str| {
        fs::write(root.join("reads.json"), data).unwrap();
        run(&root, &["--coupling", "--co-reads=reads.json", "--json"])
    };
    for data in [
        r#"[["../x","y",1]]"#,
        r#"[["/x","y",1]]"#,
        r#"[["x","x",1]]"#,
        r#"[["x","y",0]]"#,
        r#"[["x","y",-1]]"#,
        "bad",
    ] {
        let error = read(data);
        assert_eq!(error.code, Some(2));
        assert!(error.stderr.contains("reads.json"));
    }
    let stale = read(r#"[["api.py","gone.py",4]]"#);
    assert!(stale.stderr.contains("outside the scan"));
    assert_eq!(stale.stdout.trim(), "[]");
}

#[test]
fn coupling_review_can_limit_history_to_the_last_week() {
    let root = project("clean", None, "coupling-days");
    git(&root, &["init", "-q"]);
    for i in 0..3 {
        commit_pair(&root, i, 0);
    }
    date_last_commit(&root, "2001-01-01T12:00:00Z");
    fs::write(root.join("pyproject.toml"), "[tool.deslopy.limits]\nhistory.months=1000\n").unwrap();
    assert!(run(&root, &["--coupling"]).stdout.contains("3 of 3"));
    let week = run(&root, &["--coupling", "--days", "7", "--json"]);
    assert_eq!(week.code, Some(0));
    assert_eq!(week.stdout.trim(), "[]");
}

#[test]
fn coupling_review_ignores_old_code_at_reused_paths() {
    let root = project("clean", None, "coupling-reuse");
    git(&root, &["init", "-q"]);
    for i in 0..3 {
        commit_pair(&root, i, 0);
    }
    git(&root, &["rm", "api.py"]);
    git(&root, &["commit", "-qm", "remove"]);
    commit_pair(&root, 4, 0);
    let review = run(&root, &["--coupling", "--json"]);
    assert_eq!(review.code, Some(0));
    assert_eq!(review.stdout.trim(), "[]");
}

fn date_last_commit(root: &std::path::Path, date: &str) {
    let status = command("git", root)
        .env("GIT_COMMITTER_DATE", date)
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--amend",
            "--no-edit",
            "--no-gpg-sign",
        ])
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn coupling_review_counts_a_parallel_edit_under_the_old_name() {
    let root = project("clean", None, "coupling-branches");
    git(&root, &["init", "-q"]);
    commit_pair(&root, 0, 0);
    commit_pair(&root, 1, 0);
    git(&root, &["checkout", "-qb", "edited"]);
    commit_pair(&root, 2, 1);
    date_last_commit(&root, "2001-01-01T12:00:00Z");
    git(&root, &["checkout", "-qb", "moved", "HEAD~1"]);
    git(&root, &["mv", "api.py", "client.py"]);
    git(&root, &["commit", "-qm", "rename"]);
    git(&root, &["merge", "-q", "--no-edit", "edited"]);
    fs::write(root.join("pyproject.toml"), "[tool.deslopy.limits]\nhistory.months=1000\n").unwrap();
    let review = run(&root, &["--coupling", "--json"]);
    let rows: Vec<serde_json::Value> = serde_json::from_str(&review.stdout).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["files"], serde_json::json!(["client.py", "store.py"]));
    assert_eq!(rows[0]["edits"], serde_json::json!([3, 3]));
}
