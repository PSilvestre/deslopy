import enum
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from functools import cache
from typing import Literal, NewType

from runqueue.queue import order

Slot = NewType("Slot", int)
type Policy = Literal["fifo", "lifo"]


class State(enum.Enum):
    IDLE = 1
    BUSY = 2


@dataclass(frozen=True)
class Mode:
    name: str
    fair: bool


@dataclass(frozen=True)
class Span:
    lower: int
    sizes: list[int]

    def count(self, block: int) -> int:
        return self.lower + block * len(self.sizes)


class RunQueue:
    ordered = order.ordered
    owners: Mapping[int, str]

    def __init__(self, limit: int, on_done: Callable[[int], None]) -> None:
        self.items: list[int] = []
        self.head = 0
        self.limit = limit
        self.mode = Mode("fifo", fair=True)
        self.state = State.IDLE
        self.on_done = on_done
        self.history: list[int] = []
        self.slot = Slot(0)
        self.policy: Policy = "fifo"
        self.slots: tuple[Slot, ...] = ()
        self.policies: frozenset[Policy] = frozenset()
        self.weight = cache(self._weight)
        self.owners = {}
        self.spans: Mapping[int, Span] = {}
        self._waits: list[int] = []

    @property
    def waits(self) -> Sequence[int]:
        return self._waits

    def full(self) -> bool:
        self.history.append(len(self.items))
        self._waits.append(len(self.owners) + self.spans[0].count(0))
        return len(self.items) - self.head >= self.limit

    def _weight(self, task: int) -> int:
        return task * self.limit

    def fuller(self, other: "RunQueue") -> "RunQueue":
        return self if len(self.items) >= len(other.items) else other
