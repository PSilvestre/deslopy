from typing import Protocol


class Op:
    def __init__(self, name: str) -> None:
        self.name = name

    def label(self) -> str:
        return self.name if hasattr(self, "name") else ""

    def axes(self) -> tuple[int, ...]:
        dim = getattr(self, "dim", None)
        return () if dim is None else (dim,)


class SumOp(Op):
    def __init__(self, name: str, dim: int) -> None:
        super().__init__(name)
        self.dim = dim


def size(op: Op) -> int:
    return getattr(op, "size", 0)


class Lazy:
    def __getattr__(self, name: str) -> int:
        return len(name)


class Failed(Exception):
    pass


def peek(lazy: Lazy, failed: Failed) -> bool:
    return hasattr(lazy, "anything") or hasattr(failed, "code")


class Sized(Protocol):
    def size(self) -> int: ...


def measured(thing: Sized) -> bool:
    return hasattr(thing, "shape")
