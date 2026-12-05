from runqueue.queue.ring import RunQueue


class BoundedQueue(RunQueue):
    """A subclass works on what it inherits as on its own, and assigns it again."""

    def done(self) -> list[int]:
        return self.items[: self.head]

    def drop_done(self) -> None:
        self.items = self.items[self.head :]
        self.head = 0
