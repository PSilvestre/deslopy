import abc
from dataclasses import dataclass


@dataclass(frozen=True)
class Config(abc.ABC):
    """Plan vocabulary: parsed and searched without the runtime."""


@dataclass(frozen=True)
class Snapshot(Config):
    value: int = 1


@dataclass(frozen=True)
class Log(Config):
    value: int = 1


@dataclass(frozen=True)
class Replica(Config):
    value: int = 1


@dataclass(frozen=True)
class Durable(Config):
    value: int = 1


@dataclass(frozen=True)
class Coded(Config):
    value: int = 1


@dataclass(frozen=True)
class Revert(Config):
    value: int = 1
