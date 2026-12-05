from runqueue.queue import RunQueue


def admit(queue: RunQueue, task: int) -> bool:
    if queue.full():
        return False
    queue.tasks().append(task)
    return True


def next_task(queue: RunQueue) -> int | None:
    if queue.position() >= len(queue.tasks()):
        return None
    task = queue.tasks()[queue.position()]
    queue.move_to(queue.position() + 1)
    return task
