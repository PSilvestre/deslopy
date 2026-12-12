"""External callers can break a type promise."""

from typing import Any


def parse(count: int) -> int:
    if not isinstance(count, int):
        raise TypeError("count")
    return count


def _decode(name: str) -> str:
    if name is None:
        raise ValueError("missing name")
    return name


def handle(payload: Any) -> str:
    return _decode(payload)


class Version:
    def __eq__(self, other: "Version") -> bool:
        if not isinstance(other, Version):
            return NotImplemented
        return self is other


def _square(n: int) -> int:
    if n is None:
        raise ValueError("missing number")
    return n * n


def run() -> int:
    return _square(5)
