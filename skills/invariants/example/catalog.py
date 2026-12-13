class Catalog:
    def __init__(self, ids: tuple[int, ...]):
        self._ids = ids

    def count(self) -> int:
        return len(self._ids)

    def first(self) -> int:
        return self._ids[0]


def load_catalog(ids: list[int]) -> Catalog:
    if not ids:
        raise ValueError("empty catalog")
    return Catalog(tuple(sorted(set(ids))))
