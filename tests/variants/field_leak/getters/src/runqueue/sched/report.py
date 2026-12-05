from runqueue.queue import RunQueue


def backlog(queue: RunQueue) -> int:
    return len(queue.tasks()) - queue.position()


def drained(queue: RunQueue) -> bool:
    return queue.position() == len(queue.tasks())
