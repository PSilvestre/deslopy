import enum


class Op:
    def __init__(self, kind: str) -> None:
        self.kind = kind


class Job:
    def __init__(self, perf_kind: str) -> None:
        self.perf_kind = perf_kind


def window(op: Op) -> int:
    if op.kind == "F":
        return 1
    if op.kind == "B":
        return 2
    raise ValueError(op.kind)


def cost(job: Job) -> int:
    if job.perf_kind == "F":
        return 3
    if job.perf_kind == "B":
        return 4
    raise ValueError(job.perf_kind)


class Bar:
    def __init__(self, kind: str) -> None:
        self.kind = kind


class Transfer:
    def __init__(self, kind: str) -> None:
        self.kind = kind


class SpanKind(enum.Enum):
    EVERY = 1
    ONCE = 2
    NEVER = 3
