class RunQueue:
    def __init__(self, limit: int) -> None:
        self.items: list[int] = []
        self.head = 0
        self.limit = limit

    def full(self) -> bool:
        return self.backlog() >= self.limit

    def push(self, task: int) -> None:
        self.items.append(task)

    def pop(self) -> int | None:
        if self.head >= len(self.items):
            return None
        task = self.items[self.head]
        self.head += 1
        return task

    def backlog(self) -> int:
        return len(self.items) - self.head
