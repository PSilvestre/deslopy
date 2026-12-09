from runqueue.queue.ring import RunQueue


class BoundedQueue(RunQueue):
    def done(self) -> list[int]:
        return self.items[: self.head]


def drop_done(queue: RunQueue) -> None:
    """So is the module that defines a subclass of it."""
    queue.items = queue.items[queue.head :]
    queue.head = 0
