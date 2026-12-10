from lib.switches.kinds import Op, SpanKind


class Span:
    def __init__(self, kind: SpanKind) -> None:
        self.kind = kind

    def due(self, step: int) -> bool:
        if self.kind is SpanKind.EVERY:
            return True
        if self.kind is SpanKind.ONCE:
            return step == 0
        return False

    def label(self) -> str:
        if self.kind is SpanKind.EVERY:
            return "every"
        if self.kind is SpanKind.ONCE:
            return "once"
        return "never"


def width(op: Op) -> int:
    if op.kind == "F":
        return 8
    if op.kind == "B":
        return 16
    raise ValueError(op.kind)
