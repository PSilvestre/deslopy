import boot.kernel


class Timers:
    def __init__(self) -> None:
        self.armed: list[int] = []

    # A forwarder, as a `def` that passes its parameters on is, and names for a function.
    run = lambda timers, tasks: boot.kernel.tick(tasks, timers)
    __len__ = due = boot.kernel.due

    def arm(self, task: int) -> None:
        self.armed.append(task)

    def fire(self) -> list[int]:
        fired, self.armed = self.armed, []
        return fired
