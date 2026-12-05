from runqueue.queue.bounded import BoundedQueue


def trim(queue: BoundedQueue) -> None:
    queue.items.clear()
