from runqueue.queue import RunQueue


def backlog(queue: RunQueue) -> int:
    # The clock is a part of the queue: the code reaches through the queue to call it.
    queue.clock.tick()
    return len(queue.items) - queue.head


def drained(queue: RunQueue) -> bool:
    return queue.head == len(queue.items)
