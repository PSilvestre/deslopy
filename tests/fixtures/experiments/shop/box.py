def volume(a: int, b: int, c: int):
    return a * b * c


def _record(events: list[str]) -> int:
    events.append("sent")
    return len(events)


def record(events: list[str]):
    _record(events)
