from functools import reduce

from runqueue.queue import RunQueue
from runqueue.queue.ring import State


def backlog(queue: RunQueue) -> int:
    # Values that nothing can change: reading them is no leak. So is calling a method that the
    # class body names, or a function that `functools.cache` makes.
    if queue.state is State.IDLE and queue.mode.fair and queue.policy == "fifo":
        queue.on_done(queue.slot)
        queue.ordered([1])
        print(queue.slots, queue.policies, queue.weight(1), queue.weight)
    return len(queue.items) - queue.head


def fair(queues: list[RunQueue]) -> bool:
    # ty knows the queue only in part; what the part that it knows holds counts.
    return reduce(lambda one, other: one.fuller(other), queues).mode.fair


def drained(queue: RunQueue) -> bool:
    # A copy is the reader's own. A read-only type, as `Mapping`, lets the reader change nothing,
    # and nothing can assign a field of a frozen dataclass.
    print(sorted(queue.history), tuple(queue.history), queue.owners[1], queue.waits[0])
    print(queue.spans[0].sizes)
    return queue.head == len(queue.items)
