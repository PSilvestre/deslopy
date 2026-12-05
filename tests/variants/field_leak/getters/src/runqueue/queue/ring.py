class RunQueue:
    def __init__(self, limit: int) -> None:
        self.items: list[int] = []
        self.head = 0
        self.limit = limit

    def tasks(self) -> list[int]:
        """The tasks, done and to do."""
        return self.items

    def position(self) -> int:
        return self.head

    def move_to(self, head: int) -> None:
        self.head = head

    def full(self) -> bool:
        return len(self.items) - self.head >= self.limit
