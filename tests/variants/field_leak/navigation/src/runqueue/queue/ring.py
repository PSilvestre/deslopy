class Clock:
    def __init__(self) -> None:
        self.now = 0

    def tick(self) -> int:
        self.now += 1
        return self.now


class RunQueue:
    def __init__(self, limit: int) -> None:
        self.items: list[int] = []
        self.head = 0
        self.limit = limit
        self.clock = Clock()

    def full(self) -> bool:
        self.clock.tick()
        return len(self.items) - self.head >= self.limit
