class Rate:
    def __init__(self, start: int) -> None:
        self._start = start
        self._lines = 0
        self._last = start

    def observe(self, second: int) -> None:
        self._lines += 1
        self._last = second

    def per_second(self) -> int:
        return self._lines // max(self._last - self._start, 1)
