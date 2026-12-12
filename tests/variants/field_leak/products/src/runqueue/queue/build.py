from dataclasses import dataclass


class Graph:
    def __init__(self):
        self.nodes: list[str] = []

    def add(self, label: str):
        self.nodes.append(label)


class Context:
    def __init__(self):
        self._build()

    def _build(self):
        self.graph = Graph()
        self._count = 0

    def count(self):
        self._count += 1
        return self._count


@dataclass
class Event:
    start: int
    duration: int
    stop: int
    offset: int = 0

    def copy(self):
        return Event(self.start, duration=self.duration, stop=self.stop, offset=self.offset)

    def row(self):
        return {"start": self.start, "duration": self.duration, "stop": self.stop, "offset": self.offset}

    def expired(self, now: int):
        return self.stop + self.offset < now


class Job:
    def __init__(self):
        self.result = 0
        self._done = False

    def snapshot(self):
        if not self._done:
            raise RuntimeError("pending")
        return {"result": self.result}


class Resettable:
    def __init__(self):
        self._build()

    def _build(self):
        self.graph = Graph()
        self._count = 0

    def reset(self):
        self._build()
