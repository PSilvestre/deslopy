"""Replay the parent and result of each Python change without touching the checkout."""

import argparse
import ast
import io
import json
import subprocess
import tarfile
import tempfile
import time
import tomllib
from pathlib import Path


def definitions(root, paths):
    """Index production definitions in changed files by their original location."""
    found = {}
    for path in paths:
        file = root / path
        if not file.is_file() or any(
            name in {"tests", "test", "conftest"}
            or name.startswith("test_")
            or name.endswith(("_test", "_tests"))
            for name in (*path.parent.parts, path.stem)
        ):
            continue
        tree = ast.parse(file.read_bytes(), str(path))
        for node in tree.body:
            if isinstance(node, (ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)):
                found[path.as_posix(), node.lineno] = (node.name, node.end_lineno)
            if isinstance(node, ast.ClassDef):
                for method in node.body:
                    if isinstance(method, (ast.FunctionDef, ast.AsyncFunctionDef)):
                        found[path.as_posix(), method.lineno] = (
                            f"{node.name}.{method.name}",
                            method.end_lineno,
                        )
    return found


def overlap(before, after, predictions):
    # A name that survives anywhere in the change may have moved.
    surviving = {name for name, _ in after.values()}
    removed = {site for site, (name, _) in before.items() if name not in surviving}
    predicted = predictions.intersection(before)
    hits = predicted & removed

    def lines(sites):
        # Class and method spans can overlap.
        return len(
            {
                (file, n)
                for file, start in sites
                for n in range(start, before[file, start][1] + 1)
            }
        )

    return {
        "predicted": len(predicted),
        "removed": len(removed),
        "matched": len(hits),
        "matched_lines": lines(hits),
        "removed_lines": lines(removed),
        "precision": len(hits) / len(predicted) if predicted else None,
        "recall": len(hits) / len(removed) if removed else None,
    }


def entry_points(project):
    """Keep the launcher targets without requiring historical dependencies."""
    targets = []
    for section in ("scripts", "gui-scripts", "entry-points"):
        for value in project.get(section, {}).values():
            targets.extend(value.values() if isinstance(value, dict) else [value])
    return "[project.scripts]\n" + "".join(
        f"entry{i} = {json.dumps(target)}\n" for i, target in enumerate(targets)
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=Path)
    parser.add_argument("commits", nargs="+")
    parser.add_argument("--binary", type=Path, default=Path("target/quick/deslopy"))
    parser.add_argument("--python", type=Path)
    parser.add_argument("--warn", action="append", default=[])
    args = parser.parse_args()

    def git(*words):
        return subprocess.check_output(["git", *words], cwd=args.repo)

    def scan(rev, changed):
        names = git("ls-tree", "-r", "--name-only", "-z", rev).split(b"\0")
        suffixes = {Path(name.decode(errors="replace")).suffix for name in names}
        patterns = ["*" + ext for ext in (".py", ".pyi") if ext in suffixes]
        if not patterns:
            raise SystemExit(f"No Python files in {rev}")
        patterns.extend("*" + ext for ext in (".md", ".rst") if ext in suffixes)
        archive = git("archive", "--format=tar", rev, "--", *patterns)
        with tempfile.TemporaryDirectory() as tmp:
            with tarfile.open(fileobj=io.BytesIO(archive)) as files:
                files.extractall(
                    tmp, members=(f for f in files if f.isfile()), filter="data"
                )
            config = "[tool.deslopy]\nhistory = false\n[tool.deslopy.lints]\n"
            config += "".join(f'{json.dumps(name)} = "warn"\n' for name in args.warn)
            if b"pyproject.toml" in names:
                project = tomllib.loads(git("show", f"{rev}:pyproject.toml").decode())
                config += entry_points(project.get("project", {}))
            (Path(tmp) / "pyproject.toml").write_text(config)
            cmd = [args.binary.resolve(), "--json"]
            if args.python:
                cmd.extend(["--python", args.python.resolve()])
            start = time.monotonic()
            run = subprocess.run(cmd, check=False, cwd=tmp, stdout=subprocess.PIPE)
            if run.returncode not in (0, 1):
                run.check_returncode()
            seconds = time.monotonic() - start
            report = json.loads(run.stdout)
            if not report["complete"]:
                raise SystemExit(f"Incomplete scan of {rev}")
            keys = {f"{d['lint']} {d['key']}" for d in report["diagnostics"]}
            predictions = {
                (d.get("file"), d.get("line"))
                for d in report["diagnostics"]
                if d["lint"] in args.warn
            }
            return keys, round(seconds, 3), definitions(Path(tmp), changed), predictions

    for ref in args.commits:
        commit = (
            git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}")
            .decode()
            .strip()
        )
        parent = git("rev-parse", "--verify", commit + "^").decode().strip()
        stats = git("diff", "--numstat", parent, commit, "--", "*.py").splitlines()
        counts = [
            line.split(b"\t", 2)[:2] for line in stats if not line.startswith(b"-")
        ]
        files = git(
            "diff", "--no-renames", "--name-only", "-z", parent, commit, "--", "*.py"
        )
        changed = [Path(name.decode()) for name in files.split(b"\0") if name]
        before, first, old, predictions = scan(parent, changed)
        after, second, new, _ = scan(commit, changed)
        print(
            json.dumps(
                {
                    "commit": commit,
                    "parent": parent,
                    "python_lines_removed_net": sum(int(d) - int(a) for a, d in counts),
                    "seconds": [first, second],
                    "overlap": overlap(old, new, predictions),
                    "counts": [len(before), len(after)],
                    "removed": sorted(before - after),
                    "added": sorted(after - before),
                }
            ),
            flush=True,
        )


if __name__ == "__main__":
    main()
