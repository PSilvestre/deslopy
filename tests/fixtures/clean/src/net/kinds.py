from enum import Enum


class Kind(Enum):
    STREAM = 1
    DATAGRAM = 2


def describe(kind: Kind) -> str:
    return kind.name.lower()
