from dataclasses import dataclass
from typing import Protocol

from not_installed import Base


class Channel(Protocol):
    def send(self, job: str) -> None: ...


class PipeChannel:
    def send(self, job: str) -> None:
        print(job)


class Loud:
    def send(self, job: str, volume: int) -> None:
        print(job, volume)


class Opaque(Base):
    pass


class Labelled(Protocol):
    label: str


@dataclass
class Tag:
    label: str


@dataclass
class Badge:
    label: str


def post(channel: Channel, item: Labelled) -> str:
    channel.send("job")
    return item.label


def make() -> None:
    post(PipeChannel(), Tag("a"))
    post(PipeChannel(), Badge("b"))
    Loud().send("x", 1)
    Opaque()
