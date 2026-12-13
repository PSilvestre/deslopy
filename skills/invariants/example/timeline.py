class Timeline:
    def __init__(self):
        self._slots: list[tuple[int, int]] = []

    def book(self, start: int, end: int) -> None:
        if start >= end:
            raise ValueError("empty or reversed slot")
        if any(start < right and left < end for left, right in self._slots):
            raise ValueError("overlapping slot")
        self._slots.append((start, end))

    def busy(self) -> int:
        # relies on TL-1: no minute counts twice
        return sum(end - start for start, end in self._slots)
