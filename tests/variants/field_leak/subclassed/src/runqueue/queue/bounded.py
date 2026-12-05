from runqueue.queue.ring import RunQueue


class BoundedQueue(RunQueue):
    """It assigns what it inherits again: the attribute stays `RunQueue`'s."""

    def done(self) -> list[int]:
        return self.items[: self.head]

    def drop_done(self) -> None:
        self.items = self.items[self.head :]
        self.head = 0
