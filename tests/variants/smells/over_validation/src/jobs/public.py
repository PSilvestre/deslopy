from jobs.tools import read as parse

__all__ = ("parse", "connect", "Service")


def connect(address: str | None) -> str:
    return address or "localhost"


class Service:
    def run(self, count: int):
        if not isinstance(count, int):
            raise TypeError("count")
        self._save(count)

    def _save(self, count: int | None):
        print(count)


connect("local")
Service().run(parse("2"))
