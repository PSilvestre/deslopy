"""Jobs on disk.

- **R1**: a job is read once.
"""


def load(path: str, limit: int | None = None) -> list[str]:
    """The jobs in ``path``, at most ``limit`` of them (R1)."""
    with open(path) as file:
        jobs = file.read().splitlines()
    return jobs if limit is None else jobs[:limit]


def fetch(url: str, timeout: float | None = None) -> str:
    return f"{url} {timeout}"


def report(count: int | None = None) -> str:
    return f"{count}"


class Pool:
    def __init__(self, size: int, name: str | None = None) -> None:
        self.size = size
        self.name = name


class Store:
    def save(self, at: str | None = None) -> str:
        return f"{at}"


class FileStore(Store):
    def save(self, at: str | None = None) -> str:
        return f"file {at}"
