"""Replay the parent and result of each Python change without touching the checkout."""

import argparse
import io
import json
import subprocess
import tarfile
import tempfile
import time
from pathlib import Path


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

    def scan(rev):
        names = git("ls-tree", "-r", "--name-only", "-z", rev).split(b"\0")
        suffixes = {Path(name.decode(errors="replace")).suffix for name in names}
        patterns = ["*" + ext for ext in (".py", ".pyi") if ext in suffixes]
        if not patterns:
            raise SystemExit(f"No Python files in {rev}")
        archive = git("archive", "--format=tar", rev, "--", *patterns)
        with tempfile.TemporaryDirectory() as tmp:
            with tarfile.open(fileobj=io.BytesIO(archive)) as files:
                files.extractall(
                    tmp, members=(f for f in files if f.isfile()), filter="data"
                )
            config = "[tool.deslopy]\nhistory = false\n[tool.deslopy.lints]\n"
            config += "".join(f'{json.dumps(name)} = "warn"\n' for name in args.warn)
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
            return keys, round(seconds, 3)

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
        before, first = scan(parent)
        after, second = scan(commit)
        print(
            json.dumps(
                {
                    "commit": commit,
                    "parent": parent,
                    "python_lines_removed_net": sum(int(d) - int(a) for a, d in counts),
                    "seconds": [first, second],
                    "counts": [len(before), len(after)],
                    "removed": sorted(before - after),
                    "added": sorted(after - before),
                }
            ),
            flush=True,
        )


if __name__ == "__main__":
    main()
