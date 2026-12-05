from runqueue.queue import RunQueue


def backlog(queue: RunQueue) -> int:
    return queue.backlog()


def drained(queue: RunQueue) -> bool:
    # Reading a number is no leak.
    return queue.backlog() == 0 and queue.head > 0
