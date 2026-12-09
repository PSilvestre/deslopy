from lib.leaks.shared import Shared


class Left:
    def __init__(self, shared: Shared) -> None:
        self.shared = shared

    def run(self) -> int:
        return self.shared.pool.take()


class Right:
    def __init__(self, shared: Shared) -> None:
        self.shared = shared

    def run(self) -> int:
        return self.shared.pool.take()
