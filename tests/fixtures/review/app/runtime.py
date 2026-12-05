from __future__ import annotations

from lib.interfaces import plan


import abc


class Mechanism(abc.ABC):
    def run(self) -> None: ...


class Snapshot(Mechanism):
    def __init__(self, value: int) -> None:
        self.value = value

    @classmethod
    def from_config(cls, config: plan.Snapshot) -> Snapshot:
        return cls(config.value)


class Log(Mechanism):
    def __init__(self, value: int) -> None:
        self.value = value

    @classmethod
    def from_config(cls, config: plan.Log) -> Log:
        return cls(config.value)


class Replica(Mechanism):
    def __init__(self, value: int) -> None:
        self.value = value

    @classmethod
    def from_config(cls, config: plan.Replica) -> Replica:
        return cls(config.value)


class Durable(Mechanism):
    def __init__(self, value: int) -> None:
        self.value = value

    @classmethod
    def from_config(cls, config: plan.Durable) -> Durable:
        return cls(config.value)


class Coded(Mechanism):
    def __init__(self, value: int) -> None:
        self.value = value

    @classmethod
    def from_config(cls, config: plan.Coded) -> Coded:
        return cls(config.value)


class Revert(Mechanism):
    def __init__(self, value: int) -> None:
        self.value = value

    @classmethod
    def from_config(cls, config: plan.Revert) -> Revert:
        return cls(config.value)
