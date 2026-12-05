from dataclasses import dataclass, field
from functools import cached_property
from pathlib import Path


class Pool:
    def take(self) -> int:
        return 1


@dataclass(frozen=True)
class Context:
    """A context object: the collaborators it hands to each plug-in."""

    pool: Pool
    name: str


@dataclass(frozen=True)
class Result:
    """A plain record of a launch."""

    sends: list[int] = field(default_factory=list)
    count: int = 0
    where: Path = Path(".")


class Schema:
    @cached_property
    def selections(self) -> dict[str, int]:
        return {}


class Grid:
    def __init__(self) -> None:
        self._resumed: int | None = None

    def resume_at(self, line: int) -> None:
        """A recovery resumes training at ``line``."""
        self._resumed = line

    def clock(self) -> int:
        return 0 if self._resumed is None else self._resumed
