class Session:
    def __init__(self, name: str) -> None:
        self.name = name
        self._socket: str | None = None
        self._log: list[str] | None = None
        self.reset()

    def reset(self) -> None:
        self._log = []

    def open(self) -> None:
        self._socket = f"socket {self.name}"

    def rename(self, name: str) -> None:
        if self._socket is not None:
            raise RuntimeError("rename before open")
        self.name = name

    def send(self, data: str) -> None:
        if self._socket is None:
            raise RuntimeError("call open first")
        print(self._socket, data)

    def close(self) -> None:
        assert self._socket is not None
        self._socket = None

    def stop(self) -> None:
        if self._socket is None:
            return
        self._socket = None

    def note(self, line: str) -> None:
        if self._log is None:
            raise RuntimeError("no log")
        self._log.append(line)


class Plan:
    def __init__(self) -> None:
        self._frozen: str | None = None

    def freeze(self) -> None:
        self._frozen = "frozen"

    def add(self, step: str) -> None:
        if self._frozen is not None:
            raise RuntimeError("add before freeze")
        print(step)


class Cache:
    def __init__(self) -> None:
        self._rows: list[int] | None = None

    def load(self) -> None:
        self._rows = [1, 2]

    def rows(self) -> list[int]:
        if self._rows is None:
            self.load()
        assert self._rows is not None
        return self._rows


class Lock:
    def __init__(self) -> None:
        self._held: str | None = None

    def __enter__(self) -> "Lock":
        self._held = "held"
        return self

    def __exit__(self, *_: object) -> None:
        self._held = None

    def owner(self) -> str:
        if self._held is None:
            raise RuntimeError("not held")
        return self._held


def use() -> None:
    session = Session("a")
    session.rename("b")
    session.open()
    session.send("x")
    session.note("y")
    session.stop()
    session.close()
    plan = Plan()
    plan.add("a")
    plan.freeze()
    print(Cache().rows())
    with Lock() as lock:
        print(lock.owner())
