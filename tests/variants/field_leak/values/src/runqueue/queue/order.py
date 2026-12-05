def ordered[T](queue: T, items: list[int]) -> list[int]:
    return sorted(items) if queue else items


class Mode:
    """A class of the same name as the frozen `Mode` of `ring`, which it does not change."""

    def __init__(self) -> None:
        self.count = 0
