from runqueue.queue import RunQueue
from runqueue.queue.ring import Clock


def backlog(queue: RunQueue) -> int:
    # The clock is a part of the queue: the code reaches through the queue to call it, or hands
    # it on. Handing on the list of tasks is work on it: the call can change it.
    queue.clock.tick()
    stamp(queue.clock)
    return len(queue.items) - queue.head - sum(queue.items)


def stamp(clock: Clock) -> int:
    return clock.tick()


def drained(queue: RunQueue) -> bool:
    return queue.head == len(queue.items)
