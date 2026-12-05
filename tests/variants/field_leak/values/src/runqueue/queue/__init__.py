from runqueue.queue.ring import RunQueue


def fresh(limit: int) -> RunQueue:
    return RunQueue(limit, print)
