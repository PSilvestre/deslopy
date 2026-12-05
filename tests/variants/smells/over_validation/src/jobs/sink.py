from typing import Protocol


class Sink(Protocol):
    def put(self, job: str, tag: str | None = None) -> None: ...


class FileSink:
    def put(self, job: str, tag: str | None = None) -> None:
        print(job, tag)


def flush(sink: Sink, direct: FileSink) -> None:
    sink.put("a", None)
    direct.put("b", "x")
