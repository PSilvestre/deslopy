from typing import Protocol


class Channel(Protocol):
    """What the core needs of the process's link; the link lives in a higher layer."""

    def send(self, payload: bytes) -> None: ...


def report(channel: Channel, payload: bytes) -> None:
    channel.send(payload)
