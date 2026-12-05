import queue


class Worker:
    def __init__(self) -> None:
        self.jobs: queue.Queue[int] = queue.Queue()
        self._done = 0

    def run(self) -> None:
        self.jobs.get()
        self._done += 1


def feed(worker: Worker) -> None:
    worker.jobs.put(1)
