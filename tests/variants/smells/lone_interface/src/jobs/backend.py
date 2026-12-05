from abc import ABC, abstractmethod


class Backend(ABC):
    @abstractmethod
    def run(self, job: str) -> str: ...


class LocalBackend(Backend):
    def run(self, job: str) -> str:
        return job


class Sink(ABC):
    @abstractmethod
    def put(self, job: str) -> None: ...


class FileSink(Sink):
    def put(self, job: str) -> None:
        print(job)


class NullSink(Sink):
    def put(self, job: str) -> None:
        del job
