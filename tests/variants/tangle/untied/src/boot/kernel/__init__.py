from boot.kernel.timers import Timers


class Tasks:
    def __init__(self) -> None:
        self.ready: list[int] = []

    def wake(self, task: int) -> None:
        self.ready.append(task)


def tick(tasks: Tasks, timers: Timers) -> None:
    for task in timers.fire():
        tasks.wake(task)


def due(timers: Timers) -> int:
    return len(timers.armed)
