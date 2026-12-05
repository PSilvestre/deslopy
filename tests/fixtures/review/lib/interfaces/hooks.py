import abc


class Subscriber(abc.ABC):
    @abc.abstractmethod
    def on_step_start(self, step: int) -> None: ...

    @abc.abstractmethod
    def on_step_end(self, step: int) -> None: ...


class Timer(Subscriber):
    """The publisher calls the two hooks of one step in order."""

    def __init__(self) -> None:
        self._started: int | None = None

    def on_step_start(self, step: int) -> None:
        self._started = step

    def on_step_end(self, step: int) -> None:
        if self._started is None:
            raise RuntimeError("a step ended that never started")
        self._started = None
