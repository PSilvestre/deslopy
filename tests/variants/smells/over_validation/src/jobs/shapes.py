type Size = int | None


def scaled(size: int | None = None) -> int:
    return 1 if size is None else size * 2


def resize(size: Size) -> int:
    return scaled(size)


def ones(count: int | None = None) -> list[int]:
    return [1] * (count or 1)


def zeros(count: int | None = None) -> list[int]:
    return [0] * (count or 1)


class Grid:
    ones = staticmethod(ones)
    zeros = empty = staticmethod(zeros)

    def __init__(self, cells: int | None = None) -> None:
        self.cells = cells or 0


class Board(Grid):
    def __init__(self) -> None:
        super().__init__(None)


def make() -> list[int]:
    print(Board().cells, Grid(3).cells, resize(4))
    return ones(2) + Grid.ones() + zeros(2) + Grid.empty()
