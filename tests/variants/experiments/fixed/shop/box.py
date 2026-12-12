def volume(a: int, b: int, c: int):
    return a * b * c


def _record(events: list[str]) -> None:
    events.append("sent")


def record(events: list[str]):
    _record(events)
