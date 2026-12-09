from lib.leaks.worker import Worker


def feed(worker: Worker) -> None:
    worker.jobs.put(1)
