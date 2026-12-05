class Tally:
    def __init__(self, levels: int) -> None:
        self._counts = [0] * levels

    def record(self, level: int) -> None:
        self._counts[level] += 1

    def busiest(self) -> int:
        return self._counts.index(max(self._counts))

    def count(self, level: int) -> int:
        return self._counts[level]

    def total(self) -> int:
        return sum(self._counts)
