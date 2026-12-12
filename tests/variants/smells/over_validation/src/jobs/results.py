from contextlib import suppress
from typing import Optional as Maybe


def first(jobs: list[str]) -> "Maybe[str]":
    if jobs:
        return jobs[0]
    raise ValueError("no jobs")


def named(jobs: dict[str, str], name: str) -> str | None:
    return jobs.get(name)


def last(jobs: list[str]) -> str | None:
    for job in reversed(jobs):
        return job


def report(jobs: list[str]) -> None:
    head = first(jobs)
    if head is not None:
        print(head)
    print(named({}, "a"), last(jobs))


def elements() -> "tuple[str | None, ...]":
    return (None,)


def size(raw: str) -> int | None:
    with suppress(ValueError):
        return int(raw)


def use(names: "tuple[str | None, ...]") -> None:
    print(names, size("unknown"))


use(elements())


type Label = str | None


def tag(value: Label) -> Label:
    return str(value)


tag("name")

try:
    from jobs.shapes import Grid as Backend
except ImportError:
    Backend = None


def configure(backend: "Backend"):
    print(backend.cells)


def direct(backend: Backend):
    print(backend.cells)


if Backend is not None:
    configure(Backend())
    direct(Backend())
