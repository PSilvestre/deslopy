from inventory import store as stores
from inventory.store import Store


def run(pairs: list[tuple[int, int]]) -> int:
    store = Store(8)
    for key, value in pairs:
        if stores.is_full(store) or not store.insert(key, value):
            stores.remove(store, key)
    kept = sum(1 for key, _ in pairs if stores.contains(store, key))
    found = sum(1 for key, _ in pairs if store.get(key) is not None)
    rest = kept + found + stores.room(store) + store.limit()
    return stores.total(store) + (stores.largest(store) or 0) + rest
