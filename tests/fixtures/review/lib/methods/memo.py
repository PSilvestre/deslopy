import functools


class Search:
    """Five attributes of state; the rest are memoized queries."""

    def __init__(self, a: int, b: int) -> None:
        self.a, self.b = a, b
        self.seen: set[int] = set()
        self.best = 0
        self.rounds = 0
        self.square = functools.cache(lambda x: x * x)
        self.cube = functools.cache(lambda x: x * x * x)
        self.double = functools.cache(self._double)
        self.half = functools.cache(self._half)
        self.plus_a = functools.cache(lambda x: x + self.a)
        self.plus_b = functools.cache(lambda x: x + self.b)
        self.minus_a = functools.cache(lambda x: x - self.a)
        self.minus_b = functools.cache(lambda x: x - self.b)
        self.times_a = functools.cache(lambda x: x * self.a)
        self.times_b = functools.cache(lambda x: x * self.b)
        self.mod_a = functools.cache(lambda x: x % self.a)
        self.mod_b = functools.cache(lambda x: x % self.b)

    def _double(self, x: int) -> int:
        return 2 * x

    def _half(self, x: int) -> int:
        return x // 2

    def step(self) -> None:
        self.rounds += 1
        self.seen.add(self.square(self.rounds))
        self.best = max(self.best, self.cube(self.rounds), self.double(1), self.half(1), self.plus_a(1), self.plus_b(1), self.minus_a(1), self.minus_b(1), self.times_a(1), self.times_b(1), self.mod_a(1), self.mod_b(1))
