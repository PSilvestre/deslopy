from boot.kernel.timers import Timers


class Tasks:
    def __init__(self) -> None:
        self.ready: list[int] = []

    def spawn(self, timers: Timers, task: int) -> None:
        timers.arm(task)

    def wake(self, task: int) -> None:
        self.ready.append(task)
