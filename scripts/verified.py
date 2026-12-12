"""Print a patch for redundant sequence constructors after the requested checks pass."""

import argparse
import ast
import difflib
import json
import os
import shlex
import shutil
import subprocess
import sys
import tempfile
from collections import defaultdict
from pathlib import Path


def candidates(binary, python):
    cmd = [binary, "--json"]
    if python:
        cmd.extend(["--python", python])
    scan = subprocess.run(cmd, stdout=subprocess.PIPE, check=False)
    if scan.returncode not in (0, 1):
        scan.check_returncode()
    report = json.loads(scan.stdout)
    if not report["complete"]:
        raise SystemExit("Incomplete scan. No patch.")
    lines = defaultdict(set)
    for hit in report["diagnostics"]:
        if hit["lint"] == "redundant-conversion":
            path = Path(hit["file"])
            if (
                path.suffix == ".py"
                and not path.is_absolute()
                and ".." not in path.parts
            ):
                lines[path].add(hit["line"])
    return lines


def constructor(node):
    return (
        isinstance(node, ast.Call)
        and isinstance(node.func, ast.Name)
        and node.func.id in ("list", "tuple")
        and len(node.args) == 1
        and not node.keywords
    )


def replacement(source, call, inner):
    # Moving the inner call left can move its continuation lines too.
    step = inner.col_offset - call.col_offset
    if step > 0 and inner.lineno > call.lineno and b"\n" in source:
        moved = source.replace(b"\n" + b" " * step, b"\n")
        if ast.dump(ast.parse(moved, mode="eval").body) == ast.dump(inner):
            return moved
    return source


def simplify(source, lines):
    # The CLI identifies a line. Never guess between two calls on that line.
    # Python reports UTF-8 byte offsets.
    tree = ast.parse(source.decode("utf-8"))
    calls = defaultdict(list)
    for node in ast.walk(tree):
        if constructor(node) and node.lineno in lines:
            inner = node.args[0]
            if constructor(inner) or isinstance(
                inner, (ast.Tuple, ast.List, ast.ListComp)
            ):
                calls[node.lineno].append(node)
    offsets = [0]
    for line in source.splitlines(keepends=True):
        offsets.append(offsets[-1] + len(line))
    end = len(source)
    for line in sorted(calls, reverse=True):
        if len(calls[line]) != 1:
            continue
        call = calls[line][0]
        inner = call.args[0]
        start = offsets[line - 1] + call.col_offset
        stop = offsets[call.end_lineno - 1] + call.end_col_offset
        left = offsets[inner.lineno - 1] + inner.col_offset
        right = offsets[inner.end_lineno - 1] + inner.end_col_offset
        if stop > end or b"#" in source[start:left] + source[right:stop]:
            continue
        value = replacement(source[left:right], call, inner)
        if constructor(inner) and inner.func.id != call.func.id:
            name = inner.func.id.encode()
            if not value.startswith(name):
                continue
            value = call.func.id.encode() + value[len(name) :]
        source = source[:start] + value + source[stop:]
        end = start
    return source


def ignore(directory, names):
    excluded = {
        ".git",
        ".venv",
        "venv",
        "__pycache__",
        ".tox",
        ".nox",
        ".pytest_cache",
        ".mypy_cache",
    }
    return excluded | {n for n in names if Path(directory, n).is_symlink()}


def verify(snapshot, changes, commands):
    with tempfile.TemporaryDirectory() as temp:
        work = Path(temp, "work")
        shutil.copytree(snapshot, work)
        for path, content in changes.items():
            (work / path).write_bytes(content)
        # Prefer the copy over an editable installation of the original checkout.
        env = os.environ.copy()
        imports = [str(work / "src"), str(work)]
        if env.get("PYTHONPATH"):
            imports.append(env["PYTHONPATH"])
        env["PYTHONPATH"] = os.pathsep.join(imports)
        for command in commands:
            result = subprocess.run(
                command, cwd=work, env=env, stdout=sys.stderr, check=False
            )
            if result.returncode:
                return False
        return all(
            (work / path).read_bytes() == content for path, content in changes.items()
        )


def accepted(snapshot, changes, commands):
    if not verify(snapshot, {}, commands):
        raise SystemExit("Verification failed before editing. No patch.")
    if verify(snapshot, changes, commands):
        return changes
    kept = {}
    if len(changes) > 1:
        for path, edited in changes.items():
            trial = {**kept, path: edited}
            if verify(snapshot, trial, commands):
                kept = trial
            else:
                print(f"Rejected {path}", file=sys.stderr)
    if not kept:
        raise SystemExit("Verification failed after editing. No patch.")
    return kept


def run(args):
    lines = candidates(args.binary, args.python)
    if not lines:
        print("No redundant conversions.", file=sys.stderr)
        return
    with tempfile.TemporaryDirectory() as temp:
        snapshot = Path(temp, "snapshot")
        if Path.cwd() in snapshot.resolve().parents:
            raise SystemExit("Select a temporary directory outside the project.")
        shutil.copytree(".", snapshot, ignore=ignore)
        changes = {}
        for path, selected in sorted(lines.items()):
            original = (snapshot / path).read_bytes()
            edited = simplify(original, selected)
            if edited != original:
                compile(edited, str(path), "exec")
                changes[path] = edited
        if not changes:
            print("No supported edits.", file=sys.stderr)
            return
        changes = accepted(snapshot, changes, args.verify)
        if any(path.read_bytes() != (snapshot / path).read_bytes() for path in changes):
            raise SystemExit("Project changed during verification. No patch.")
        removed = 0
        for path, edited in changes.items():
            old = (snapshot / path).read_bytes().splitlines(keepends=True)
            new = edited.splitlines(keepends=True)
            removed += len(old) - len(new)
            for line in difflib.diff_bytes(
                difflib.unified_diff,
                old,
                new,
                os.fsencode(f"a/{path}"),
                os.fsencode(f"b/{path}"),
            ):
                sys.stdout.buffer.write(line)
                if not line.endswith(b"\n"):
                    sys.stdout.buffer.write(b"\n\\ No newline at end of file\n")
        print(
            f"Verified files {len(changes)}, net lines removed {removed}.",
            file=sys.stderr,
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(prog="deslopy fix", description=__doc__)
    parser.add_argument("binary", help=argparse.SUPPRESS)
    parser.add_argument("--verify", required=True, action="append", type=shlex.split)
    parser.add_argument(
        "--python", help="the environment for deslopy's import resolution"
    )
    args = parser.parse_args()
    if not all(args.verify):
        parser.error("--verify needs a command")
    try:
        run(args)
    except (OSError, SyntaxError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from error
