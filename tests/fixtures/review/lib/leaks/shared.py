from lib.leaks.records import Pool


class Shared:
    """Its own method takes from the pool, so the class guards it."""

    def __init__(self, pool: Pool) -> None:
        self.pool = pool
        self._taken = 0

    def take_one(self) -> int:
        self._taken += 1
        return self.pool.take()


class Left:
    def __init__(self, shared: Shared) -> None:
        self.shared = shared

    def run(self) -> int:
        return self.shared.pool.take()


class Right:
    def __init__(self, shared: Shared) -> None:
        self.shared = shared

    def run(self) -> int:
        return self.shared.pool.take()
