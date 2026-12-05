class Door:
    """A phase guard: lock is refused only while someone is inside."""

    def __init__(self) -> None:
        self._visitor: str | None = None

    def enter(self, visitor: str) -> None:
        if self._visitor is not None:
            raise RuntimeError("occupied")
        self._visitor = visitor

    def leave(self) -> None:
        self._visitor = None

    def lock(self) -> None:
        if self._visitor is not None:
            raise RuntimeError("someone is inside")
