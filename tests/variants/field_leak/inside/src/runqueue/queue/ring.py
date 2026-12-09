class RunQueue:
    def __init__(self, limit: int) -> None:
        self.items: list[int] = []
        self.head = 0
        self.limit = limit

    def full(self) -> bool:
        return len(self.items) - self.head >= self.limit


def refill(queue: RunQueue, tasks: list[int]) -> None:
    """The module that defines a class hides its attributes: its code is inside."""
    queue.items.extend(tasks)
    queue.head = 0
