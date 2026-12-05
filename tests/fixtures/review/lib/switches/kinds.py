import enum


class Op:
    def __init__(self, kind: str) -> None:
        self.kind = kind


class Job:
    def __init__(self, perf_kind: str) -> None:
        self.perf_kind = perf_kind


def window(op: Op) -> int:
    return 1 if op.kind == "F" else 2 if op.kind == "B" else 0


def cost(job: Job) -> int:
    return 3 if job.perf_kind == "F" else 4 if job.perf_kind == "B" else 0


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
