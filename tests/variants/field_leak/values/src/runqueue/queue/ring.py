import enum
from collections.abc import Callable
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


class RunQueue:
    ordered = order.ordered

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

    def full(self) -> bool:
        self.history.append(len(self.items))
        return len(self.items) - self.head >= self.limit

    def _weight(self, task: int) -> int:
        return task * self.limit

    def fuller(self, other: "RunQueue") -> "RunQueue":
        return self if len(self.items) >= len(other.items) else other
