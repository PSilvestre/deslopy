"""Print a patch after the requested checks pass on the original and edited copies."""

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


def candidates(args):
    cmd = (
        [args.binary, "fix", "--deletion-plan"]
        if args.delete
        else [args.binary, "--json"]
    )
    if args.python:
        cmd.extend(["--python", args.python])
    scan = subprocess.run(cmd, stdout=subprocess.PIPE, check=False)
    if scan.returncode not in (0, 1):
        scan.check_returncode()
    report = json.loads(scan.stdout)
    if not report["complete"]:
        raise SystemExit("Incomplete scan. No patch.")
    if args.delete:
        groups = report["groups"]
        if args.delete != "*":
            if args.delete not in groups:
                raise SystemExit(f"No deletion candidate for {args.delete}.")
            return {args.delete: groups[args.delete]}
        return groups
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


class Unsupported(Exception):
    """A group cannot be removed intact."""


def definitions(tree):
    for node in tree.body:
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            yield node, None
        if isinstance(node, ast.ClassDef):
            for method in node.body:
                if isinstance(method, (ast.FunctionDef, ast.AsyncFunctionDef)):
                    yield method, node


def clean_imports(source, module, package, removed):
    # Only rewrite direct, single-line imports in files that lose a definition.
    tree = ast.parse(source.decode())
    lines = source.splitlines(keepends=True)
    for node in ast.walk(tree):
        if not isinstance(node, ast.ImportFrom):
            continue
        origin = node.module or ""
        if node.level:
            parts = module.split(".")
            prefix = parts[: len(parts) - node.level + int(package)]
            origin = ".".join([*prefix, origin]) if origin else ".".join(prefix)
        keep = [a for a in node.names if (origin, a.name) not in removed]
        if len(keep) == len(node.names):
            continue
        line = lines[node.lineno - 1]
        dropped = {a.asname or a.name for a in node.names if a not in keep}
        if (
            node.col_offset
            or any(isinstance(n, ast.Name) and n.id in dropped for n in ast.walk(tree))
            or node.end_lineno != node.lineno
            or line[node.end_col_offset :].strip()
        ):
            raise Unsupported("cannot safely rewrite an import")
        node.names = keep
        lines[node.lineno - 1] = (
            ast.unparse(node).encode() + line[node.end_col_offset :] if keep else b""
        )
    return b"".join(lines)


def deletions(snapshot, groups):
    selected = defaultdict(dict)
    modules = {}
    changes = {}
    for key, sites in groups.items():
        for index, site in enumerate(sites):
            path = Path(site["file"])
            if path.is_absolute() or ".." in path.parts or path.suffix != ".py":
                raise Unsupported(f"invalid source path {path}")
            if key == site["module"]:
                changes[path] = None
            else:
                modules[path] = site["module"]
                selected[path][site["line"]] = key if index == 0 else None

    removed = set()
    for path, sites in selected.items():
        source = (snapshot / path).read_bytes()
        tree = ast.parse(source.decode())
        lines = source.splitlines(keepends=True)
        for node, parent in definitions(tree):
            if node.lineno not in sites:
                continue
            key = sites.pop(node.lineno)
            prefix = modules[path] + ("." + parent.name if parent else "")
            if (
                (key and key != f"{prefix}.{node.name}")
                or node.decorator_list
                or not node.name.startswith("_")
            ):
                raise Unsupported(f"unexpected definition in {path}")
            if not parent:
                removed.add((modules[path], node.name))
            start, end = node.lineno - 1, node.end_lineno
            empty_class = parent and all(
                m is node or not lines[m.lineno - 1] for m in parent.body
            )
            if not empty_class:
                while end < len(lines) and not lines[end].strip():
                    end += 1
            indent = lines[start][: node.col_offset]
            newline = b"\r\n" if lines[start].endswith(b"\r\n") else b"\n"
            lines[start:end] = [b""] * (end - start)
            if empty_class:
                lines[start] = indent + b"pass" + newline
        if sites:
            raise Unsupported(f"missing definition in {path}")
        changes[path] = b"".join(lines)

    for path, module in modules.items():
        changes[path] = clean_imports(
            changes[path], module, path.name == "__init__.py", removed
        )
    return changes


def conversions(snapshot, groups):
    changes = {}
    for path, selected in sorted(groups.items()):
        original = (snapshot / path).read_bytes()
        edited = simplify(original, selected)
        if edited != original:
            changes[path] = edited
    return changes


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
            if content is None:
                (work / path).unlink()
            else:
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
            (
                not os.path.lexists(work / path)
                if content is None
                else (work / path).is_file() and (work / path).read_bytes() == content
            )
            for path, content in changes.items()
        )


def accepted(snapshot, groups, args):
    if not args.delete:
        groups = conversions(snapshot, groups)
        if not groups:
            print("No supported edits.", file=sys.stderr)
            return {}

    def trial(selected):
        try:
            changes = deletions(snapshot, selected) if args.delete else selected
            for path, content in changes.items():
                if content is not None:
                    compile(content, str(path), "exec")
        except (SyntaxError, Unsupported) as error:
            print(f"Skipped edit. {error}", file=sys.stderr)
            return {}
        return changes if changes and verify(snapshot, changes, args.verify) else {}

    if not verify(snapshot, {}, args.verify):
        raise SystemExit("Verification failed before editing. No patch.")
    result = trial(groups)
    kept = groups if result else {}
    if not result and len(groups) > 1:
        for key, group in groups.items():
            attempt = {**kept, key: group}
            changes = trial(attempt)
            if changes:
                kept, result = attempt, changes
            else:
                print(f"Rejected {key}", file=sys.stderr)
    if not result:
        raise SystemExit("Verification failed after editing. No patch.")
    if args.delete:
        for key in kept:
            print(f"Verified deletion {key}", file=sys.stderr)
    return result


def run(args):
    groups = candidates(args)
    if not groups:
        print(
            "No deletion candidates." if args.delete else "No redundant conversions.",
            file=sys.stderr,
        )
        return
    with tempfile.TemporaryDirectory() as temp:
        snapshot = Path(temp, "snapshot")
        if Path.cwd() in snapshot.resolve().parents:
            raise SystemExit("Select a temporary directory outside the project.")
        shutil.copytree(".", snapshot, ignore=ignore)
        changes = accepted(snapshot, groups, args)
        if not changes:
            return
        if any(path.read_bytes() != (snapshot / path).read_bytes() for path in changes):
            raise SystemExit("Project changed during verification. No patch.")
        removed = 0
        for path, edited in changes.items():
            old = (snapshot / path).read_bytes().splitlines(keepends=True)
            new = [] if edited is None else edited.splitlines(keepends=True)
            removed += len(old) - len(new)
            for line in difflib.diff_bytes(
                difflib.unified_diff,
                old,
                new,
                os.fsencode(f"a/{path}"),
                b"/dev/null" if edited is None else os.fsencode(f"b/{path}"),
            ):
                sys.stdout.buffer.write(line)
                if not line.endswith(b"\n"):
                    sys.stdout.buffer.write(b"\n\\ No newline at end of file\n")
        print(
            f"Verified files {len(changes)}, net lines removed {removed}.",
            file=sys.stderr,
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        prog="deslopy fix",
        description=__doc__,
        allow_abbrev=False,
        epilog="Use deslopy fix --deletion-plan to list candidate keys and source locations.",
    )
    parser.add_argument("binary", help=argparse.SUPPRESS)
    parser.add_argument(
        "--delete",
        nargs="?",
        const="*",
        metavar="KEY",
        help="try all deletion groups or one candidate key instead of conversions",
    )
    parser.add_argument("--verify", required=True, action="append", type=shlex.split)
    parser.add_argument(
        "--python", help="the environment for deslopy's import resolution"
    )
    args = parser.parse_args()
    if args.delete == "":
        parser.error("--delete needs a nonempty key")
    if not all(args.verify):
        parser.error("--verify needs a command")
    try:
        run(args)
    except (OSError, SyntaxError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from error
