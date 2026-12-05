from runqueue import queue, sched


def run(tasks: list[int]) -> int:
    ready = queue.fresh(4)
    ran = 0
    for task in tasks:
        if not sched.admit(ready, task):
            ran += drain(ready)
    return ran + sched.backlog(ready)


def drain(ready: queue.RunQueue) -> int:
    ran = 0
    while not sched.drained(ready):
        if sched.next_task(ready) is not None:
            ran += 1
    return ran
