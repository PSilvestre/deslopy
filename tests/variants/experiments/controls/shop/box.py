def volume(a: int, b: int, c: int):
    return a * b * c


def _record(events: list[str]) -> int:
    events.append("sent")
    return len(events)


def record(events: list[str]):
    _record(events)


def _exported():
    return 1


def _hook():
    return 2


def _tested():
    return 3


class Sensor:
    def _read(self):
        return 4


def observe(sensor: Sensor, other):
    sensor._read()
    return other._read()


def hooks(events):
    _record(events)
    _exported()
    _tested()
    _hook()
    return _hook, _record(events)
