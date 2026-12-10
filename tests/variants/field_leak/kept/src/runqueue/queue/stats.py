class Stats:
    """A record: no method keeps `done` or `failed` in step with what it keeps."""

    def __init__(self) -> None:
        self.done: list[int] = []
        self.failed: list[int] = []
        self._names: dict[int, str] = {}

    def total(self) -> int:
        return len(self.done) + len(self.failed)

    def name(self, job: int) -> str:
        if job not in self._names:
            self._names[job] = f"job-{job}"
        return self._names[job]


class Ledger:
    """Keeps `used` in step with `_peak`, through a method that it calls."""

    def __init__(self) -> None:
        self.used: list[int] = []
        self._peak = 0

    def add(self, size: int) -> None:
        self.used.append(size)
        self._note()

    def _note(self) -> None:
        self._peak = max(self._peak, sum(self.used))
