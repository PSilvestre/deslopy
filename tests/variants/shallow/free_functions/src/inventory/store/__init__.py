from inventory.store.table import Table


class Store:
    def __init__(self, limit: int) -> None:
        self.table = Table()
        self.limit_of = limit

    def limit(self) -> int:
        return self.limit_of

    def insert(self, key: int, value: int) -> bool:
        if self.table.count() >= self.limit_of:
            return False
        self.table.put(key, value)
        return True

    def get(self, key: int) -> int | None:
        at = self.table.find(key)
        return None if at is None else self.table.value(at)


def remove(store: Store, key: int) -> int | None:
    at = store.table.find(key)
    return None if at is None else store.table.take(at)


def contains(store: Store, key: int) -> bool:
    return store.table.find(key) is not None


def room(store: Store) -> int:
    return store.limit_of - store.table.count()


def is_full(store: Store) -> bool:
    return room(store) == 0


def total(store: Store) -> int:
    return sum(store.table.value(at) for at in range(store.table.count()))


def largest(store: Store) -> int | None:
    return max((store.table.value(at) for at in range(store.table.count())), default=None)
